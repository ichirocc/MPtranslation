//! Utterance segmentation (energy VAD) for 16 kHz mono audio.
//!
//! Pure state machine: `Vad::feed` takes samples and reports utterances and
//! partial snapshots to a `VadSink`. The capture thread owns one `Vad`, so the
//! logic is tested without an audio device.

use crate::room::{HighPass, NoiseGate};
use crate::voice::voiced;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub const SAMPLE_RATE: usize = 16000;
const STEP: usize = 1600; // 100 ms
/// Unified minimum utterance length for normal and stop/disconnect cuts (No.26).
pub const MIN_UTTERANCE_SAMPLES: usize = 4800;
/// Voiced time (frames above the gate) an utterance needs; a click or a cough
/// of one 100 ms frame is not sent to recognition.
const MIN_VOICED_MS: usize = 200;
/// A 100 ms frame with this much pitch in it is part of a voice.
const VOICED_FRAME_MS: f32 = 40.0;
/// Trailing silence kept at the end of an utterance; the rest of the
/// end-of-speech wait (vad_silence_ms) is cut before recognition.
const KEEP_TAIL_SILENCE_MS: usize = 300;
/// A pause this long is looked at early (`Vad::ending_early`).
const PAUSE_MS: usize = 300;
/// A voice that has become softer than the gate (the end of a sentence, a face turned away) keeps its utterance
/// open for this long after the last loud frame.
const SOFT_VOICE_MS: usize = 1000;
/// Speech that reaches the length limit is cut at the quietest point of its
/// last 3 s (a breath, a gap between words); the rest begins the next utterance.
const CUT_SEARCH_SAMPLES: usize = 3 * SAMPLE_RATE;
/// The quietest point: the middle of a window this long, tried every 20 ms.
const CUT_WINDOW: usize = SAMPLE_RATE / 10;
const CUT_STEP: usize = SAMPLE_RATE / 50;

/// Where to cut speech that reached the length limit while the speaker goes on
/// (the same rule as the Android app's `PhraseSplit.quietestCut`).
fn quietest_cut(speech: &[f32]) -> usize {
    let from = speech
        .len()
        .saturating_sub(CUT_SEARCH_SAMPLES)
        .max(speech.len() / 2);
    let energy = |at: usize| -> f64 {
        let window = &speech[at..at + CUT_WINDOW];
        window.iter().map(|&v| v as f64 * v as f64).sum()
    };
    (from..(speech.len() + 1).saturating_sub(CUT_WINDOW))
        .step_by(CUT_STEP)
        .map(|at| (energy(at), at + CUT_WINDOW / 2))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(speech.len(), |(_, cut)| cut)
}

pub trait VadSink {
    /// Id for a new utterance (0 = none).
    fn alloc_id(&mut self) -> i64;
    /// The utterance `id` ends now, and its last voice (or where it is cut) was `ago_ms` before.
    /// Comes before `chunk`.
    fn ended(&mut self, _id: i64, _ago_ms: usize) {}
    /// A finished utterance; empty `pcm` means "too short, dismiss its partial bubble".
    fn chunk(&mut self, id: i64, pcm: Vec<f32>);
    /// Snapshot of a long utterance in progress (partial preview).
    fn partial(&mut self, id: i64, pcm: Vec<f32>);
    /// The utterance as it would be finished now, in its pause number `pause` (`Vad::ending_early`).
    fn pause(&mut self, _id: i64, _pause: u64, _pcm: Vec<f32>) {}
    /// The utterance so far, every half second while somebody speaks (Japanese only): the noise
    /// reducer works on it before the end (`denoise::Ear::feed`).
    fn so_far(&mut self, _pcm: &[f32]) {}
    /// How loud the utterance `id` was against the room, one line for the log (no text; `Levels::line`).
    /// Comes before `ended`, also for an utterance that is dropped.
    fn levels(&mut self, _id: i64, _line: String) {}
}

/// Levels (RMS of 100 ms frames, full scale 1) of one utterance, for the log: whether a soft or far
/// voice only just passed the gate.
#[derive(Clone, Copy, Default)]
struct Levels {
    /// the gate and the room when the first frame passed
    gate: f32,
    room: f32,
    /// the first and the last frame above the gate, and the loudest
    first: f32,
    last: f32,
    peak: f32,
}

