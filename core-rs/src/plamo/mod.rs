//! PLaMo 3 Translate in pure Rust (replaces llama.cpp): GGUF loading,
//! k-quant matrix products on a thread team, the PLaMo tokenizer, the
//! repetition-penalty + greedy sampler and GGUF LoRA adapters.
//!
//! The key/value cache is kept between prompts: a prompt that starts with
//! tokens already in the cache (the same conversation history, a retry of
//! the same input) only computes the tokens after them. Each token's numbers
//! depend only on the tokens before it, so this changes no result.
//!
//! Generation drafts the tokens that followed the last few tokens where they
//! occurred earlier in the prompt (prompt lookup decoding: a glossary term, a
//! phrase of an earlier translation) and checks the draft in the same pass as
//! the token before it: the weights are read once for all of them. A drafted
//! token is kept only when the sampler picks it from its own logits, which are
//! those of one-token-at-a-time generation bit for bit, so the text is too.
pub mod attn;
pub mod gguf;
pub mod lora;
pub mod model;
pub mod quant;
pub mod tokenizer;

use std::path::Path;
use std::sync::Arc;

/// Repetition penalty over the last 64 sampled tokens, then the most likely token.
const PENALTY_LAST_N: usize = 64;
const PENALTY_REPEAT: f32 = 1.1;
/// Caches kept at once (one per kind of prompt: the translator uses one per
/// direction, ja<->ne and ja<->vi, and one for prompts without history).
const MAX_SLOTS: usize = 5;
/// Drafted tokens checked with each generated token (prompt lookup).
const DRAFT_MAX: usize = 3;
/// Every this many generations of a slot, the other way (drafts on or off)
/// is timed again, so a CPU where checking drafts costs more than it saves
/// turns them off by itself (and back on when that changes).
const PROBE_EVERY: u64 = 8;

/// A cache and the tokens whose keys/values it holds (positions 0..toks.len()).
struct Slot {
    key: String,
    cache: model::Cache,
    toks: Vec<i32>,
    used: u64,
    /// generation ms per token without drafts [0] and with them [1]
    /// (moving averages; NaN: not timed yet)
    speed: [f64; 2],
    gens: u64,
}

impl Slot {
    fn new(cache: model::Cache) -> Slot {
        Slot {
            key: String::new(),
            cache,
            toks: Vec::new(),
            used: 0,
            speed: [f64::NAN; 2],
            gens: 0,
        }
    }
}

/// How a generation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenEnd {
    /// `on_token` refused a token (end of the text)
    Ended,
    /// `max` tokens were sampled
    Limit,
    /// `valid` turned false
    Cancelled,
}

/// Counts of the last generation: forward passes, drafted tokens, drafted
/// tokens kept, and whether drafts were on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DraftStats {
    pub passes: usize,
    pub drafted: usize,
    pub accepted: usize,
    pub on: bool,
}

/// A generation that draws its tokens: the temperature and a random number generator
/// (xorshift64*), as the Android app's engine.
struct Draw {
    temperature: f32,
    state: u64,
}

impl Draw {
    fn new(temperature: f32, seed: u64) -> Draw {
        let state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        Draw { temperature, state }
    }

