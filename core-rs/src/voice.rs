//! Is there a voice in this audio? Used before Whisper, whose
//! large-v3-turbo decoder gives no usable <|nospeech|> probability: on fan
//! noise, clicks or a cough it confidently writes "Hãy subscribe cho kênh ..."
//! or "Cảm ơn các bạn đã theo dõi ...".
//!
//! A frame is voiced when its normalised autocorrelation has a clear peak at
//! a pitch period (60-400 Hz) after a dip, which vowels have and noise,
//! clicks and knocks do not. Low-pass noise (a fan) has a high but steadily
//! falling autocorrelation, so the dip is required.

const SR: usize = 16000;
const FRAME: usize = 512;
const HOP: usize = 320; // 20 ms
const LAG_MIN: usize = SR / 400;
const LAG_MAX: usize = SR / 60;
const PEAK_MIN: f32 = 0.6;
const DIP_MIN: f32 = 0.3;
const SPEECH_GAP: usize = SR * 3 / 10;

/// Which frames (of 32 ms, one every 20 ms) are voiced.
fn voiced_frames(pcm: &[f32]) -> Vec<bool> {
    if pcm.len() < FRAME {
        return Vec::new();
    }
    let frames = || {
        (0..=pcm.len() - FRAME)
            .step_by(HOP)
            .map(|i| &pcm[i..i + FRAME])
    };
    let energy: Vec<f32> = frames().map(variance).collect();
    // Frames far below the loud part of the clip (pauses) are not judged.
    let mut sorted = energy.clone();
    sorted.sort_by(f32::total_cmp);
    let p90 = sorted[(sorted.len() * 9 / 10).min(sorted.len() - 1)];
    let floor = (0.05 * p90).max(1e-10);
    let mut buf = vec![0f32; FRAME];
    let mut r = vec![0f32; LAG_MAX + 2];
    let voiced = |(f, &e): (&[f32], &f32)| {
        if e < floor {
            return false;
        }
        let mean = f.iter().sum::<f32>() / FRAME as f32;
        for (d, &s) in buf.iter_mut().zip(f) {
            *d = s - mean;
        }
        frame_voiced(&buf, &mut r)
    };
    frames().zip(&energy).map(voiced).collect()
}

/// Voiced time in ms and the voiced share of the whole clip.
pub fn voiced(pcm: &[f32]) -> (f32, f32) {
    let n_voiced = voiced_frames(pcm).into_iter().filter(|&v| v).count();
    let ms = (n_voiced * HOP) as f32 * 1000.0 / SR as f32;
    let total_ms = pcm.len() as f32 * 1000.0 / SR as f32;
    (ms, ms / total_ms.max(1.0))
}

/// For every whole stretch of `frame` samples, whether somebody speaks in it: voiced sound, and what
/// lies between two voiced sounds less than SPEECH_GAP apart (consonants, short stops).
pub fn speech(pcm: &[f32], frame: usize) -> Vec<bool> {
    let mut out = vec![false; pcm.len() / frame];
    let mut last: Option<usize> = None;
    for (i, _) in voiced_frames(pcm).iter().enumerate().filter(|(_, &v)| v) {
        let at = i * HOP + FRAME / 2;
        let from = last.filter(|&l| at - l <= SPEECH_GAP).unwrap_or(at);
        for o in out.iter_mut().take(at / frame + 1).skip(from / frame) {
            *o = true;
        }
        last = Some(at);
    }
    out
}

/// Enough voice for recognition: 400 ms in all, or a short reply ("Vâng")
/// that is mostly voice.
pub fn has_voice(pcm: &[f32]) -> bool {
    let (ms, share) = voiced(pcm);
    ms >= 400.0 || (ms >= 150.0 && share >= 0.15)
}

fn variance(f: &[f32]) -> f32 {
    let n = f.len() as f32;
    let mean = f.iter().sum::<f32>() / n;
    f.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / n
}

