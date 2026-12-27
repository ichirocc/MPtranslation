//! Copied from the phone version (MagiTranslator rtranslator-native/src/denoise.rs, magi.561); the network is run by
//! rten here instead of the phone's own ONNX engine.
//!
//! Loud noise taken out before the recognition: DPDFNet-4 (Ceva, Apache-2.0, https://huggingface.co/Ceva-IP/DPDFNet), 10 ms
//! at a time, so that most of the work is done while the person speaks.
//!
//! The recognizer hears the raw and the cleaned sound half and half: the cleaned sound alone is recognised worse than the
//! raw one. In quiet places nothing is changed and the network is not run. Measured in ColabMagi (asr/denoise.py).

use rten::{Model, NodeId, RunOptions, ThreadPool};
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::sync::Arc;

/// DPDFNet-4 by Ceva (Apache-2.0), the same file as the phone version's.
pub const FILE: &[u8] = include_bytes!("../models/dpdfnet4.onnx");

const N: usize = 320;
const HOP: usize = 160;
const BINS: usize = N / 2 + 1;
/// The network gives a frame back four frames after it came in.
const LATE: usize = 4 * HOP;
/// Pieces of 100 ms, one every 50 ms, tell how loud the sound is.
const PIECE: usize = 1600;
/// The voice less than this above the quietest pieces: a noisy place. Quiet rooms gave 33 dB and more, noise to 20.
const NOISY_DB: f64 = 25.0;
/// The loudest pieces lose more than this when the noise is taken out: there was no voice.
const NO_VOICE_DB: f64 = -20.0;
/// PC only: a loud voice that broke up (samples at the top) loses so much to the network that it reads as no
/// voice (14 of 100 such clips, measured 12-27 by the speech thread): heard as it came. The speech thread's line
/// is 1% of the samples at 0.99 or more; 0.97 here, because the sound has been through the high-pass filter and
/// the resampler, which take a little off the flat tops.
const BROKEN: f32 = 0.97;
const BROKEN_SHARE: f64 = 0.01;

/// Cut-off runs longer than this are left as they are, and so many good samples on each side draw the curve.
const LONGEST_CUT: usize = 40;
const SIDE: usize = 4;
/// The repaired sound is brought down to this when it goes above it.
const REPAIRED_PEAK: f32 = 0.95;

/// Whether a loud voice broke up at the top of the microphone's range.
pub fn broken(x: &[f32]) -> bool {
    let top = x.iter().filter(|v| v.abs() >= BROKEN).count();
    top as f64 >= BROKEN_SHARE * x.len() as f64 && top > 0
}

/// The phone's repair_clipped (MagiTranslator PR 326), with the top at BROKEN: each run of cut-off samples drawn
/// again with the cubic that fits the good samples on both sides best, then the whole brought down below
/// REPAIRED_PEAK. A drawn sample keeps the sign of the cut and lies between 1 and 4 times the top. Measured by the
/// speech thread on public voices cut at 18 dB: kana errors 3.85% as cut, 3.23% repaired.
pub fn repair_clipped(x: &[f32]) -> Vec<f32> {
    let bad: Vec<bool> = x.iter().map(|v| v.abs() >= BROKEN).collect();
    let mut y = x.to_vec();
    let mut a = 0;
    while a < x.len() {
        if !bad[a] {
            a += 1;
            continue;
        }
        let mut b = a;
        while b < x.len() && bad[b] {
            b += 1;
        }
        let around: Vec<usize> = (a.saturating_sub(SIDE)..a)
            .chain(b..(b + SIDE).min(x.len()))
            .filter(|&k| !bad[k])
            .collect();
        if around.len() >= 4 && b - a <= LONGEST_CUT {
            let points: Vec<(f64, f64)> = around
                .iter()
                .map(|&k| (k as f64 - a as f64, x[k] as f64))
                .collect();
            if let Some(c) = cubic(&points) {
                let sign = x[a].signum();
                for (i, out) in y[a..b].iter_mut().enumerate() {
                    let t = i as f64;
                    let v = ((c[0] * t + c[1]) * t + c[2]) * t + c[3];
                    if v.signum() as f32 == sign {
                        *out = sign * (v.abs() as f32).clamp(1.0, 4.0);
                    }
                }
            }
        }
        a = b;
    }
    let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak > REPAIRED_PEAK {
        for v in &mut y {
            *v *= REPAIRED_PEAK / peak;
        }
    }
    y
}

