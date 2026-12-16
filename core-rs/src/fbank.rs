//! Log-mel front ends for the two ASR models.
//!
//! Parakeet (NeMo AudioToMelSpectrogramPreprocessor):
//!   preemphasis 0.97 on the whole signal, center=True with zero padding of
//!   n_fft/2, n_fft=512, symmetric Hann window of 400 samples centred in the
//!   FFT frame, power spectrum, librosa slaney mel scale + slaney norm,
//!   log(x + 2^-24), per-feature normalisation with unbiased std + 1e-5.
//!
//! Whisper (whisper.audio.log_mel_spectrogram):
//!   center=True with reflect padding of n_fft/2, n_fft=400, periodic Hann
//!   window of 400 samples, power spectrum, the last STFT frame dropped,
//!   librosa slaney mel scale + slaney norm, log10 clamped at 1e-10, floor at
//!   max-8, then (x+4)/4.
//!
//! Frames are independent, so they are computed on several threads; each frame
//! is computed exactly as on one thread, so the result does not depend on the
//! thread count.
// Index loops mirror the reference formulas (NeMo / Whisper); keep them readable.
#![allow(clippy::needless_range_loop)]

use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

pub const SAMPLE_RATE: usize = 16000;
const WIN_LEN: usize = 400;
const HOP_LEN: usize = 160;
const FFT512: usize = 512;

#[derive(Clone, Copy)]
struct C64 {
    re: f64,
    im: f64,
}

fn twiddles() -> &'static [C64] {
    static TW: OnceLock<Vec<C64>> = OnceLock::new();
    TW.get_or_init(|| {
        (0..FFT512 / 2)
            .map(|k| {
                let ang = -2.0 * PI * k as f64 / FFT512 as f64;
                C64 {
                    re: ang.cos(),
                    im: ang.sin(),
                }
            })
            .collect()
    })
}

/// Radix-2 FFT for n = 512 (Parakeet).
fn fft_radix2_512(a: &mut [C64]) {
    let n = FFT512;
    let tw = twiddles();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = n / len;
        let mut i = 0;
        while i < n {
            for k in 0..len / 2 {
                let u = a[i + k];
                let w = tw[k * step];
                let x = a[i + k + len / 2];
                let v = C64 {
                    re: x.re * w.re - x.im * w.im,
                    im: x.re * w.im + x.im * w.re,
                };
                a[i + k] = C64 {
                    re: u.re + v.re,
                    im: u.im + v.im,
                };
                a[i + k + len / 2] = C64 {
                    re: u.re - v.re,
                    im: u.im - v.im,
                };
            }
            i += len;
        }
        len <<= 1;
    }
}

fn hz_to_mel_slaney(hz: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    if hz < min_log_hz {
        return hz / f_sp;
    }
    let logstep = 6.4f64.ln() / 27.0;
    min_log_hz / f_sp + (hz / min_log_hz).ln() / logstep
}

fn mel_to_hz_slaney(mel: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    if mel < min_log_mel {
        return f_sp * mel;
    }
    let logstep = 6.4f64.ln() / 27.0;
    min_log_hz * (logstep * (mel - min_log_mel)).exp()
}

struct MelTables {
    n_mels: usize,
    n_fft: usize,
    n_bins: usize,
    whisper: bool,
    window: Vec<f64>,
    fb: Vec<Vec<f64>>,
    dft_cos: Vec<f64>,
    dft_sin: Vec<f64>,
}

