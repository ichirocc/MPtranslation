//! Where another person begins to speak in a recording. A group's talk comes as one recording when the next person
//! answers before the microphone has heard its end of silence; cut here, each person's words are recognised (and
//! translated, and their language told) on their own.
//!
//! The voice model is CAM++ (3D-Speaker, iic/speech_campplus_sv_zh_en_16k-common_advanced, Apache-2.0): a vector of 192
//! numbers for a stretch of sound, near to each other for the same voice. The vectors live only while one recording is
//! looked at: nothing about a voice is kept, compared with an earlier recording or given a name.
//!
//! 1. The voice of every 1.5 s, twice a second, on all threads. Where the voice before a place and the one after it differ, a cut.
//! 2. Neighbouring pieces of a like voice are joined again, and pieces too short to tell.
//! 3. Each cut left moves to the quiet place near it where the voices right before and right after differ most.
//!
//! Two people at once are not told apart, and answers under 1.5 s stay with their neighbour. The numbers below were
//! chosen on six real meetings (AMI, one far microphone) and checked on six others.
//!
//! Which frames are speech comes from the caller (voice::speech): by loudness alone the hiss after the last word
//! counted as a second person, in 17 of 120 recordings of one voice.
//!
//! The rule and its numbers are those of the Android app (MagiTranslator, rtranslator-native/src/speaker.rs, magi.496).

use crate::kaldi::{Fbank, N_MELS};
use crate::nn::campplus::CamPlus;
use crate::nn::{Cancel, Stop};
use crate::team::{Parts, Team};

/// all lengths are counted in frames of 32 ms
pub const FRAME: usize = 512;
/// two people need this much sound: two voice windows
pub const LEAST_SAMPLES: usize = 2 * WINDOW * FRAME;
/// a voice window (1.5 s) and the step to the next one (0.5 s)
const WINDOW: usize = 47;
const STEP: usize = 16;
/// steps to each side among which the least alike place is taken (1 s), and the least distance of two cuts
const NEAR: usize = 2;
/// under this likeness a place is a cut at first
const DIFFERENT: f32 = 0.4;
/// from this likeness on neighbouring pieces are one voice
const SAME: f32 = 0.25;
/// speech a piece must have to stand alone (1.5 s)
const LEAST_SPEECH: usize = 47;
/// how far a cut may move, and how much sound beside it is compared (2.9 s, 2 s)
const REACH: usize = 90;
const BESIDE: usize = 62;
/// a voice needs this much sound to be told (0.5 s)
const LEAST_VOICE: usize = 16;
/// the upper end of the features this model was trained with (Kaldi's default: half the sampling rate)
const HIGH: f64 = 8000.0;
/// a quiet place: this many frames under QUIET times the usual level of the speech
const QUIET_FRAMES: usize = 3;
const QUIET: f32 = 0.12;
/// sound a cut leaves on each side at least (0.5 s)
const EDGE: usize = 16;

pub struct Speaker {
    model: CamPlus,
    fbank: Fbank,
}

type Voice = Vec<f32>;

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn unit(mut v: Voice) -> Voice {
    let n = dot(&v, &v).sqrt().max(1e-9);
    for x in &mut v {
        *x /= n;
    }
    v
}

fn mean<'a>(voices: impl IntoIterator<Item = &'a Voice>) -> Voice {
    let mut sum = Vec::new();
    for v in voices {
        if sum.is_empty() {
            sum = vec![0.0; v.len()];
        }
        for (s, x) in sum.iter_mut().zip(v) {
            *s += x;
        }
    }
    unit(sum)
}

/// the voice of the frames from..to, out of the windows inside them; of a shorter piece, the window around its middle
fn voice_of(windows: &[Voice], from: usize, to: usize) -> Voice {
    let inside = |i: &usize| i * STEP + 4 >= from && i * STEP + WINDOW <= to + 4;
    let v: Vec<&Voice> = (0..windows.len())
        .filter(inside)
        .map(|i| &windows[i])
        .collect();
    if !v.is_empty() {
        return mean(v);
    }
    let middle = ((from + to) / 2).saturating_sub(WINDOW / 2);
    windows[((middle + STEP / 2) / STEP).min(windows.len() - 1)].clone()
}