/// The cubic c0 t^3 + c1 t^2 + c2 t + c3 nearest to the points (least squares); None when they do not fix one.
fn cubic(p: &[(f64, f64)]) -> Option<[f64; 4]> {
    let mut m = [[0f64; 5]; 4];
    for &(t, v) in p {
        let pow = [t * t * t, t * t, t, 1.0];
        for i in 0..4 {
            for j in 0..4 {
                m[i][j] += pow[i] * pow[j];
            }
            m[i][4] += pow[i] * v;
        }
    }
    for i in 0..4 {
        let r = (i..4).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))?;
        m.swap(i, r);
        if m[i][i].abs() < 1e-9 {
            return None;
        }
        let pivot = m[i];
        for (k, row) in m.iter_mut().enumerate() {
            if k != i {
                let f = row[i] / pivot[i];
                for (v, p) in row[i..].iter_mut().zip(&pivot[i..]) {
                    *v -= f * p;
                }
            }
        }
    }
    Some([
        m[0][4] / m[0][0],
        m[1][4] / m[1][1],
        m[2][4] / m[2][2],
        m[3][4] / m[3][3],
    ])
}
/// Start values of the network's running averages, from the file's metadata: (first, last, how many).
const START: [(f32, f32, usize); 2] = [(-60.0, -90.0, 32), (1e-3, 1e-4, 96)];

/// A recording kept as heard so far is cut to its last KEEP samples when it has grown to twice as long.
const KEEP: usize = 30 * 16000;
/// The recognition is not kept waiting longer than this at the end of a recording: it then hears the raw sound.
const LONGEST_WAIT: f64 = 0.7;
/// Slower than this (time for the time of the sound): the work cannot be done while the person speaks.
const TOO_SLOW: f64 = 0.8;

/// The most sound worked on in one go while the person speaks (1 s; it is handed over every 0.5 s).
const AT_ONCE: usize = 16000;

/// What the recognizer should hear.
pub enum Heard {
    /// The sound as it came.
    Raw,
    /// Half the raw sound, half the cleaned one.
    Mixed(Vec<f32>),
    /// Nobody speaks.
    NoVoice,
    /// The voice was too loud and cut off: the cut tops drawn again, no noise taken out.
    Repaired(Vec<f32>),
}

pub struct Denoiser {
    model: Model,
    /// spec, state_in, spec_e, state_out
    ids: [NodeId; 4],
    /// steps of a few ms: threads would cost more than they save
    one: RunOptions,
    state_len: usize,
    window: Vec<f32>,
    /// cos and sin of 2 pi k / N
    turn: Vec<(f32, f32)>,
}

/// The sound of one recording so far, and where the network stands in it.
#[derive(Default)]
pub struct Stream {
    raw: Vec<f32>,
    state: Vec<f32>,
    /// Overlapped output; ready up to `frames * HOP - LATE` samples of the recording.
    out: Vec<f32>,
    frames: usize,
}

impl Stream {
    /// Where `pcm` begins in this recording, if it is the same one.
    fn find(&self, pcm: &[f32]) -> Option<usize> {
        let head = pcm.get(..HOP)?;
        let same = |o: &usize| self.raw[*o..].iter().zip(pcm).all(|(a, b)| a == b);
        self.raw
            .windows(HOP)
            .enumerate()
            .filter(|(_, w)| *w == head)
            .map(|(o, _)| o)
            .find(same)
    }

    /// Frames that could be worked out from the sound so far.
    fn waiting(&self) -> usize {
        (self.raw.len() / HOP).saturating_sub(self.frames)
    }

    /// Drops up to `n` samples from the start, in whole frames; returns how many.
    fn forget(&mut self, n: usize) -> usize {
        let frames = (n / HOP).min(self.frames.saturating_sub(1));
        self.raw.drain(..frames * HOP);
        self.out.drain(..(frames * HOP).min(self.out.len()));
        self.frames -= frames;
        frames * HOP
    }
}