fn frame_voiced(f: &[f32], r: &mut [f32]) -> bool {
    let n = f.len();
    for (lag, slot) in r.iter_mut().enumerate().skip(1) {
        let (a, b) = (&f[..n - lag], &f[lag..]);
        let (mut ab, mut aa, mut bb) = (0f32, 0f32, 0f32);
        for (&x, &y) in a.iter().zip(b) {
            ab += x * y;
            aa += x * x;
            bb += y * y;
        }
        *slot = ab / ((aa * bb).sqrt() + 1e-12);
    }
    let mut lowest = f32::MAX;
    for lag in 1..=LAG_MAX {
        if lag >= LAG_MIN {
            let peak = r[lag] >= r[lag - 1] && r[lag] >= r[lag + 1];
            if peak && r[lag] > PEAK_MIN && r[lag] - lowest >= DIP_MIN {
                return true;
            }
        }
        lowest = lowest.min(r[lag]);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }

    /// A vowel-like sound: glottal pulses at `f0` through two formant resonators.
    fn vowel(ms: usize, f0: f32) -> Vec<f32> {
        let n = SR * ms / 1000;
        let period = SR as f32 / f0;
        let mut x = vec![0f32; n];
        let mut next = 0f32;
        for (i, v) in x.iter_mut().enumerate() {
            if i as f32 >= next {
                *v = 1.0;
                next += period;
            }
        }
        for (fc, bw) in [(700f32, 110f32), (1200.0, 120.0)] {
            let r = (-std::f32::consts::PI * bw / SR as f32).exp();
            let th = 2.0 * std::f32::consts::PI * fc / SR as f32;
            let (a1, a2) = (2.0 * r * th.cos(), -r * r);
            let (mut y1, mut y2) = (0f32, 0f32);
            for v in x.iter_mut() {
                let y = *v + a1 * y1 + a2 * y2;
                y2 = y1;
                y1 = y;
                *v = y;
            }
        }
        let peak = x.iter().fold(0f32, |m, &v| m.max(v.abs()));
        x.iter().map(|v| v / peak * 0.3).collect()
    }

    #[test]
    fn vowels_have_voice() {
        assert!(has_voice(&vowel(1500, 120.0)));
        assert!(has_voice(&vowel(1500, 230.0)));
        // A short reply inside an utterance with 300 ms of preroll and tail.
        let mut short = vec![0.001f32; SR * 3 / 10];
        short.extend(vowel(350, 180.0));
        short.extend(vec![0.001f32; SR * 3 / 10]);
        assert!(has_voice(&short));
        let said = speech(&short, 512);
        assert_eq!(said.len(), short.len() / 512);
        let ms = said.iter().filter(|&&s| s).count() * 32;
        assert!((250..=450).contains(&ms), "{ms}");
    }

    #[test]
    fn noise_has_no_voice() {
        let mut s = 7u64;
        let white: Vec<f32> = (0..SR * 3).map(|_| rng(&mut s) * 0.05).collect();
        assert!(!has_voice(&white));
        // Fan: strongly low-passed noise.
        let mut y = 0f32;
        let fan: Vec<f32> = (0..SR * 3)
            .map(|_| {
                y = 0.98 * y + 0.02 * rng(&mut s);
                y
            })
            .collect();
        assert!(!has_voice(&fan));
        // Clicks / knocks: short decaying bursts in silence.
        let mut knock = vec![0f32; SR * 3];
        for start in [4000usize, 21000, 38000] {
            for k in 0..400 {
                knock[start + k] = rng(&mut s) * (-(k as f32) / 60.0).exp() * 0.5;
            }
        }
        assert!(!has_voice(&knock));
        assert!(speech(&white, 512).iter().filter(|&&s| s).count() < 5);
        assert!(!has_voice(&[]));
        assert!(!has_voice(&vec![0f32; SR]));
    }
}
