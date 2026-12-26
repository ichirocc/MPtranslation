//! When each step of one utterance happened, for the app's log (request 31): never what was said.
//! All steps are taken from one monotonic clock.
use crate::translator::TranslateOutcome;
use std::collections::BTreeMap;
use std::time::Instant;

/// What the translation model did for one text, with everything that was tried again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    pub tokens_in: usize,
    pub tokens_out: usize,
    pub tries: u32,
    pub prefill_ms: f64,
    /// the first token of the first try
    pub first: Option<Instant>,
}

/// One utterance or typed text on its way.
#[derive(Clone, Debug)]
pub struct Times {
    /// the utterance was cut off here, so long after the last voice; None: typed
    cut: Option<(Instant, usize)>,
    audio_ms: usize,
    /// recognised, or typed
    pub text_at: Option<Instant>,
    pub begun: Option<Instant>,
    pub made: Option<Instant>,
    pub work: Work,
    pub pair: String,
    pub chars: usize,
    /// the kinds of problems found, or how the translation ended
    pub check: String,
    pub steps: String,
}

impl Times {
    fn new(cut: Option<(Instant, usize)>, audio_ms: usize) -> Times {
        Times {
            cut,
            audio_ms,
            text_at: None,
            begun: None,
            made: None,
            work: Work::default(),
            pair: String::new(),
            chars: 0,
            check: String::new(),
            steps: String::new(),
        }
    }

    pub fn typed(now: Instant) -> Times {
        Times {
            text_at: Some(now),
            ..Times::new(None, 0)
        }
    }

    /// What is known of the finished translation.
    pub fn done(&mut self, src: &str, dst: &str, text: &str, r: &TranslateOutcome) {
        self.work = r.work;
        self.pair = format!("{src}>{dst}");
        self.chars = text.chars().count();
        self.steps = r.steps.clone();
        self.check = match r.err.status() {
            Some(e) => e.to_string(),
            None if r.issues.is_empty() => "ok".into(),
            None => r.issues.clone(),
        };
    }

    /// Milliseconds until the first token, from there until the translation was made, and both.
    pub fn model_ms(&self) -> [f64; 3] {
        let (Some(a), Some(c)) = (self.begun, self.made) else {
            return [0.0; 3];
        };
        let b = self.work.first.unwrap_or(c);
        [(a, b), (b, c), (a, c)].map(|(x, y)| y.saturating_duration_since(x).as_secs_f64() * 1000.0)
    }

    /// One JSON object; the steps are in milliseconds, each from the end of the one before, and
    /// `total` from the last voice (or the typed text) until `shown`.
    pub fn json(&self, id: i64, shown: Instant) -> String {
        let ms = |from: Option<Instant>, to: Option<Instant>| match (from, to) {
            (Some(a), Some(b)) => (b.saturating_duration_since(a).as_secs_f64() * 1000.0).round(),
            _ => 0.0,
        };
        let cut = self.cut.map(|c| c.0);
        let silence = self.cut.map_or(0, |c| c.1);
        let plain = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_ascii() && !c.is_ascii_control() && !matches!(c, '"' | '\\'))
                .collect()
        };
        // answered without the model: no first token
        let first = self.work.first.or(self.made);
        let mut s = format!(
            "{{\"id\":{id},\"pair\":\"{}\",\"spoken\":{}",
            plain(&self.pair),
            self.cut.is_some()
        );
        if self.cut.is_some() {
            s += &format!(
                ",\"audio\":{},\"end_wait\":{silence},\"asr\":{}",
                self.audio_ms,
                ms(cut, self.text_at)
            );
        }
        s += &format!(
            ",\"queue\":{},\"first\":{},\"write\":{},\"show\":{},\"total\":{}",
            ms(self.text_at, self.begun),
            ms(self.begun, first),
            ms(first, self.made),
            ms(self.made, Some(shown)),
            silence as f64 + ms(cut.or(self.text_at), Some(shown)),
        );
        let w = &self.work;
        s += &format!(
            ",\"chars\":{},\"tok_in\":{},\"tok_out\":{},\"tries\":{},\"prefill\":{:.0},\"check\":\"{}\",\"made\":\"{}\"}}",
            self.chars,
            w.tokens_in,
            w.tokens_out,
            w.tries,
            w.prefill_ms,
            plain(&self.check),
            plain(&self.steps)
        );
        s
    }
}

/// The utterances on their way, by id; those nobody asked about are forgotten.
#[derive(Default)]
pub struct Book(BTreeMap<i64, Times>);

const KEPT: usize = 64;

impl Book {
    pub fn put(&mut self, id: i64, t: Times) {
        self.0.insert(id, t);
        while self.0.len() > KEPT {
            self.0.pop_first();
        }
    }
    /// The speech of `id` ended `silence_ms` before `now`.
    pub fn cut(&mut self, id: i64, now: Instant, silence_ms: usize) {
        self.put(id, Times::new(Some((now, silence_ms)), 0));
    }
    pub fn audio(&mut self, id: i64, samples: usize) {
        self.with(id, |t| t.audio_ms = samples / 16);
    }
    /// A part of `id`'s recording goes on as `new`.
    pub fn split(&mut self, id: i64, new: i64) {
        if let Some(t) = self.0.get(&id).cloned() {
            self.put(new, t);
        }
    }
    pub fn with(&mut self, id: i64, change: impl FnOnce(&mut Times)) {
        if let Some(t) = self.0.get_mut(&id) {
            change(t);
        }
    }
    pub fn take(&mut self, id: i64) -> Option<Times> {
        self.0.remove(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn steps_add_up_to_the_total() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut b = Book::default();
        b.cut(7, t, 1000);
        b.audio(7, 32000);
        b.with(7, |x| {
            x.text_at = Some(at(300));
            x.begun = Some(at(310));
            x.work = Work {
                tokens_in: 200,
                tokens_out: 20,
                tries: 1,
                prefill_ms: 90.0,
                first: Some(at(430)),
            };
            x.made = Some(at(1430));
            x.pair = "ja>ne".into();
            x.chars = 12;
            x.check = "ok".into();
            x.steps = "plain\"薬".into();
        });
        assert_eq!(
            b.take(7).unwrap().json(7, at(1440)),
            "{\"id\":7,\"pair\":\"ja>ne\",\"spoken\":true,\"audio\":2000,\"end_wait\":1000,\"asr\":300,\"queue\":10,\"first\":120,\"write\":1000,\"show\":10,\"total\":2440,\"chars\":12,\"tok_in\":200,\"tok_out\":20,\"tries\":1,\"prefill\":90,\"check\":\"ok\",\"made\":\"plain\"}"
        );
        assert!(b.take(7).is_none());
    }

    #[test]
    fn a_typed_text_has_no_speech_and_old_ones_are_forgotten() {
        let t = Instant::now();
        let mut b = Book::default();
        for id in 1..=100 {
            b.put(id, Times::typed(t));
        }
        assert!(b.take(36).is_none());
        let s = b.take(37).unwrap().json(37, t);
        assert!(
            s.contains("\"spoken\":false") && !s.contains("audio"),
            "{s}"
        );
    }
}
