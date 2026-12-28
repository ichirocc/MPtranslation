//! Vietnamese speech recognition: VietASR 68M (zzasdf/viet_iter3_pseudo_label,
//! Apache-2.0, trained further on medical talk), a Zipformer2 transducer, the
//! model the Android app uses for Vietnamese. Kaldi's log-mel features, the
//! encoder (nn/zipformer.rs) and greedy decoding as sherpa-onnx does it: at
//! every encoder frame the joiner scores the tokens given the last two written
//! ones; blank and <unk> write nothing, any other token is written and the
//! prediction moves on.
//!
//! It writes no punctuation, numbers as words, and capitals only (the text is
//! returned in small letters with a capital first letter).

use crate::kaldi::{fft, Fbank};
use crate::nn::qgemm::{Kernel, QAct};
use crate::nn::zip::Zip;
use crate::nn::zipformer::{Decoder, Encoder, Joiner};
use crate::nn::{Cancel, Stop};
use crate::team::Team;

const SR: usize = 16000;
/// the upper end of the features the model was trained with
const HIGH: f64 = 7600.0;
/// the encoder's first layers need 9 frames for one output frame
const LEAST_FRAMES: usize = 9;
const BLANK: usize = 0;
const UNKNOWN: usize = 2;
/// Encoder frames scored together while the prediction stays the same
/// (each frame is quantized on its own, so this changes no number).
const BLOCK: usize = 8;
/// When the archive's model writes nothing, it is decoded once more with this
/// taken off the score of "nothing" (blank), as in the Android app: trained to
/// stay silent on sounds without a voice, it was silent on some short replies
/// too. 190 pieces of two words cut from read speech, nothing written: the
/// model before it 16, this one 42, decoded again 17. (For every part the
/// scores would fall, and languages are told apart by them.)
const BLANK_LESS: f32 = 1.5;
/// What the model writes for a door, a fan or an alarm: one of these words
/// alone for 69% of 1,487 sounds without a voice ("ừ" = yes for 61%), with a
/// score as high as for speech. Such a lone word counts only when the sound
/// has a voice in it ([`voice`]); longer texts and other words are never
/// touched. (Same list and rule as the Android app.)
const SOUND_WORDS: [&str; 7] = ["ừ", "à", "đây", "từ", "tức", "ơ", "ờ"];

/// The model's four files: in the archive (VietASR_v3.zip) or, for the version
/// before it (the publisher's files), in the models folder.
pub const ENCODER: &str = "VietASR_encoder.int8.onnx";
pub const DECODER: &str = "VietASR_decoder.int8.onnx";
pub const JOINER: &str = "VietASR_joiner.int8.onnx";
pub const TOKENS: &str = "VietASR_tokens.txt";
pub const FILE_NAMES: [&str; 4] = [ENCODER, DECODER, JOINER, TOKENS];

/// The four files of the model.
pub struct Files<'a> {
    pub encoder: &'a str,
    pub decoder: &'a str,
    pub joiner: &'a str,
    pub tokens: &'a str,
}

pub struct Vietnamese {
    enc: Encoder,
    dec: Decoder,
    join: Joiner,
    vocab: Vec<String>,
    /// [`BLANK_LESS`], or 0 for the model before it
    blank_less: f32,
    kernel: Kernel,
    pub fbank: Fbank,
}

#[derive(Clone, Debug, Default)]
pub struct Heard {
    pub text: String,
    pub n_tokens: usize,
    /// mean log probability of the written tokens (0 when nothing was written)
    pub avg_logprob: f32,
    /// the lone word dropped because the sound has no voice in it
    pub sound: Option<String>,
}

