//! PLaMo 3 Translate through llama.cpp: phrasebook, per-direction history,
//! care glossary, generation and the validator retry.
//!
//! `Translator` is not shared between threads by itself: the runtime keeps it
//! in one `Mutex` (the LLM lock), so llama.cpp is only ever used by one thread
//! at a time.

use crate::glossary::{Glossary, Term};
use crate::text_util;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;
use std::time::{Duration, Instant};

mod ffi {
    use super::*;
    extern "C" {
        pub fn magi_llama_backend_init();
        pub fn magi_llama_backend_free();
        pub fn magi_llama_load_model(path: *const c_char) -> *mut c_void;
        pub fn magi_llama_free_model(m: *mut c_void);
        pub fn magi_llama_new_context(
            m: *mut c_void,
            n_ctx: c_int,
            n_batch: c_int,
            n_threads: c_int,
        ) -> *mut c_void;
        pub fn magi_llama_free_context(c: *mut c_void);
        pub fn magi_llama_new_sampler(m: *const c_void) -> *mut c_void;
        pub fn magi_llama_free_sampler(s: *mut c_void);
        pub fn magi_llama_reset_sampler(s: *mut c_void);
        pub fn magi_llama_sample(s: *mut c_void, c: *mut c_void) -> i32;
        pub fn magi_llama_clear_memory(c: *mut c_void);
        pub fn magi_llama_decode(c: *mut c_void, tokens: *mut i32, n: i32) -> c_int;
        pub fn magi_llama_tokenize(
            m: *const c_void,
            text: *const c_char,
            len: i32,
            out: *mut i32,
            n_max: i32,
            add_bos: c_int,
            special: c_int,
        ) -> i32;
        pub fn magi_llama_token_to_piece(
            m: *const c_void,
            tok: i32,
            buf: *mut c_char,
            len: i32,
            special: c_int,
        ) -> i32;
        pub fn magi_llama_is_eog(m: *const c_void, tok: i32) -> c_int;
        pub fn magi_llama_lora_init(m: *mut c_void, path: *const c_char) -> *mut c_void;
        pub fn magi_llama_lora_free(a: *mut c_void);
        pub fn magi_llama_set_lora(c: *mut c_void, a: *mut c_void, scale: f32) -> c_int;
    }
}

pub const HISTORY_TTL: Duration = Duration::from_secs(180);
const N_CTX: i32 = 1536;
const MAX_PROMPT_TOKENS: usize = 1200;
const HARD_PROMPT_LIMIT: usize = 1280;
const MAX_GEN: usize = 384;
const MAX_HISTORY: usize = 3;

/// Why a translation failed or is marked (status reported to the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TransErr {
    #[default]
    None,
    InputTooLong,
    DecodeError,
    OutputTruncated,
    Empty,
}

impl TransErr {
    pub fn status(self) -> Option<&'static str> {
        match self {
            TransErr::None => None,
            TransErr::InputTooLong => Some("input_too_long"),
            TransErr::DecodeError => Some("decode_error"),
            TransErr::OutputTruncated => Some("output_truncated"),
            TransErr::Empty => Some("translation_empty"),
        }
    }
}

/// Result of a validator call: 0 = no hard issue, larger = worse, -1 = not checked.
pub struct Verdict {
    pub score: i32,
    pub issues: String,
}

#[derive(Clone)]
struct HistTurn {
    input: String,
    output: String,
    ts: Instant,
}

#[derive(Default, Clone)]
struct Cand {
    out: String,
    ended: bool,
    used_hist: bool,
    score: i32,
    issues: String,
}

impl Cand {
    fn usable(&self) -> bool {
        self.ended && !self.out.is_empty()
    }
}

/// Host validator: (source, output, src_lang, dst_lang) -> verdict.
pub type ValidateFn<'a> = dyn Fn(&str, &str, &str, &str) -> Verdict + 'a;

pub struct TranslateOutcome {
    pub text: String,
    pub err: TransErr,
    /// Hard issue kinds the validator still sees in the kept translation.
    pub issues: String,
}

struct Llama {
    model: *mut c_void,
    ctx: *mut c_void,
    sampler: *mut c_void,
    lora: *mut c_void,
}

// The raw llama.cpp handles are only used while the owning Translator is
// locked, so moving them between threads is sound.
unsafe impl Send for Llama {}