fn db(level: f32) -> f32 {
    if level > 0.0 {
        (20.0 * level.log10()).max(-99.0)
    } else {
        -99.0
    }
}

impl Levels {
    fn line(&self, id: i64, gate_now: f32, voiced_ms: usize, all_ms: usize, kept: bool) -> String {
        format!(
            "voice_level: #{id} gate {:.1} room {:.1} first {:.1} last {:.1} peak {:.1} gate_at_end {:.1} dBFS, voiced {voiced_ms}/{all_ms} ms, {}",
            db(self.gate),
            db(self.room),
            db(self.first),
            db(self.last),
            db(self.peak),
            db(gate_now),
            if kept { "kept" } else { "dropped" }
        )
    }
}

/// How often the utterance so far is handed over (the phone's NoiseReducer.FEED_EVERY_MS).
const SO_FAR_EVERY_MS: usize = 500;

pub struct Vad {
    max_utt_ms: usize,
    silence_cut_ms: usize,
    max_samples: usize,
    utterance: Vec<f32>,
    preroll: VecDeque<Vec<f32>>,
    pending: Vec<f32>,
    in_speech: bool,
    cur_id: i64,
    silence_ms: usize,
    /// time below the gate that was still a voice, since the last frame above it
    soft_ms: usize,
    speech_ms: usize,
    /// For every 100 ms of the utterance: above the gate or not.
    voiced: Vec<bool>,
    last_partial_ms: usize,
    last_so_far_ms: usize,
    high_pass: HighPass,
    gate: NoiseGate,
    levels: Levels,
    partials: bool,
    /// the pause that ends its utterance at once, when utterances may end early
    over: Option<Arc<AtomicU64>>,
    /// pauses looked at so far, and whether the last one goes on
    pauses: u64,
    in_pause: bool,
}

impl Vad {
    pub fn new(max_utterance_ms: i32, vad_silence_ms: i32, partials: bool) -> Vad {
        // Clamp to 28 s so chunks always fit inside Whisper's 30 s window (No.27).
        let max_utt_ms = (if max_utterance_ms > 0 {
            max_utterance_ms
        } else {
            12000
        })
        .clamp(3000, 28000) as usize;
        let silence_cut_ms = if vad_silence_ms > 0 {
            vad_silence_ms as usize
        } else {
            1000
        };
        let max_samples = SAMPLE_RATE * max_utt_ms / 1000;
        Vad {
            max_utt_ms,
            silence_cut_ms,
            max_samples,
            utterance: Vec::with_capacity(max_samples + SAMPLE_RATE),
            preroll: VecDeque::new(),
            pending: Vec::new(),
            in_speech: false,
            cur_id: 0,
            silence_ms: 0,
            soft_ms: 0,
            speech_ms: 0,
            voiced: Vec::new(),
            last_partial_ms: 0,
            last_so_far_ms: 0,
            high_pass: HighPass::new(SAMPLE_RATE),
            gate: NoiseGate::default(),
            levels: Levels::default(),
            partials,
            over: None,
            pauses: 0,
            in_pause: false,
        }
    }

    /// The sink is shown every pause of PAUSE_MS. When it finds that the sentence is over, it puts the pause's
    /// number into `over`, and the utterance ends there if nobody has spoken since.
    pub fn ending_early(mut self, over: Arc<AtomicU64>) -> Vad {
        self.over = Some(over);
        self
    }

    /// What `finish` leaves of the utterance's end.
    fn trimmed(&self) -> usize {
        let cut = self.silence_ms.saturating_sub(KEEP_TAIL_SILENCE_MS) * SAMPLE_RATE / 1000;
        self.utterance.len().saturating_sub(cut)
    }

    fn enough_voice(&self) -> bool {
        self.voiced.iter().filter(|&&v| v).count() * 100 >= MIN_VOICED_MS
    }

