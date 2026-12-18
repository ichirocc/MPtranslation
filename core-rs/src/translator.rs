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
/// Tokens per pass when a history is computed ahead of time (`warm`): about
/// as fast per token as one long pass; a pass given up halfway (warming
/// gives way between layers) loses at most this many.
const WARM_CHUNK: usize = 32;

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

/// What `Translator::warm` did.
pub struct Warmed {
    /// false: `stop` asked it to give way before every history was cached
    pub finished: bool,
    /// when the oldest turn of a direction expires (its next prompt changes then)
    pub next: Option<Instant>,
}

pub struct TranslateOutcome {
    pub text: String,
    pub err: TransErr,
    /// Hard issue kinds the validator still sees in the kept translation.
    pub issues: String,
    /// The source as the model read it (Japanese numbers in digits, 37度2分 as
    /// 37.2度): what the translation's numbers are compared with.
    pub input: String,
}

pub struct Translator {
    /// the model (RefCell: generation needs it mutably while history is borrowed)
    plamo: RefCell<crate::plamo::Plamo>,
    history: HashMap<String, Vec<HistTurn>>,
    phrasebook: HashMap<&'static str, HashMap<&'static str, &'static str>>,
    glossary: Glossary,
    /// Conversation generation the history belongs to (None before the first translation).
    hist_gen: Option<u64>,
    /// The question the partner just asked, as translated into Japanese: a short
    /// answer (はい, 結構です ...) to it is written out before translation. Used up
    /// by the next Japanese utterance (the Android app's lastQuestionJa).
    last_question: Option<(String, Instant)>,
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
            last_question: None,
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
        self.last_question = None;
        true
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.last_question = None;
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
            input: String::new(),
        };
        let text = text_util::sanitize_prompt_input(raw_text);
        let pair = format!("{src}->{dst}");
        let now = Instant::now();
        let src_code = lang_code(src);
        let dst_code = lang_code(dst);
        // The question the partner just asked is used up by this Japanese utterance, whatever
        // translates it; a new utterance of the partner replaces it.
        let question = if src_code == "ja" {
            self.last_question
                .take()
                .filter(|(_, ts)| now.duration_since(*ts) <= HISTORY_TTL)
                .map(|(q, _)| q)
        } else {
            self.last_question = None;
            None
        };
        // What the model reads (the Android app's input preparation, crate::prep). Japanese:
        // fillers, widths and long marks cleaned, kanji numerals before a counter in digits
        // (三時半 -> 3時30分, 4万5千 -> 45000, 37度2分 -> 37.2度); nothing left = nothing to
        // translate. Nepali: Hindi words of the speech recognition in Nepali.
        let (text, answered) = match src_code {
            "ja" => {
                let norm = crate::prep::normalize(&text);
                if norm.is_empty() {
                    return res;
                }
                // はい after 痛くないですか？ means "not painful": written out from the question
                let answered = question.as_deref().map(|q| crate::prep::clarify(q, &norm));
                (norm, answered)
            }
            "ne" => (crate::prep::ne_model_input(&text), None),
            _ => (text, None),
        };
        // An answer written out from the question goes to the model: the phrasebook's bare
        // はい -> हजुर would lose what it answers.
        let written_out = answered.as_ref().is_some_and(|a| *a != text);

        if let Some(book) = self.phrasebook.get(pair.as_str()).filter(|_| !written_out) {
            let nkey = text_util::normalize_key(&text, src == "vi");
            let asks = text_util::ends_with_question(&text);
            if let Some((key, val)) = book.get_key_value(nkey.as_str()) {
                // "ठिक छ?" (is it OK?) must not get the answer "大丈夫です。".
                if !asks || text_util::phrase_key_is_question(key, src) {
                    let out = match (src_code, dst_code) {
                        ("ja", "ne") => crate::post::finish_ne(val, &text),
                        (_, "ja") => crate::post::finish_ja(val),
                        _ => text_util::sanitize_care_output(val, dst),
                    };
                    if valid() {
                        if dst_code == "ja" {
                            // a question from the phrasebook is a question too
                            self.last_question =
                                crate::prep::is_question_ja(&out).then(|| (out.clone(), now));
                        }
                        let hist = self.history.entry(pair).or_default();
                        prune(hist, now);
                        hist.push(HistTurn {
                            input: text.clone(),
                            output: out.clone(),
                            ts: now,
                        });
                        if hist.len() > MAX_HISTORY {
                            hist.remove(0);
                        }
                    }
                    res.text = out;
                    res.input = text;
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
        // What was said (the history keeps it, and the final check reads it).
        let said = text.clone();
        // Japanese: the answer written out, older and dialect forms in today's Japanese
        // (お出でだ, ぶちゃる, ガン見 ...), subjectless set phrases with their subject
        // (手が離せない, お待たせしました). Nepali: a call at the start (दिदी, / ए बाबु,)
        // taken off (the model wrote दाइ as お父さん) and given back as すみません、 / ねえ、;
        // के हेर्ने? asked as "what should I look at" (के हेर्नुपर्छ?).
        let mut call = None;
        let text = match src_code {
            "ja" => crate::prep::ja_model_input(answered.as_deref().unwrap_or(&text), None),
            "ne" => {
                let q = match crate::prep::ne_call(&text) {
                    Some((rest, c)) => {
                        call = Some(c);
                        rest.to_string()
                    }
                    None => text,
                };
                crate::prep::deliberative(&q)
            }
            _ => text,
        };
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

        res.input = text.clone();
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
        if let Some(call) = call.filter(|c| !best.out.is_empty() && !best.out.starts_with(c)) {
            best.out = format!("{call}{}", best.out);
            if let (Some(v), true) = (validate, best.score >= 0) {
                let r = v(&said, src_code, &best.out, dst_code);
                best.score = r.score.max(-1);
                best.issues = r.issues;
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
        if dst_code == "ja" && valid() {
            self.last_question =
                crate::prep::is_question_ja(&best.out).then(|| (best.out.clone(), Instant::now()));
        }
        if !best.ended {
            // Cut at the length limit: shown with a warning, kept out of history.
            res.err = TransErr::OutputTruncated;
            return res;
        }
        if valid() {
            let h = self.history.entry(pair).or_default();
            h.push(HistTurn {
                input: if src_code == "ne" { said } else { text },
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
        let mut ok = self.push_history(&mut t, hist, start, src, dst);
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

    /// The start of every prompt with history: the dataset tag and the turns
    /// `hist[start..]` (what `warm` computes ahead of time).
    fn push_history(
        &self,
        t: &mut Vec<i32>,
        hist: &[HistTurn],
        start: usize,
        src: &str,
        dst: &str,
    ) -> bool {
        let in_tag = format!("<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>{src}<|plamo:msg|>");
        let out_tag =
            format!("<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>{dst}<|plamo:msg|>");
        let mut ok = self.tokenize(
            t,
            "<|plamo:tag|>dataset<|plamo:msg|>translation",
            true,
            true,
        );
        for h in &hist[start..] {
            ok &= self.tokenize(t, &in_tag, false, true);
            ok &= self.tokenize(t, &h.input, false, false);
            ok &= self.tokenize(t, &out_tag, false, true);
            ok &= self.tokenize(t, &h.output, false, false);
        }
        ok
    }

    /// Idle work: computes each direction's history (the start of its next
    /// prompt) into that direction's cache, the most recently used direction
    /// first, so that its next translation only computes the new input. Once
    /// three turns are kept, every translation pushes the oldest out and its
    /// next prompt differs right after the dataset tag: without this the whole
    /// history would be computed again while the reader waits. `stop` is asked
    /// between passes. The results are those of computing the prompt at once.
    pub fn warm(&mut self, hist_gen: u64, stop: &dyn Fn() -> bool) -> Warmed {
        self.sync_history(hist_gen);
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        let mut pairs: Vec<(Instant, String)> = Vec::new();
        for (pair, h) in self.history.iter_mut() {
            prune(h, now);
            if let (Some(first), Some(last)) = (h.first(), h.last()) {
                // a turn is kept while its age is at most HISTORY_TTL
                let at = first.ts + HISTORY_TTL + Duration::from_millis(1);
                next = Some(next.map_or(at, |n| n.min(at)));
                pairs.push((last.ts, pair.clone()));
            }
        }
        pairs.sort_by_key(|p| std::cmp::Reverse(p.0));
        for (_, pair) in pairs {
            let Some((src, dst)) = pair.split_once("->") else {
                continue;
            };
            let (src, dst) = (lang_code(src), lang_code(dst));
            let mut t = Vec::new();
            let hist = &self.history[&pair];
            // past MAX_PROMPT_TOKENS the next prompt drops turns: not knowable yet
            if !self.push_history(&mut t, hist, 0, src, dst) || t.len() > MAX_PROMPT_TOKENS {
                continue;
            }
            let r = self
                .plamo
                .borrow_mut()
                .warm(&slot_key(src, dst, true), &t, WARM_CHUNK, stop);
            if let Ok(false) = r {
                return Warmed {
                    finished: false,
                    next,
                };
            }
        }
        Warmed {
            finished: true,
            next,
        }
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
            l.select(&slot_key(src, dst_code, with_hist));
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
        let end = self
            .plamo
            .borrow_mut()
            .generate(max_gen, valid, &mut |tk, tok| {
                // the end of generation, or the start of a new tagged block
                if tk.is_eog(tok) || contains(&tk.piece(tok, true), b"<|plamo:") {
                    return false;
                }
                out.extend_from_slice(&tk.piece(tok, false));
                true
            });
        match end {
            Ok(crate::plamo::GenEnd::Ended) => c.ended = true,
            Ok(crate::plamo::GenEnd::Limit) => {}
            Ok(crate::plamo::GenEnd::Cancelled) => return false,
            Err(_) => {
                // No.7: discard truncated partial translation on decode error.
                *err = TransErr::DecodeError;
                return false;
            }
        }
        let s = text_util::strip_invalid_utf8(&out);
        let s = s.trim_matches(['\n', '\r', ' ', '\t']);
        // The Android app's finishing (crate::post). Nepali: spacing, the danda, Hindi words,
        // है for a Japanese ね, honorifics as जी, the care-training wording. Japanese: no
        // spaces, list marks or looped clauses; a 彼 guessed for उहाँ dropped.
        c.out = match (src, dst_code) {
            ("ja", "ne") => crate::post::finish_ne_output(text, s),
            ("ne", "ja") => crate::post::finish_ja_from_ne(s, text),
            (_, "ja") => crate::post::finish_ja(s),
            _ => s.to_string(),
        };
        c.out = text_util::sanitize_care_output(&c.out, dst);
        true
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// A cache per direction (and one for every prompt without history, which
/// shares only the dataset tag with any other), so each keeps the prefix its
/// next prompt starts with.
fn slot_key(src: &str, dst: &str, with_hist: bool) -> String {
    if with_hist {
        format!("{src}>{dst}")
    } else {
        "/plain".to_string()
    }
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