impl Drop for Llama {
    fn drop(&mut self) {
        unsafe {
            if !self.sampler.is_null() {
                ffi::magi_llama_free_sampler(self.sampler);
            }
            if !self.lora.is_null() && !self.ctx.is_null() {
                ffi::magi_llama_set_lora(self.ctx, std::ptr::null_mut(), 0.0);
                ffi::magi_llama_lora_free(self.lora);
            }
            if !self.ctx.is_null() {
                ffi::magi_llama_free_context(self.ctx);
            }
            if !self.model.is_null() {
                ffi::magi_llama_free_model(self.model);
            }
            ffi::magi_llama_backend_free();
        }
    }
}

pub struct Translator {
    llama: Llama,
    history: HashMap<String, Vec<HistTurn>>,
    phrasebook: HashMap<&'static str, HashMap<&'static str, &'static str>>,
    glossary: Glossary,
    /// Conversation generation the history belongs to (None before the first translation).
    hist_gen: Option<u64>,
}

fn path_cstring(p: &str) -> Option<CString> {
    CString::new(p).ok()
}

impl Translator {
    /// Loads PLaMo (memory-mapped, CPU only). None when the model or the context cannot be created.
    pub fn load(model_path: &str, threads: usize) -> Option<Translator> {
        let path = path_cstring(model_path)?;
        unsafe {
            ffi::magi_llama_backend_init();
            let model = ffi::magi_llama_load_model(path.as_ptr());
            let mut llama = Llama {
                model,
                ctx: std::ptr::null_mut(),
                sampler: std::ptr::null_mut(),
                lora: std::ptr::null_mut(),
            };
            if model.is_null() {
                return None; // Drop frees the backend
            }
            llama.ctx = ffi::magi_llama_new_context(model, N_CTX, N_CTX, threads.max(1) as c_int);
            if llama.ctx.is_null() {
                return None;
            }
            llama.sampler = ffi::magi_llama_new_sampler(model);
            if llama.sampler.is_null() {
                return None;
            }
            let mut t = Translator {
                llama,
                history: HashMap::new(),
                phrasebook: phrasebook(),
                glossary: Glossary::default(),
                hist_gen: None,
            };
            t.glossary.load_builtin();
            Some(t)
        }
    }

    /// Facility glossary files next to the models.
    pub fn load_user_glossary(&mut self, dir: &Path) {
        self.glossary.load_user(dir);
    }

    /// Replaces the LoRA adapter; an empty path removes it. History is cleared either way.
    pub fn load_lora(&mut self, path: &str) -> bool {
        let l = &mut self.llama;
        unsafe {
            if path.is_empty() {
                if !l.lora.is_null() {
                    ffi::magi_llama_set_lora(l.ctx, std::ptr::null_mut(), 0.0);
                    ffi::magi_llama_lora_free(l.lora);
                    l.lora = std::ptr::null_mut();
                }
            } else {
                let Some(p) = path_cstring(path) else {
                    return false;
                };
                let next = ffi::magi_llama_lora_init(l.model, p.as_ptr());
                if next.is_null() {
                    return false;
                }
                if ffi::magi_llama_set_lora(l.ctx, next, 1.0) != 0 {
                    ffi::magi_llama_lora_free(next);
                    // Restore a defined adapter state: the previous LoRA, or none.
                    ffi::magi_llama_set_lora(l.ctx, l.lora, 1.0);
                    return false;
                }
                if !l.lora.is_null() {
                    ffi::magi_llama_lora_free(l.lora);
                }
                l.lora = next;
            }
            ffi::magi_llama_clear_memory(l.ctx);
        }
        self.history.clear();
        true
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        unsafe { ffi::magi_llama_clear_memory(self.llama.ctx) };
    }

    /// Drops the history when the conversation generation changed since the
    /// last translation (clear history is applied lazily, on this thread).
    pub fn sync_history(&mut self, hist_gen: u64) {
        if self.hist_gen != Some(hist_gen) {
            if self.hist_gen.is_some() {
                self.clear_history();
            }
            self.hist_gen = Some(hist_gen);
        }
    }

    fn tokenize(&self, out: &mut Vec<i32>, s: &str, add_bos: bool, special: bool) -> bool {
        if s.is_empty() {
            return true;
        }
        let m = self.llama.model;
        let len = s.len() as i32;
        unsafe {
            let n = -ffi::magi_llama_tokenize(
                m,
                s.as_ptr() as *const c_char,
                len,
                std::ptr::null_mut(),
                0,
                add_bos as c_int,
                special as c_int,
            );
            if n <= 0 {
                return false;
            }
            let old = out.len();
            out.resize(old + n as usize, 0);
            ffi::magi_llama_tokenize(
                m,
                s.as_ptr() as *const c_char,
                len,
                out.as_mut_ptr().add(old),
                n,
                add_bos as c_int,
                special as c_int,
            ) >= 0
        }
    }