    /// In the silence of an utterance: whether the pause ends it before its time.
    fn ends_early(&mut self, sink: &mut dyn VadSink) -> bool {
        let Some(over) = &self.over else { return false };
        if self.in_pause {
            return over.load(Ordering::SeqCst) == self.pauses;
        }
        if self.silence_ms >= PAUSE_MS && self.enough_voice() {
            self.in_pause = true;
            self.pauses += 1;
            let pcm = self.utterance[..self.trimmed()].to_vec();
            sink.pause(self.cur_id, self.pauses, pcm);
        }
        false
    }

    /// Ends the current utterance: trims the end-of-speech silence and drops
    /// it when it holds too little voice.
    fn finish(&mut self, sink: &mut dyn VadSink) {
        self.finish_after(self.silence_ms, sink);
    }

    fn finish_after(&mut self, ago_ms: usize, sink: &mut dyn VadSink) {
        let kept = self.enough_voice() && self.trimmed() >= MIN_UTTERANCE_SAMPLES;
        let voiced_ms = self.voiced.iter().filter(|&&v| v).count() * 100;
        // how much of it has a pitch (a voice), not only a level: a door or a dish has none
        let pitched_ms = voiced(&self.utterance[..self.trimmed()]).0 as usize;
        let line = format!(
            "{}, pitched {pitched_ms} ms",
            self.levels.line(
                self.cur_id,
                self.gate.levels().0,
                voiced_ms,
                self.speech_ms,
                kept
            )
        );
        sink.levels(self.cur_id, line);
        sink.ended(self.cur_id, ago_ms);
        self.utterance.truncate(self.trimmed());
        if !self.enough_voice() {
            self.utterance.clear();
        }
        let id = self.cur_id;
        if self.utterance.len() >= MIN_UTTERANCE_SAMPLES {
            sink.chunk(id, std::mem::take(&mut self.utterance));
        } else {
            self.utterance.clear();
            // Empty chunk so any temporary partial bubble for the id can be dismissed.
            if id > 0 {
                sink.chunk(id, Vec::new());
            }
        }
        self.in_speech = false;
        self.in_pause = false;
        self.cur_id = 0;
        self.speech_ms = 0;
        self.silence_ms = 0;
        self.voiced.clear();
        self.last_partial_ms = 0;
        self.last_so_far_ms = 0;
    }

    /// The length limit, with the speaker going on: the speech up to its
    /// quietest point is finished, the rest begins the next utterance.
    fn cut_at_limit(&mut self, sink: &mut dyn VadSink) {
        let cut = quietest_cut(&self.utterance);
        let rest = self.utterance.split_off(cut);
        let voiced = self.voiced.split_off((cut / STEP).min(self.voiced.len()));
        // The end-of-speech silence, if any, lies in the rest.
        let silence_ms = std::mem::take(&mut self.silence_ms);
        let levels = self.levels;
        self.finish_after(rest.len() * 1000 / SAMPLE_RATE, sink);
        if rest.is_empty() {
            return;
        }
        // the same speech goes on: its beginning is the one already heard
        self.levels = levels;
        self.in_speech = true;
        self.cur_id = sink.alloc_id();
        self.speech_ms = rest.len() * 1000 / SAMPLE_RATE;
        self.silence_ms = silence_ms.min(self.speech_ms);
        self.utterance = rest;
        self.voiced = voiced;
    }

    fn push_preroll(&mut self, frame: &[f32]) {
        self.preroll.push_back(frame.to_vec());
        if self.preroll.len() > 3 {
            self.preroll.pop_front();
        }
    }

    /// Processes whole 100 ms frames; the rest waits for more samples.
    pub fn feed(&mut self, samples: &[f32], sink: &mut dyn VadSink) {
        self.add_pending(samples);
        let mut off = 0;
        while off + STEP <= self.pending.len() {
            let frame: Vec<f32> = self.pending[off..off + STEP].to_vec();
            off += STEP;
            self.frame(&frame, sink);
        }
        if off > 0 {
            self.pending.drain(..off);
        }
    }