/// step 1: the places where the voice changes, the least alike one near by
fn changes(windows: &[Voice]) -> Vec<usize> {
    let n = windows.len();
    let alike: Vec<f32> = (0..n)
        .map(|k| match k.checked_sub(WINDOW / STEP) {
            None => 1.0,
            Some(l) => dot(&windows[l], &windows[k]),
        })
        .collect();
    let mut cuts: Vec<usize> = Vec::new();
    for k in 0..n {
        let near = &alike[k.saturating_sub(NEAR)..(k + NEAR + 1).min(n)];
        if alike[k] < DIFFERENT
            && near.iter().all(|&v| v >= alike[k])
            && cuts.last().is_none_or(|&c| k * STEP >= c + NEAR * STEP)
        {
            cuts.push(k * STEP);
        }
    }
    cuts
}

/// step 2: `cuts` without those between pieces of one voice or beside a piece with too little speech
fn joined(windows: &[Voice], cuts: Vec<usize>, speech: &[bool]) -> Vec<usize> {
    let mut at: Vec<usize> = std::iter::once(0)
        .chain(cuts)
        .chain([speech.len()])
        .collect();
    at.dedup();
    while at.len() > 2 {
        let voices: Vec<Voice> = at
            .windows(2)
            .map(|p| voice_of(windows, p[0], p[1]))
            .collect();
        let alike: Vec<f32> = voices.windows(2).map(|p| dot(&p[0], &p[1])).collect();
        let most = (0..alike.len()).fold(0, |b, i| if alike[i] > alike[b] { i } else { b });
        let mut out = most;
        if alike[most] < SAME {
            let said: Vec<usize> = at
                .windows(2)
                .map(|p| speech[p[0]..p[1]].iter().filter(|&&s| s).count())
                .collect();
            let short = (0..said.len()).fold(0, |b, i| if said[i] < said[b] { i } else { b });
            if said[short] >= LEAST_SPEECH {
                break;
            }
            // with the neighbour whose voice is nearer
            out = if short == 0 {
                0
            } else if short == said.len() - 1 || alike[short - 1] >= alike[short] {
                short - 1
            } else {
                short
            };
        }
        at.remove(out + 1);
    }
    at[1..at.len() - 1].to_vec()
}

impl Speaker {
    pub fn load(path: &str) -> Result<Speaker, String> {
        Ok(Speaker {
            model: CamPlus::load(path)?,
            fbank: Fbank::new(HIGH),
        })
    }

    /// the voice in the sound, as a vector of length 1
    pub fn voice(&self, pcm: &[f32]) -> Voice {
        let (mut x, frames) = self.fbank.features_here(pcm);
        for b in 0..N_MELS.min(x.len()) {
            let m = x[b..].iter().step_by(N_MELS).sum::<f32>() / frames as f32;
            for v in x[b..].iter_mut().step_by(N_MELS) {
                *v -= m;
            }
        }
        unit(self.model.run(&x))
    }

    /// the voices of several stretches (frames from..to), each worked out by one thread
    fn voices(
        &self,
        team: &Team,
        pcm: &[f32],
        stretches: &[(usize, usize)],
        cancel: Cancel,
    ) -> Result<Vec<Voice>, Stop> {
        let mut out = vec![Voice::new(); stretches.len()];
        let po = Parts::new(&mut out[..]);
        team.for_chunks(stretches.len(), &|i| {
            if cancel() {
                return;
            }
            let (from, to) = stretches[i];
            // SAFETY: the place i belongs to this task only
            let place = unsafe { po.range(i, 1) };
            place[0] = self.voice(&pcm[from * FRAME..to * FRAME]);
        });
        if cancel() {
            Err(Stop)
        } else {
            Ok(out)
        }
    }