/// Power of the 100 ms pieces, quietest first.
fn pieces(x: &[f32]) -> Vec<f64> {
    let power = |p: &[f32]| {
        p.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / p.len().max(1) as f64 + 1e-10
    };
    let mut e: Vec<f64> = if x.len() <= PIECE {
        vec![power(x)]
    } else {
        x.windows(PIECE).step_by(PIECE / 2).map(power).collect()
    };
    e.sort_by(f64::total_cmp);
    e
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// Mean power of the loudest fifth of the pieces.
fn loudest(pieces: &[f64]) -> f64 {
    mean(&pieces[pieces.len() - (pieces.len() / 5).max(1)..])
}

/// Whether the voice stands out little from the quietest tenth of the sound.
pub fn noisy(x: &[f32]) -> bool {
    let p = pieces(x);
    10.0 * (loudest(&p) / mean(&p[..(p.len() / 10).max(1)])).log10() < NOISY_DB
}

impl Denoiser {
    pub fn load(file: &[u8]) -> Result<Denoiser, String> {
        let window = (0..N)
            .map(|n| {
                let s = (std::f64::consts::PI * (n as f64 + 0.5) / N as f64).sin();
                (std::f64::consts::FRAC_PI_2 * s * s).sin() as f32
            })
            .collect();
        let turn = (0..N)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / N as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .collect();
        let model = Model::load(file.to_vec()).map_err(|e| format!("denoiser: {e}"))?;
        let id = |n: &str| model.find_node(n).ok_or(format!("denoiser: no {n}"));
        let ids = [
            id("spec")?,
            id("state_in")?,
            id("spec_e")?,
            id("state_out")?,
        ];
        let one =
            RunOptions::default().with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(1))));
        let d = Denoiser {
            model,
            ids,
            one,
            state_len: 52592,
            window,
            turn,
        };
        d.step(&[0.0; N], &mut d.start())?; // a file of another shape is found out here
        Ok(d)
    }

    fn start(&self) -> Vec<f32> {
        let mut s: Vec<f32> = START
            .iter()
            .flat_map(|&(a, b, n)| (0..n).map(move |i| a + (b - a) * i as f32 / (n - 1) as f32))
            .collect();
        s.resize(self.state_len, 0.0);
        s
    }

    /// One frame of N samples through the network; the state goes on.
    fn step(&self, frame: &[f32], state: &mut Vec<f32>) -> Result<Vec<f32>, String> {
        let x: Vec<f32> = frame.iter().zip(&self.window).map(|(a, w)| a * w).collect();
        // for a real signal, the samples n and N - n share their cos and sin
        let even: Vec<f32> = (1..N / 2).map(|n| x[n] + x[N - n]).collect();
        let odd: Vec<f32> = (1..N / 2).map(|n| x[n] - x[N - n]).collect();
        let mut spec = Vec::with_capacity(2 * BINS);
        for k in 0..BINS {
            let (mut re, mut im) = (x[0] + if k % 2 == 0 { x[N / 2] } else { -x[N / 2] }, 0f32);
            let mut at = 0;
            for (e, o) in even.iter().zip(&odd) {
                at = (at + k) % N;
                re += e * self.turn[at].0;
                im -= o * self.turn[at].1;
            }
            spec.extend([re, im]);
        }
        let spec = NdTensor::from_data([1, 1, BINS, 2], spec);
        let st = NdTensor::from_data([self.state_len], std::mem::take(state));
        let [y, next] = self
            .model
            .run_n(
                vec![
                    (self.ids[0], spec.view().into()),
                    (self.ids[1], st.view().into()),
                ],
                [self.ids[2], self.ids[3]],
                Some(self.one.clone()),
            )
            .map_err(|e| format!("denoiser: {e}"))?;
        let y: NdTensor<f32, 4> = y.try_into().map_err(|e| format!("denoiser: {e:?}"))?;
        let next: rten_tensor::Tensor<f32> =
            next.try_into().map_err(|e| format!("denoiser: {e:?}"))?;
        if y.len() != 2 * BINS || next.len() != self.state_len {
            return Err("denoiser: unexpected outputs".into());
        }
        *state = next.to_vec();
        let y = y.to_vec();
        let mut back = vec![0f32; N];
        for (n, b) in back.iter_mut().enumerate() {
            let mut sum = y[0]
                + if n % 2 == 0 {
                    y[2 * (BINS - 1)]
                } else {
                    -y[2 * (BINS - 1)]
                };
            let mut at = 0;
            for k in 1..BINS - 1 {
                at = (at + n) % N;
                sum += 2.0 * (y[2 * k] * self.turn[at].0 - y[2 * k + 1] * self.turn[at].1);
            }
            *b = sum / N as f32 * self.window[n];
        }
        Ok(back)
    }

    /// Frame number `frames` (its middle at `frames * HOP`), added to the output.
    fn advance(
        &self,
        raw: &[f32],
        state: &mut Vec<f32>,
        out: &mut Vec<f32>,
        frames: &mut usize,
    ) -> Result<(), String> {
        let first = (*frames * HOP) as isize - HOP as isize;
        let frame: Vec<f32> = (first..first + N as isize)
            .map(|i| {
                if i < 0 {
                    0.0
                } else {
                    raw.get(i as usize).copied().unwrap_or(0.0)
                }
            })
            .collect();
        let back = self.step(&frame, state)?;
        let at = first - LATE as isize;
        if at + N as isize > 0 {
            out.resize((at + N as isize) as usize, 0.0);
        }
        for (i, v) in back.iter().enumerate() {
            if at + i as isize >= 0 {
                out[(at + i as isize) as usize] += v;
            }
        }
        *frames += 1;
        Ok(())
    }

    /// The sound so far, from the start of the recording or of a later part of it: the network goes on where it stood.
    /// Returns where `pcm` begins in what is kept of the recording.
    pub fn feed(&self, s: &mut Stream, pcm: &[f32]) -> Result<usize, String> {
        let mut at = s.find(pcm).unwrap_or_else(|| {
            *s = Stream {
                state: self.start(),
                ..Stream::default()
            };
            0
        });
        if at + pcm.len() > s.raw.len() {
            let known = s.raw.len() - at;
            s.raw.extend_from_slice(&pcm[known..]);
        }
        while s.waiting() > 0 {
            if let Err(e) = self.advance(&s.raw, &mut s.state, &mut s.out, &mut s.frames) {
                *s = Stream::default();
                return Err(e);
            }
        }
        if s.raw.len() > 2 * KEEP {
            at -= s.forget(at.min(s.raw.len() - KEEP));
        }
        Ok(at)
    }

    /// The cleaned sound, as long as `pcm`.
    pub fn clean(&self, s: &mut Stream, pcm: &[f32]) -> Result<Vec<f32>, String> {
        let at = self.feed(s, pcm)?;
        let end = at + pcm.len();
        // the last frames, with silence behind the sound; the stream itself stays where it is
        let (mut state, mut out, mut frames) = (s.state.clone(), s.out.clone(), s.frames);
        while frames * HOP < end + LATE + HOP {
            self.advance(&s.raw, &mut state, &mut out, &mut frames)?;
        }
        Ok(out[at..end].to_vec())
    }

    pub fn heard(&self, s: &mut Stream, pcm: &[f32]) -> Result<Heard, String> {
        if pcm.is_empty() || !noisy(pcm) {
            return Ok(Heard::Raw);
        }
        let clean = self.clean(s, pcm)?;
        if 10.0 * (loudest(&pieces(&clean)) / loudest(&pieces(pcm))).log10() < NO_VOICE_DB {
            return Ok(Heard::NoVoice);
        }
        Ok(Heard::Mixed(
            pcm.iter()
                .zip(&clean)
                .map(|(a, b)| 0.5 * a + 0.5 * b)
                .collect(),
        ))
    }
}

