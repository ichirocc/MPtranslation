//! PLaMo 3 Translate (the pure-Rust model in `plamo`): phrasebook,
//! per-direction history, care glossary, generation and the validator retry.
//!
//! `Translator` is not shared between threads by itself: the runtime keeps it
//! in one `Mutex` (the LLM lock). The model's matrix products run in parallel
//! on its own thread pool.

use crate::glossary::{Glossary, Term};
use crate::phrases::{PhraseBook, ViPhrases};
use crate::post::ne_digits;
use crate::retry;
use crate::text_util;
use crate::word_table::WordTable;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const HISTORY_TTL: Duration = Duration::from_secs(180);
const N_CTX: i32 = 1536;
const MAX_PROMPT_TOKENS: usize = 1200;
const HARD_PROMPT_LIMIT: usize = 1280;
const MAX_GEN: usize = 512;
const MAX_HISTORY: usize = 3;
/// Examples given after the conversation: at most this many, at least this similar
/// (Dice on character bigrams): ja -> ne chrF++ up on all three test sets, 2026-11-28. One
/// instead of three takes 14 % less time and costs 1.5 points on care talk (2026-12-31).
const MAX_EXAMPLES: usize = 3;
const MIN_EXAMPLE_SIMILARITY: f64 = 0.3;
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

/// The rules of `crate::rewrite` in use, each measured on this app's model
/// (docs/android_sync.md). `translate_tsv` switches them one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Japanese set expressions written anew for the model (8時10分前 -> 7時50分)
    pub ja_input: bool,
    /// Nepali requests and misread words written anew
    pub ne_input: bool,
    /// Vietnamese weekdays, numbers, requests written anew
    pub vi_input: bool,
    /// Nepali in the usual spelling and with the final mark the speech recognition leaves out
    pub ne_written: bool,
    /// Nepali number words in digits
    pub ne_numbers: bool,
    /// hints for fixed expressions (明後日 -> पर्सि)
    pub fixed_terms: bool,
    /// hints for everyday words (絆創膏 -> प्लास्टर)
    pub hint_words: bool,
    /// glossary entries left out (chosen on the Android app's model)
    pub hint_skip: bool,
    /// hints for people's names (प्रकाशले -> プラカシュさん)
    pub names: bool,
    /// 私は written in for the Japanese speaker, and "and you?" after the answer
    pub subject: bool,
    /// the person spoken to taken off the Nepali sentence (दिदी म घर जान्छु)
    pub calls: bool,
    /// somebody's own words in quotation marks (Nepali)
    pub quotes: bool,
    /// from Japanese only the examples that stand in the utterance word for word (the Android
    /// app's jane.exampleContains; off: with the public model the translations got worse)
    pub whole_examples: bool,
    /// a lost 〜ないでください (ja -> ne) translated once more with the similar examples
    pub keep_requests: bool,
}

impl Rules {
    pub const NONE: Rules = Rules {
        ja_input: false,
        ne_input: false,
        vi_input: false,
        ne_written: false,
        ne_numbers: false,
        fixed_terms: false,
        hint_words: false,
        hint_skip: false,
        names: false,
        subject: false,
        calls: false,
        quotes: false,
        whole_examples: false,
        keep_requests: false,
    };
}