    fn frame(&mut self, frame: &[f32], sink: &mut dyn VadSink) {
        let mean = frame.iter().map(|&v| v as f64).sum::<f64>() / STEP as f64;
        let sq: f64 = frame.iter().map(|&v| (v as f64 - mean).powi(2)).sum();
        let rms = (sq / STEP as f64).sqrt() as f32;

        let (gate, room) = self.gate.levels();
        let near = self.gate.is_voice(rms);
        // A soft part of the speech itself does not tell how loud the room is.
        let pitched = !near && voiced(frame).0 >= VOICED_FRAME_MS;
        if !near && !pitched {
            self.gate.hear_room(rms);
        }

        if near {
            if !self.in_speech {
                self.in_speech = true;
                self.silence_ms = 0;
                self.speech_ms = 0;
                self.voiced.clear();
                self.last_partial_ms = 0;
                self.last_so_far_ms = 0;
                self.cur_id = sink.alloc_id();
                self.levels = Levels {
                    gate,
                    room,
                    first: rms,
                    last: rms,
                    peak: rms,
                };
                for pr in self.preroll.drain(..) {
                    self.utterance.extend_from_slice(&pr);
                    self.voiced.push(false);
                    self.speech_ms += 100;
                }
            }
            self.levels.last = rms;
            self.levels.peak = self.levels.peak.max(rms);
            self.utterance.extend_from_slice(frame);
            self.speech_ms += 100;
            self.voiced.push(true);
            self.silence_ms = 0;
            self.soft_ms = 0;
            self.in_pause = false;
        } else if self.in_speech {
            self.utterance.extend_from_slice(frame);
            self.voiced.push(false);
            self.speech_ms += 100;
            self.silence_ms += 100;
            if pitched && self.gate.above_room(rms) && self.soft_ms < SOFT_VOICE_MS {
                self.soft_ms += self.silence_ms;
                self.silence_ms = 0;
                self.in_pause = false;
            }
            let soft_cut = self.speech_ms + 2000 >= self.max_utt_ms && self.silence_ms >= 300;
            if self.silence_ms >= self.silence_cut_ms || soft_cut || self.ends_early(sink) {
                self.finish(sink);
            }
        } else {
            self.push_preroll(frame);
        }

        // Low-overhead partial snapshot during long speech (>=1.5 s, every ~2.0 s).
        if self.in_speech
            && self.partials
            && self.cur_id > 0
            && self.speech_ms >= 1500
            && (self.last_partial_ms == 0 || self.speech_ms - self.last_partial_ms >= 2000)
            && self.speech_ms + 500 < self.max_utt_ms
        {
            self.last_partial_ms = self.speech_ms;
            sink.partial(self.cur_id, self.utterance.clone());
        }

        if self.in_speech
            && self.partials
            && self.cur_id > 0
            && self.speech_ms >= self.last_so_far_ms + SO_FAR_EVERY_MS
        {
            self.last_so_far_ms = self.speech_ms;
            sink.so_far(&self.utterance);
        }

        if self.in_speech && self.speech_ms >= self.max_utt_ms {
            self.preroll.clear();
            self.cut_at_limit(sink);
        }
    }

    /// Samples that arrived after the last `feed` (stop/disconnect); they are
    /// added to the utterance by `flush` without further segmentation.
    pub fn append_pending(&mut self, samples: &[f32]) {
        self.add_pending(samples);
    }

    /// The rumble of the room is taken out here: recognition gets the filtered sound too.
    fn add_pending(&mut self, samples: &[f32]) {
        let high_pass = &mut self.high_pass;
        self.pending
            .extend(samples.iter().map(|&s| high_pass.process(s)));
    }

    /// Stop or device loss: the utterance in progress is finished with the
    /// samples still pending (up to the length limit).
    pub fn flush(&mut self, sink: &mut dyn VadSink) {
        if self.in_speech {
            let room = self.max_samples.saturating_sub(self.utterance.len());
            let take = room.min(self.pending.len());
            self.utterance.extend_from_slice(&self.pending[..take]);
            self.finish(sink);
        }
        self.pending.clear();
    }
}

/// Streaming resampler from the device rate to 16 kHz mono: a windowed-sinc
/// low-pass at the device rate, then linear interpolation.
pub struct Resampler {
    step: f64,
    taps: Vec<f32>,
    hist: Vec<f32>,
    filtered: Vec<f32>,
    pos: f64,
}