impl MelTables {
    fn new(n_mels: usize, whisper: bool) -> Self {
        let n_fft = if whisper { 400 } else { 512 };
        let n_bins = n_fft / 2 + 1;
        // Whisper: torch.hann_window(400) (periodic). NeMo: periodic=False (symmetric).
        let denom = if whisper {
            WIN_LEN as f64
        } else {
            (WIN_LEN - 1) as f64
        };
        let window = (0..WIN_LEN)
            .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f64 / denom).cos()))
            .collect();
        let mel_min = hz_to_mel_slaney(0.0);
        let mel_max = hz_to_mel_slaney(SAMPLE_RATE as f64 / 2.0);
        let freqs: Vec<f64> = (0..n_mels + 2)
            .map(|i| {
                mel_to_hz_slaney(mel_min + (mel_max - mel_min) * i as f64 / (n_mels + 1) as f64)
            })
            .collect();
        let mut fb = vec![vec![0.0; n_bins]; n_mels];
        for m in 0..n_mels {
            let (f_l, f_c, f_r) = (freqs[m], freqs[m + 1], freqs[m + 2]);
            let enorm = 2.0 / (f_r - f_l);
            for k in 0..n_bins {
                let f_k = k as f64 * SAMPLE_RATE as f64 / n_fft as f64;
                let lower = (f_k - f_l) / (f_c - f_l);
                let upper = (f_r - f_k) / (f_r - f_c);
                fb[m][k] = enorm * 0.0f64.max(lower.min(upper));
            }
        }
        let (mut dft_cos, mut dft_sin) = (Vec::new(), Vec::new());
        if n_fft != FFT512 {
            dft_cos.resize(n_bins * n_fft, 0.0);
            dft_sin.resize(n_bins * n_fft, 0.0);
            for k in 0..n_bins {
                for i in 0..n_fft {
                    let ang = 2.0 * PI * ((k * i) % n_fft) as f64 / n_fft as f64;
                    dft_cos[k * n_fft + i] = ang.cos();
                    dft_sin[k * n_fft + i] = ang.sin();
                }
            }
        }
        MelTables {
            n_mels,
            n_fft,
            n_bins,
            whisper,
            window,
            fb,
            dft_cos,
            dft_sin,
        }
    }

    fn power_spectrum(&self, frame: &[f64], power: &mut [f64], buf: &mut [C64]) {
        if self.n_fft == FFT512 {
            for i in 0..FFT512 {
                buf[i] = C64 {
                    re: frame[i],
                    im: 0.0,
                };
            }
            fft_radix2_512(buf);
            for k in 0..self.n_bins {
                power[k] = buf[k].re * buf[k].re + buf[k].im * buf[k].im;
            }
        } else {
            let n = self.n_fft;
            for k in 0..self.n_bins {
                let c = &self.dft_cos[k * n..(k + 1) * n];
                let s = &self.dft_sin[k * n..(k + 1) * n];
                let (mut re, mut im) = (0.0, 0.0);
                for i in 0..n {
                    re += frame[i] * c[i];
                    im -= frame[i] * s[i];
                }
                power[k] = re * re + im * im;
            }
        }
    }
}

fn mel_tables(n_mels: usize, whisper: bool) -> Arc<MelTables> {
    static CACHE: OnceLock<Mutex<Vec<Arc<MelTables>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = c
        .iter()
        .find(|t| t.n_mels == n_mels && t.whisper == whisper)
    {
        return t.clone();
    }
    let t = Arc::new(MelTables::new(n_mels, whisper));
    c.push(t.clone());
    t
}

pub fn is_silent_pcm(pcm: &[f32]) -> bool {
    pcm.iter().fold(0.0f32, |m, s| m.max(s.abs())) < 1e-4
}