/// Is there a spoken syllable in the sound? 0 and above = yes. Looks at the
/// longest stretch of 32 ms frames that repeat with a voice's period (70 to
/// 400 Hz) and weighs how clearly it repeats, how far it stands above the
/// quiet parts, how close its pitch is to a speaking voice, whether it is one
/// single line (a beep) and whether it goes on for more than 0.8 s (a hum).
/// Fitted in the Android app on half of 730 real Vietnamese "ừ/ờ/à" and 1,000
/// sounds without a voice, checked on the other half: 97% of the clean
/// fillers and 5% of the sounds pass.
pub fn voice(pcm: &[f32]) -> f64 {
    const FRAME: usize = 512;
    const LAGS: std::ops::RangeInclusive<usize> = SR / 400..=SR / 70;
    let last = *LAGS.end() + 1;
    let hann: Vec<f64> = (0..FRAME)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (FRAME - 1) as f64).cos())
        .collect();
    let mut levels = Vec::new();
    // [clearness, period, level, share of the strongest line]
    let (mut best, mut run): (Vec<[f64; 4]>, Vec<[f64; 4]>) = (Vec::new(), Vec::new());
    let energy = |a: &[f32]| a.iter().map(|&v| v as f64 * v as f64).sum::<f64>();
    for x in (0..)
        .map(|i| i * FRAME)
        .take_while(|s| s + FRAME + last <= pcm.len())
        .map(|s| &pcm[s..s + FRAME + last])
    {
        let e0 = energy(&x[..FRAME]);
        levels.push(10.0 * (e0 / FRAME as f64 + 1e-12).log10());
        let mut peak = (0.0, 0);
        if e0 >= 1e-8 {
            let r: Vec<f64> = (0..=last)
                .map(|lag| {
                    if lag == 0 {
                        return 0.0;
                    }
                    let y = &x[lag..lag + FRAME];
                    x.iter()
                        .zip(y)
                        .map(|(&a, &b)| a as f64 * b as f64)
                        .sum::<f64>()
                        / (e0 * energy(y)).max(1e-60).sqrt()
                })
                .collect();
            let mut low = f64::MAX;
            for lag in 1..last {
                if LAGS.contains(&lag)
                    && r[lag] >= r[lag - 1]
                    && r[lag] >= r[lag + 1]
                    && r[lag] - low >= 0.5
                    && r[lag] > peak.0
                {
                    peak = (r[lag], lag);
                }
                low = low.min(r[lag]);
            }
        }
        if peak.0 < 0.5 {
            run.clear();
            continue;
        }
        let mut re: Vec<f64> = x.iter().zip(&hann).map(|(&a, w)| a as f64 * w).collect();
        let mut im = vec![0.0; FRAME];
        fft(&mut re, &mut im);
        let power: Vec<f64> = (0..=FRAME / 2)
            .map(|i| re[i] * re[i] + im[i] * im[i])
            .collect();
        let top = (3..power.len()).fold(2, |k, i| if power[i] > power[k] { i } else { k });
        let line = power[top - 2..(top + 3).min(power.len())]
            .iter()
            .sum::<f64>()
            / power.iter().sum::<f64>();
        if run
            .last()
            .is_some_and(|f| (peak.1 as f64 / f[1] - 1.0).abs() >= 0.2)
        {
            run.clear();
        }
        run.push([peak.0, peak.1 as f64, levels[levels.len() - 1], line]);
        if run.len() > best.len() {
            best = run.clone();
        }
    }
    if best.is_empty() {
        return -99.0;
    }
    levels.sort_by(f64::total_cmp);
    let mean = |f: &dyn Fn(&[f64; 4]) -> f64| best.iter().map(f).sum::<f64>() / best.len() as f64;
    let clear = best.iter().map(|f| f[0]).fold(0.0, f64::max);
    let above = (mean(&|f| f[2]) - levels[(levels.len() - 1) / 10]).clamp(0.0, 20.0);
    let pitch = (mean(&|f| SR as f64 / f[1]) / 150.0).log2().abs();
    13.5 * clear + 0.05 * above
        - 2.4 * pitch
        - 5.7 * mean(&|f| f[3])
        - if best.len() > 25 { 5.7 } else { 0.0 }
        - 8.2
}