    fn unit(&mut self) -> f64 {
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        (self.state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A token drawn from the softmax at the temperature, among the most likely ones that
    /// hold 95% of it, so that a rare token cannot break a word.
    fn pick(&mut self, l: &[f32]) -> usize {
        const TOP_P: f64 = 0.95;
        let max = l.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        // tokens more than e^-14 less likely than the best one can never be drawn
        let mut c: Vec<(usize, f64)> = l
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| {
                let d = (v - max) / self.temperature;
                (d > -14.0).then(|| (i, f64::from(d).exp()))
            })
            .collect();
        c.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let whole: f64 = c.iter().map(|x| x.1).sum();
        let (mut held, mut n) = (0.0, 0);
        while n < c.len() && held < TOP_P * whole {
            held += c[n].1;
            n += 1;
        }
        let mut at = self.unit() * held;
        for x in &c[..n] {
            at -= x.1;
            if at < 0.0 {
                return x.0;
            }
        }
        c.first().map_or(0, |x| x.0)
    }
}

pub struct Plamo {
    pub model: model::Model,
    pub tok: tokenizer::Tokenizer,
    slots: Vec<Slot>,
    cur: usize,
    n_ctx: usize,
    tick: u64,
    scratch: model::Scratch,
    /// logits of the last pass, `[rows][n_vocab]`; the sampler reads row `row`
    logits: Vec<f32>,
    row: usize,
    recent: std::collections::VecDeque<i32>,
    /// Some: forced (off unless asked for, see `load`); None: on or off by measured speed
    pub drafts: Option<bool>,
    pub draft_stats: DraftStats,
    /// vocabulary projections limited to one script, by language
    heads: std::collections::HashMap<String, Arc<model::HeadSubset>>,
    /// MAGI_PLAMO_VOCAB=0 keeps the whole vocabulary (A/B)
    vocab_on: bool,
    /// the tokens are drawn, not the most likely ones (other wordings)
    draw: Option<Draw>,
    /// repetition penalty (1: none, as the phone app's engine); MAGI_PLAMO_PENALTY sets it (A/B)
    pub penalty: f32,
}

impl Plamo {
    pub fn load(path: &Path, n_ctx: usize, threads: usize) -> Result<Plamo, String> {
        let g = Arc::new(gguf::Gguf::open(path)?);
        let tok = tokenizer::Tokenizer::from_gguf(&g)?;
        let model = model::Model::load(g, threads)?;
        let slot = Slot::new(model.new_cache(n_ctx));
        // Drafts are off: checking them cost more than they saved wherever it was measured (x86 AVX2, 4 threads:
        // 16.9 ms a token without, 20.7 with; the phone's ARM likewise, magi.588). The tokens are the same either
        // way. MAGI_PLAMO_DRAFT=1 forces them on, =auto lets the measured speed of each slot decide.
        let drafts = match std::env::var("MAGI_PLAMO_DRAFT").as_deref() {
            Ok("1") => Some(true),
            Ok("auto") => None,
            _ => Some(false),
        };
        Ok(Plamo {
            model,
            tok,
            slots: vec![slot],
            cur: 0,
            n_ctx,
            tick: 0,
            scratch: Default::default(),
            logits: Vec::new(),
            row: 0,
            recent: Default::default(),
            drafts,
            draft_stats: DraftStats::default(),
            heads: Default::default(),
            vocab_on: std::env::var("MAGI_PLAMO_VOCAB").as_deref() != Ok("0"),
            draw: None,
            penalty: std::env::var("MAGI_PLAMO_PENALTY")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|p: &f32| *p >= 1.0)
                .unwrap_or(PENALTY_REPEAT),
        })
    }

    /// Forgets every cached token.
    pub fn clear(&mut self) {
        for s in &mut self.slots {
            s.cache.clear();
            s.toks.clear();
        }
        self.logits.clear();
        self.row = 0;
    }

    /// Uses the cache kept for prompts of kind `key` (the least recently used
    /// one is taken over when all are in use).
    pub fn select(&mut self, key: &str) {
        self.tick += 1;
        let i = match self.slots.iter().position(|s| s.key == key) {
            Some(i) => i,
            None if self.slots.len() < MAX_SLOTS && !self.slots[0].key.is_empty() => {
                self.slots.push(Slot::new(self.model.new_cache(self.n_ctx)));
                self.slots.len() - 1
            }
            None => {
                let i = (0..self.slots.len())
                    .min_by_key(|&i| self.slots[i].used)
                    .unwrap_or(0);
                let s = &mut self.slots[i];
                s.cache.clear();
                s.toks.clear();
                s.speed = [f64::NAN; 2];
                s.gens = 0;
                i
            }
        };
        let s = &mut self.slots[i];
        s.key = key.to_string();
        s.used = self.tick;
        self.cur = i;
    }

    /// Runs a whole prompt, reusing the cached tokens it starts with (at least
    /// its last token is computed, for the logits). Returns how many were reused.
    pub fn prefill(&mut self, tokens: &[i32]) -> Result<usize, String> {
        let s = &mut self.slots[self.cur];
        let same = s
            .toks
            .iter()
            .zip(tokens)
            .take_while(|(a, b)| a == b)
            .count()
            .min(tokens.len().saturating_sub(1));
        s.toks.truncate(same);
        s.cache.len = same;
        self.decode(&tokens[same..])?;
        Ok(same)
    }