/// Whether a Japanese sentence says "not" at its end (飲ませないでください, 出ていません), where the
/// model takes it over from an example: 落ちた薬は、飲ませてください came out as "do not give" after
/// a phrase of the book that says so (6 of 28 such pairs, 2026-12-31).
fn ends_in_not(ja: &str) -> bool {
    let polite = ["ください", "下さい", "お願いします", "ほしいです", "です"];
    let end = |c: char| "。！？!?、よねか \n".contains(c);
    let mut t = ja.trim_end_matches(end);
    for p in polite {
        t = t.strip_suffix(p).unwrap_or(t).trim_end_matches(end);
    }
    let asks = ["くれません", "もらえません", "いただけません", "頂けません"];
    let not = [
        "ない",
        "ないで",
        "ないように",
        "ないようにして",
        "ません",
        "なかった",
        "ませんでした",
        "禁止",
        "だめ",
        "ダメ",
    ];
    not.iter().any(|n| t.ends_with(n)) && !asks.iter().any(|a| t.ends_with(a))
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            ja_input: true,
            ne_input: true,
            vi_input: true,
            ne_written: true,
            ne_numbers: true,
            fixed_terms: true,
            hint_words: true,
            hint_skip: true,
            names: true,
            subject: true,
            calls: true,
            quotes: true,
            whole_examples: false,
            keep_requests: true,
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
    /// the prompt had turns of the conversation: `hist[hist_start..]`
    used_hist: bool,
    hist_start: usize,
    /// the prompt had the glossary
    with_terms: bool,
    /// the prompt had example sentences from the phrase book
    with_examples: bool,
    score: i32,
    issues: String,
    /// how it was made (TranslateOutcome::steps)
    label: String,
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

#[derive(Default)]
pub struct TranslateOutcome {
    pub text: String,
    pub err: TransErr,
    /// Hard issue kinds the validator still sees in the kept translation.
    pub issues: String,
    /// The source as the model read it (Japanese numbers in digits, 37度2分 as
    /// 37.2度): what the translation's numbers are compared with.
    pub input: String,
    /// How the kept translation was made, for logs and tests (the Android app's candidate
    /// labels): `phrase` (the phrasebook, no model), `counting` (numbers counted aloud), `history` / `plain` (with or without
    /// the conversation), `+noterms`
    /// (without the glossary), `+looped` (the loop guard stopped it), `+by-sentence`,
    /// `subject` (the subject written out); `copied>` in front: the first translation gave
    /// back an earlier turn's and was thrown away.
    pub steps: String,
    pub work: crate::timing::Work,
}

pub struct Translator {
    /// the model (RefCell: generation needs it mutably while history is borrowed)
    plamo: RefCell<crate::plamo::Plamo>,
    history: HashMap<String, Vec<HistTurn>>,
    /// directions whose oldest turn went and whose new prompt start `warm` has not computed yet
    cold: HashSet<String>,
    /// more translations wait: this one goes without the earlier turns, to catch up (the phone app's rule)
    rush: bool,
    /// see `set_alone`
    alone: bool,
    /// Short Vietnamese phrases (ja <-> vi)
    phrasebook: HashMap<&'static str, HashMap<&'static str, &'static str>>,
    /// Japanese <-> Nepali sentences answered without the model, also the examples
    /// (crate::phrases): the user's phrases.tsv, then the built-in ones
    phrases: Arc<PhraseBook>,
    /// Japanese -> Vietnamese sentences (the user's phrases_ja_vi.tsv, then the built-in ones)
    vi_phrases: Arc<ViPhrases>,
    /// similar phrase-book sentences given to the model as examples
    examples: bool,
    /// whole sentences answered from the phrase books
    phrase_answers: bool,
    glossary: Glossary,
    /// the words of the table with their readings
    names: Vec<(String, String)>,
    /// the user's own word table, over everything else
    words: WordTable,
    /// Conversation generation the history belongs to (None before the first translation).
    hist_gen: Option<u64>,
    /// The question the partner just asked, as translated into Japanese: a short
    /// answer (はい, 結構です ...) to it is written out before translation. Used up
    /// by the next Japanese utterance (the Android app's lastQuestionJa).
    last_question: Option<(String, Instant)>,
    /// input rewriting and word hints (crate::rewrite)
    rules: Rules,
    /// Japanese output in the polite style (default on, as the Android app's setPolite)
    polite: bool,
    /// the tone of the Nepali or Vietnamese carried into the Japanese
    tone: bool,
    /// Gets the text of the first translation while the model writes it (`set_draft`).
    draft: RefCell<Option<DraftSink>>,
    /// True while that first translation is being written.
    drafting: std::cell::Cell<bool>,
    /// The first sentences of the text as the phrase book has them: the start of the first answer to it, not of
    /// another try (`PhraseBook::leading`).
    lead: RefCell<Option<String>>,
    /// Instead of `time_limit`, for measurements.
    fixed_limit: Option<std::time::Duration>,
    /// When the translation being made counts as slow (None: not looked at, as for `warm`, or told).
    slow_at: std::cell::Cell<Option<Instant>>,
    /// what the model did for the translation being made
    work: std::cell::Cell<crate::timing::Work>,
    /// Told once when a translation is slow (`set_slow`).
    slow: Option<SlowSink>,
}

/// Told when a translation takes longer than it should.
pub type SlowSink = Box<dyn Fn() + Send>;

/// How long one translation takes at most when all is well, with everything that is tried again;
/// it follows the most tokens the text can need. After that the reader is told, and nothing is cut
/// off: Nepali and Japanese say "not" with the last word, so half a sentence can mean the opposite.
fn time_limit(text: &str) -> std::time::Duration {
    let tokens = retry::max_tokens(text).min(384) as u64;
    std::time::Duration::from_millis(2_500 + 50 * tokens)
}

/// The most tokens a translation of `text` may take (PlamoTranslator.maxTokens). A line of a record (times, figures,
/// medicines) takes more of them per letter than speech: on the phone, 48 letters met the cap of 192 and were cut off.
fn most_tokens(text: &str, dst_code: &str) -> usize {
    if dst_code == "ja" {
        retry::max_tokens(text)
    } else {
        (48 + 5 * text.encode_utf16().count()).min(512)
    }
}

/// A translation that was cut off must not look like a finished sentence.
fn left_open(t: &str) -> String {
    let t = t.trim_end_matches(['।', '.', '。', '…', ' ']);
    if t.is_empty() {
        String::new()
    } else {
        format!("{t}…")
    }
}

/// Receives a translation in progress: the model's text so far, before the
/// finishing and the checks (the finished translation may differ).
pub type DraftSink = Box<dyn FnMut(&str) + Send>;

/// Drafts are sent at most this often while the model writes.
const DRAFT_EVERY: std::time::Duration = std::time::Duration::from_millis(120);

impl Translator {
    /// Loads PLaMo (memory-mapped, CPU only). None when the model cannot be used.
    pub fn load(model_path: &str, threads: usize) -> Option<Translator> {
        let p = crate::plamo::Plamo::load(Path::new(model_path), N_CTX as usize, threads.max(1))
            .ok()?;
        let mut t = Translator {
            plamo: RefCell::new(p),
            history: HashMap::new(),
            cold: HashSet::new(),
            rush: false,
            alone: false,
            phrasebook: phrasebook(),
            phrases: PhraseBook::builtin(),
            vi_phrases: Arc::new(ViPhrases::builtin()),
            examples: true,
            phrase_answers: true,
            glossary: Glossary::default(),
            names: Vec::new(),
            words: WordTable::default(),
            hist_gen: None,
            last_question: None,
            rules: Rules::default(),
            polite: true,
            tone: true,
            draft: RefCell::new(None),
            drafting: std::cell::Cell::new(false),
            lead: RefCell::new(None),
            fixed_limit: None,
            slow_at: std::cell::Cell::new(None),
            slow: None,
            work: Default::default(),
        };
        t.glossary.load_builtin();
        Some(t)
    }

    /// Facility glossary and phrase files next to the models.
    pub fn load_user_glossary(&mut self, dir: &Path) {
        self.load_user_words(&[dir.to_path_buf()]);
    }

    /// The same from several folders, read afresh; a later folder counts before an earlier one.
    pub fn load_user_words(&mut self, dirs: &[PathBuf]) {
        self.glossary.load_builtin();
        for d in dirs {
            self.glossary.load_user(d);
        }
        self.load_user_phrases(dirs);
    }

    /// The tone of the source carried into the Japanese (post::ja_tone; on by default).
    pub fn set_tone(&mut self, on: bool) {
        self.tone = on;
    }

    pub fn set_time_limit(&mut self, limit: std::time::Duration) {
        self.fixed_limit = Some(limit);
    }

    /// `sink` is called once when a translation from now on takes longer than it should.
    pub fn set_slow(&mut self, sink: Option<SlowSink>) {
        self.slow = sink;
    }

    fn tell_when_slow(&self) {
        if self.slow_at.get().is_some_and(|t| Instant::now() >= t) {
            self.slow_at.set(None);
            if let Some(f) = &self.slow {
                f();
            }
        }
    }

    pub fn set_word_table(&mut self, words: WordTable) {
        let rows = words.readings();
        let rows = rows.lines().filter_map(|l| l.split_once('\t'));
        self.names = rows.map(|(w, r)| (w.into(), r.into())).collect();
        self.words = words;
    }

    /// The facility's phrases.tsv (Japanese TAB Nepali [TAB ja>ne|ne>ja], the Android
    /// app's `#!jane phrases` file), asked before the built-in phrases, and its
    /// phrases_ja_vi.tsv (Japanese TAB Vietnamese). Missing files are fine; a file over
    /// 8 MiB is not read. Returns the lines taken from each.
    fn load_user_phrases(&mut self, dirs: &[PathBuf]) -> (usize, usize) {
        const MAX_BYTES: u64 = 8 * 1024 * 1024;
        let read = |dir: &Path, name: &str| {
            let path = dir.join(name);
            let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_BYTES);
            small
                .then(|| std::fs::read(&path).ok())
                .flatten()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
        };
        let (mut book, mut n) = (PhraseBook::builtin(), 0);
        for text in dirs.iter().filter_map(|d| read(d, "phrases.tsv")) {
            let (user, parsed) = PhraseBook::from_text(&text);
            n += parsed.entries.len();
            book = Arc::new(user.with_fallback(book));
        }
        self.phrases = book;
        // of two lines for the same sentence the first counts
        let texts = dirs.iter().rev();
        let texts = texts.filter_map(|d| read(d, "phrases_ja_vi.tsv"));
        let text = texts.fold(String::new(), |a, t| a + &t + "\n");
        let vi = ViPhrases::load(&text);
        let n_vi = vi.len();
        self.vi_phrases = Arc::new(vi.with_builtin());
        (n, n_vi)
    }

    /// The books and the user's words for a sentence that waits (crate::ready).
    pub fn ready(&self) -> crate::ready::Ready {
        crate::ready::Ready {
            phrases: self.phrases.clone(),
            vi_phrases: self.vi_phrases.clone(),
            words: self.words.clone(),
        }
    }

    /// The short-phrase table (Vietnamese): an input asking with only "?" gets an
    /// entry only when the entry asks too.
    fn short_phrase(&self, pair: &str, text: &str, src: &str) -> Option<String> {
        let book = self.phrasebook.get(pair)?;
        let nkey = text_util::normalize_key(text, src == "vi");
        let (key, val) = book.get_key_value(nkey.as_str())?;
        (!text_util::ends_with_question(text) || text_util::phrase_key_is_question(key, src))
            .then(|| val.to_string())
    }

    /// Similar phrase-book sentences as examples for the model (on by default).
    pub fn set_examples(&mut self, on: bool) {
        self.examples = on;
    }

    /// Whole sentences answered from the phrase books (on by default; off for tests
    /// of the model on phrase-book sentences).
    pub fn set_phrase_answers(&mut self, on: bool) {
        self.phrase_answers = on;
    }

    /// Which rewriting and hint rules are used (for measurements).
    pub fn set_rules(&mut self, rules: Rules) {
        self.rules = rules;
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
        self.cold.clear();
        self.last_question = None;
        true
    }

    /// Japanese output in the polite style (on by default).
    /// Where the first translation's text goes while the model writes it (None:
    /// nowhere). A translation answered without the model (phrase book, counting)
    /// sends none. The finished translation is the same with or without a sink.
    pub fn set_draft(&mut self, sink: Option<DraftSink>) {
        *self.draft.borrow_mut() = sink;
    }

    pub fn set_polite(&mut self, on: bool) {
        self.polite = on;
    }

    /// More translations wait: the next ones read no earlier turns until this is set back.
    pub fn set_rush(&mut self, rush: bool) {
        self.rush = rush;
    }

    /// The next texts are cells of a picture: translated without the conversation and not kept
    /// as turns of it.
    pub fn set_alone(&mut self, alone: bool) {
        self.alone = alone;
    }

    /// The tokens of the last prompt and of what the model wrote after it (for comparing
    /// engines on the prompts the app makes).
    pub fn last_tokens(&self) -> Vec<i32> {
        self.plamo.borrow().cached_tokens().to_vec()
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.cold.clear();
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
        let text = text_util::sanitize_prompt_input(raw_text);
        let (from, to) = (lang_code(src), lang_code(dst));
        // A text that is one row of the user's table is answered as written there.
        if let Some(out) = self.words.whole(from, to, &text).map(str::to_string) {
            if !self.alone {
                self.last_question = None;
            }
            if valid() {
                self.remember(&format!("{src}->{dst}"), &text, &out, to);
            }
            return TranslateOutcome {
                text: ne_digits::shown(to, &out).into_owned(),
                input: text,
                steps: "words".to_string(),
                ..Default::default()
            };
        }
        let limit = self.fixed_limit.unwrap_or_else(|| time_limit(&text));
        self.slow_at.set(Some(Instant::now() + limit));
        self.work.take();
        let mut res = self.translate_text(&text, src, dst, valid, validate);
        self.slow_at.set(None);
        res.work = self.work.take();
        // ね, よ and plain Japanese as the speaker's; the history and the short answers keep
        // the です / ます the model wrote
        if self.tone && to == "ja" {
            res.text = crate::post::ja_tone::fit(&text, from, &res.text);
        }
        // A chosen word that is not in the translation: marked, not translated again (the
        // same input gives the same answer).
        let whole = !res.text.is_empty() && res.err == TransErr::None;
        if whole && self.words.missing(from, to, &text, &res.text) > 0 {
            if !res.issues.is_empty() {
                res.issues.push(',');
            }
            res.issues.push_str("TERM_MISSING");
        }
        // after the checks and the history, which keep the digits the model wrote
        res.text = ne_digits::shown(to, &res.text).into_owned();
        res
    }

    /// Keeps a translation made without the model as a turn of the conversation.
    fn remember(&mut self, pair: &str, input: &str, out: &str, dst: &str) {
        if self.alone {
            return;
        }
        let now = Instant::now();
        if dst == "ja" {
            // a question from the phrasebook is a question too
            self.last_question = crate::prep::is_question_ja(out).then(|| (out.to_string(), now));
        }
        let hist = self.history.entry(pair.to_string()).or_default();
        prune(hist, now);
        let turn = HistTurn {
            input: input.to_string(),
            output: out.to_string(),
            ts: now,
        };
        if keep_turn(hist, turn) {
            self.cold.insert(pair.to_string());
        }
    }

    fn translate_text(
        &mut self,
        raw_text: &str,
        src: &str,
        dst: &str,
        valid: &dyn Fn() -> bool,
        validate: Option<&ValidateFn>,
    ) -> TranslateOutcome {
        let mut res = TranslateOutcome::default();
        let text = raw_text.to_string();
        let pair = format!("{src}->{dst}");
        let now = Instant::now();
        let src_code = lang_code(src);
        let dst_code = lang_code(dst);
        // The question the partner just asked is used up by this Japanese utterance, whatever
        // translates it; a new utterance of the partner replaces it.
        let question = if self.alone {
            None
        } else if src_code == "ja" {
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
                // Shinshu words and Kansai endings in standard Japanese
                let norm = crate::prep::normalize(&crate::prep::standard(&text));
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
        // Nepali in the usual spelling, with its question mark or danda (the speech
        // recognition writes neither), and number words in digits (सत्तरी -> 70, सवा दुई
        // बजे -> 2:15 बजे): the phrase book, the glossary, the model and the checks read this
        // text; the phrase book is looked up as said first (an entry may be written with
        // the number words).
        let mut as_said: Vec<String> = Vec::new();
        let mut text = text;
        if src_code == "ne" {
            for (on, rule) in ne_as_read(&self.rules) {
                let next = if on { rule(&text) } else { text.clone() };
                if next != text {
                    as_said.push(std::mem::replace(&mut text, next));
                }
            }
        }
        // An answer written out from the question goes to the model: the phrasebook's bare
        // はい -> हजुर would lose what it answers.
        let written_out = answered.as_ref().is_some_and(|a| *a != text);

        // A whole sentence in a phrase book is answered from there (crate::phrases: the
        // keys ignore the final punctuation, not whether it asks).
        let hit = if written_out || !self.phrase_answers {
            None
        } else {
            match (src_code, dst_code) {
                ("ja", "ne") => (self.phrases.lookup_ja_ne(&text)).or_else(|| self.named(&text)),
                ("ne", "ja") => as_said
                    .iter()
                    .find_map(|t| self.phrases.lookup_ne_ja(t))
                    .or_else(|| self.phrases.lookup_ne_ja(&text)),
                _ => self.short_phrase(&pair, &text, src).or_else(|| {
                    ((src_code, dst_code) == ("ja", "vi"))
                        .then(|| self.vi_phrases.lookup_ja_vi(&text))
                        .flatten()
                }),
            }
        };
        // The person a Nepali sentence is said to (दिदी म घर जान्छु) is taken off and given back in
        // front of the translation; only a call, or a phrase of the book after it, is answered at once.
        let spoken_to = Some(crate::rewrite::ne_call(&text)).filter(|(call, rest)| {
            self.rules.calls
                && (src_code, dst_code) == ("ne", "ja")
                && !(call.is_empty() && *rest == text)
        });
        let hit = hit.or_else(|| {
            let (call, rest) = spoken_to
                .as_ref()
                .filter(|(c, _)| self.phrase_answers && !c.is_empty())?;
            if rest.is_empty() {
                return Some(call.replace('、', "。"));
            }
            Some(format!("{call}{}", self.phrases.lookup_ne_ja(rest)?))
        });
        // Counting aloud (十五十六十七) in digits, not by the model, which lost and added numbers.
        let counted = match (hit.is_none() && !written_out, src_code, dst_code) {
            (true, "ja", "ne") => crate::rewrite::counting::to_ne(&text),
            (true, "ja", "vi") => crate::rewrite::counting::to_vi(&text),
            _ => None,
        };
        let step = if counted.is_some() {
            "counting"
        } else {
            "phrase"
        };
        if let Some(val) = hit.or(counted) {
            let out = match (src_code, dst_code) {
                ("ja", "ne") => crate::post::finish_ne(&val, &text),
                (_, "ja") => crate::post::finish_ja(&val),
                _ => text_util::sanitize_care_output(&val, dst),
            };
            // nothing left after the finishing: the model translates it
            if !out.is_empty() {
                if valid() {
                    self.remember(&pair, &text, &out, dst_code);
                }
                res.text = out;
                res.input = text;
                res.steps = step.to_string();
                return res;
            }
        }
        if !valid() {
            return res;
        }
        // The first sentences are in the book, the ones after them are not: the model reads all of it and writes
        // only the rest.
        let lead = ((src_code, dst_code) == ("ja", "ne") && self.phrase_answers && !written_out)
            .then(|| self.phrases.leading(&text))
            .flatten();

        let hist = {
            let h = self.history.entry(pair.clone()).or_default();
            prune(h, now);
            if self.rush || self.alone {
                Vec::new()
            } else {
                if self.cold.remove(&pair) {
                    only_last(h);
                }
                h.clone()
            }
        };
        // What was said (the history keeps it, and the final check reads it).
        let said = text.clone();
        // Japanese: the answer written out, older and dialect forms in today's Japanese
        // (お出でだ, ぶちゃる, ガン見 ...), subjectless set phrases with their subject
        // (手が離せない, お待たせしました). Nepali: a call at the start (दिदी, / ए बाबु,)
        // taken off (the model wrote दाइ as お父さん) and given back as すみません、 / ねえ、;
        // के हेर्ने? asked as "what should I look at" (के हेर्नुपर्छ?).
        let mut call = None;
        // 元気です。あなたは？: "and you?" is written after the translation of the rest
        let mut back = false;
        let text = match src_code {
            "ja" => {
                let t = crate::prep::ja_model_input(answered.as_deref().unwrap_or(&text), None);
                let t = match (self.rules.ja_input, dst_code) {
                    (false, _) => t,
                    (true, "vi") => crate::rewrite::subject::who(&crate::rewrite::bans::vi(
                        &crate::rewrite::ja_input_vi(&t),
                    )),
                    // 8時10分前 -> 7時50分, 〜てもらっていい？ -> 〜てもらえますか？
                    (true, _) => crate::rewrite::subject::who(&crate::rewrite::bans::ne(
                        &crate::rewrite::ja_input_ne(&t),
                    )),
                };
                let t = closed(t);
                if self.rules.subject && dst_code == "ne" {
                    use crate::rewrite::subject;
                    let rest = subject::without_back(&t);
                    back = rest.len() < t.len();
                    // 担々麺を食べました after 何を食べましたか？ came out as "you ate"
                    subject::add(&rest, question.as_deref(), &self.turns_ja_ne(now))
                } else {
                    t
                }
            }
            "vi" if self.rules.vi_input => vi_as_read(&text),
            "ne" => {
                let q = match spoken_to {
                    Some((c, rest)) => {
                        call = Some(c);
                        rest
                    }
                    None => text,
                };
                let q = crate::prep::deliberative(&q);
                // खोलिदिनु पर्‍यो "please open" was read as something past
                let q = if self.rules.ne_input {
                    crate::rewrite::ne_input(&q)
                } else {
                    q
                };
                if self.rules.quotes {
                    crate::rewrite::ne_quotes(&q)
                } else {
                    q
                }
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
        let text = if src_code == "ja" {
            crate::check::numbers::large(raw_text, &text)
        } else {
            text
        };
        let terms = self.hints(src_code, dst_code, &text);

        // The steps of the Android app's PlamoTranslator (crate::retry) after the first
        // translation are for ja <-> ne: a sentence dropped, the wrong person, a past lost.
        let ja_ne = matches!((src_code, dst_code), ("ja", "ne") | ("ne", "ja"));
        // Phrase-book sentences like the input, given to the model as earlier turns after
        // the conversation (the closest last, next to the input): a sentence the book
        // does not hold word for word is translated with the wording of a close one.
        // Only ja -> ne: for ne -> ja the examples brought in medical words the
        // Nepali does not say (Windows measurement, 2026-12).
        let examples = |whole: bool| -> Vec<HistTurn> {
            if (src_code, dst_code) != ("ja", "ne") || !self.examples {
                return Vec::new();
            }
            let mut v: Vec<HistTurn> = self
                .phrases
                .examples()
                .similar(
                    &text,
                    src_code,
                    4 * MAX_EXAMPLES,
                    MIN_EXAMPLE_SIMILARITY,
                    whole,
                )
                .into_iter()
                .filter(|(ja, _)| ends_in_not(ja) == ends_in_not(&text))
                .take(MAX_EXAMPLES)
                .map(|(input, output)| HistTurn {
                    input,
                    output,
                    ts: now,
                })
                .collect();
            v.reverse();
            v
        };
        let ex = examples(self.rules.whole_examples);
        let mut err = TransErr::None;
        // One candidate: the model's finished translation of `input`, with or without the
        // conversation and the glossary; a prompt over the limit is made once more without
        // the glossary.
        let cand = |me: &Translator,
                    input: &str,
                    with_hist: bool,
                    with_terms: bool,
                    with_ex: bool,
                    c: &mut Cand,
                    err: &mut TransErr|
         -> bool {
            let t: &[Term] = if with_terms { &terms } else { &[] };
            let e: &[HistTurn] = if with_ex { &ex } else { &[] };
            let mut ok = me.generate(
                input, &hist, e, src_code, dst_code, dst, t, with_hist, c, err, valid,
            );
            if !ok && *err == TransErr::InputTooLong && !t.is_empty() && valid() {
                *err = TransErr::None;
                ok = me.generate(
                    input,
                    &hist,
                    e,
                    src_code,
                    dst_code,
                    dst,
                    &[],
                    with_hist,
                    c,
                    err,
                    valid,
                );
            }
            if ok {
                let base = if c.used_hist { "history" } else { "plain" };
                let examples = if c.with_examples { "+examples" } else { "" };
                let bare = if !terms.is_empty() && !c.with_terms {
                    "+noterms"
                } else {
                    ""
                };
                c.label = format!("{base}{examples}{bare}{}", c.label);
            }
            ok
        };
        // Every candidate is checked against what the model was asked to translate.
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
        // The model sometimes stops after the first sentence (ありがとうございました。…
        // できました。 -> only the thanks): then each sentence on its own, with the same
        // history and glossary, kept unless it is worse. A sentence left empty gives it up
        // (joining the rest would drop it unseen).
        let by_sentence = |me: &Translator, c: Cand| -> Cand {
            let ja = src_code == "ja";
            if !ja_ne || !retry::dropped_sentence(&text, &c.out, ja) {
                return c;
            }
            let t: &[Term] = if c.with_terms { &terms } else { &[] };
            let mut joined = String::new();
            let mut ended = true;
            for sentence in retry::sentences(&text, ja) {
                let mut part = Cand::default();
                let mut e = TransErr::None;
                if !me.generate_raw(
                    sentence,
                    &hist,
                    if c.with_examples { &ex } else { &[] },
                    src_code,
                    dst_code,
                    t,
                    c.used_hist,
                    &mut part,
                    &mut e,
                    valid,
                ) || part.out.is_empty()
                {
                    return c;
                }
                ended &= part.ended;
                if ja && !joined.is_empty() {
                    joined.push(' ');
                }
                joined.push_str(&part.out);
            }
            let mut split = Cand {
                out: me.finish(&text, &joined, src_code, dst_code, dst),
                ended,
                label: format!("{}+by-sentence", c.label),
                ..c.clone()
            };
            check(&mut split);
            if better(&c, &split) {
                c
            } else {
                split
            }
        };
        // A glossary hint can start the model on a loop (पहिलो पहिलो पहिलो ...): once more
        // without the glossary, kept when it is better.
        let loops_bare = |me: &Translator, c: Cand| -> Cand {
            if !c.with_terms || !c.issues.split(',').any(|k| k == "REPETITION") {
                return c;
            }
            let mut bare = Cand::default();
            let mut e = TransErr::None;
            if !cand(me, &text, c.used_hist, false, false, &mut bare, &mut e) {
                return c;
            }
            check(&mut bare);
            if better(&bare, &c) {
                bare
            } else {
                c
            }
        };

        res.input = text.clone();
        let mut best = Cand::default();
        // the first translation is shown while it is written (set_draft)
        self.drafting.set(true);
        self.lead.replace(lead.filter(|_| !text.contains('\n')));
        let first_ok = cand(self, &text, true, true, true, &mut best, &mut err);
        self.drafting.set(false);
        self.lead.take();
        if !first_ok {
            res.err = err;
            return res;
        }
        if !terms.is_empty() && !best.usable() {
            // A glossary hint can start the model on an endless or an empty answer: once
            // more without it.
            let mut bare = Cand::default();
            if !cand(self, &text, true, false, true, &mut bare, &mut err) {
                res.err = err;
                return res;
            }
            best = bare;
        }
        check(&mut best);
        // A translation with the conversation that gives back an earlier turn's translation
        // for a different input (a garbled short input returned もう眠くなります。 word for
        // word; なぜ。 -> किन? and then other sentences as किन? too) is thrown away and made
        // without the conversation.
        let turns: Vec<(&str, &str)> = hist[best.hist_start.min(hist.len())..]
            .iter()
            .map(|h| (h.input.as_str(), h.output.as_str()))
            .collect();
        let copied = best.used_hist
            && (retry::copied_turn(&text, &best.out, &turns).is_some()
                || retry::repeats_last_short(&text, &best.out, &turns));
        let mut first = None;
        if !copied {
            best = by_sentence(self, best);
            if !best.used_hist {
                // no conversation in the prompt: this was the translation without it
                best = loops_bare(self, best);
            } else if !(best.usable() && best.score <= 0) {
                // A translation with a hard problem (lost negation, number, question word
                // ...) or none at all is made once more without the conversation history;
                // the better one is kept.
                first = Some(best.clone());
            }
        }
        if copied || first.is_some() {
            let mut plain = Cand::default();
            if cand(self, &text, false, true, true, &mut plain, &mut err) {
                check(&mut plain);
                plain = by_sentence(self, plain);
                plain = loops_bare(self, plain);
                best = match first {
                    Some(f) if !better(&plain, &f) => f,
                    _ => plain,
                };
            } else {
                match first {
                    // keep the first translation
                    Some(f) if err != TransErr::None && valid() => {
                        err = TransErr::None;
                        best = f;
                    }
                    _ => {
                        res.err = err;
                        return res;
                    }
                }
            }
        }
        if (src_code, dst_code) == ("ja", "ne")
            && best.with_examples
            && (!(best.usable() && best.score <= 0) || crate::neg_request::lost(&text, &best.out))
        {
            // The examples can carry the model away from the input: a translation made
            // with them that has a hard problem, or that no longer asks not to do what
            // 〜ないでください asks not to (crate::neg_request), is made once more
            // without them. The request kept decides; otherwise the better one is kept,
            // the one with the examples when they are as good.
            let mut c = Cand::default();
            let mut e = TransErr::None;
            if cand(
                self,
                &text,
                best.used_hist,
                best.with_terms,
                false,
                &mut c,
                &mut e,
            ) {
                check(&mut c);
                let c = by_sentence(self, c);
                let lost_ex = crate::neg_request::lost(&text, &best.out);
                let lost_no = crate::neg_request::lost(&text, &c.out);
                let take = if lost_ex != lost_no {
                    !lost_no && c.usable()
                } else {
                    better(&c, &best)
                };
                if take {
                    best = Cand {
                        label: format!("{}+examples-dropped", c.label),
                        ..c
                    };
                }
            }
        }
        // The request not to do something is gone, also after what `repair` puts right below.
        let gone = |ne: &str| {
            let kept = crate::neg_request::repair(&text, ne);
            crate::neg_request::lost(&text, kept.as_deref().unwrap_or(ne))
        };
        if (src_code, dst_code) == ("ja", "ne") && self.rules.keep_requests && gone(&best.out) {
            // With only the examples the utterance holds (whole_examples), or none, the public
            // model turned some requests round: 急に起き上がらないでください came out as "please
            // get up suddenly" (5 of 30; none with the similar examples). Once more with those,
            // then from the words as they were said; taken only when it asks not to.
            let wide = examples(false);
            let tries = [(&text, wide.as_slice(), true), (&said, &[][..], false)];
            for (input, e, with_terms) in tries {
                let t: &[Term] = if with_terms { &terms } else { &[] };
                let mut c = Cand::default();
                let mut why = TransErr::None;
                let ok = self.generate(
                    input, &hist, e, src_code, dst_code, dst, t, false, &mut c, &mut why, valid,
                );
                if ok && c.usable() && !gone(&c.out) {
                    c.label = format!("request-kept{}", c.label);
                    check(&mut c);
                    best = c;
                    break;
                }
            }
        }
        if (src_code, dst_code) == ("ja", "ne") {
            // The Japanese ending fixes who acts (お薬を飲んでいただけますか: the listener)
            // but the Nepali says someone else (के म औषधि सेवन गर्न सक्छु? "may I take the
            // medicine?"): once more with the subject written out (あなたが / 私が), which
            // Japanese leaves unsaid but Nepali needs; kept only when it then agrees.
            let who = retry::ja_person(&text);
            if retry::contradicts(who, &best.out) {
                let explicit = retry::with_subject(&text, who);
                let mut c = Cand::default();
                let mut e = TransErr::None;
                if explicit != text
                    && cand(self, &explicit, false, true, false, &mut c, &mut e)
                    && !c.out.is_empty()
                    && !retry::contradicts(who, &c.out)
                {
                    c.label = "subject".to_string();
                    check(&mut c);
                    if !better(&best, &c) {
                        best = c;
                    }
                }
            }
        } else if (src_code, dst_code) == ("ne", "ja")
            && retry::first_person_past_without_subject(&text)
            && retry::tense_lost(&text, &best.out)
        {
            // A report in the first person past with the subject left out (ब्रेक लगाउन
            // बिर्सें "I forgot the brake") read as a request or in the present
            // (忘れないでください, 忘れます): once more with मैले in front, which gets the
            // tense right; the 私は it then adds is dropped, as Japanese leaves it out. Kept
            // only when the tense is then right.
            let mut c = Cand::default();
            let mut e = TransErr::None;
            if cand(
                self,
                &format!("मैले {text}"),
                false,
                true,
                false,
                &mut c,
                &mut e,
            ) {
                let out = crate::post::finish_ja(&retry::strip_leading_watashi(&c.out));
                if !out.is_empty() && !retry::tense_lost(&text, &out) {
                    c.out = text_util::sanitize_care_output(&out, dst);
                    c.label = "subject".to_string();
                    check(&mut c);
                    if !better(&best, &c) {
                        best = c;
                    }
                }
            }
        }
        // A list that lost an item (crate::list_items): once more, taken only with every item.
        let list = src_code == "ja" && best.usable() && best.ended;
        if list && crate::list_items::dropped(&text, &best.out, dst_code) && valid() {
            let mut c = Cand::default();
            let mut e = TransErr::None;
            let written = if dst_code == "ne" && best.used_hist {
                cand(self, &text, false, true, true, &mut c, &mut e)
            } else {
                // drawn at a low temperature: the likeliest answer is the one that lost it.
                // The hints stay: without them 杖 came out as a wholly other, indecent word
                let langs = (src_code, dst_code, dst);
                let how = Some((0.4, 1));
                let again = self.write_alone(&text, langs, &terms, how, valid);
                c.out = again.unwrap_or_default();
                c.ended = true;
                !c.out.is_empty()
            };
            if written && c.ended && !crate::list_items::dropped(&text, &c.out, dst_code) {
                c.label = "list".to_string();
                check(&mut c);
                if !better(&best, &c) {
                    best = c;
                }
            }
        }
        // Japanese <-> Vietnamese has no other check: a unit that changed, or a ban or a "not yet"
        // that was lost (crate::check::safety, as the Android app), is drawn once more and taken
        // only when it is right; else the reader is told (`unsafe_kind`).
        let wrong = |out: &str| match (src_code, dst_code) {
            ("ja", "vi") | ("vi", "ja") => {
                crate::check::safety::wrong(src_code == "ja", &said, out)
            }
            _ => None,
        };
        if best.usable() && best.ended && wrong(&best.out).is_some() && valid() {
            let langs = (src_code, dst_code, dst);
            let again = self.write_alone(&text, langs, &terms, Some((0.4, 1)), valid);
            let again = again.unwrap_or_default();
            let whole = retry::sentences(&again, dst_code == "ja").len()
                >= retry::sentences(&best.out, dst_code == "ja").len();
            let lost =
                src_code == "ja" && crate::check::safety::number_lost(&text, &again).is_some();
            if !again.is_empty() && whole && !lost && wrong(&again).is_none() {
                best.out = again;
                best.label = "safety".to_string();
            }
        }
        if (src_code, dst_code) == ("ja", "ne") {
            // ५० लाख for 50万: the zeros as said (crate::check::zeros)
            if let Some(out) = crate::check::zeros::repair(&text, &best.out, false) {
                best.out = out;
                best.label.push_str("+num-repair");
                check(&mut best);
            }
            // the negation put at the end as the particle न (crate::neg_request::repair)
            if let Some(out) = crate::neg_request::repair(&text, &best.out) {
                best.out = out;
                best.label.push_str("+neg-repair");
                check(&mut best);
            }
        }
        // A short answer (いいです after "shall I help you?") that still came out the other way,
        // a decline as a yes: the phrase book's sentence.
        let meant = answered.as_deref().and_then(crate::prep::meant);
        if let Some(m) = meant.filter(|m| crate::check::answer::flipped(*m, &best.out, dst_code)) {
            best.out = self.plain_answer(m, dst_code);
            best.ended = true;
            best.label.push_str("+answer-kept");
            check(&mut best);
        }
        if let Some(call) = call
            .filter(|c| !c.is_empty() && !best.out.is_empty() && !best.out.starts_with(c.as_str()))
        {
            best.out = format!("{call}{}", best.out);
            if let (Some(v), true) = (validate, best.score >= 0) {
                let r = v(&said, src_code, &best.out, dst_code);
                best.score = r.score.max(-1);
                best.issues = r.issues;
            }
        }
        if back && best.ended && !best.out.is_empty() {
            best.out = crate::rewrite::subject::with_back(&best.out);
        }
        // A person the sentence does not name, put in by the model, goes: the "tôi" of a symptom
        // (ja -> vi), the 彼 / 彼女 for bà or ông who is spoken to (vi -> ja).
        match (src_code, dst_code) {
            ("ja", "vi") => best.out = crate::post::vi_unsaid::drop(&said, &best.out),
            ("vi", "ja") => best.out = crate::post::ja_unsaid::drop(&said, &best.out),
            ("ne", "ja") => best.out = crate::post::ja_about::say(&said, &best.out),
            _ => {}
        }
        res.steps = format!("{}{}", if copied { "copied>" } else { "" }, best.label);
        if best.score > 0 {
            res.issues = best.issues.clone();
        }
        if let Some(kind) = wrong(&best.out).map(|w| unsafe_kind(&w)) {
            res.issues = kind.to_string();
        }
        if best.out.is_empty() {
            res.err = TransErr::Empty;
            return res;
        }
        res.text = best.out.clone();
        if dst_code == "ja" && valid() && !self.alone {
            self.last_question =
                crate::prep::is_question_ja(&best.out).then(|| (best.out.clone(), Instant::now()));
        }
        if !best.ended {
            // Cut at the length limit: shown with a warning, kept out of history.
            res.text = left_open(&res.text);
            res.err = TransErr::OutputTruncated;
            return res;
        }
        if valid() && !self.alone {
            // what was said, as the Android app keeps it (the model may have read it
            // written out or rephrased)
            let h = self.history.entry(pair.clone()).or_default();
            let turn = HistTurn {
                input: said,
                output: best.out,
                ts: Instant::now(),
            };
            if keep_turn(h, turn) {
                self.cold.insert(pair);
            }
        }
        res.err = err;
        res
    }

    /// "Not needed" or "no problem" in the words of the phrase book, unless those were changed
    /// into something else.
    fn plain_answer(&self, meant: crate::prep::Meant, dst: &str) -> String {
        use crate::prep::Meant::{Consent, Decline};
        let ja = match meant {
            Decline => "必要ありません",
            Consent => "問題ありません",
        };
        let book = match dst {
            "ne" => self.phrases.lookup_ja_ne(ja),
            _ => self.vi_phrases.lookup_ja_vi(ja),
        };
        let own = match (dst, meant) {
            ("ne", Decline) => "आवश्यक छैन।",
            ("ne", Consent) => "कुनै समस्या छैन।",
            (_, Decline) => "Không cần thiết",
            (_, Consent) => "Không có vấn đề gì",
        };
        book.filter(|s| !s.trim().is_empty() && !crate::check::answer::flipped(meant, s, dst))
            .unwrap_or_else(|| own.to_string())
    }

    /// The conversation in both directions, oldest first, as (Japanese, Nepali).
    fn turns_ja_ne(&self, now: Instant) -> Vec<(&str, &str)> {
        let turns = |pair: &str| self.history.get(pair).into_iter().flatten();
        let mut all: Vec<(Instant, &str, &str)> = turns("ja->ne")
            .map(|h| (h.ts, h.input.as_str(), h.output.as_str()))
            .chain(turns("ne->ja").map(|h| (h.ts, h.output.as_str(), h.input.as_str())))
            .filter(|t| now.saturating_duration_since(t.0) <= HISTORY_TTL)
            .collect();
        all.sort_by_key(|t| t.0);
        all.into_iter().map(|(_, ja, ne)| (ja, ne)).collect()
    }

    /// A line of the phrase book said with somebody's name (田中さん、手を洗ってください).
    fn named(&self, text: &str) -> Option<String> {
        if !self.rules.names || !crate::named::may(text) {
            return None;
        }
        use crate::rewrite::{names, surnames};
        let own = names_read(&self.names, text, Vec::new());
        let known = names::add("ja", "ne", text, surnames::add(text, own));
        let hints = self.hints("ja", "ne", text).into_iter();
        let hints: Vec<(Term, bool)> = hints.map(|t| (t, false)).collect();
        let look = |t: &str| self.phrases.lookup_ja_ne(t);
        crate::named::ne(text, look, &known, &hints)
    }

    /// The words given to the model with `text`: the glossary, fixed expressions, names,
    /// everyday words and the user's own table.
    fn hints(&self, src: &str, dst: &str, text: &str) -> Vec<Term> {
        // Glossary hints (ja <-> ne, ja -> vi), right before the current input.
        let terms: Vec<Term> = match (src, dst) {
            ("ja", "ne") => self.glossary.terms_ja_ne(text),
            ("ne", "ja") => self.glossary.terms_ne_ja(text),
            ("ja", "vi") => self.glossary.terms_ja_vi(text),
            _ => Vec::new(),
        };
        // Fixed expressions and everyday words the model does not know (crate::rewrite::hints)
        use crate::rewrite::hints;
        let mut t = terms;
        // Not into Vietnamese: without its hint the public model turned とろみをつける (to thicken)
        // into "pha loãng" (to thin).
        if self.rules.hint_skip && dst != "vi" {
            t = hints::skip(src, dst, text, t);
        }
        if self.rules.fixed_terms {
            t = hints::all_fixed(src, dst, text, t);
        }
        if self.rules.names {
            t = crate::rewrite::names::add(src, dst, text, t);
        }
        if self.rules.hint_words {
            t = hints::everyday(src, dst, text, t);
        }
        if (src, dst) == ("ja", "ne") {
            t = names_read(&self.names, text, t);
        }
        self.words.first(src, dst, text, t)
    }

    /// Whether other wordings can be looked for (`alternatives`).
    pub fn has_alternatives(src: &str, dst: &str, text: &str) -> bool {
        crate::alternatives::offered(lang_code(src), lang_code(dst), text)
    }

    /// Other wordings of the translation `shown` of `text`, each given to `found` as soon as
    /// it is there (crate::alternatives). The conversation is neither read nor changed.
    /// Ok(how many); Err: `valid` turned false, or the model failed.
    pub fn alternatives(
        &mut self,
        text: &str,
        src: &str,
        dst: &str,
        shown: &str,
        valid: &dyn Fn() -> bool,
        found: &mut dyn FnMut(crate::alternatives::Choice),
    ) -> Result<usize, crate::alternatives::Cut> {
        let text = text_util::sanitize_prompt_input(text);
        let (from, to) = (lang_code(src), lang_code(dst));
        if !crate::alternatives::offered(from, to, &text) {
            return Ok(0);
        }
        // the person a Nepali sentence is said to is taken off, as in the translation
        let (call, text) = match (from, to) {
            ("ne", "ja") if self.rules.calls => crate::rewrite::ne_call(&text),
            _ => (String::new(), text),
        };
        let read = self.read_alone(from, to, &text);
        let mut m = Wordings {
            terms: self.hints(from, to, &read),
            lost: self.words.missing(from, to, &text, shown),
            t: self,
            text: &text,
            read: &read,
            call: &call,
            src: from,
            dst: to,
            dst_name: dst,
            valid,
        };
        let mut found = |mut c: crate::alternatives::Choice| {
            c.text = ne_digits::shown(to, &c.text).into_owned();
            found(c)
        };
        let r = crate::alternatives::find(&mut m, from, to, &read, shown, &mut found);
        self.plamo.borrow_mut().set_draw(None);
        r
    }

    /// `text` translated again with `chosen` for its word `word` (jane.Alternatives.withWord),
    /// and whether it seems to say the same; None when the word or a number is not in it.
    /// The conversation is neither read nor changed.
    pub fn with_word(
        &mut self,
        text: &str,
        src: &str,
        dst: &str,
        (word, chosen): (&str, &str),
        valid: &dyn Fn() -> bool,
    ) -> Result<Option<(crate::alternatives::Choice, bool)>, crate::alternatives::Cut> {
        use crate::alternatives as a;
        let text = text_util::sanitize_prompt_input(text);
        let (word, chosen) = (
            text_util::sanitize_prompt_input(word),
            text_util::sanitize_prompt_input(chosen),
        );
        let (word, chosen) = (word.trim(), chosen.trim());
        let (from, to) = (lang_code(src), lang_code(dst));
        if !a::offered(from, to, &text) || a::word_problem(&text, to, word, chosen).is_some() {
            return Ok(None);
        }
        let (call, text) = match (from, to) {
            ("ne", "ja") if self.rules.calls => crate::rewrite::ne_call(&text),
            _ => (String::new(), text),
        };
        let read = self.read_alone(from, to, &text);
        let mut terms = vec![Term {
            source: word.to_string(),
            target: chosen.to_string(),
        }];
        let other = |t: &Term| !t.source.contains(word) && !word.contains(&t.source);
        terms.extend(self.hints(from, to, &read).into_iter().filter(other));
        let mut m = Wordings {
            terms,
            lost: usize::MAX,
            t: self,
            text: &text,
            read: &read,
            call: &call,
            src: from,
            dst: to,
            dst_name: dst,
            valid,
        };
        let t = m.write(None)?;
        if t.is_empty() || !a::has_word(&read, &t, from, to, chosen) {
            return Ok(None);
        }
        let back = if to == "ja" {
            String::new()
        } else {
            a::Model::back(&mut m, &t)?
        };
        let mut c = a::Choice { text: t, back };
        let kept = a::sense_kept(from, &text, &read, &c);
        c.text = ne_digits::shown(to, &c.text).into_owned();
        Ok(Some((c, kept)))
    }

    /// A translation put back into the language it was made from, for the user to compare
    /// (jane.Alternatives.backTranslation). The model is given only the translation: with the
    /// conversation it would copy the source from there. None: not all of it came out.
    pub fn back_translation(
        &mut self,
        shown: &str,
        src: &str,
        dst: &str,
        valid: &dyn Fn() -> bool,
    ) -> Result<Option<String>, crate::alternatives::Cut> {
        let (from, to) = (lang_code(src), lang_code(dst));
        let mut lines = Vec::new();
        for line in text_util::sanitize_prompt_input(shown).trim().lines() {
            let mut out = Vec::new();
            for piece in back_pieces(line, from == "ja") {
                // a number or a price stays as it is
                if !piece.chars().any(char::is_alphabetic) {
                    out.push(piece.to_string());
                    continue;
                }
                let read = self.read_alone(from, to, piece);
                let terms = crate::rewrite::hints::fixed(from, to, &read, Vec::new());
                let t = self.write_alone(&read, (from, to, dst), &terms, None, valid)?;
                if t.trim().is_empty() {
                    return Ok(None);
                }
                out.push(ne_digits::shown(to, &t).into_owned());
            }
            lines.push(out.join(if to == "ja" { "" } else { " " }));
        }
        let all = lines.join("\n");
        Ok((!all.trim().is_empty()).then_some(all))
    }

    /// What the model reads for a sentence by itself: the rewriting of `translate` that needs
    /// no conversation.
    fn read_alone(&self, src: &str, dst: &str, text: &str) -> String {
        use crate::rewrite as r;
        match src {
            "ja" => {
                let t = crate::prep::normalize(&crate::prep::standard(text));
                let t = crate::prep::ja_model_input(&t, None);
                let t = match (self.rules.ja_input, dst) {
                    (false, _) => t,
                    (true, "vi") => r::subject::who(&r::bans::vi(&r::ja_input_vi(&t))),
                    (true, _) => r::subject::who(&r::bans::ne(&r::ja_input_ne(&t))),
                };
                let t = closed(t);
                let t = match dst {
                    "ne" => crate::glossary::name_tablets(&t).unwrap_or(t),
                    _ => t,
                };
                crate::check::numbers::large(text, &t)
            }
            "vi" if self.rules.vi_input => vi_as_read(text),
            "ne" => {
                let mut t = crate::prep::ne_model_input(text);
                let more: [Step; 3] = [
                    (true, |s: &str| crate::prep::deliberative(s)),
                    (self.rules.ne_input, r::ne_input),
                    (self.rules.quotes, r::ne_quotes),
                ];
                for (on, rule) in ne_as_read(&self.rules).into_iter().chain(more) {
                    if on {
                        t = rule(&t);
                    }
                }
                t
            }
            _ => text.to_string(),
        }
    }

    /// One text of the model for a prompt without the conversation; "" when it did not end.
    fn write_alone(
        &self,
        read: &str,
        (src, dst, dst_name): (&str, &str, &str),
        terms: &[Term],
        draw: Option<(f32, u64)>,
        valid: &dyn Fn() -> bool,
    ) -> Result<String, crate::alternatives::Cut> {
        let (mut c, mut err) = (Cand::default(), TransErr::None);
        self.plamo.borrow_mut().set_draw(draw);
        let ok = self.generate_raw(
            read,
            &[],
            &[],
            src,
            dst,
            terms,
            false,
            &mut c,
            &mut err,
            valid,
        );
        self.plamo.borrow_mut().set_draw(None);
        if !ok || !valid() {
            return Err(crate::alternatives::Cut);
        }
        if !c.usable() || c.out.contains('\n') {
            return Ok(String::new());
        }
        Ok(self.finish(read, &c.out, src, dst, dst_name))
    }

    /// PLaMo 3 Translate prompt (PFML3), as in the model card:
    ///   <|plamo:tag|>dataset<|plamo:msg|>translation
    ///   <|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>SOURCE
    ///   <|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ne<|plamo:msg|>TRANSLATION
    /// with earlier pairs as history and an empty final output. Only our markup
    /// is parsed for special tokens; SOURCE/TRANSLATION are raw text.
    #[allow(clippy::too_many_arguments)]
    fn build_tokens(
        &self,
        text: &str,
        hist: &[HistTurn],
        start: usize,
        ex: &[HistTurn],
        src: &str,
        dst: &str,
        terms: &[Term],
    ) -> Option<Vec<i32>> {
        let mut t = Vec::new();
        let in_tag = format!("<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>{src}<|plamo:msg|>");
        // Japanese is asked for in the polite style, as the Android app does (the bare model
        // answered in plain style); only the output being written: the history stays as it is,
        // so its cached prefix is the same.
        let form = if dst == "ja" && self.polite {
            "<|plamo:key|>form<|plamo:val|>polite"
        } else {
            ""
        };
        let out_tag =
            format!("<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>{dst}{form}<|plamo:msg|>");
        let mut ok = self.push_history(&mut t, hist, start, src, dst);
        // the examples after the conversation, the closest last: they are picked for each
        // input, so placed first they would change the prompt right after its header and
        // the conversation's cached prefix would be lost on every turn
        ok &= self.push_turns(&mut t, ex, src, dst);
        if !terms.is_empty() {
            ok &= self.tokenize(&mut t, "<|plamo:tag|>glossary", false, true);
            for g in terms {
                ok &= self.tokenize(&mut t, "<|plamo:index|>", false, true);
                ok &= self.tokenize(&mut t, &g.source, false, false);
                ok &= self.tokenize(&mut t, "<|plamo:item|>", false, true);
                // without its bracketed note, which the model copied into the translation
                ok &= self.tokenize(
                    &mut t,
                    &crate::glossary::without_note(&g.target),
                    false,
                    false,
                );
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
        let ok = self.tokenize(
            t,
            "<|plamo:tag|>dataset<|plamo:msg|>translation",
            true,
            true,
        );
        ok & self.push_turns(t, &hist[start..], src, dst)
    }

    /// Earlier turns or examples, each its source and translation, as the prompt
    /// has them.
    fn push_turns(&self, t: &mut Vec<i32>, turns: &[HistTurn], src: &str, dst: &str) -> bool {
        let in_tag = format!("<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>{src}<|plamo:msg|>");
        let out_tag =
            format!("<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>{dst}<|plamo:msg|>");
        let mut ok = true;
        for h in turns {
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
            if r.is_ok() {
                self.cold.remove(&pair);
            }
        }
        Warmed {
            finished: true,
            next,
        }
    }

    /// The model's translation of `text`, finished for the target (crate::post).
    #[allow(clippy::too_many_arguments)]
    fn generate(
        &self,
        text: &str,
        hist: &[HistTurn],
        ex: &[HistTurn],
        src: &str,
        dst_code: &str,
        dst: &str,
        terms: &[Term],
        with_hist: bool,
        c: &mut Cand,
        err: &mut TransErr,
        valid: &dyn Fn() -> bool,
    ) -> bool {
        if !self.generate_raw(
            text, hist, ex, src, dst_code, terms, with_hist, c, err, valid,
        ) {
            return false;
        }
        c.out = self.finish(text, &c.out, src, dst_code, dst);
        true
    }

    /// The model's text for `text` (trimmed, not finished). With `with_hist` the
    /// prompt has as many of the latest turns as fit; the examples `ex` follow them
    /// (left out when even without the turns the prompt would be too long).
    #[allow(clippy::too_many_arguments)]
    fn generate_raw(
        &self,
        text: &str,
        hist: &[HistTurn],
        ex: &[HistTurn],
        src: &str,
        dst_code: &str,
        terms: &[Term],
        with_hist: bool,
        c: &mut Cand,
        err: &mut TransErr,
        valid: &dyn Fn() -> bool,
    ) -> bool {
        // a count far from its medicine, or with no name of the thing (`finish` knows)
        let counted = ((src, dst_code) == ("ne", "ja") && self.rules.ne_numbers)
            .then(|| crate::rewrite::ne_counts(text));
        let text = counted.as_deref().unwrap_or(text);
        {
            let mut l = self.plamo.borrow_mut();
            l.select(&slot_key(src, dst_code, with_hist));
            l.set_vocab(Some(dst_code));
        }
        let mut start = if with_hist { 0 } else { hist.len() };
        let mut ex = ex;
        let mut tokens = self.build_tokens(text, hist, start, ex, src, dst_code, terms);
        while let Some(t) = &tokens {
            if t.len() <= MAX_PROMPT_TOKENS {
                break;
            }
            // the oldest turn first, the examples once no turn is left
            if start < hist.len() {
                start += 1;
            } else if !ex.is_empty() {
                ex = &[];
            } else {
                break;
            }
            tokens = self.build_tokens(text, hist, start, ex, src, dst_code, terms);
        }
        c.used_hist = start < hist.len();
        c.hist_start = start;
        c.with_terms = !terms.is_empty();
        c.with_examples = !ex.is_empty();
        let Some(tokens) = tokens else {
            *err = TransErr::DecodeError;
            return false;
        };
        let mut tokens = tokens;
        let begun = self.lead.take().map(|l| l + " ").unwrap_or_default();
        if !begun.is_empty() && !self.tokenize(&mut tokens, &begun, false, false) {
            *err = TransErr::DecodeError;
            return false;
        }
        let nt = tokens.len();
        if nt == 0 || nt >= HARD_PROMPT_LIMIT {
            *err = if nt >= HARD_PROMPT_LIMIT {
                TransErr::InputTooLong
            } else {
                TransErr::DecodeError
            };
            return false;
        }
        let mut work = self.work.get();
        let t0 = Instant::now();
        let filled = self.plamo.borrow_mut().prefill(&tokens);
        work.prefill_ms += t0.elapsed().as_secs_f64() * 1000.0;
        work.tokens_in += nt;
        work.tries += 1;
        self.work.set(work);
        if filled.is_err() {
            *err = TransErr::DecodeError;
            return false;
        }
        let led = !begun.is_empty();
        let mut out: Vec<u8> = begun.into_bytes();
        c.ended = false;
        // The Android app's loop guard (PlamoEngine.loopCut): the same 1-4 words three times
        // in a row (one more than the Japanese says them) stop the generation and the copies
        // the source has are kept, instead of a loop running to the token limit and being
        // thrown away (14 s for 207 tokens of 「किसिमको किसिमको ...」 on a phone).
        let repeats = if src == "ja" {
            crate::check::traps::ja_repeats(text)
        } else {
            0
        };
        let mut looped: Option<String> = None;
        // the text so far for set_draft's sink, now and then
        let mut draft = self.draft.borrow_mut();
        let mut draft = draft.as_mut().filter(|_| self.drafting.get());
        let mut drafted_at: Option<Instant> = None;
        let mut drafted = String::new();
        // generous for Nepali written from short Japanese, and a bound on a loop the guard
        // does not see (one without spaces)
        let max_gen = MAX_GEN
            .min(N_CTX as usize - nt)
            .min(most_tokens(text, dst_code));
        let end = self
            .plamo
            .borrow_mut()
            .generate(max_gen, valid, &mut |tk, tok| {
                work.tokens_out += 1;
                work.first.get_or_insert_with(Instant::now);
                // the end of generation, or the start of a new tagged block
                if tk.is_eog(tok) || contains(&tk.piece(tok, true), b"<|plamo:") {
                    return false;
                }
                out.extend_from_slice(&tk.piece(tok, false));
                self.tell_when_slow();
                let so_far = text_util::strip_invalid_utf8(&out);
                if let Some(at) = retry::loop_cut(&so_far, repeats) {
                    looped = Some(so_far[..at].to_string());
                    return false;
                }
                if let Some(sink) = draft.as_mut() {
                    let shown = so_far.trim_matches(['\n', '\r', ' ', '\t']);
                    if !shown.is_empty()
                        && shown != drafted
                        && drafted_at.is_none_or(|t| t.elapsed() >= DRAFT_EVERY)
                    {
                        sink(&ne_digits::shown(dst_code, shown));
                        drafted = shown.to_string();
                        drafted_at = Some(Instant::now());
                    }
                }
                true
            });
        self.work.set(work);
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
        // the loop guard's mark; the caller puts how the prompt was made in front
        c.label = format!(
            "{}{}",
            if led { "+lead" } else { "" },
            if looped.is_some() { "+looped" } else { "" }
        );
        let s = match looped {
            Some(kept) => kept,
            None => text_util::strip_invalid_utf8(&out),
        };
        c.out = s.trim_matches(['\n', '\r', ' ', '\t']).to_string();
        true
    }

    /// The Android app's finishing of the model's text for `text` (crate::post).
    /// Nepali: spacing, the danda, Hindi words, है for a Japanese ね, honorifics as जी,
    /// the care-training wording. Japanese: no spaces, list marks or looped clauses; a
    /// 彼 guessed for उहाँ dropped.
    fn finish(&self, text: &str, raw: &str, src: &str, dst_code: &str, dst: &str) -> String {
        let out = match (src, dst_code) {
            ("ja", "ne") => crate::post::finish_ne_output(text, raw),
            ("ne", "ja") if self.rules.ne_numbers => {
                crate::rewrite::ja_unnamed(text, &crate::post::finish_ja_from_ne(raw, text))
            }
            ("ne", "ja") => crate::post::finish_ja_from_ne(raw, text),
            (_, "ja") => crate::post::finish_ja(raw),
            _ => raw.to_string(),
        };
        let out = if dst_code == "ja" {
            crate::check::units::without_added_day(text, &out)
        } else {
            out
        };
        text_util::sanitize_care_output(&out, dst)
    }
}

/// A line of this many characters goes back in one piece, a longer one sentence by sentence.
const BACK_LINE: usize = 200;

fn back_pieces(line: &str, ja: bool) -> Vec<&str> {
    let line = line.trim();
    if line.chars().count() <= BACK_LINE {
        return if line.is_empty() { vec![] } else { vec![line] };
    }
    retry::sentences(line, ja)
}

/// The model for `Translator::alternatives`: one sentence and what it was translated as.
struct Wordings<'a> {
    t: &'a Translator,
    /// as it was said, and as the model reads it
    text: &'a str,
    read: &'a str,
    /// the person it is said to, in Japanese, in front of the translation
    call: &'a str,
    src: &'a str,
    dst: &'a str,
    dst_name: &'a str,
    terms: Vec<Term>,
    /// chosen words of the user that the shown translation lacks
    lost: usize,
    valid: &'a dyn Fn() -> bool,
}

impl Wordings<'_> {
    /// A finished translation, drawn as `how` says, or the most likely one.
    fn write(&self, how: Option<(f32, u64)>) -> Result<String, crate::alternatives::Cut> {
        let langs = (self.src, self.dst, self.dst_name);
        let t = self
            .t
            .write_alone(self.read, langs, &self.terms, how, self.valid)?;
        if t.is_empty() || self.t.words.missing(self.src, self.dst, self.text, &t) > self.lost {
            return Ok(String::new());
        }
        let t = format!("{}{t}", self.call);
        Ok(if self.t.tone && self.dst == "ja" {
            crate::post::ja_tone::fit(self.text, self.src, &t)
        } else {
            t
        })
    }
}

impl crate::alternatives::Model for Wordings<'_> {
    fn draw(&mut self, seed: u64) -> Result<String, crate::alternatives::Cut> {
        self.write(Some((crate::alternatives::TEMPERATURE, seed)))
    }

    fn back(&mut self, text: &str) -> Result<String, crate::alternatives::Cut> {
        let read = self.t.read_alone(self.dst, "ja", text);
        let terms = crate::rewrite::hints::fixed(self.dst, "ja", &read, Vec::new());
        let langs = (self.dst, "ja", "ja");
        self.t.write_alone(&read, langs, &terms, None, self.valid)
    }

    fn held(&mut self, text: &str) -> Result<f32, crate::alternatives::Cut> {
        let cut = crate::alternatives::Cut;
        let t = text.strip_prefix(self.call).unwrap_or(text);
        let t = self.t.read_alone(self.dst, self.src, t);
        let prompt = self
            .t
            .build_tokens(&t, &[], 0, &[], self.dst, self.src, &[]);
        let mut said = Vec::new();
        self.t.tokenize(&mut said, self.read, false, false);
        let mut l = self.t.plamo.borrow_mut();
        l.select(&slot_key(self.dst, self.src, false));
        l.set_vocab(None);
        let stop = || !(self.valid)();
        match l.score(&prompt.ok_or(cut)?, &said, &stop) {
            Ok(Some(s)) => Ok(s),
            _ => Err(crate::alternatives::Cut),
        }
    }
}

/// A finished Japanese sentence with 。 at its end, for the model (JaNumberPhrases.closed): typed
/// and read off a picture it often has none, and トイレに行ってもいいです came out as "may I go
/// to the toilet". Not a piece that goes on (来ますから、), a word or a cell of a table.
fn closed(mut ja: String) -> String {
    const ENDS: [&str; 11] = [
        "ください",
        "下さい",
        "ます",
        "ません",
        "ました",
        "です",
        "でした",
        "ないで",
        "いけない",
        "だめ",
        "ダメ",
    ];
    let bare = ["よね", "よ", "ね"].iter().find_map(|e| ja.strip_suffix(e));
    let bare = bare.unwrap_or(&ja);
    if ENDS.iter().any(|e| bare.ends_with(e)) {
        ja.push('。');
    }
    ja
}

/// What `crate::check::safety::wrong` found, by the name the screen knows.
fn unsafe_kind(wrong: &str) -> &'static str {
    match wrong {
        "not" => "NEGATION_LOST",
        "script" => "UNTRANSLATED_SOURCE_SCRIPT",
        _ => "NUMBER_LOST",
    }
}

/// Whether candidate `a` is better than `b` (the Android app's JaNeTranslator.better
/// for PLaMo, whose candidates have no model score): one with a translation wins over
/// one without; then no hard issue over some, a less severe set, fewer issues; a tie
/// keeps `b`.
fn better(a: &Cand, b: &Cand) -> bool {
    match (a.usable(), b.usable()) {
        (true, false) => true,
        (false, _) => false,
        (true, true) => a.score >= 0 && b.score >= 0 && a.score < b.score,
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

/// Keeps a turn, the latest MAX_HISTORY of them. true: the oldest one went, so the next
/// prompt has another start and nothing computed for it.
fn keep_turn(hist: &mut Vec<HistTurn>, turn: HistTurn) -> bool {
    hist.push(turn);
    let over = hist.len() > MAX_HISTORY;
    if over {
        hist.remove(0);
    }
    over
}

/// Sentence after sentence (a pasted text, quick talk) leaves no time for `warm`: with the
/// oldest turn going every time, every sentence computed the whole history again (1 to 2 s
/// on a laptop). Only the last turn stays then, and the next sentences add theirs to it.
fn only_last(hist: &mut Vec<HistTurn>) {
    hist.drain(..hist.len().saturating_sub(1));
}

/// ISO code for PFML3; anything unexpected falls back to Japanese.
fn lang_code(c: &str) -> &'static str {
    match c {
        "ne" => "ne",
        "vi" => "vi",
        _ => "ja",
    }
}

/// Short Vietnamese phrases; Japanese <-> Nepali ones are in crate::phrases
/// (own.tsv and builtin.tsv).
fn phrasebook() -> HashMap<&'static str, HashMap<&'static str, &'static str>> {
    let mk = |v: &[(&'static str, &'static str)]| v.iter().copied().collect::<HashMap<_, _>>();
    let mut m = HashMap::new();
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

/// A word of the user's table said before an honorific is a name: with its reading in Nepali
/// letters as a hint, where no other hint has it (the Android app's withUserNames: a given name
/// of one kanji was read as the word it also is, and was gone from the Nepali).
fn names_read(names: &[(String, String)], text: &str, mut terms: Vec<Term>) -> Vec<Term> {
    const HONORIFICS: [&str; 8] = ["さん", "様", "さま", "くん", "君", "ちゃん", "氏", "先生"];
    let called = |name: &str| {
        let mut after = text
            .match_indices(name)
            .map(|(i, _)| &text[i + name.len()..]);
        after.any(|t| HONORIFICS.iter().any(|h| t.starts_with(h)))
    };
    for (name, reading) in names {
        if !called(name) || terms.iter().any(|t| t.source.contains(name.as_str())) {
            continue;
        }
        let katakana = |c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            c => c,
        };
        let kana: String = reading.chars().map(katakana).collect();
        let ne = crate::rewrite::kana_devanagari::transliterate(&kana);
        if let Some(target) = ne.filter(|t| !t.is_empty()) {
            let source = name.clone();
            terms.push(Term { source, target });
        }
    }
    terms
}

/// What a Vietnamese text goes through before the model reads it: the amounts and readings said in
/// words in digits, the rest of the rules, and for speech the capital letter and the mark at its end.
fn vi_as_read(text: &str) -> String {
    crate::rewrite::vi_read(text)
}

/// A rule for the text and whether it is on.
type Step = (bool, fn(&str) -> String);

/// What a Nepali text goes through before anything looks at it: the usual spelling, then the
/// numbers in digits, also those said in English (टु मिनेट) or digit by digit.
fn ne_as_read(rules: &Rules) -> [Step; 3] {
    use crate::rewrite::{ne_pieces, ne_said_numbers, ne_written};
    [
        (rules.ne_written, ne_written),
        (rules.ne_numbers, ne_said_numbers),
        (rules.ne_numbers, ne_pieces),
    ]
}

#[cfg(test)]
mod tests {
    use super::{names_read, Term};

    #[test]
    fn an_example_that_says_the_opposite_is_left_out() {
        use super::ends_in_not;
        for t in [
            "落ちた薬は、飲ませないでください。",
            "便が3日出ていません。",
            "左側に置かないでね",
            "ここは禁止です。",
        ] {
            assert!(ends_in_not(t), "{t}");
        }
        for t in [
            "落ちた薬は、飲ませてください。",
            "無理に続けないで、一度止めてください。",
            "窓を開けてくれませんか？",
        ] {
            assert!(!ends_in_not(t), "{t}");
        }
    }

    #[test]
    fn nepali_numbers_said_in_english_are_digits_for_the_model() {
        let rules = super::Rules {
            ne_written: true,
            ne_numbers: true,
            ..Default::default()
        };
        for (said, digits) in [
            ("टु मिनेट थिच्नुहोस्।", "2 मिनेट"),
            ("शून्य दशमलव एक दुई पाँच मिलिग्राम दिनुहोस्।", "0.125 मिलिग्राम"),
            ("प्रेसर वान थर्टी बाइ एटी छ।", "130/80"),
            ("दुई तीन मिनेट काँप्नुभयो।", "2-3 मिनेट"),
        ] {
            let read = super::ne_as_read(&rules)
                .iter()
                .fold(
                    said.to_string(),
                    |t, (on, rule)| if *on { rule(&t) } else { t },
                );
            assert!(read.contains(digits), "{read}");
        }
    }

    #[test]
    fn amounts_said_in_vietnamese_words_are_digits_for_the_model() {
        for (said, digits) in [
            ("Cho uống không phẩy một hai năm miligam.", "0,125"),
            ("Huyết áp một trăm ba mươi tám mươi.", "130/80"),
            ("Tiêm hai mươi lăm đơn vị insulin.", "25 đơn vị"),
        ] {
            let read = super::vi_as_read(said);
            assert!(read.contains(digits), "{read}");
        }
    }

    /// 九十錠 was once read as "9 to 10 tablets": every whole number stays itself.
    #[test]
    fn a_whole_number_in_kanji_is_one_number() {
        let kanji = |n: usize| {
            let one = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
            let of = |d: usize, unit: &str| match d {
                0 => String::new(),
                1 => unit.to_string(),
                _ => format!("{}{unit}", one[d]),
            };
            format!(
                "{}{}{}",
                of(n / 100, "百"),
                of(n / 10 % 10, "十"),
                one[n % 10]
            )
        };
        let units = "錠 分間 回 日間 人 時間 週間 単位 ミリグラム ミリリットル パーセント 度";
        let mut wrong = Vec::new();
        for n in 1..=999 {
            for unit in units.split(' ') {
                let said = format!("{}{unit}です。", kanji(n));
                let ne = crate::prep::normalize(&said);
                let vi = crate::prep::normalize(&crate::rewrite::ja_input_vi(&said));
                for read in [ne, vi] {
                    let digits = read.trim_end_matches("です。").trim_end_matches(unit);
                    // a small number may stay in kanji
                    if digits != n.to_string() && digits != kanji(n) {
                        wrong.push(format!("{said} {read}"));
                    }
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(40)]
        );
    }

    /// hai mươi lăm viên is 25, however the sentence is cut
    #[test]
    fn a_whole_number_in_vietnamese_is_one_number() {
        let one = "không một hai ba bốn năm sáu bảy tám chín";
        let one: Vec<&str> = one.split(' ').collect();
        let below_100 = |n: usize| match (n / 10, n % 10) {
            (0, d) => one[d].to_string(),
            (1, 0) => "mười".into(),
            (1, 5) => "mười lăm".into(),
            (1, d) => format!("mười {}", one[d]),
            (t, 0) => format!("{} mươi", one[t]),
            (t, 1) => format!("{} mươi mốt", one[t]),
            (t, 5) => format!("{} mươi lăm", one[t]),
            (t, d) => format!("{} mươi {}", one[t], one[d]),
        };
        let words = |n: usize| match (n / 100, n % 100) {
            (0, r) => below_100(r),
            (h, 0) => format!("{} trăm", one[h]),
            (h, r) if r < 10 => format!("{} trăm lẻ {}", one[h], one[r]),
            (h, r) => format!("{} trăm {}", one[h], below_100(r)),
        };
        let mut wrong = Vec::new();
        for n in 1..=999 {
            for unit in ["viên", "phút", "đơn vị", "miligam", "ngày", "người"] {
                let said = format!("Có {} {unit}.", words(n));
                let read = super::vi_as_read(&said);
                let digits: String = read.chars().filter(char::is_ascii_digit).collect();
                let plain = read.contains(&format!(" {n} ")) && digits == n.to_string();
                if !plain && read != said {
                    wrong.push(format!("{said} {read}"));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(40)]
        );
    }

    #[test]
    fn a_name_of_the_table_is_given_with_its_reading() {
        let names = [("光".to_string(), "ひかる".to_string())];
        let hints = |text: &str, terms: Vec<Term>| -> Vec<String> {
            let all = names_read(&names, text, terms).into_iter();
            all.map(|t| format!("{} {}", t.source, t.target)).collect()
        };
        assert_eq!(hints("光さんが来ました。", vec![]), ["光 हिकारु"]);
        assert!(hints("光が入ります。", vec![]).is_empty());
        let other = Term {
            source: "光さん".into(),
            target: "x".into(),
        };
        assert_eq!(hints("光さんが来ました。", vec![other]), ["光さん x"]);
    }

    #[test]
    fn a_lost_not_of_vietnamese_is_told() {
        use super::unsafe_kind;
        use crate::check::safety::wrong;
        let kind = |ja, text, out| wrong(ja, text, out).map(|w| unsafe_kind(&w));
        let ban = "一人で立たせないでください。";
        assert_eq!(kind(true, ban, "Hãy để cụ tự đứng."), Some("NEGATION_LOST"));
        assert_eq!(kind(true, ban, "Đừng để cụ tự đứng."), None);
        let dose = kind(true, "5mg飲みます。", "Uống 5 g.");
        assert_eq!(dose, Some("NUMBER_LOST"));
    }

    #[test]
    fn a_finished_sentence_is_closed() {
        for (ja, want) in [
            ("トイレに行ってもいいです", "トイレに行ってもいいです。"),
            ("飲ませないで", "飲ませないで。"),
            ("行きませんでしたよね", "行きませんでしたよね。"),
            ("先生が来ますから、", "先生が来ますから、"),
            ("飲みますか", "飲みますか"),
            ("血圧 138/84", "血圧 138/84"),
            ("食堂です。", "食堂です。"),
        ] {
            assert_eq!(super::closed(ja.into()), want);
        }
    }

    #[test]
    fn a_text_of_many_sentences_seldom_computes_its_history_again() {
        use super::{keep_turn, only_last, HistTurn, MAX_HISTORY};
        let turn = |i: usize| HistTurn {
            input: i.to_string(),
            output: String::new(),
            ts: std::time::Instant::now(),
        };
        let (mut h, mut cold, mut again) = (Vec::new(), false, 0);
        for i in 0..30 {
            if std::mem::take(&mut cold) {
                only_last(&mut h);
                again += 1;
                assert_eq!(h.len(), 1);
                assert_eq!(h[0].input, (i - 1).to_string());
            }
            cold = keep_turn(&mut h, turn(i));
            assert!(h.len() <= MAX_HISTORY);
        }
        assert_eq!(again, 9); // of 30; each time one turn, not three
        only_last(&mut Vec::new());
    }

    #[test]
    fn the_time_limit_follows_the_length() {
        let s = |n: usize| super::time_limit(&"あ".repeat(n)).as_secs();
        assert_eq!((s(1), s(10), s(40), s(500)), (5, 6, 10, 21));
    }

    #[test]
    fn a_cut_translation_is_left_open() {
        use super::left_open;
        assert_eq!(left_open("कम्मर झुक।"), "कम्मर झुक…");
        assert_eq!(left_open("Tôi không thể gập đầu"), "Tôi không thể gập đầu…");
        assert_eq!(left_open("薬を。"), "薬を…");
        assert_eq!(left_open("।"), "");
    }

    #[test]
    fn only_a_long_line_goes_back_in_pieces() {
        assert_eq!(super::back_pieces("飲みました。寝ました。", true).len(), 1);
        assert!(super::back_pieces("  ", true).is_empty());
        let long = "夕食の後に薬を飲みました。".repeat(20);
        assert_eq!(super::back_pieces(&long, true).len(), 20);
    }

    #[test]
    fn a_line_of_a_record_may_take_more_tokens() {
        let cell = "あ".repeat(48);
        assert_eq!(super::most_tokens(&cell, "ne"), 288);
        assert_eq!(super::most_tokens(&cell, "vi"), 288);
        assert_eq!(super::most_tokens(&cell, "ja"), 192);
        assert_eq!(super::most_tokens(&"あ".repeat(300), "ne"), 512);
    }
}