    fn piece(&self, tok: i32, special: bool) -> Vec<u8> {
        let mut buf = [0u8; 256];
        unsafe {
            let n = ffi::magi_llama_token_to_piece(
                self.llama.model,
                tok,
                buf.as_mut_ptr() as *mut c_char,
                buf.len() as i32,
                special as c_int,
            );
            if n >= 0 {
                return buf[..n as usize].to_vec();
            }
            let mut big = vec![0u8; (-n) as usize];
            let n2 = ffi::magi_llama_token_to_piece(
                self.llama.model,
                tok,
                big.as_mut_ptr() as *mut c_char,
                -n,
                special as c_int,
            );
            big.truncate(n2.max(0) as usize);
            big
        }
    }

    /// Translates `raw_text`. `valid` is polled while generating (false = the
    /// conversation was cleared or the runtime is stopping: give up). `validate`
    /// is the optional meaning check (ja <-> ne).
    pub fn translate(
        &mut self,
        raw_text: &str,
        src: &str,
        dst: &str,
        valid: &dyn Fn() -> bool,
        validate: Option<&ValidateFn>,
    ) -> TranslateOutcome {
        let mut res = TranslateOutcome {
            text: String::new(),
            err: TransErr::None,
            issues: String::new(),
        };
        let text = text_util::sanitize_prompt_input(raw_text);
        let pair = format!("{src}->{dst}");
        let now = Instant::now();

        if let Some(book) = self.phrasebook.get(pair.as_str()) {
            let nkey = text_util::normalize_key(&text, src == "vi");
            let question = text_util::ends_with_question(&text);
            if let Some((key, val)) = book.get_key_value(nkey.as_str()) {
                // "ठिक छ?" (is it OK?) must not get the answer "大丈夫です。".
                if !question || text_util::phrase_key_is_question(key, src) {
                    let out = text_util::sanitize_care_output(val, dst);
                    if valid() {
                        let hist = self.history.entry(pair).or_default();
                        prune(hist, now);
                        hist.push(HistTurn {
                            input: text,
                            output: out.clone(),
                            ts: now,
                        });
                        if hist.len() > MAX_HISTORY {
                            hist.remove(0);
                        }
                    }
                    res.text = out;
                    return res;
                }
            }
        }
        if !valid() {
            return res;
        }

        let hist = {
            let h = self.history.entry(pair.clone()).or_default();
            prune(h, now);
            h.clone()
        };
        let src_code = lang_code(src);
        let dst_code = lang_code(dst);
        // 「2錠飲んでください」 lost its noun in Nepali (२ वटा लिनुहोस्, "take 2"):
        // the model input names the tablets (錠剤を2錠飲んでください -> २ वटा चक्की ...).
        let text = if (src_code, dst_code) == ("ja", "ne") {
            crate::glossary::name_tablets(&text).unwrap_or(text)
        } else {
            text
        };
        // Glossary hints (ja <-> ne, ja -> vi), right before the current input.
        let terms: Vec<Term> = match (src_code, dst_code) {
            ("ja", "ne") => self.glossary.terms_ja_ne(&text),
            ("ne", "ja") => self.glossary.terms_ne_ja(&text),
            ("ja", "vi") => self.glossary.terms_ja_vi(&text),
            _ => Vec::new(),
        };

        let mut err = TransErr::None;
        let gen = |me: &Translator,
                   with_hist: bool,
                   with_glossary: bool,
                   c: &mut Cand,
                   err: &mut TransErr|
         -> bool {
            me.generate(
                &text,
                &hist,
                src_code,
                dst_code,
                dst,
                if with_glossary { &terms } else { &[] },
                with_hist,
                c,
                err,
                valid,
            )
        };
        let check = |c: &mut Cand| {
            c.score = -1;
            c.issues.clear();
            if !c.usable() {
                return;
            }
            if let Some(v) = validate {
                let r = v(&text, src_code, &c.out, dst_code);
                c.score = if r.score < 0 { -1 } else { r.score };
                c.issues = r.issues;
            }
        };

        let mut best = Cand::default();
        if !gen(self, true, true, &mut best, &mut err) {
            // A long input with many glossary terms can pass the prompt limit: once more without them.
            if err != TransErr::InputTooLong || terms.is_empty() || !valid() {
                res.err = err;
                return res;
            }
            err = TransErr::None;
            if !gen(self, true, false, &mut best, &mut err) {
                res.err = err;
                return res;
            }
        }
        if !terms.is_empty() && !best.usable() {
            // A glossary hint can start the model on a loop or an empty answer: once more without it.
            let mut bare = Cand::default();
            if !gen(self, true, false, &mut bare, &mut err) {
                res.err = err;
                return res;
            }
            best = bare;
        }
        check(&mut best);
        if best.score > 0 && best.used_hist {
            // A translation with a hard problem (lost negation, number, question word ...) is made
            // once more without the conversation history; the better one is kept.
            let mut plain = Cand::default();
            if gen(self, false, true, &mut plain, &mut err) {
                check(&mut plain);
                if plain.usable() && plain.score >= 0 && plain.score < best.score {
                    best = plain;
                }
            } else if err != TransErr::None && valid() {
                err = TransErr::None; // keep the first translation
            } else {
                res.err = err;
                return res;
            }
        }
        if best.score > 0 {
            res.issues = best.issues.clone();
        }
        if best.out.is_empty() {
            res.err = TransErr::Empty;
            return res;
        }
        res.text = best.out.clone();
        if !best.ended {
            // Cut at the length limit: shown with a warning, kept out of history.
            res.err = TransErr::OutputTruncated;
            return res;
        }
        if valid() {
            let h = self.history.entry(pair).or_default();
            h.push(HistTurn {
                input: text,
                output: best.out,
                ts: Instant::now(),
            });
            if h.len() > MAX_HISTORY {
                h.remove(0);
            }
        }
        res.err = err;
        res
    }

