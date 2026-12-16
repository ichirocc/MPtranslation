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

/// Voiced time in ms and the voiced share of the whole clip.
pub fn voiced(pcm: &[f32]) -> (f32, f32) {
    if pcm.len() < FRAME {
        return (0.0, 0.0);
    }
    let starts: Vec<usize> = (0..=pcm.len() - FRAME).step_by(HOP).collect();
    let energy: Vec<f32> = starts
        .iter()
        .map(|&i| variance(&pcm[i..i + FRAME]))
        .collect();
    // Frames far below the loud part of the clip (pauses) are not judged.
    let mut sorted = energy.clone();
    sorted.sort_by(f32::total_cmp);
    let p90 = sorted[(sorted.len() * 9 / 10).min(sorted.len() - 1)];
    let floor = (0.05 * p90).max(1e-10);
    let mut buf = vec![0f32; FRAME];
    let mut r = vec![0f32; LAG_MAX + 2];
    let mut n_voiced = 0usize;
    for (&i, &e) in starts.iter().zip(&energy) {
        if e < floor {
            continue;
        }
        let f = &pcm[i..i + FRAME];
        let mean = f.iter().sum::<f32>() / FRAME as f32;
        for (d, &s) in buf.iter_mut().zip(f) {
            *d = s - mean;
        }
        if frame_voiced(&buf, &mut r) {
            n_voiced += 1;
        }
    }
    let ms = (n_voiced * HOP) as f32 * 1000.0 / SR as f32;
    let total_ms = pcm.len() as f32 * 1000.0 / SR as f32;
    (ms, ms / total_ms.max(1.0))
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
        assert!(!has_voice(&[]));
        assert!(!has_voice(&vec![0f32; SR]));
    }
}
