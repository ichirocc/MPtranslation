//! PLaMo 3 Translate in pure Rust (replaces llama.cpp): GGUF loading,
//! k-quant matrix products on a thread pool, the PLaMo tokenizer, the
//! repetition-penalty + greedy sampler and GGUF LoRA adapters.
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

pub struct Plamo {
    pub model: model::Model,
    pub tok: tokenizer::Tokenizer,
    cache: model::Cache,
    logits: Vec<f32>,
    recent: std::collections::VecDeque<i32>,
}

impl Plamo {
    pub fn load(path: &Path, n_ctx: usize, threads: usize) -> Result<Plamo, String> {
        let g = Arc::new(gguf::Gguf::open(path)?);
        let tok = tokenizer::Tokenizer::from_gguf(&g)?;
        let model = model::Model::load(g, threads)?;
        let cache = model.new_cache(n_ctx);
        Ok(Plamo {
            model,
            tok,
            cache,
            logits: Vec::new(),
            recent: Default::default(),
        })
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.logits.clear();
    }

    pub fn reset_sampler(&mut self) {
        self.recent.clear();
    }

    pub fn last_logits(&self) -> &[f32] {
        &self.logits
    }

    pub fn decode(&mut self, tokens: &[i32]) -> Result<(), String> {
        self.logits = self.model.forward(tokens, &mut self.cache)?;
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