impl Resampler {
    pub fn new(in_rate: u32) -> Resampler {
        let in_rate = in_rate.max(1) as f64;
        let step = in_rate / SAMPLE_RATE as f64;
        let taps = if step > 1.0 {
            let n = 63usize;
            let fc = 7600.0 / in_rate; // cut-off below the 8 kHz Nyquist of the output
            let mid = (n - 1) as f64 / 2.0;
            let mut t: Vec<f64> = (0..n)
                .map(|i| {
                    let x = i as f64 - mid;
                    let sinc = if x == 0.0 {
                        2.0 * fc
                    } else {
                        (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x)
                    };
                    let w = 0.42
                        - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos()
                        + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos();
                    sinc * w
                })
                .collect();
            let sum: f64 = t.iter().sum();
            t.iter_mut().for_each(|v| *v /= sum);
            t.into_iter().map(|v| v as f32).collect()
        } else {
            vec![1.0]
        };
        let hist = vec![0.0; taps.len() - 1];
        Resampler {
            step,
            taps,
            hist,
            filtered: Vec::new(),
            pos: 0.0,
        }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        let nt = self.taps.len();
        self.hist.extend_from_slice(input);
        for i in 0..self.hist.len().saturating_sub(nt - 1) {
            let acc: f32 = self.hist[i..i + nt]
                .iter()
                .zip(self.taps.iter())
                .map(|(a, b)| a * b)
                .sum();
            self.filtered.push(acc);
        }
        let keep_from = self.hist.len().saturating_sub(nt - 1);
        self.hist.drain(..keep_from);
        while self.pos + 1.0 < self.filtered.len() as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            out.push(self.filtered[i] * (1.0 - f) + self.filtered[i + 1] * f);
            self.pos += self.step;
        }
        let used = (self.pos as usize).min(self.filtered.len());
        self.filtered.drain(..used);
        self.pos -= used as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Rec {
        next: i64,
        ended: Vec<(i64, usize)>,
        chunks: Vec<(i64, usize)>,
        partials: usize,
        so_far: Vec<usize>,
        pauses: Vec<(i64, u64, usize)>,
        over: Option<Arc<AtomicU64>>,
        levels: Vec<String>,
    }
    impl VadSink for Rec {
        fn levels(&mut self, _id: i64, line: String) {
            self.levels.push(line);
        }
        fn alloc_id(&mut self) -> i64 {
            self.next += 1;
            self.next
        }
        fn ended(&mut self, id: i64, ago_ms: usize) {
            self.ended.push((id, ago_ms));
        }
        fn chunk(&mut self, id: i64, pcm: Vec<f32>) {
            self.chunks.push((id, pcm.len()));
        }
        fn partial(&mut self, _id: i64, _pcm: Vec<f32>) {
            self.partials += 1;
        }
        fn so_far(&mut self, pcm: &[f32]) {
            self.so_far.push(pcm.len() * 1000 / SAMPLE_RATE);
        }
        fn pause(&mut self, id: i64, pause: u64, pcm: Vec<f32>) {
            self.pauses.push((id, pause, pcm.len()));
            if let Some(o) = &self.over {
                o.store(pause, Ordering::SeqCst);
            }
        }
    }

    fn noise(ms: usize, amp: f32) -> Vec<f32> {
        (0..SAMPLE_RATE * ms / 1000)
            .map(|i| (((i * 2654435761) % 1000) as f32 / 500.0 - 1.0) * amp)
            .collect()
    }
    /// A tone that begins and ends softly over 20 ms.
    fn voice(ms: usize) -> Vec<f32> {
        let n = SAMPLE_RATE * ms / 1000;
        (0..n)
            .map(|i| {
                let edge = i.min(n - 1 - i) as f32 / 320.0;
                (i as f32 * 0.07).sin() * 0.2 * edge.min(1.0)
            })
            .collect()
    }

