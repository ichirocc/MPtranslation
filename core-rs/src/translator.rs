//! PLaMo 3 Translate (the pure-Rust model in `plamo`): phrasebook,
//! per-direction history, care glossary, generation and the validator retry.
//!
//! `Translator` is not shared between threads by itself: the runtime keeps it
//! in one `Mutex` (the LLM lock). The model's matrix products run in parallel
//! on its own thread pool.

use crate::glossary::{Glossary, Term};
use crate::text_util;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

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

/// Meaning check: (source, src_lang, output, dst_lang) -> verdict.
pub type ValidateFn<'a> = dyn Fn(&str, &str, &str, &str) -> Verdict + 'a;

pub struct TranslateOutcome {
    pub text: String,
    pub err: TransErr,
    /// Hard issue kinds the validator still sees in the kept translation.
    pub issues: String,
}

pub struct Translator {
    /// the model (RefCell: generation needs it mutably while history is borrowed)
    plamo: RefCell<crate::plamo::Plamo>,
    history: HashMap<String, Vec<HistTurn>>,
    phrasebook: HashMap<&'static str, HashMap<&'static str, &'static str>>,
    glossary: Glossary,
    /// Conversation generation the history belongs to (None before the first translation).
    hist_gen: Option<u64>,
}

impl Translator {
    /// Loads PLaMo (memory-mapped, CPU only). None when the model cannot be used.
    pub fn load(model_path: &str, threads: usize) -> Option<Translator> {
        let p = crate::plamo::Plamo::load(Path::new(model_path), N_CTX as usize, threads.max(1))
            .ok()?;
        let mut t = Translator {
            plamo: RefCell::new(p),
            history: HashMap::new(),
            phrasebook: phrasebook(),
            glossary: Glossary::default(),
            hist_gen: None,
        };
        t.glossary.load_builtin();
        Some(t)
    }

    /// Facility glossary files next to the models.
    pub fn load_user_glossary(&mut self, dir: &Path) {
        self.glossary.load_user(dir);
    }

    /// Replaces the LoRA adapter; an empty path removes it (the old one stays
    /// when the new one cannot be loaded). History is cleared on success.
    pub fn load_lora(&mut self, path: &str) -> bool {
        let r = self
            .plamo
            .get_mut()
            .set_lora((!path.is_empty()).then(|| Path::new(path)));
        if r.is_err() {
            return false;
        }
        self.history.clear();
        true
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.plamo.get_mut().clear();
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
        out.extend(self.plamo.borrow().tok.tokenize(s, add_bos, special));
        true
    }

    fn piece(&self, tok: i32, special: bool) -> Vec<u8> {
        self.plamo.borrow().tok.piece(tok, special)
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
        {
            let mut l = self.plamo.borrow_mut();
            // A cache per direction (and one for prompts without history), so each
            // keeps the prefix its next prompt most likely starts with.
            l.select(&format!(
                "{src}>{dst_code}{}",
                if with_hist { "" } else { "/plain" }
            ));
            l.reset_sampler();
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
        let Some(tokens) = tokens else {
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
        if self.plamo.borrow_mut().prefill(&tokens).is_err() {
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
            let tok = self.plamo.borrow_mut().sample();
            if self.plamo.borrow().tok.is_eog(tok) {
                c.ended = true;
                break;
            }
            let special = self.piece(tok, true);
            if contains(&special, b"<|plamo:") {
                c.ended = true;
                break;
            }
            out.extend_from_slice(&self.piece(tok, false));
            if self.plamo.borrow_mut().decode(&[tok]).is_err() {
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