/// The reducer in the app: the recording that goes on and the one before it, which may still wait to be recognised, and
/// how fast this phone is.
pub struct Ear {
    denoiser: Denoiser,
    /// the one used last at the end
    streams: Vec<Stream>,
    /// Time for the time of the sound, of late.
    pace: f64,
}

/// How far one [`Ear::feed`] goes in the recording so far: AT_ONCE further than the last one. A recording that began in a
/// quiet place and turned noisy is caught up with over several of them: in one go, the end of it would wait for all.
fn next_end(s: &Stream, pcm: &[f32]) -> usize {
    let done = s
        .find(pcm)
        .map_or(0, |at| (s.frames * HOP).saturating_sub(at));
    pcm.len().min(done + AT_ONCE)
}

impl Ear {
    pub fn load(file: &[u8]) -> Result<Ear, String> {
        let denoiser = Denoiser::load(file)?;
        let mut ear = Ear {
            denoiser,
            streams: Vec::new(),
            pace: 0.0,
        };
        ear.timed(&mut Stream::default(), &[0.0; 20 * HOP])?;
        Ok(ear)
    }

    fn timed(&mut self, s: &mut Stream, pcm: &[f32]) -> Result<(), String> {
        let (t, before) = (
            std::time::Instant::now(),
            s.find(pcm).map_or(0, |_| s.frames),
        );
        self.denoiser.feed(s, pcm)?;
        let sound = s.frames.saturating_sub(before) as f64 * HOP as f64 / 16000.0;
        if sound >= 0.1 {
            let pace = t.elapsed().as_secs_f64() / sound;
            self.pace = if self.pace == 0.0 {
                pace
            } else {
                0.7 * self.pace + 0.3 * pace
            };
        }
        Ok(())
    }