    /// The end of a sentence said softly is part of the utterance; a soft voice that goes on and on is not.
    #[test]
    fn a_soft_end_is_kept() {
        let kept = |soft_ms: usize| {
            let mut v = Vad::new(12000, 1000, false);
            let mut r = Rec::default();
            v.feed(&noise(2000, 0.004), &mut r);
            v.feed(&voice(2000), &mut r);
            let soft: Vec<f32> = voice(soft_ms).iter().map(|s| s * 0.045).collect();
            v.feed(&soft, &mut r);
            v.feed(&noise(1500, 0.004), &mut r);
            assert_eq!(r.chunks.len(), 1);
            r.chunks[0].1 * 1000 / SAMPLE_RATE
        };
        assert_eq!(kept(800), 300 + 2000 + 800 + 300);
        assert_eq!(kept(4000), 300 + 2000 + 1000 + 300);
    }

    #[test]
    fn one_utterance_with_trimmed_tail() {
        let mut v = Vad::new(12000, 1000, true);
        let mut r = Rec::default();
        v.feed(&noise(500, 0.001), &mut r);
        v.feed(&voice(2000), &mut r);
        v.feed(&noise(1500, 0.001), &mut r);
        assert_eq!(r.chunks.len(), 1);
        let (id, n) = r.chunks[0];
        assert_eq!(id, 1);
        // 300 ms preroll + 2000 ms voice + 300 ms kept tail
        assert_eq!(n, SAMPLE_RATE * 2600 / 1000);
        assert_eq!(r.partials, 1);
        // the last voice, not the moment it was decided
        assert_eq!(r.ended, vec![(1, 1000)]);
        // the noise reducer gets the utterance so far every half second, the pause after it too
        assert_eq!(r.so_far, [500, 1000, 1500, 2000, 2500, 3000]);
    }

    #[test]
    fn nothing_so_far_for_other_languages() {
        let mut v = Vad::new(12000, 1000, false);
        let mut r = Rec::default();
        v.feed(&noise(500, 0.001), &mut r);
        v.feed(&voice(2000), &mut r);
        v.feed(&noise(1500, 0.001), &mut r);
        assert_eq!((r.chunks.len(), r.so_far.len()), (1, 0));
    }

    #[test]
    fn click_is_dropped_and_stop_flushes() {
        let mut v = Vad::new(12000, 1000, false);
        let mut r = Rec::default();
        v.feed(&noise(500, 0.001), &mut r);
        v.feed(&voice(100), &mut r);
        v.feed(&noise(1200, 0.001), &mut r);
        assert_eq!(r.chunks, vec![(1, 0)]); // one 100 ms frame: dismissed
        v.feed(&voice(1000), &mut r);
        v.flush(&mut r);
        assert_eq!(r.chunks.len(), 2);
        assert_eq!(r.chunks[1].0, 2);
        assert!(r.chunks[1].1 >= MIN_UTTERANCE_SAMPLES);
    }

    #[test]
    fn long_speech_is_cut() {
        let mut v = Vad::new(3000, 1000, false);
        let mut r = Rec::default();
        v.feed(&noise(300, 0.001), &mut r);
        for _ in 0..14 {
            v.feed(&voice(400), &mut r); // words with short gaps
            v.feed(&noise(100, 0.001), &mut r);
        }
        assert!(r.chunks.len() >= 2);
        assert!(r.chunks.iter().all(|c| c.1 <= SAMPLE_RATE * 3));
    }

    /// Speech without a pause is cut in the short gap before the limit, not at
    /// the limit itself, and nothing is lost: the rest begins the next one.
    #[test]
    fn long_speech_is_cut_in_a_gap() {
        let mut v = Vad::new(3000, 1000, false);
        let mut r = Rec::default();
        v.feed(&noise(300, 0.001), &mut r);
        v.feed(&voice(2000), &mut r);
        v.feed(&noise(200, 0.001), &mut r);
        v.feed(&voice(1500), &mut r);
        v.feed(&noise(1500, 0.001), &mut r);
        assert_eq!(r.chunks.len(), 2);
        assert_eq!((r.chunks[0].0, r.chunks[1].0), (1, 2));
        let ms: Vec<usize> = r.chunks.iter().map(|c| c.1 * 1000 / SAMPLE_RATE).collect();
        // 300 ms preroll + 2000 ms voice + a part of the 200 ms gap
        assert!((2300..=2500).contains(&ms[0]), "{ms:?}");
        assert_eq!(ms[0] + ms[1], 300 + 2000 + 200 + 1500 + 300);
    }

