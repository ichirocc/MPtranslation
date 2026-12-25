//! Kaldi's log-mel features (the sound mirrored at both ends: snip_edges = false), as VietASR
//! (vietnamese.rs) and the voice model of speaker.rs were trained with.

use crate::team::{Parts, Team};

const SR: usize = 16000;
const SHIFT: usize = 160; // 10 ms
const WINDOW: usize = 400; // 25 ms
const FFT: usize = 512;
const LOW: f64 = 20.0;
const PREEMPH: f64 = 0.97;
pub const N_MELS: usize = 80;

/// Kaldi's mel bands: triangles in mel over the bins below the Nyquist one.
fn mel_bands(high: f64) -> Vec<(usize, Vec<f64>)> {
    let mel = |f: f64| 1127.0 * (1.0 + f / 700.0).ln();
    let (lo, step) = (mel(LOW), (mel(high) - mel(LOW)) / (N_MELS + 1) as f64);
    (0..N_MELS)
        .map(|b| {
            let (left, center, right) = (
                lo + b as f64 * step,
                lo + (b + 1) as f64 * step,
                lo + (b + 2) as f64 * step,
            );
            let w: Vec<f64> = (0..FFT / 2)
                .map(|i| {
                    let m = mel(i as f64 * SR as f64 / FFT as f64);
                    if m <= left || m >= right {
                        0.0
                    } else if m <= center {
                        (m - left) / (center - left)
                    } else {
                        (right - m) / (right - center)
                    }
                })
                .collect();
            let first = w.iter().position(|&v| v > 0.0).unwrap_or(0);
            let last = w.iter().rposition(|&v| v > 0.0).unwrap_or(0);
            (first, w[first..=last].to_vec())
        })
        .collect()
}

/// In-place radix-2 FFT (length a power of two).
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len <<= 1;
    }
}

pub struct Fbank {
    window: Vec<f64>,
    /// per mel band: the first FFT bin and the weights from there
    mel: Vec<(usize, Vec<f64>)>,
}

impl Fbank {
    /// `high`: the upper end of the highest band in Hz, as the model was trained with.
    pub fn new(high: f64) -> Fbank {
        let step = 2.0 * std::f64::consts::PI / (WINDOW - 1) as f64;
        Fbank {
            window: (0..WINDOW)
                .map(|i| (0.5 - 0.5 * (step * i as f64).cos()).powf(0.85))
                .collect(),
            mel: mel_bands(high),
        }
    }

    /// Log-mel features [frames][80]: one frame per 10 ms, worked out by this thread.
    pub fn features_here(&self, pcm: &[f32]) -> (Vec<f32>, usize) {
        let frames = Self::frames(pcm);
        let mut out = vec![0f32; frames * N_MELS];
        self.rows(pcm, 0, &mut out);
        (out, frames)
    }

    /// The same, spread over the team.
    pub fn features(&self, team: &Team, pcm: &[f32]) -> (Vec<f32>, usize) {
        let frames = Self::frames(pcm);
        let mut out = vec![0f32; frames * N_MELS];
        let po = Parts::new(&mut out[..]);
        const ROWS: usize = 16;
        team.for_chunks(frames.div_ceil(ROWS), &|c| {
            let first = c * ROWS;
            let n = ROWS.min(frames - first);
            // SAFETY: these rows belong to this task only
            let rows = unsafe { po.range(first * N_MELS, n * N_MELS) };
            self.rows(pcm, first, rows);
        });
        (out, frames)
    }

    fn frames(pcm: &[f32]) -> usize {
        (pcm.len() + SHIFT / 2) / SHIFT
    }

    /// The rows of the frames from `first` on.
    fn rows(&self, pcm: &[f32], first: usize, out: &mut [f32]) {
        let n = pcm.len() as isize;
        let (mut re, mut im) = (vec![0f64; FFT], vec![0f64; FFT]);
        for (f, row) in out.chunks_exact_mut(N_MELS).enumerate() {
            let start = ((first + f) * SHIFT + SHIFT / 2) as isize - (WINDOW / 2) as isize;
            re.fill(0.0);
            im.fill(0.0);
            for (k, r) in re[..WINDOW].iter_mut().enumerate() {
                let mut i = start + k as isize;
                while i < 0 || i >= n {
                    i = if i < 0 { -i - 1 } else { 2 * n - 1 - i };
                }
                *r = pcm[i as usize] as f64;
            }
            let mean = re[..WINDOW].iter().sum::<f64>() / WINDOW as f64;
            for r in re[..WINDOW].iter_mut() {
                *r -= mean;
            }
            for k in (0..WINDOW).rev() {
                re[k] = (re[k] - PREEMPH * re[k.saturating_sub(1)]) * self.window[k];
            }
            fft(&mut re, &mut im);
            for (v, (low, w)) in row.iter_mut().zip(&self.mel) {
                let power = |i: usize| re[i] * re[i] + im[i] * im[i];
                let e: f64 = w.iter().zip(*low..).map(|(&q, i)| q * power(i)).sum();
                *v = e.max(f32::EPSILON as f64).ln() as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn mel_bands_cover_the_range_once() {
        let m = mel_bands(7600.0);
        assert_eq!(m.len(), N_MELS);
        // inside the range the falling side of one triangle and the rising side of the next add up to 1
        let mut sum = vec![0.0; FFT / 2];
        for (first, w) in &m {
            for (i, v) in w.iter().enumerate() {
                sum[first + i] += v;
            }
        }
        let (lo, hi) = (m[1].0 + 1, m[N_MELS - 1].0);
        assert!(sum[lo..hi].iter().all(|v| (v - 1.0).abs() < 1e-9));
    }

    #[test]
    fn fft_of_a_tone() {
        let n = 64;
        let mut re: Vec<f64> = (0..n)
            .map(|i| (2.0 * PI * 5.0 * i as f64 / n as f64).cos())
            .collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        assert!((re[5] - 32.0).abs() < 1e-9 && (re[59] - 32.0).abs() < 1e-9);
        assert!(re
            .iter()
            .enumerate()
            .all(|(i, v)| i == 5 || i == 59 || v.abs() < 1e-9));
    }
}