    /// Computes `tokens` into the cache kept for prompts of kind `key` ahead of
    /// time (e.g. the conversation history the next prompt will start with), so
    /// that `prefill` then reuses them. Runs passes of `chunk` tokens and asks
    /// `stop` before each pass and each layer: Ok(false) when it stopped early
    /// (the finished passes are kept). Tokens already cached are not computed
    /// again. Changes no result: each token's numbers depend only on the tokens
    /// before it.
    pub fn warm(
        &mut self,
        key: &str,
        tokens: &[i32],
        chunk: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        self.select(key);
        let s = &mut self.slots[self.cur];
        let mut done = s
            .toks
            .iter()
            .zip(tokens)
            .take_while(|(a, b)| a == b)
            .count();
        s.toks.truncate(done);
        s.cache.len = done;
        while done < tokens.len() {
            if stop() {
                return Ok(false);
            }
            let end = (done + chunk.max(1)).min(tokens.len());
            if !self.run(&tokens[done..end], 0, stop)? {
                return Ok(false);
            }
            done = end;
        }
        Ok(true)
    }

    pub fn reset_sampler(&mut self) {
        self.recent.clear();
    }

    /// The next generations draw their tokens (temperature, seed: the same seed gives the
    /// same text) instead of taking the most likely ones; None: as usual again.
    pub fn set_draw(&mut self, how: Option<(f32, u64)>) {
        self.draw = how.map(|(t, seed)| Draw::new(t, seed));
    }

    /// `prefill` that gives way: Ok(false) when `stop` ended it.
    pub fn prefill_until(
        &mut self,
        tokens: &[i32],
        rows: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let s = &mut self.slots[self.cur];
        let same = s
            .toks
            .iter()
            .zip(tokens)
            .take_while(|(a, b)| a == b)
            .count()
            .min(tokens.len().saturating_sub(rows));
        s.toks.truncate(same);
        s.cache.len = same;
        self.run(&tokens[same..], rows, stop)
    }

