//! PLaMo 3 Translate in pure Rust (replaces llama.cpp): GGUF loading,
//! k-quant matrix products on a thread team, the PLaMo tokenizer, the
//! repetition-penalty + greedy sampler and GGUF LoRA adapters.
//!
//! The key/value cache is kept between prompts: a prompt that starts with
//! tokens already in the cache (the same conversation history, a retry of
//! the same input) only computes the tokens after them. Each token's numbers
//! depend only on the tokens before it, so this changes no result.
pub mod attn;
pub mod gguf;
pub mod model;
pub mod quant;
pub mod team;
pub mod tokenizer;

use std::path::Path;
use std::sync::Arc;

/// Repetition penalty over the last 64 sampled tokens, then the most likely token.
const PENALTY_LAST_N: usize = 64;
const PENALTY_REPEAT: f32 = 1.1;
/// Caches kept at once (one per kind of prompt, e.g. per translation direction).
const MAX_SLOTS: usize = 4;

/// A cache and the tokens whose keys/values it holds (positions 0..toks.len()).
struct Slot {
    key: String,
    cache: model::Cache,
    toks: Vec<i32>,
    used: u64,
}

pub struct Plamo {
    pub model: model::Model,
    pub tok: tokenizer::Tokenizer,
    slots: Vec<Slot>,
    cur: usize,
    n_ctx: usize,
    tick: u64,
    scratch: model::Scratch,
    logits: Vec<f32>,
    recent: std::collections::VecDeque<i32>,
}

impl Plamo {
    pub fn load(path: &Path, n_ctx: usize, threads: usize) -> Result<Plamo, String> {
        let g = Arc::new(gguf::Gguf::open(path)?);
        let tok = tokenizer::Tokenizer::from_gguf(&g)?;
        let model = model::Model::load(g, threads)?;
        let slot = Slot {
            key: String::new(),
            cache: model.new_cache(n_ctx),
            toks: Vec::new(),
            used: 0,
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
            recent: Default::default(),
        })
    }

    /// Forgets every cached token.
    pub fn clear(&mut self) {
        for s in &mut self.slots {
            s.cache.clear();
            s.toks.clear();
        }
        self.logits.clear();
    }

    /// Uses the cache kept for prompts of kind `key` (the least recently used
    /// one is taken over when all are in use).
    pub fn select(&mut self, key: &str) {
        self.tick += 1;
        let i = match self.slots.iter().position(|s| s.key == key) {
            Some(i) => i,
            None if self.slots.len() < MAX_SLOTS && !self.slots[0].key.is_empty() => {
                self.slots.push(Slot {
                    key: String::new(),
                    cache: self.model.new_cache(self.n_ctx),
                    toks: Vec::new(),
                    used: 0,
                });
                self.slots.len() - 1
            }
            None => {
                let i = (0..self.slots.len())
                    .min_by_key(|&i| self.slots[i].used)
                    .unwrap_or(0);
                let s = &mut self.slots[i];
                s.cache.clear();
                s.toks.clear();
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

    pub fn reset_sampler(&mut self) {
        self.recent.clear();
    }

    pub fn last_logits(&self) -> &[f32] {
        &self.logits
    }

    /// Runs `tokens` after those already in the cache.
    pub fn decode(&mut self, tokens: &[i32]) -> Result<(), String> {
        let s = &mut self.slots[self.cur];
        // keep the token list in step with the cache (a fresh cache after `clear`)
        s.toks.truncate(s.cache.len);
        self.model
            .forward(tokens, &mut s.cache, &mut self.scratch, &mut self.logits)?;
        s.toks.extend_from_slice(tokens);
        Ok(())
    }

    pub fn sample(&mut self) -> i32 {
        // The penalty touches only the recent tokens (each once), not the whole
        // vocabulary; their logits are put back after the choice.
        let mut saved: Vec<(usize, f32)> = Vec::with_capacity(self.recent.len());
        for &t in &self.recent {
            let i = t as usize;
            if i >= self.logits.len() || saved.iter().any(|s| s.0 == i) {
                continue;
            }
            let v = self.logits[i];
            saved.push((i, v));
            self.logits[i] = if v <= 0.0 {
                v * PENALTY_REPEAT
            } else {
                v / PENALTY_REPEAT
            };
        }
        // the first of equal maxima wins, as llama.cpp's greedy sampler
        let mut best = (0usize, f32::NEG_INFINITY);
        for (i, &v) in self.logits.iter().enumerate() {
            if v > best.1 {
                best = (i, v);
            }
        }
        for (i, v) in saved {
            self.logits[i] = v;
        }
        let t = best.0 as i32;
        self.recent.push_back(t);
        if self.recent.len() > PENALTY_LAST_N {
            self.recent.pop_front();
        }
        t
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