    /// PLaMo 3 Translate prompt (PFML3), as in the model card:
    ///   <|plamo:tag|>dataset<|plamo:msg|>translation
    ///   <|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>SOURCE
    ///   <|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ne<|plamo:msg|>TRANSLATION
    /// with earlier pairs as history and an empty final output. Only our markup
    /// is parsed for special tokens; SOURCE/TRANSLATION are raw text.
    fn build_tokens(
        &self,
        text: &str,
        hist: &[HistTurn],
        start: usize,
        src: &str,
        dst: &str,
        terms: &[Term],
    ) -> Option<Vec<i32>> {
        let mut t = Vec::new();
        let in_tag = format!("<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>{src}<|plamo:msg|>");
        let out_tag =
            format!("<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>{dst}<|plamo:msg|>");
        let mut ok = self.tokenize(
            &mut t,
            "<|plamo:tag|>dataset<|plamo:msg|>translation",
            true,
            true,
        );
        for h in &hist[start..] {
            ok &= self.tokenize(&mut t, &in_tag, false, true);
            ok &= self.tokenize(&mut t, &h.input, false, false);
            ok &= self.tokenize(&mut t, &out_tag, false, true);
            ok &= self.tokenize(&mut t, &h.output, false, false);
        }
        if !terms.is_empty() {
            ok &= self.tokenize(&mut t, "<|plamo:tag|>glossary", false, true);
            for g in terms {
                ok &= self.tokenize(&mut t, "<|plamo:index|>", false, true);
                ok &= self.tokenize(&mut t, &g.source, false, false);
                ok &= self.tokenize(&mut t, "<|plamo:item|>", false, true);
                ok &= self.tokenize(&mut t, &g.target, false, false);
            }
        }
        ok &= self.tokenize(&mut t, &in_tag, false, true);
        ok &= self.tokenize(&mut t, text, false, false);
        ok &= self.tokenize(&mut t, &out_tag, false, true);
        ok.then_some(t)
    }