    fn stream(&mut self, pcm: &[f32]) -> Stream {
        if let Some(i) = self.streams.iter().position(|s| s.find(pcm).is_some()) {
            return self.streams.remove(i);
        }
        if self.streams.len() > 1 {
            self.streams.remove(0);
        }
        Stream::default()
    }

    /// The recording so far, while the person speaks. False: this phone is too slow for it.
    pub fn feed(&mut self, pcm: &[f32]) -> Result<bool, String> {
        if pcm.len() < HOP || !noisy(pcm) || broken(pcm) {
            return Ok(true);
        }
        let mut s = self.stream(pcm);
        let upto = next_end(&s, pcm);
        self.timed(&mut s, &pcm[..upto])?;
        self.streams.push(s);
        Ok(self.pace < TOO_SLOW)
    }

    /// What the recognizer should hear of the whole recording; the raw sound when the rest would take too long.
    pub fn heard(&mut self, pcm: &[f32]) -> Result<Heard, String> {
        if broken(pcm) {
            return Ok(Heard::Repaired(repair_clipped(pcm)));
        }
        if pcm.len() < HOP || !noisy(pcm) {
            return Ok(Heard::Raw);
        }
        let mut s = self.stream(pcm);
        let left = s.find(pcm).map_or(pcm.len(), |at| {
            (at + pcm.len()).saturating_sub(s.frames * HOP)
        }) + LATE
            + HOP;
        let heard = if left as f64 / 16000.0 * self.pace > LONGEST_WAIT {
            Ok(Heard::Raw)
        } else {
            self.denoiser.heard(&mut s, pcm)
        };
        self.streams.push(s);
        heard
    }