    /// How well `text` follows `prompt`: the mean log probability of its tokens. None when
    /// `stop` ended it. The whole vocabulary is needed (`set_vocab(None)`).
    pub fn score(
        &mut self,
        prompt: &[i32],
        text: &[i32],
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<f32>, String> {
        let n = text.len();
        if n == 0 || prompt.is_empty() || prompt.len() + n > self.n_ctx {
            return Ok(Some(f32::NAN));
        }
        let all: Vec<i32> = prompt.iter().chain(&text[..n - 1]).copied().collect();
        if !self.prefill_until(&all, n, stop)? {
            return Ok(None);
        }
        let mut sum = 0f64;
        for (i, &t) in text.iter().enumerate() {
            let l = self.logits_row(i);
            let max = f64::from(l.iter().copied().fold(f32::NEG_INFINITY, f32::max));
            let whole: f64 = l.iter().map(|&v| (f64::from(v) - max).exp()).sum();
            let own = l.get(t as usize).copied().unwrap_or(f32::NAN);
            sum += f64::from(own) - max - whole.ln();
        }
        Ok(Some((sum / n as f64) as f32))
    }

    /// The tokens in the cache now: the last prompt and what was generated after it.
    pub fn cached_tokens(&self) -> &[i32] {
        &self.slots[self.cur].toks
    }

    /// The logits the sampler reads next.
    pub fn last_logits(&self) -> &[f32] {
        let v = self.model.n_vocab;
        self.logits
            .get(self.row * v..(self.row + 1) * v)
            .unwrap_or(&[])
    }

    /// Runs `tokens` after those already in the cache.
    pub fn decode(&mut self, tokens: &[i32]) -> Result<(), String> {
        self.decode_rows(tokens, 1)
    }

    /// Runs `tokens` and keeps the logits of the last `rows` of them; the
    /// sampler reads the first of those rows.
    pub fn decode_rows(&mut self, tokens: &[i32], rows: usize) -> Result<(), String> {
        self.run(tokens, rows, &|| false).map(|_| ())
    }

    /// One pass; Ok(false) when `stop` ended it between layers (nothing kept).
    fn run(
        &mut self,
        tokens: &[i32],
        rows: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let s = &mut self.slots[self.cur];
        // keep the token list in step with the cache (a fresh cache after `clear`)
        s.toks.truncate(s.cache.len);
        self.row = 0;
        let r = self.model.forward_until(
            tokens,
            &mut s.cache,
            &mut self.scratch,
            &mut self.logits,
            rows,
            stop,
        );
        match r {
            Ok(true) => {
                s.toks.extend_from_slice(tokens);
                Ok(true)
            }
            other => {
                self.logits.clear();
                other
            }
        }
    }

    /// Row `i` of the logits of the last pass (empty past the last row).
    pub fn logits_row(&self, i: usize) -> &[f32] {
        let v = self.model.n_vocab;
        self.logits.get(i * v..(i + 1) * v).unwrap_or(&[])
    }

    /// Drops the last `n` tokens from the cache (drafted tokens not kept).
    fn unwind(&mut self, n: usize) {
        let s = &mut self.slots[self.cur];
        s.cache.len -= n.min(s.cache.len);
        s.toks.truncate(s.cache.len);
    }

    /// Greedy generation after `prefill`: samples at most `max` tokens and
    /// calls `on_token` with each, in order; a token it refuses ends the text
    /// (it is not run). `valid` is asked before each token. The tokens, the
    /// cache and the sampler end exactly as with one token per pass.
    pub fn generate(
        &mut self,
        max: usize,
        valid: &dyn Fn() -> bool,
        on_token: &mut dyn FnMut(&tokenizer::Tokenizer, i32) -> bool,
    ) -> Result<GenEnd, String> {
        // a drawn text is not drafted, and its speed not counted
        let on = self.draw.is_none() && self.drafts_on();
        self.draft_stats = DraftStats {
            on,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        // drafted tokens in the cache that the sampler has not reached yet
        let mut ahead: std::collections::VecDeque<i32> = Default::default();
        let mut n = 0;
        let end = loop {
            if n == max {
                break GenEnd::Limit;
            }
            if !valid() {
                break GenEnd::Cancelled;
            }
            let t = self.sample();
            n += 1;
            if !on_token(&self.tok, t) {
                break GenEnd::Ended;
            }
            if ahead.front() == Some(&t) {
                // the draft was right: its logits were computed with the pass
                ahead.pop_front();
                self.row += 1;
                self.draft_stats.accepted += 1;
                continue;
            }
            self.unwind(ahead.len());
            ahead.clear();
            // never past the samples left or the cache (t takes one position)
            let room = (max - n).min(self.slots[self.cur].cache.free().saturating_sub(1));
            let draft = if on {
                self.lookup(t, DRAFT_MAX.min(room))
            } else {
                Vec::new()
            };
            let mut rows = Vec::with_capacity(1 + draft.len());
            rows.push(t);
            rows.extend_from_slice(&draft);
            self.decode_rows(&rows, rows.len())?;
            self.draft_stats.passes += 1;
            self.draft_stats.drafted += draft.len();
            ahead.extend(draft);
        };
        // the cache keeps the tokens one-at-a-time generation would have run
        self.unwind(ahead.len());
        if end != GenEnd::Cancelled && n >= 8 && self.draw.is_none() {
            let ms = t0.elapsed().as_secs_f64() * 1e3 / n as f64;
            let e = &mut self.slots[self.cur].speed[usize::from(on)];
            *e = if e.is_finite() {
                0.7 * *e + 0.3 * ms
            } else {
                ms
            };
        }
        Ok(end)
    }

    /// Whether this generation drafts: first one of each way is timed (without
    /// drafts first), then the way that has been faster for this slot, and the
    /// other way every PROBE_EVERY-th time.
    fn drafts_on(&mut self) -> bool {
        if let Some(f) = self.drafts {
            return f;
        }
        let s = &mut self.slots[self.cur];
        s.gens += 1;
        let [plain, drafted] = s.speed;
        if !plain.is_finite() {
            return false;
        }
        if !drafted.is_finite() {
            return true;
        }
        let better = drafted <= plain;
        if s.gens.is_multiple_of(PROBE_EVERY) {
            !better
        } else {
            better
        }
    }

    /// The draft after `t` (not yet in the cache): the tokens that followed the
    /// latest earlier occurrence of the last 3 (else 2) tokens of the cached
    /// tokens + `t`, at most `k` (prompt lookup decoding, Saxena 2023).
    fn lookup(&self, t: i32, k: usize) -> Vec<i32> {
        let ctx = &self.slots[self.cur].toks;
        lookup(ctx, t, k)
    }

    pub fn sample(&mut self) -> i32 {
        let v = self.model.n_vocab;
        let lg: &mut [f32] = match self.logits.get_mut(self.row * v..(self.row + 1) * v) {
            Some(l) => l,
            None => &mut [],
        };
        if let Some(d) = self.draw.as_mut() {
            return d.pick(lg) as i32;
        }
        // The penalty touches only the recent tokens (each once), not the whole
        // vocabulary; their logits are put back after the choice.
        let mut saved: Vec<(usize, f32)> = Vec::with_capacity(self.recent.len());
        for &t in &self.recent {
            let i = t as usize;
            if i >= lg.len() || saved.iter().any(|s| s.0 == i) {
                continue;
            }
            let v = lg[i];
            saved.push((i, v));
            lg[i] = if v <= 0.0 {
                v * self.penalty
            } else {
                v / self.penalty
            };
        }
        // the first of equal maxima wins, as llama.cpp's greedy sampler
        let mut best = (0usize, f32::NEG_INFINITY);
        for (i, &v) in lg.iter().enumerate() {
            if v > best.1 {
                best = (i, v);
            }
        }
        for (i, v) in saved {
            lg[i] = v;
        }
        let t = best.0 as i32;
        self.recent.push_back(t);
        if self.recent.len() > PENALTY_LAST_N {
            self.recent.pop_front();
        }
        t
    }

    /// Limits the next passes' candidate tokens to those that can be part of
    /// text in `lang` (its script, digits, punctuation, control and byte
    /// tokens), the others never chosen; None or a language without a rule:
    /// the whole vocabulary. The projection then reads a fraction of its rows.
    pub fn set_vocab(&mut self, lang: Option<&str>) {
        let lang = lang.filter(|l| self.vocab_on && script_rule(l));
        let head = lang.map(|l| {
            if let Some(h) = self.heads.get(l) {
                return h.clone();
            }
            let ids = (0..self.model.n_vocab as u32)
                .filter(|&i| {
                    let t = self.tok.types[i as usize];
                    t != tokenizer::T_NORMAL || piece_in_script(&self.tok.piece(i as i32, true), l)
                })
                .collect();
            let h = Arc::new(self.model.head_subset(ids));
            self.heads.insert(l.to_string(), h.clone());
            h
        });
        self.model.set_head(head);
    }

    /// Rows the vocabulary projection reads now (None: all).
    pub fn vocab_rows(&self) -> Option<usize> {
        self.model.head_rows()
    }

    /// Loads (Some) or removes (None) a LoRA adapter; the old one stays on failure.
    pub fn set_lora(&mut self, path: Option<&Path>) -> Result<(), String> {
        match path {
            None => self.model.set_lora(None),
            Some(p) => {
                let l = self.model.load_lora(p)?;
                self.model.set_lora(Some(l));
            }
        }
        self.clear();
        Ok(())
    }
}

/// Languages `piece_in_script` has a rule for. Japanese has none: its kept
/// rows are half the vocabulary (no measurable gain) and English terms in
/// Japanese text (SpO2, CT, Wi-Fi) came out wrong without the others.
fn script_rule(lang: &str) -> bool {
    lang == "ne"
}

/// Whether a token's text can appear in Nepali text: the Devanagari script,
/// ASCII (digits, punctuation, Latin with at most 2 letters or no small ones,
/// for units and abbreviations such as mg, dL, CT, PCR, AED), the word-start
/// mark, general punctuation and Latin-1 signs. Text that is not whole UTF-8
/// (pieces of a character) stays. The phone app's rule allows one Latin
/// letter only; with it 120mg/dL, 100ml and AED came out garbled.
pub fn piece_in_script(piece: &[u8], lang: &str) -> bool {
    let Ok(s) = std::str::from_utf8(piece) else {
        return true;
    };
    let letters = s.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if letters > 2 && s.chars().any(|c| c.is_ascii_lowercase()) {
        return false;
    }
    s.chars().all(|c| {
        let u = c as u32;
        u < 0x80
            || c == '\u{2581}'
            || (0x2000..=0x206F).contains(&u)
            || (0xA0..=0xBF).contains(&u)
            || match lang {
                "ne" => (0x0900..=0x097F).contains(&u) || (0xA8E0..=0xA8FF).contains(&u),
                _ => true,
            }
    })
}

/// Prompt lookup decoding's draft: the tokens that followed the latest earlier
/// occurrence of the last 3 (else 2) tokens of `ctx` + `t` in that same
/// sequence, at most `k` (a single token matches too often to be worth it).
pub fn lookup(ctx: &[i32], t: i32, k: usize) -> Vec<i32> {
    if k == 0 {
        return Vec::new();
    }
    let len = ctx.len() + 1;
    let at = |i: usize| if i < ctx.len() { ctx[i] } else { t };
    for n in [3usize, 2] {
        if len < n + 1 {
            continue;
        }
        let suf = len - n;
        for s in (0..suf).rev() {
            if (0..n).all(|j| at(s + j) == at(suf + j)) {
                let e = (s + n + k).min(len);
                if e > s + n {
                    return (s + n..e).map(at).collect();
                }
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{lookup, piece_in_script, Draw};

    #[test]
    fn drawn_as_often_as_likely() {
        let draws = |temperature: f32, seed: u64, n: usize| -> Vec<usize> {
            let l = [-5.0f32, 2.0, 1.0, 0.0];
            let mut d = Draw::new(temperature, seed);
            (0..n).map(|_| d.pick(&l)).collect()
        };
        let got = draws(1.0, 7, 20000);
        let share = |i: usize| got.iter().filter(|&&x| x == i).count() as f64 / 20000.0;
        assert!((share(1) - 0.665).abs() < 0.02, "{}", share(1));
        assert!((share(2) - 0.245).abs() < 0.02, "{}", share(2));
        assert_eq!(share(0), 0.0); // outside the 95%
        assert_eq!(draws(0.8, 3, 200), draws(0.8, 3, 200));
        assert_ne!(draws(0.8, 3, 200), draws(0.8, 4, 200));
        assert!(draws(0.01, 3, 200).iter().all(|&x| x == 1));
    }

    #[test]
    fn nepali_keeps_its_script_units_and_abbreviations() {
        for p in [
            "\u{2581}नमस्ते",
            "छ।",
            "120",
            "mg",
            "/dL",
            "\u{2581}CT",
            "PCR",
            "AED",
            "°C",
            "%",
            "\u{2581}A",
        ] {
            assert!(piece_in_script(p.as_bytes(), "ne"), "{p}");
        }
        for p in ["\u{2581}the", "ing", "mmHg", "こんにちは", "Việt", "привет"] {
            assert!(!piece_in_script(p.as_bytes(), "ne"), "{p}");
        }
        // part of a character (UTF-8 cut in the middle) stays
        assert!(piece_in_script(&"न".as_bytes()[..2], "ne"));
    }

    #[test]
    fn lookup_continues_the_latest_earlier_occurrence() {
        // ... 5 6 7 [8 9] ... 5 6 7 [1] ... | 6 7 -> latest is "6 7 1"
        let ctx = [5, 6, 7, 8, 9, 0, 5, 6, 7, 1, 2, 4, 6];
        assert_eq!(lookup(&ctx, 7, 3), vec![1, 2, 4]);
        assert_eq!(lookup(&ctx, 7, 1), vec![1]);
        // a 3-token match wins over a later 2-token one
        let ctx = [1, 2, 3, 4, 9, 2, 3, 5, 1, 2];
        assert_eq!(lookup(&ctx, 3, 2), vec![4, 9]);
        // the continuation may run into the suffix itself
        let ctx = [7, 7, 7];
        assert_eq!(lookup(&ctx, 7, 3), vec![7]);
        // nothing to continue
        assert!(lookup(&[1, 2, 3], 4, 3).is_empty());
        assert!(lookup(&[1, 2], 1, 0).is_empty());
        assert!(lookup(&[], 1, 3).is_empty());
    }
}