    #[allow(clippy::too_many_arguments)]
    fn generate(
        &self,
        text: &str,
        hist: &[HistTurn],
        src: &str,
        dst_code: &str,
        dst: &str,
        terms: &[Term],
        with_hist: bool,
        c: &mut Cand,
        err: &mut TransErr,
        valid: &dyn Fn() -> bool,
    ) -> bool {
        let l = &self.llama;
        unsafe {
            ffi::magi_llama_clear_memory(l.ctx);
            ffi::magi_llama_reset_sampler(l.sampler);
        }
        let mut start = if with_hist { 0 } else { hist.len() };
        let mut tokens = self.build_tokens(text, hist, start, src, dst_code, terms);
        while let Some(t) = &tokens {
            if t.len() <= MAX_PROMPT_TOKENS || start >= hist.len() {
                break;
            }
            start += 1;
            tokens = self.build_tokens(text, hist, start, src, dst_code, terms);
        }
        c.used_hist = start < hist.len();
        let Some(mut tokens) = tokens else {
            *err = TransErr::DecodeError;
            return false;
        };
        let nt = tokens.len();
        if nt == 0 || nt >= HARD_PROMPT_LIMIT {
            *err = if nt >= HARD_PROMPT_LIMIT {
                TransErr::InputTooLong
            } else {
                TransErr::DecodeError
            };
            return false;
        }
        if unsafe { ffi::magi_llama_decode(l.ctx, tokens.as_mut_ptr(), nt as i32) } != 0 {
            *err = TransErr::DecodeError;
            return false;
        }
        let mut out: Vec<u8> = Vec::new();
        c.ended = false;
        let max_gen = MAX_GEN.min(N_CTX as usize - nt);
        for _ in 0..max_gen {
            if !valid() {
                return false;
            }
            let mut tok = unsafe { ffi::magi_llama_sample(l.sampler, l.ctx) };
            if unsafe { ffi::magi_llama_is_eog(l.model, tok) } != 0 {
                c.ended = true;
                break;
            }
            let special = self.piece(tok, true);
            if contains(&special, b"<|plamo:") {
                c.ended = true;
                break;
            }
            out.extend_from_slice(&self.piece(tok, false));
            if unsafe { ffi::magi_llama_decode(l.ctx, &mut tok, 1) } != 0 {
                // No.7: discard truncated partial translation on decode error.
                *err = TransErr::DecodeError;
                return false;
            }
        }
        let s = text_util::strip_invalid_utf8(&out);
        let s = s.trim_matches(['\n', '\r', ' ', '\t']);
        c.out = text_util::sanitize_care_output(s, dst);
        true
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn prune(hist: &mut Vec<HistTurn>, now: Instant) {
    hist.retain(|h| now.duration_since(h.ts) <= HISTORY_TTL);
}

/// ISO code for PFML3; anything unexpected falls back to Japanese.
fn lang_code(c: &str) -> &'static str {
    match c {
        "ne" => "ne",
        "vi" => "vi",
        _ => "ja",
    }
}

fn phrasebook() -> HashMap<&'static str, HashMap<&'static str, &'static str>> {
    let mk = |v: &[(&'static str, &'static str)]| v.iter().copied().collect::<HashMap<_, _>>();
    let mut m = HashMap::new();
    m.insert(
        "ja->ne",
        mk(&[
            ("こんにちは", "नमस्ते।"),
            ("おはようございます", "शुभ बिहानी।"),
            ("ありがとうございます", "धन्यवाद।"),
            ("ありがとう", "धन्यवाद।"),
            ("はい", "हजुर।"),
            ("いいえ", "होइन।"),
            ("うん", "अँ।"),
            ("大丈夫ですか", "ठिक हुनुहुन्छ?"),
            ("痛いですか", "दुखेको छ?"),
            ("お水", "पानी।"),
            ("トイレ", "शौचालय।"),
        ]),
    );
    m.insert(
        "ne->ja",
        mk(&[
            ("नमस्ते", "こんにちは。"),
            ("धन्यवाद", "ありがとうございます。"),
            ("हजुर", "はい。"),
            ("होइन", "いいえ。"),
            ("ठिक छ", "大丈夫です。"),
            ("दुखेको छ", "痛いです。"),
            ("पानी", "お水。"),
        ]),
    );
    m.insert(
        "ja->vi",
        mk(&[
            ("こんにちは", "Xin chào."),
            ("おはようございます", "Chào buổi sáng."),
            ("ありがとうございます", "Cảm ơn bạn."),
            ("ありがとう", "Cảm ơn."),
            ("はい", "Vâng."),
            ("うん", "Vâng."),
            ("いいえ", "Không."),
            ("大丈夫ですか", "Bạn có ổn không?"),
            ("痛いですか", "Bạn có đau không?"),
            ("お水", "Nước."),
            ("トイレ", "Nhà vệ sinh."),
        ]),
    );
    m.insert(
        "vi->ja",
        mk(&[
            ("xin chào", "こんにちは。"),
            ("cảm ơn", "ありがとうございます。"),
            ("cảm ơn bạn", "ありがとうございます。"),
            ("vâng", "はい。"),
            ("không", "いいえ。"),
            ("nước", "お水。"),
        ]),
    );
    m
}