    pub fn pace(&self) -> f64 {
        self.pace
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_part_is_found_and_the_past_forgotten() {
        let x: Vec<f32> = (0..HOP * 50).map(|i| (i as f32 * 0.37).sin()).collect();
        let mut s = Stream {
            raw: x.clone(),
            out: x.clone(),
            frames: 50,
            ..Stream::default()
        };
        assert_eq!(s.find(&x[1000..]), Some(1000));
        assert_eq!(s.find(&x[..100]), None);
        assert_eq!(s.forget(1000), 960);
        assert_eq!(
            (s.find(&x[1000..]), s.frames, s.out.len()),
            (Some(40), 44, x.len() - 960)
        );
        assert_eq!(s.waiting(), 0);
    }

    #[test]
    fn a_long_recording_is_caught_up_with_in_steps() {
        let x: Vec<f32> = (0..16000 * 5).map(|i| (i as f32 * 0.37).sin()).collect();
        let mut s = Stream::default();
        let mut ends = Vec::new();
        for _ in 0..6 {
            let end = next_end(&s, &x);
            s = Stream {
                raw: x[..end].to_vec(),
                frames: end / HOP,
                ..Stream::default()
            };
            ends.push(end / 16000);
        }
        assert_eq!(ends, [1, 2, 3, 4, 5, 5]);
        assert_eq!(next_end(&s, &x[16000..]), 64000); // a later part of the same recording
        assert_eq!(next_end(&s, &[0.5; 40000]), 16000); // another recording
    }

    /// a steady hum with a louder tone every second
    fn sound(hum: f32) -> Vec<f32> {
        (0..48000)
            .map(|i| {
                (i as f32 * 0.9).sin() * hum
                    + if i % 16000 < 4800 {
                        (i as f32 * 0.2).sin() * 0.2
                    } else {
                        0.0
                    }
            })
            .collect()
    }

    #[test]
    fn a_voice_that_broke_up_is_found_after_the_filter() {
        // a loud tone clipped at the top, then the capture's high-pass filter
        let mut hp = crate::room::HighPass::new(16000);
        let x: Vec<f32> = (0..16000)
            .map(|i| hp.process(((i as f32 * 0.05).sin() * 3.0).clamp(-1.0, 1.0)))
            .collect();
        assert!(broken(&x));
        let mut hp = crate::room::HighPass::new(16000);
        let loud: Vec<f32> = (0..16000)
            .map(|i| hp.process((i as f32 * 0.05).sin() * 0.9))
            .collect();
        assert!(!broken(&loud));
        assert!(!broken(&[]));
    }

    #[test]
    fn a_cut_off_voice_is_drawn_again() {
        let wave: Vec<f32> = (0..16000).map(|i| (i as f32 / 7.0).sin() * 1.5).collect();
        let cut: Vec<f32> = wave.iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        assert!(broken(&cut));
        let y = repair_clipped(&cut);
        let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - REPAIRED_PEAK).abs() < 1e-6);
        // nearer the whole wave than the cut one, at the same scale
        let off = |z: &[f32]| {
            z.iter()
                .zip(&wave)
                .map(|(a, b)| (a / REPAIRED_PEAK * 1.5 - b).powi(2))
                .sum::<f32>()
        };
        let cut_scaled: Vec<f32> = cut.iter().map(|v| v * REPAIRED_PEAK / 1.5).collect();
        assert!(
            off(&y) < off(&cut_scaled) / 10.0,
            "{} {}",
            off(&y),
            off(&cut_scaled)
        );
    }

    #[test]
    fn the_cubic_goes_through_four_points() {
        let pts = [(-2.0, -1.0), (-1.0, 2.0), (3.0, 0.5), (4.0, 7.0)];
        let c = cubic(&pts).unwrap();
        for &(t, v) in &pts {
            assert!((((c[0] * t + c[1]) * t + c[2]) * t + c[3] - v).abs() < 1e-9);
        }
    }

    #[test]
    fn noise_is_told_from_quiet() {
        assert!(!noisy(&sound(0.001)));
        assert!(noisy(&sound(0.05)));
        assert!(noisy(&[0.1; 100]));
    }

    /// The same sound as the phone's engine gives for a noisy made-up signal (its output written by the phone
    /// crate's own Denoiser::clean, magi.561).
    #[test]
    fn same_sound_as_the_phone() {
        let mut seed = 12345u32;
        let x: Vec<f32> = (0..32000)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (seed >> 8) as f32 / 16777216.0 - 0.5;
                0.08 * n
                    + if (i / 4000) % 2 == 0 {
                        0.15 * ((i as f32) * 0.07).sin() * ((i as f32) * 0.0031).sin()
                    } else {
                        0.0
                    }
            })
            .collect();
        let d = Denoiser::load(FILE).unwrap();
        let y = d.clean(&mut Stream::default(), &x).unwrap();
        let phone: Vec<f32> = include_bytes!("../models/denoise_phone.bin")
            .chunks(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let signal: f64 = phone.iter().map(|&v| (v as f64).powi(2)).sum();
        let diff: f64 = phone
            .iter()
            .zip(&y)
            .map(|(&a, &b)| (a as f64 - b as f64).powi(2))
            .sum();
        let db = 10.0 * (signal / diff.max(1e-30)).log10();
        assert_eq!(y.len(), phone.len());
        assert!(db > 70.0, "{db} dB");
    }
}