/// "MỘT HAI" -> "Một hai"
fn sentence_case(s: &str) -> String {
    let low = s.to_lowercase();
    let mut c = low.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The pieces of tokens.txt, whose lines are "piece number" in order.
fn numbered(tokens: &str) -> Result<Vec<String>, String> {
    let mut vocab = Vec::new();
    for (i, line) in tokens.lines().enumerate() {
        let (piece, id) = line
            .rsplit_once(' ')
            .ok_or_else(|| format!("line {} has no number", i + 1))?;
        if id.trim().parse() != Ok(i) {
            return Err(format!("line {} numbered {id}", i + 1));
        }
        vocab.push(piece.to_string());
    }
    Ok(vocab)
}

impl Vietnamese {
    /// Loads the four files named [`FILE_NAMES`] from `path`: the published
    /// archive (without unpacking it) or a folder.
    pub fn open(path: &str, team: &Team, kernel: Kernel) -> Result<Vietnamese, String> {
        if !std::path::Path::new(path).is_dir() {
            return Self::load_archive(path, team, kernel);
        }
        let [e, d, j, t] = FILE_NAMES.map(|n| {
            std::path::Path::new(path)
                .join(n)
                .to_string_lossy()
                .into_owned()
        });
        Self::load(
            &Files {
                encoder: &e,
                decoder: &d,
                joiner: &j,
                tokens: &t,
            },
            team,
            kernel,
        )
    }

    fn load_archive(path: &str, team: &Team, kernel: Kernel) -> Result<Vietnamese, String> {
        let z = Zip::open(path)?;
        let tokens = z.bytes(TOKENS)?;
        let vocab = numbered(&String::from_utf8_lossy(&tokens))
            .map_err(|e| format!("{path}: {TOKENS}: {e}"))?;
        let mut model = Self::whole(
            Encoder::from_model(&z.model(ENCODER)?, team, kernel)?,
            Decoder::from_model(&z.model(DECODER)?, team, kernel)?,
            Joiner::from_model(&z.model(JOINER)?, team, kernel)?,
            vocab,
            kernel,
        )?;
        model.blank_less = BLANK_LESS;
        Ok(model)
    }

    pub fn load(f: &Files, team: &Team, kernel: Kernel) -> Result<Vietnamese, String> {
        let vocab = std::fs::read_to_string(f.tokens)
            .map_err(|e| e.to_string())
            .and_then(|t| numbered(&t))
            .map_err(|e| format!("{}: {e}", f.tokens))?;
        let enc =
            Encoder::load(f.encoder, team, kernel).map_err(|e| format!("{}: {e}", f.encoder))?;
        let dec =
            Decoder::load(f.decoder, team, kernel).map_err(|e| format!("{}: {e}", f.decoder))?;
        let join =
            Joiner::load(f.joiner, team, kernel).map_err(|e| format!("{}: {e}", f.joiner))?;
        Self::whole(enc, dec, join, vocab, kernel)
    }

    fn whole(
        enc: Encoder,
        dec: Decoder,
        join: Joiner,
        vocab: Vec<String>,
        kernel: Kernel,
    ) -> Result<Vietnamese, String> {
        if enc.d != join.d()
            || dec.d != join.d()
            || join.vocab != vocab.len()
            || dec.vocab != vocab.len()
        {
            return Err("VietASR: the model's parts do not fit".into());
        }
        Ok(Vietnamese {
            enc,
            dec,
            join,
            vocab,
            blank_less: 0.0,
            kernel,
            fbank: Fbank::new(HIGH),
        })
    }

    /// Greedy decoding of the encoder's frames with `less` taken off the score
    /// of blank: the text as written, the sum of the log probabilities of its
    /// tokens and their number.
    fn decode(
        &self,
        team: &Team,
        enc: &[f32],
        less: f32,
        cancel: Cancel,
    ) -> Result<(String, f64, usize), Stop> {
        let d = self.enc.d;
        let nf = enc.len() / d;
        let mut last = [-1i64, BLANK as i64];
        let mut pred = self.dec.run(team, last);
        let (mut text, mut sum, mut n) = (String::new(), 0f64, 0usize);
        let mut qa = QAct::new(self.kernel);
        let mut scores = Vec::new();
        let v = self.join.vocab;
        let mut f = 0;
        while f < nf {
            if cancel() {
                return Err(Stop);
            }
            let rows = BLOCK.min(nf - f);
            self.join.run(
                team,
                &mut qa,
                &enc[f * d..(f + rows) * d],
                &pred,
                &mut scores,
            );
            let mut next = f + rows;
            for r in 0..rows {
                let y = &scores[r * v..(r + 1) * v];
                let (mut k, mut top) = (BLANK, y[BLANK] - less);
                for (i, &s) in y.iter().enumerate().skip(1) {
                    if s > top {
                        (k, top) = (i, s);
                    }
                }
                if k == BLANK || k == UNKNOWN {
                    continue;
                }
                sum -= y
                    .iter()
                    .map(|&s| ((s - y[k]) as f64).exp())
                    .sum::<f64>()
                    .ln();
                n += 1;
                text.push_str(&self.vocab[k]);
                last = [last[1], k as i64];
                pred = self.dec.run(team, last);
                next = f + r + 1;
                break;
            }
            f = next;
        }
        Ok((text, sum, n))
    }

    /// What is said in `pcm` (16 kHz, -1..1).
    pub fn hear(&self, team: &Team, pcm: &[f32], cancel: Cancel) -> Result<Heard, Stop> {
        let (feats, frames) = self.fbank.features(team, pcm);
        if frames < LEAST_FRAMES {
            return Ok(Heard::default());
        }
        let enc = self.enc.forward(team, &feats, cancel)?;
        let (mut text, mut sum, mut n) = self.decode(team, &enc, 0.0, cancel)?;
        if n == 0 && self.blank_less > 0.0 {
            (text, sum, n) = self.decode(team, &enc, self.blank_less, cancel)?;
        }
        let text = text.replace('\u{2581}', " ").trim().to_string();
        let mut heard = Heard {
            text: sentence_case(&text),
            n_tokens: n,
            avg_logprob: if n == 0 { 0.0 } else { (sum / n as f64) as f32 },
            sound: None,
        };
        let low = heard.text.to_lowercase();
        if SOUND_WORDS.contains(&low.as_str()) && voice(pcm) < 0.0 {
            heard.sound = Some(std::mem::take(&mut heard.text));
        }
        Ok(heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// half a second of `f` between quiet parts, with a trace of noise
    fn clip(f: impl Fn(f64) -> f64) -> Vec<f32> {
        let mut seed = 1u32;
        (0..SR * 3 / 2)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let hiss = (seed >> 16) as f64 / 65536.0 - 0.5;
                let on = if (SR / 2..SR).contains(&i) {
                    0.1 * f(i as f64 / SR as f64)
                } else {
                    0.0
                };
                (0.002 * hiss + on) as f32
            })
            .collect()
    }

    #[test]
    fn a_vowel_is_a_voice_and_a_beep_is_not() {
        // a vocal-fold tone with its overtones, falling from 170 to 130 Hz as in "ừ"
        let vowel = clip(|t| {
            (1..12)
                .map(|k| (2.0 * PI * k as f64 * (210.0 * t - 40.0 * t * t)).sin() / k as f64)
                .sum()
        });
        assert!(voice(&vowel) >= 0.0, "{}", voice(&vowel));
        let hum: Vec<f32> = (0..SR * 3)
            .map(|i| (0.1 * (2.0 * PI * 100.0 * i as f64 / SR as f64).sin()) as f32)
            .collect();
        for (name, x) in [
            ("beep", clip(|t| (2.0 * PI * 1000.0 * t).sin())),
            ("hiss", clip(|_| 0.0)),
            ("silence", vec![0.0; SR]),
            ("nothing", vec![]),
            ("hum", hum),
        ] {
            assert!(voice(&x) < 0.0, "{name}: {}", voice(&x));
        }
    }

    #[test]
    fn capitals_become_a_sentence() {
        assert_eq!(sentence_case("ĐỐI VỚI SPRINGBOK"), "Đối với springbok");
        assert_eq!(sentence_case(""), "");
    }
}