    /// A pause in which the sentence is over ends the utterance, with the very sound that was shown; another one
    /// does not, and an answer that comes after the speaker went on counts for nothing.
    #[test]
    fn a_sentence_that_is_over_ends_early() {
        let over = Arc::new(AtomicU64::new(0));
        let mut v = Vad::new(12000, 1000, false).ending_early(over.clone());
        let mut r = Rec::default();
        v.feed(&noise(500, 0.001), &mut r);
        v.feed(&voice(1000), &mut r);
        v.feed(&noise(600, 0.001), &mut r);
        assert_eq!((r.chunks.len(), r.pauses.len()), (0, 1));
        v.feed(&voice(100), &mut r);
        over.store(1, Ordering::SeqCst); // too late
        v.feed(&voice(900), &mut r);
        r.over = Some(over);
        v.feed(&noise(500, 0.001), &mut r);
        assert_eq!(r.pauses[1].1, 2);
        assert_eq!(r.chunks, vec![(r.pauses[1].0, r.pauses[1].2)]);
        // without an answer: at the usual time, still the sound that was shown
        r.over = None;
        v.feed(&voice(1000), &mut r);
        v.feed(&noise(1200, 0.001), &mut r);
        assert_eq!(r.chunks[1], (2, r.pauses[2].2));
    }

    /// A loud steady sound begins and does not stop: it is let go, and a voice over it is still cut out.
    #[test]
    fn voice_over_a_steady_sound() {
        let mut v = Vad::new(12000, 1000, false);
        let mut r = Rec::default();
        v.feed(&noise(20000, 0.05), &mut r);
        let before = r.chunks.len();
        v.feed(&noise(5000, 0.05), &mut r);
        assert_eq!(r.chunks.len(), before);
        let mut both = noise(2000, 0.05);
        for (b, s) in both.iter_mut().zip(voice(2000)) {
            *b += s;
        }
        v.feed(&both, &mut r);
        v.feed(&noise(1500, 0.05), &mut r);
        assert_eq!(r.chunks.len(), before + 1);
        let ms = r.chunks[before].1 * 1000 / SAMPLE_RATE;
        assert!((2300..=2700).contains(&ms), "{ms}");
    }

    #[test]
    fn resampler_rates() {
        for rate in [16000u32, 44100, 48000] {
            let mut rs = Resampler::new(rate);
            let mut out = Vec::new();
            let tone: Vec<f32> = (0..rate as usize)
                .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / rate as f32).sin())
                .collect();
            for c in tone.chunks(480) {
                rs.process(c, &mut out);
            }
            assert!(
                (out.len() as i64 - 16000).abs() < 80,
                "{rate}: {}",
                out.len()
            );
            let rms = (out[2000..14000].iter().map(|v| v * v).sum::<f32>() / 12000.0).sqrt();
            assert!((rms - 0.707).abs() < 0.03, "{rate}: rms {rms}");
        }
    }

    #[test]
    fn the_log_gets_the_levels_of_each_utterance() {
        let mut vad = Vad::new(12000, 1000, false);
        let mut rec = Rec::default();
        // 2 s of a quiet room, 1 s of a voice (a sine of 0.2: -17 dBFS), the room again
        vad.feed(&noise(2000, 0.001), &mut rec);
        vad.feed(&voice(1000), &mut rec);
        vad.feed(&noise(1500, 0.001), &mut rec);
        assert_eq!(rec.levels.len(), 1, "{:?}", rec.levels);
        let line = &rec.levels[0];
        // the test's noise repeats (it has a pitch), so it is not taken as the room: the levels of the start hold
        assert!(
            line.starts_with("voice_level: #1 gate -42.6 room -48.6 first -17."),
            "{line}"
        );
        assert!(
            line.contains(" peak -17.")
                && line.contains("voiced 1000/")
                && line.contains(", kept, pitched "),
            "{line}"
        );
        // a click of 100 ms is in the log too, as dropped
        vad.feed(&voice(100), &mut rec);
        vad.feed(&noise(1500, 0.001), &mut rec);
        assert!(
            rec.levels[1].contains(", dropped, pitched "),
            "{:?}",
            rec.levels
        );
    }
}
