//! Nepali speech recognition: IndicConformer 120M (AI4Bharat, MIT) trained
//! further for MagiTranslator (ichirocc/ColabMagi, release parakeet-ne-v2),
//! the model the Android app uses. It is a transducer like Parakeet, without
//! durations: at every frame it writes tokens until it answers "nothing".
//!
//! It writes numbers as Devanagari digits or as words, and no punctuation.

use crate::fbank;
use crate::nn::parakeet::{Decoder, Encoder};
use crate::nn::qgemm::Kernel;
use crate::nn::zip::Zip;
use crate::nn::{Cancel, Stop};
use crate::team::Team;

/// Silence added behind the speech (the last syllable is often missing without it).
const TAIL: usize = fbank::SAMPLE_RATE / 2;
/// Tokens written at one frame at most.
const MAX_PER_FRAME: usize = 10;

pub struct Nepali {
    enc: Encoder,
    dec: Decoder,
    vocab: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Heard {
    pub text: String,
    pub n_tokens: usize,
    /// mean log probability of the written tokens
    pub avg_logprob: f32,
}

/// The most probable output and its log probability.
fn best(logits: &[f32]) -> (usize, f32) {
    let mut k = 0;
    for (i, &v) in logits.iter().enumerate() {
        if v > logits[k] {
            k = i;
        }
    }
    let sum: f64 = logits.iter().map(|&v| ((v - logits[k]) as f64).exp()).sum();
    (k, -sum.ln() as f32)
}

impl Nepali {
    /// Loads the published archive (Parakeet_ne_v2.zip) without unpacking it.
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> Result<Nepali, String> {
        let z = Zip::open(path)?;
        let enc = Encoder::from_model(&z.model("encoder.int8.onnx")?, team, kernel)?;
        let (d, j) = (z.model("decoder.int8.onnx")?, z.model("joint.int8.onnx")?);
        let dec = Decoder::from_models(&d, &j, team, kernel)?;
        let vocab: Vec<String> = String::from_utf8_lossy(&z.bytes("vocab.txt")?)
            .lines()
            .map(str::to_string)
            .collect();
        // the last output is "nothing"
        if enc.d != dec.enc_dim || dec.tokens != vocab.len() + 1 || dec.outputs != dec.tokens {
            return Err(format!("{path}: the model's parts do not fit"));
        }
        Ok(Nepali { enc, dec, vocab })
    }

    /// What is said in `pcm` (16 kHz); nothing for audio without speech.
    pub fn hear(&self, team: &Team, pcm: &[f32], cancel: Cancel) -> Result<Heard, Stop> {
        let mut x = pcm.to_vec();
        x.resize(pcm.len() + TAIL, 0.0);
        let (mel, _) = fbank::compute_log_mel(&x, self.enc.n_mels, true, 0, false, team.threads());
        let frames = self.enc.forward(team, &mel, cancel)?;
        let frames = self.dec.project_frames(team, &frames);
        let zero = self.dec.zero_state();
        let next = |token: usize, h: &[f32], c: &[f32]| {
            self.dec.predict(team, &[(token, h, c)])?.pop().ok_or(Stop)
        };
        let nothing = self.vocab.len();
        let mut state = next(nothing, &zero, &zero)?;
        let (mut ids, mut sum, mut out) = (Vec::new(), 0f64, Vec::new());
        for frame in frames.chunks_exact(self.dec.hidden) {
            if cancel() {
                return Err(Stop);
            }
            for _ in 0..MAX_PER_FRAME {
                self.dec.joint(team, &[(frame, &state.g)], &mut out);
                let (k, lp) = best(&out);
                if k == nothing {
                    break;
                }
                ids.push(k);
                sum += lp as f64;
                state = next(k, &state.h, &state.c)?;
            }
        }
        let text: String = ids.iter().map(|&k| self.vocab[k].as_str()).collect();
        Ok(Heard {
            text: text.replace('\u{2581}', " ").trim().to_string(),
            n_tokens: ids.len(),
            avg_logprob: (sum / ids.len().max(1) as f64) as f32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_output_and_its_probability() {
        let (k, lp) = best(&[0.0, 2.0f32.ln(), 2.0f32.ln(), f32::NEG_INFINITY]);
        assert_eq!(k, 1); // the first of equals
        assert!((lp - 0.4f32.ln()).abs() < 1e-6);
    }
}