/// Returns (frames x n_mels row-major by frame, frames). With
/// `fixed_target_frames` > 0 the output is padded or truncated to that many
/// frames (Whisper's 30 s window). `threads` frames are computed in parallel.
pub fn compute_log_mel(
    pcm: &[f32],
    n_mels: usize,
    apply_cmvn: bool,
    fixed_target_frames: usize,
    whisper_norm: bool,
    threads: usize,
) -> (Vec<f32>, usize) {
    if pcm.len() < 2 || n_mels == 0 {
        return (Vec::new(), 0);
    }
    let tbl = mel_tables(n_mels, whisper_norm);
    let n_fft = tbl.n_fft;
    let pad = n_fft / 2;
    let n = pcm.len();

    // Centre padding: reflect for Whisper, zeros (after preemphasis) for NeMo.
    // With a fixed 30 s window Whisper first appends zeros to the audio, so
    // only the left edge is reflected and frames may run past the audio.
    let zero_tail = whisper_norm && fixed_target_frames > 0;
    let mut src = vec![0.0f64; n + 2 * pad + if zero_tail { WIN_LEN } else { 0 }];
    if whisper_norm {
        for i in 0..n {
            src[pad + i] = pcm[i] as f64;
        }
        for i in 0..pad {
            src[pad - 1 - i] = pcm[(i + 1).min(n - 1)] as f64;
            if !zero_tail {
                src[pad + n + i] = pcm[(n as isize - 2 - i as isize).max(0) as usize] as f64;
            }
        }
    } else {
        src[pad] = pcm[0] as f64;
        for i in 1..n {
            src[pad + i] = pcm[i] as f64 - 0.97 * pcm[i - 1] as f64;
        }
    }

    let mut raw_frames = 1 + n / HOP_LEN;
    if zero_tail {
        raw_frames = (n + pad).div_ceil(HOP_LEN); // last frame that still overlaps audio
    } else if whisper_norm {
        raw_frames -= 1; // whisper drops the last STFT frame
    }
    if raw_frames == 0 {
        return (Vec::new(), 0);
    }
    let out_frames = if fixed_target_frames > 0 {
        fixed_target_frames
    } else {
        raw_frames
    };
    let proc_frames = raw_frames.min(out_frames);
    let win_off = (n_fft - WIN_LEN) / 2; // torch.stft centres a shorter window in the frame

    let mut mel = vec![0.0f32; out_frames * n_mels];
    let threads = threads.clamp(1, 8).min(proc_frames.max(1));
    let per = proc_frames.div_ceil(threads);
    let src = &src;
    let tbl_ref = &tbl;
    let max_log10 = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (ci, chunk) in mel[..proc_frames * n_mels]
            .chunks_mut(per * n_mels)
            .enumerate()
        {
            handles.push(scope.spawn(move || {
                let mut frame = vec![0.0f64; n_fft];
                let mut power = vec![0.0f64; tbl_ref.n_bins];
                let mut buf = vec![C64 { re: 0.0, im: 0.0 }; n_fft];
                let mut mx = -1e30f64;
                for (fi, row) in chunk.chunks_mut(n_mels).enumerate() {
                    let t = ci * per + fi;
                    let base = t * HOP_LEN;
                    frame.iter_mut().for_each(|v| *v = 0.0);
                    for i in 0..WIN_LEN {
                        frame[win_off + i] = src[base + win_off + i] * tbl_ref.window[i];
                    }
                    tbl_ref.power_spectrum(&frame, &mut power, &mut buf);
                    for (m, out) in row.iter_mut().enumerate() {
                        let e: f64 = tbl_ref.fb[m]
                            .iter()
                            .zip(power.iter())
                            .map(|(f, p)| f * p)
                            .sum();
                        let val = if whisper_norm {
                            let v = e.max(1e-10).log10();
                            mx = mx.max(v);
                            v
                        } else {
                            (e + 5.960464477539063e-08).ln() // 2^-24, NeMo log_zero_guard_value
                        };
                        *out = val as f32;
                    }
                }
                mx
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or(-1e30))
            .fold(-1e30f64, f64::max)
    });

    if whisper_norm {
        // Frames past the audio are log10(1e-10) in Whisper's 30 s padding, i.e. clamped to max-8.
        let floor_val = max_log10 - 8.0;
        for t in 0..out_frames {
            for m in 0..n_mels {
                let idx = t * n_mels + m;
                let v = if t < proc_frames {
                    (mel[idx] as f64).max(floor_val)
                } else {
                    floor_val
                };
                mel[idx] = ((v + 4.0) / 4.0) as f32;
            }
        }
    } else if apply_cmvn && proc_frames > 1 {
        for m in 0..n_mels {
            let mut sum = 0.0f64;
            for t in 0..proc_frames {
                sum += mel[t * n_mels + m] as f64;
            }
            let mean = sum / proc_frames as f64;
            let mut sq = 0.0f64;
            for t in 0..proc_frames {
                let d = mel[t * n_mels + m] as f64 - mean;
                sq += d * d;
            }
            let inv_std = 1.0 / ((sq / (proc_frames - 1) as f64).sqrt() + 1e-5);
            for t in 0..proc_frames {
                let idx = t * n_mels + m;
                mel[idx] = ((mel[idx] as f64 - mean) * inv_std) as f32;
            }
        }
    }
    (mel, out_frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * 0.05).sin() * 0.3 + ((i * 7919) % 101) as f32 * 1e-4)
            .collect()
    }

    #[test]
    fn thread_count_does_not_change_features() {
        let pcm = tone(16000 * 3 + 123);
        for (n_mels, cmvn, target, wn) in [
            (80, true, 0, false),
            (128, true, 0, false),
            (128, false, 3000, true),
            (80, false, 0, true),
        ] {
            let (a, fa) = compute_log_mel(&pcm, n_mels, cmvn, target, wn, 1);
            let (b, fb) = compute_log_mel(&pcm, n_mels, cmvn, target, wn, 4);
            assert_eq!(fa, fb);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn frame_counts() {
        let pcm = tone(16000);
        assert_eq!(compute_log_mel(&pcm, 80, true, 0, false, 2).1, 101);
        assert_eq!(compute_log_mel(&pcm, 128, false, 3000, true, 2).1, 3000);
        assert_eq!(compute_log_mel(&pcm, 80, false, 0, true, 2).1, 100);
        assert!(is_silent_pcm(&[0.0; 100]));
        assert!(!is_silent_pcm(&pcm));
    }
}