    /// The places (samples) where another voice begins; empty for one voice, and for sound too short for two.
    /// `speech`: for every whole FRAME of the sound, whether somebody speaks in it.
    pub fn cuts(
        &self,
        team: &Team,
        pcm: &[f32],
        speech: &[bool],
        cancel: Cancel,
    ) -> Result<Vec<usize>, Stop> {
        let frames = (pcm.len() / FRAME).min(speech.len());
        let speech = &speech[..frames];
        // two people who say enough to stand alone, or nothing to look for
        if frames < 2 * WINDOW || speech.iter().filter(|&&s| s).count() < 2 * LEAST_SPEECH {
            return Ok(vec![]);
        }
        let stretches: Vec<(usize, usize)> = (0..=frames - WINDOW)
            .step_by(STEP)
            .map(|k| (k, k + WINDOW))
            .collect();
        let windows = self.voices(team, pcm, &stretches, cancel)?;
        let found = joined(&windows, changes(&windows), speech);
        if found.is_empty() {
            return Ok(vec![]);
        }
        let level: Vec<f32> = pcm
            .chunks_exact(FRAME)
            .take(frames)
            .map(|f| (dot(f, f) / FRAME as f32).sqrt())
            .collect();
        let mut sorted = level.clone();
        sorted.sort_by(f32::total_cmp);
        let least = sorted[frames * 7 / 10] * QUIET; // the middle of the louder 60% = the usual level of the speech
        let quiet: Vec<bool> = level.iter().map(|&l| l < least).collect();
        let mut at = vec![0];
        at.extend(found);
        at.push(frames);
        for i in 1..at.len() - 1 {
            at[i] = self.place(
                team,
                cancel,
                pcm,
                &windows,
                &quiet,
                at[i - 1],
                at[i],
                at[i + 1],
            )?;
        }
        Ok(at[1..at.len() - 1].iter().map(|f| f * FRAME).collect())
    }

    /// step 3: the cut `b` between the voices of a..b and b..c, moved to the middle of a quiet place
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        team: &Team,
        cancel: Cancel,
        pcm: &[f32],
        windows: &[Voice],
        quiet: &[bool],
        a: usize,
        b: usize,
        c: usize,
    ) -> Result<usize, Stop> {
        let (low, high) = (
            (a + EDGE).max(b.saturating_sub(REACH)),
            c.saturating_sub(EDGE).min(b + REACH),
        );
        // the two voices, away from the doubtful place
        let first = voice_of(windows, a, (a + WINDOW).max(b.saturating_sub(25)));
        let second = voice_of(windows, if c - b > WINDOW + 25 { b + 25 } else { b }, c);
        // the sound right before and right after each quiet place, two stretches per place
        let (mut places, mut beside) = (vec![], vec![]);
        let mut t = low;
        while t < high {
            if !quiet[t] {
                t += 1;
                continue;
            }
            let from = t;
            while t < high && quiet[t] {
                t += 1;
            }
            let (before, after) = (from.saturating_sub(BESIDE).max(a), (t + BESIDE).min(c));
            if t - from < QUIET_FRAMES || from - before < LEAST_VOICE || after - t < LEAST_VOICE {
                continue;
            }
            places.push((from + t) / 2);
            beside.extend([(before, from), (t, after)]);
        }
        let voices = self.voices(team, pcm, &beside, cancel)?;
        let alike = voices.chunks_exact(2).map(|p| {
            let (l, r) = (&p[0], &p[1]);
            dot(l, r) + 0.5 * (dot(l, &second) + dot(r, &first) - dot(l, &first) - dot(r, &second))
        });
        Ok(alike
            .zip(places)
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map_or(b, |(_, p)| p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// windows of a recording whose voice is `who(frame)` (0 = one direction, 1 = another), as the model would give them
    fn heard(frames: usize, who: impl Fn(usize) -> usize) -> Vec<Voice> {
        (0..=frames - WINDOW)
            .step_by(STEP)
            .map(|k| {
                let ones = (k..k + WINDOW).filter(|&f| who(f) == 1).count() as f32 / WINDOW as f32;
                unit(vec![1.0 - ones, ones, 0.1])
            })
            .collect()
    }

    #[test]
    fn a_change_of_voice_is_found_and_one_voice_is_left_whole() {
        let two = heard(400, |f| (f >= 200) as usize);
        let cuts = joined(&two, changes(&two), &[true; 400]);
        assert_eq!(cuts.len(), 1);
        assert!(cuts[0].abs_diff(200) <= STEP, "{cuts:?}");
        let one = heard(400, |_| 0);
        assert!(joined(&one, changes(&one), &[true; 400]).is_empty());
    }

    #[test]
    fn a_short_answer_stays_with_a_neighbour_and_like_pieces_are_joined() {
        let one = heard(400, |_| 0);
        assert!(joined(&one, vec![100, 200, 300], &[true; 400]).is_empty());
        let two = heard(400, |f| (f >= 200) as usize);
        let mut speech = [true; 400];
        speech[230..].fill(false); // the second person says less than 1.5 s
        assert!(joined(&two, vec![200], &speech).is_empty());
    }
}
