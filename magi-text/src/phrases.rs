//! Whole sentences answered from a phrase book, and translated examples for the
//! model: the Android app's PhraseBook, ExampleBank, ViPhrases and the phrase
//! lines of its UserDictionary (jane), with the same keys and lookups.
//!
//! A book can have a fallback, asked only for sentences the book does not know
//! at all: the user's own phrases (phrases.tsv in the user folder) come first,
//! then MPtranslation's own lines, then the built-in ones. Lines marked `ja>ne`
//! are not read back for ne -> ja, and a Nepali sentence with two different
//! Japanese readings is not used for ne -> ja either.
use crate::check::jregex::{self as j, p};
use crate::in_use::InUse;
use fancy_regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

/// The built-in phrases: from the Android app's assets/jane/phrases_builtin.tsv
/// (sources in its header).
const BUILTIN: &str = include_str!("phrases/builtin.tsv");
/// MPtranslation's own phrases, asked before the built-in ones.
const OWN: &str = include_str!("phrases/own.tsv");
/// The built-in Japanese -> Vietnamese phrases: the Android app's
/// assets/jane/phrases_ja_vi.tsv.
pub(crate) static BUILTIN_VI: InUse<Cow<'static, str>> =
    InUse::new(|| include_str!("phrases/builtin_ja_vi.tsv").into());

/// `PhraseBook::builtin`; the app's user can change the built-in phrases.
pub(crate) static BOOK: InUse<Arc<PhraseBook>> = InUse::new(|| read_book(BUILTIN));

pub(crate) fn read_book(builtin: &str) -> Arc<PhraseBook> {
    let (builtin, _) = PhraseBook::from_text(builtin);
    let (own, _) = PhraseBook::from_text(OWN);
    Arc::new(own.with_fallback(Arc::new(builtin)))
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

// ---------------- keys (PhraseBook.keyJa / keyNe) ----------------

static JA_SPACES: LazyLock<Regex> = LazyLock::new(|| p("[\\s\u{3000}]+"));
static JA_END_PUNCT: LazyLock<Regex> = LazyLock::new(|| p("[。．.！!？?、,…]+$"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| p("\\s+"));
static NE_END_PUNCT: LazyLock<Regex> = LazyLock::new(|| p("[\\s।॥.?!,]+$"));
static QUESTION_END: LazyLock<Regex> = LazyLock::new(|| p("[?？][\\s。．.！!、,…।॥]*$"));
// a sentence marked as a question by its words is a question with or without "?"
static JA_QUESTION_WORDS: LazyLock<Regex> = LazyLock::new(|| p("(?:か|かな|かしら)$"));
static NE_QUESTION_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    p(
        "(?<![\\u0900-\\u0963\\u0966-\\u097F])(?:के|कस्तो|कस्ता|कस्ती|कहाँ|कहां|किन|कति|कसरी|कुन|कसको|कसलाई|कसले|कहिले)(?![\\u0900-\\u0963\\u0966-\\u097F])",
    )
});
static ENDS_QUESTION: LazyLock<Regex> = LazyLock::new(|| p("[?？]\\s*$"));
static JA_QUESTION_END: LazyLock<Regex> = LazyLock::new(|| p("([?？]|か[。．.]?)\\s*$"));

/// One phrase in the spellings speech recognition writes (お疲れさまです / お疲れ様です), and
/// with or without the softening ね, よ after a request (見てくださいね); for the key only.
/// 寒いですね keeps its ね: 寒いです is "I am cold".
static JA_SPELLINGS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        ("お?(?:疲れ|つかれ)(?:さま|さん|様)", "お疲れ様"),
        ("ご?苦労(?:さま|さん|様)", "ご苦労様"),
        ("ご愁傷(?:さま|さん|様)", "ご愁傷様"),
        ("下さ(?=い|っ)", "くださ"),
        ("(?<=気を)付(?=け)", "つ"),
        ("(?<=お)じゃま(?=し|いた)", "邪魔"),
        ("有り?難う", "ありがとう"),
        ("御座い", "ござい"),
        ("宜しく", "よろしく"),
        ("致し(?=ま|て)", "いたし"),
        ("出来(?=ま|る|た|な)", "でき"),
        ("(?<=ください|ましょう)(?:よね|ね|よ)ー?$", ""),
    ]
    .into_iter()
    .map(|(r, with)| (p(r), with))
    .collect()
});

/// The lookup key of a Japanese sentence: normalised (crate::prep::normalize),
/// no spaces, the final punctuation left out, but a question kept apart
/// (「痛い。」 and 「痛い」 share a key, 「痛い？」 and 「痛いですか」 get "?").
pub fn key_ja(s: &str) -> String {
    let t = crate::prep::normalize(s);
    let t = j::replace(&JA_SPACES, &t, "", 0);
    let asks = j::is_match(&QUESTION_END, &t);
    let mut t = j::replace(&JA_END_PUNCT, &t, "", 0);
    for (r, with) in JA_SPELLINGS.iter() {
        t = j::replace(r, &t, with, 0);
    }
    if asks || j::is_match(&JA_QUESTION_WORDS, &t) {
        t.push('?');
    }
    t
}

/// Everyday sentences are written in kana or kanji and with a drawn-out end (いいですねぇ,
/// こんにちはー); for whole sentences only: the example bank compares them as written.
static JA_USUAL: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"ー(?=\??$)", ""),
        (r"(?<=です|ます|した|よ)ね[えぇ](?=\??$)", "ね"),
        ("良い", "いい"),
        ("良かっ", "よかっ"),
        (r"(?<=いい)なぁ?(?=\??$)", "なあ"),
        ("(?<=こちらこそ)、", ""),
        ("初めまして", "はじめまして"),
        ("(?<=こんにち|こんばん)わ", "は"),
        ("おねがい", "お願い"),
        ("是非", "ぜひ"),
        ("美味し", "おいし"),
        ("羨まし", "うらやまし"),
        ("懐かし", "なつかし"),
        ("凄", "すご"),
        ("可愛", "かわい"),
        ("面白", "おもしろ"),
        ("一緒", "いっしょ"),
        ("だいすき", "大好き"),
        ("まったく", "全く"),
        ("本当|ほんとう", "ほんと"),
    ]
    .into_iter()
    .map(|(r, with)| (p(r), with))
    .collect()
});

/// The key of a whole sentence: `key_ja` in the usual spelling.
pub fn phrase_key(s: &str) -> String {
    JA_USUAL
        .iter()
        .fold(key_ja(s), |t, (r, with)| j::replace(r, &t, with, 0))
}

/// A greeting and what is said after it. Other pairs stay with the model: お水、お願いします is one
/// request.
static GREETING: LazyLock<Regex> = LazyLock::new(|| {
    p(
        r"^((?:こんにち|こんばん)[はわ]|おはよう(?:ございます)?|(?:はじめ|初め)まして|お?(?:疲れ|つかれ)(?:さま|様)(?:です|でした)?|お世話になっております)ー?[、。！!\s]+(\S.*)$",
    )
});
static WELL: LazyLock<Regex> = LazyLock::new(|| p(r"^どうも[、。！!\s]+(?=\S)"));
static STOP: LazyLock<Regex> = LazyLock::new(|| p(r"[\s।.!]+$"));

/// こんばんは、よろしくお願いします from the two phrases of the book: in one piece the model made
/// "happy holidays together" of it.
fn greeting(ja: &str, lookup: impl Fn(&str) -> Option<String>, stop: &str) -> Option<String> {
    let whole = crate::prep::normalize(ja);
    let t = j::replace(&WELL, &whole, "", 1);
    if t != whole {
        return lookup(&t); // どうも、はじめまして
    }
    let c = j::captures(&GREETING, &t)?;
    let first = lookup(j::group(&c, 1))?;
    let rest = lookup(j::group(&c, 2))?;
    Some(format!("{}{stop}{rest}", j::replace(&STOP, &first, "", 0)))
}

/// Several sentences said in one breath, every one of them in the book: their translations one after
/// the other. One that is not there, or is too short to stand alone (大丈夫です。 answers something),
/// leaves the whole to the model, which reads them together.
fn sentences(ja: &str, lookup: impl Fn(&str) -> Option<String>, stop: &str) -> Option<String> {
    let parts = parts(ja);
    if parts.len() < 2 {
        return None;
    }
    let (n, out) = known(&parts, lookup, stop);
    (n == parts.len()).then_some(out)
}

fn ends_ne(s: &str) -> bool {
    s.ends_with(['।', '.', '?', '!', '…'])
}

/// The translations of the first sentences that are in the book, and how many they are.
fn known(parts: &[&str], lookup: impl Fn(&str) -> Option<String>, stop: &str) -> (usize, String) {
    let mut out = String::new();
    for (n, part) in parts.iter().enumerate() {
        let known = (!near::key(part).is_empty()).then(|| lookup(part));
        let Some(v) = known.flatten() else {
            return (n, out);
        };
        if !out.is_empty() {
            if !ends_ne(&out) {
                out.push_str(stop);
            }
            out.push(' ');
        }
        out.push_str(&v);
    }
    (parts.len(), out)
}

fn parts(ja: &str) -> Vec<&str> {
    let ends = |c: char| "。！？!?".contains(c);
    let mut parts = Vec::new();
    let mut from = 0;
    let mut chars = ja.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if ends(c) && !chars.peek().is_some_and(|&(_, next)| ends(next)) {
            let to = i + c.len_utf8();
            parts.push(j::trim(&ja[from..to]));
            from = to;
        }
    }
    let rest = j::trim(&ja[from..]);
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts
}

/// The lookup key of a Nepali sentence: the spelling variants Nepali writers mix
/// freely made one (candrabindu / anusvara, long / short i and u, ZWJ / ZWNJ),
/// spaces made one, the final punctuation left out, a question kept apart.
pub fn key_ne(s: &str) -> String {
    let t: String = j::nfc(s)
        .chars()
        .filter(|&c| c != '\u{200C}' && c != '\u{200D}')
        .map(|c| match c {
            '|' => '।',
            'ँ' => 'ं',
            'ी' => 'ि',
            'ू' => 'ु',
            'ई' => 'इ',
            'ऊ' => 'उ',
            c => c,
        })
        .collect();
    let t = j::trim(&j::replace(&SPACES, &t, " ", 0)).to_string();
    let asks = j::is_match(&QUESTION_END, &t);
    let mut t = j::replace(&NE_END_PUNCT, &t, "", 0);
    if asks || j::is_match(&NE_QUESTION_WORDS, &t) {
        t.push('?');
    }
    t
}

/// A question asked with only the question mark gets an entry only if the entry
/// asks too ("ठिक छ?" must not be answered with the statement 大丈夫です).
fn question_guard(input: &str, value: &str, value_is_ne: bool) -> Option<String> {
    if !j::is_match(&ENDS_QUESTION, input) {
        return Some(value.to_string());
    }
    let asks = if value_is_ne {
        j::is_match(&ENDS_QUESTION, value)
    } else {
        j::is_match(&JA_QUESTION_END, value)
    };
    asks.then(|| value.to_string())
}

// ---------------- the phrase book (PhraseBook) ----------------

/// One accepted line as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub ja: String,
    pub ne: String,
    pub ja_to_ne_only: bool,
    pub ne_to_ja_only: bool,
}

#[derive(Default)]
pub struct PhraseBook {
    ja_ne: HashMap<String, String>,
    /// by the usual spelling (`phrase_key`), asked after `ja_ne`: 可愛いです and かわいいです may both
    /// have their own line
    ja_ne_usual: HashMap<String, String>,
    /// by `near::key`, asked last
    ja_ne_near: HashMap<String, String>,
    ne_ja: HashMap<String, String>,
    ambiguous_ne: HashSet<String>,
    /// Nepali key -> Japanese key of ja>ne lines, kept only to tell ambiguity
    one_way_ja: HashMap<String, String>,
    pairs: Vec<Pair>,
    ja_share: Mutex<HashMap<String, f64>>,
    examples: OnceLock<Arc<ExampleBank>>,
    fallback: Option<Arc<PhraseBook>>,
}

impl PhraseBook {
    pub fn fallback(&self) -> Option<&PhraseBook> {
        self.fallback.as_deref()
    }

    /// The book asked for sentences this one has no entry for.
    pub fn with_fallback(mut self, f: Arc<PhraseBook>) -> Self {
        self.fallback = Some(f);
        self.examples = OnceLock::new();
        self
    }

    pub fn add(&mut self, ja: &str, ne: &str, ja_to_ne_only: bool, ne_to_ja_only: bool) {
        self.add_line(ja, ne, ja_to_ne_only, ne_to_ja_only, true);
    }

    /// `example`: false for the whole sentence only (一緒です = the same here), not an example for
    /// similar ones (息子と一緒です).
    pub(crate) fn add_line(
        &mut self,
        ja: &str,
        ne: &str,
        ja_to_ne_only: bool,
        ne_to_ja_only: bool,
        example: bool,
    ) {
        if ja_to_ne_only && ne_to_ja_only {
            return;
        }
        let (kj, kn) = (key_ja(ja), key_ne(ne));
        if kj.is_empty() || kn.is_empty() {
            return;
        }
        let (ja, ne) = (j::trim(ja).to_string(), j::trim(ne).to_string());
        if example {
            self.pairs.push(Pair {
                ja: ja.clone(),
                ne: ne.clone(),
                ja_to_ne_only,
                ne_to_ja_only,
            });
        }
        self.examples = OnceLock::new();
        self.ja_share
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        if !ne_to_ja_only {
            self.ja_ne_usual
                .entry(phrase_key(&ja))
                .or_insert_with(|| ne.clone());
            self.ja_ne_near
                .entry(near::key(&ja))
                .or_insert_with(|| ne.clone());
            self.ja_ne.entry(kj.clone()).or_insert(ne);
        }
        if self.ambiguous_ne.contains(&kn) {
            return;
        }
        // a ja>ne line is not read back itself, but it still counts as a second
        // Japanese reading of its Nepali: either order, the Nepali is then ambiguous
        let other = match self.ne_ja.get(&kn) {
            Some(v) => Some(key_ja(v)),
            None => self.one_way_ja.get(&kn).cloned(),
        };
        if other.is_some_and(|o| o != kj) {
            self.ne_ja.remove(&kn);
            self.one_way_ja.remove(&kn);
            self.ambiguous_ne.insert(kn);
            return;
        }
        if ja_to_ne_only {
            self.one_way_ja.entry(kn).or_insert(kj);
        } else {
            self.ne_ja.entry(kn).or_insert(ja);
        }
    }

    /// The Japanese entries of this book (not its fallback's).
    pub fn len(&self) -> usize {
        self.ja_ne.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ja_ne.is_empty()
    }

    /// This book's lines as written (not its fallback's).
    pub fn pairs(&self) -> &[Pair] {
        &self.pairs
    }

    /// Share of this book's lines whose Japanese contains `term` (0..1).
    pub fn ja_share(&self, term: &str) -> f64 {
        if term.is_empty() || self.pairs.is_empty() {
            return 0.0;
        }
        let mut cache = self.ja_share.lock().unwrap_or_else(|e| e.into_inner());
        *cache.entry(term.to_string()).or_insert_with(|| {
            let n = self.pairs.iter().filter(|p| p.ja.contains(term)).count();
            n as f64 / self.pairs.len() as f64
        })
    }

    /// This book's lines (then the fallback's) as an example bank, built on first use.
    pub fn examples(&self) -> Arc<ExampleBank> {
        self.examples
            .get_or_init(|| {
                let mut b = ExampleBank::default();
                let mut book = Some(self);
                while let Some(p) = book {
                    for e in &p.pairs {
                        b.add(&e.ja, &e.ne, e.ja_to_ne_only, e.ne_to_ja_only);
                    }
                    book = p.fallback.as_deref();
                }
                Arc::new(b)
            })
            .clone()
    }

    pub fn lookup_ja_ne(&self, ja: &str) -> Option<String> {
        self.entry_ja_ne(ja)
            .or_else(|| greeting(ja, |t| self.lookup_ja_ne(t), "। "))
            .or_else(|| self.near_ja_ne(ja))
            .or_else(|| sentences(ja, |t| self.lookup_ja_ne(t), "।"))
    }

    /// The first sentences of `ja` from the book when others follow that are not in it: the start of the model's answer.
    pub fn leading(&self, ja: &str) -> Option<String> {
        let parts = parts(ja);
        let (n, mut out) = known(&parts, |t| self.lookup_ja_ne(t), "।");
        if n == 0 || n == parts.len() {
            return None;
        }
        if !ends_ne(&out) {
            out.push('।');
        }
        Some(out)
    }

    /// A sentence that differs from a line only by what `near` takes away.
    fn near_ja_ne(&self, ja: &str) -> Option<String> {
        let k = near::key(ja);
        if k.is_empty() {
            return None;
        }
        let mut book = Some(self);
        while let Some(b) = book {
            if let Some(v) = b.ja_ne_near.get(&k) {
                return match k.ends_with('?') {
                    true => question_guard(ja, v, true),
                    false => Some(v.clone()),
                };
            }
            book = b.fallback.as_deref();
        }
        None
    }

    fn entry_ja_ne(&self, ja: &str) -> Option<String> {
        let hit = self.ja_ne.get(&key_ja(ja));
        if let Some(v) = hit.or_else(|| self.ja_ne_usual.get(&phrase_key(ja))) {
            return question_guard(ja, v, true);
        }
        self.fallback.as_ref()?.entry_ja_ne(ja)
    }

    pub fn lookup_ne_ja(&self, ne: &str) -> Option<String> {
        let kn = key_ne(ne);
        if let Some(v) = self.ne_ja.get(&kn) {
            return question_guard(ne, v, false);
        }
        // a Nepali this book knows but does not read back (ambiguous or ja>ne) is not
        // handed to the fallback
        if self.ambiguous_ne.contains(&kn) || self.one_way_ja.contains_key(&kn) {
            return None;
        }
        self.fallback.as_ref()?.lookup_ne_ja(ne)
    }

    /// A book of the phrase lines of `text` (see `parse`).
    pub fn from_text(text: &str) -> (PhraseBook, Parsed) {
        let parsed = parse(text);
        let mut b = PhraseBook::default();
        for e in &parsed.entries {
            b.add_line(
                &e.source,
                &e.target,
                e.ja_to_ne_only,
                e.ne_to_ja_only,
                !e.whole_only,
            );
        }
        (b, parsed)
    }

    /// The built-in phrases with MPtranslation's own lines asked first.
    pub fn builtin() -> Arc<PhraseBook> {
        BOOK.get().as_ref().clone()
    }
}

// ---------------- phrase lines (UserDictionary, kind "phrases") ----------------

pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_FIELD_CHARS: usize = 400;

/// One phrase line: Japanese, Nepali, and the one direction it is for, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub source: String,
    pub target: String,
    pub ja_to_ne_only: bool,
    pub ne_to_ja_only: bool,
    /// `ja>ne=`: for the whole sentence only, no example for similar ones
    pub whole_only: bool,
}

impl Entry {
    /// a ne>ja line is keyed by its Nepali, so it may share its Japanese with a
    /// two-way line
    fn key(&self) -> String {
        if self.ne_to_ja_only {
            format!("ne\u{0}{}", self.target)
        } else {
            self.source.clone()
        }
    }
}

/// What reading a phrase file gave: only counts are shown or logged.
#[derive(Default, Debug)]
pub struct Parsed {
    pub entries: Vec<Entry>,
    pub rejected: usize,
    pub duplicates: usize,
    /// the first line names another kind of jane dictionary (#!jane ja-ne-terms ...)
    pub other_kind: bool,
}

fn java_is_iso_control(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1F}' | '\u{7F}'..='\u{9F}')
}

fn clean(s: &str) -> Option<String> {
    let t = j::trim(&j::nfc(s)).to_string();
    if t.is_empty() || len16(&t) > MAX_FIELD_CHARS || t.chars().any(java_is_iso_control) {
        return None;
    }
    Some(t)
}

fn has_devanagari(s: &str) -> bool {
    s.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c))
}

/// UserDictionary.entry for a phrase line: japanese TAB nepali [TAB ja>ne|ja>ne=|ne>ja].
fn entry(line: &str) -> Option<Entry> {
    let c: Vec<&str> = line.split('\t').collect();
    if c.len() < 2 || c.len() > 3 {
        return None;
    }
    let (a, b) = (clean(c[0])?, clean(c[1])?);
    let (mut ja_ne_only, mut ne_ja_only, mut whole_only) = (false, false, false);
    if c.len() == 3 {
        let flag = j::trim(c[2]);
        if !(flag.is_empty() || matches!(flag, "ja>ne" | "ja>ne=" | "ne>ja")) {
            return None;
        }
        whole_only = flag == "ja>ne=";
        ja_ne_only = whole_only || flag == "ja>ne";
        ne_ja_only = flag == "ne>ja";
    }
    // the Japanese side must not be Devanagari and the Nepali side must be
    // (catches swapped columns)
    if has_devanagari(&a) || !has_devanagari(&b) {
        return None;
    }
    Some(Entry {
        source: a,
        target: b,
        ja_to_ne_only: ja_ne_only,
        ne_to_ja_only: ne_ja_only,
        whole_only,
    })
}

/// The kind a `#!jane` first line names, or None when the line is no header.
fn header_kind(first: &str) -> Option<String> {
    let l = j::trim(first.strip_prefix('\u{FEFF}').unwrap_or(first));
    l.strip_prefix("#!jane ").map(|h| j::trim(h).to_string())
}

/// The phrase lines of a file in the Android app's format (`#!jane phrases`
/// first; lines starting with # are comments). The header may be left out; a
/// file whose header names another kind gives nothing. A later line with the
/// same Japanese (or, ne>ja, the same Nepali) is a duplicate and left out.
pub fn parse(text: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let mut first = lines.next();
    if let Some(kind) = first.and_then(header_kind) {
        if kind != "phrases" {
            out.other_kind = true;
            return out;
        }
        first = None;
    }
    let mut seen = HashSet::new();
    for line in first.into_iter().chain(lines) {
        if j::trim(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(e) = entry(line) else {
            out.rejected += 1;
            continue;
        };
        if !seen.insert(e.key()) {
            out.duplicates += 1;
            continue;
        }
        if out.entries.len() >= MAX_ENTRIES {
            out.rejected += 1;
            continue;
        }
        out.entries.push(e);
    }
    out
}

// ---------------- examples (ExampleBank) ----------------

/// A character bigram of a key, in UTF-16 units as Java counts them (a key of
/// one unit is its own gram).
type Gram = (u16, Option<u16>);

fn grams(key: &str) -> Vec<Gram> {
    let u: Vec<u16> = key.encode_utf16().collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for w in u.windows(2) {
        let g = (w[0], Some(w[1]));
        if seen.insert(g) {
            out.push(g);
        }
    }
    if out.is_empty() && !u.is_empty() {
        out.push((u[0], None));
    }
    out
}

#[derive(Default)]
struct Side {
    /// (source, target, source key)
    list: Vec<(String, String, String)>,
    index: HashMap<Gram, Vec<usize>>,
    sizes: Vec<usize>,
}

impl Side {
    fn add(&mut self, key: String, source: &str, target: &str) {
        let g = grams(&key);
        if g.is_empty() {
            return;
        }
        let id = self.list.len();
        self.list
            .push((source.to_string(), target.to_string(), key));
        self.sizes.push(g.len());
        for x in g {
            self.index.entry(x).or_default().push(id);
        }
    }
}

/// Translated example sentences looked up by similarity: the closest ones are
/// given to the model after the conversation, so a sentence the phrase book does
/// not hold word for word is still translated with the wording and terms of a
/// close one. A character-bigram index scored with the Dice coefficient.
#[derive(Default)]
pub struct ExampleBank {
    ja: Side,
    ne: Side,
}

/// Inputs shorter than this (key, UTF-16 units) get no examples: a short utterance
/// (えっ, どうぞ) shares a bigram or two with unrelated examples, and they led the
/// model astray.
pub const MIN_KEY_CHARS: usize = 8;

/// From Japanese: how alike the closest example must be when it does not stand in the utterance.
const NEAR: f64 = 0.70;

static NOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("な(?:い|く(?!な)|か[っろ]|けれ|きゃ)|ません|ず(?!つ)|禁止|だめ|ダメ").unwrap()
});
const APART: [&str; 15] = [
    "右左",
    "上下",
    "前後",
    "朝昼夕夜晩",
    "内外",
    "男女",
    "高低",
    "強弱",
    "多少",
    "早遅",
    "開閉",
    "入出",
    "増減",
    "熱冷",
    "0123456789一二三四五六七八九十半",
];

/// Whether a Japanese example can stand beside a sentence it is much alike: a thing was changed,
/// not what is said of it. 雪を下ろしてから運転してください made "do not drive" into "drive": the
/// negations, sides, times and numbers must be the same, and the letters that differ may not be
/// the ending of a verb.
fn same_sense(a: &str, b: &str) -> bool {
    let count = |s: &str| NOT.find_iter(s).flatten().count();
    if count(a) != count(b) {
        return false;
    }
    for set in APART {
        let only = |s: &str| s.chars().filter(|&c| set.contains(c)).collect::<String>();
        let (x, y) = (only(a), only(b));
        if !x.is_empty() && !y.is_empty() && x != y {
            return false;
        }
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let from = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let most = a.len().min(b.len()) - from;
    let (ra, rb) = (a.iter().rev(), b.iter().rev());
    let end = ra.zip(rb).take(most).take_while(|(x, y)| x == y).count();
    let mut apart = a[from..a.len() - end].iter().chain(&b[from..b.len() - end]);
    let n = apart.clone().count();
    n == 0
        || apart.clone().any(|c| !('ぁ'..='ゖ').contains(c))
        || n <= 2 && apart.all(|c| "をがはもにへ".contains(*c))
}

static NOT_NE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?:दैन|छैन|होइन|एन|हुन्न|ैनन्|इनँ|िनँ|दिन)$").unwrap());
const APART_NE: [(&str, &str); 7] = [
    ("दायाँ", "बायाँ"),
    ("अघि", "पछि"),
    ("पहिले", "पछि"),
    ("बिहान", "बेलुका"),
    ("बिहान", "राति"),
    ("माथि", "तल"),
    ("भित्र", "बाहिर"),
];

/// The same for a Nepali one: खुवाउनुहोस् / नखुवाउनुहोस्, छ / छैन, left / right.
fn same_sense_ne(a: &str, b: &str) -> bool {
    let words = |s: &str| -> HashSet<String> {
        s.split(|c: char| {
            matches!(
                c,
                ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r' | '।' | ',' | '.' | '?' | '!'
            )
        })
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
    };
    let (a, b) = (words(a), words(b));
    let x: HashSet<&str> = a.difference(&b).map(String::as_str).collect();
    let y: HashSet<&str> = b.difference(&a).map(String::as_str).collect();
    let turned = |w: &&str| {
        y.contains(format!("न{w}").as_str()) || w.strip_prefix('न').is_some_and(|r| y.contains(r))
    };
    let not = |s: &HashSet<&str>| s.iter().any(|w| NOT_NE.is_match(w).unwrap_or(false));
    if x.iter().any(turned) || not(&x) != not(&y) {
        return false;
    }
    !APART_NE
        .iter()
        .any(|(p, q)| x.contains(p) && y.contains(q) || x.contains(q) && y.contains(p))
}

/// The last four letters are the same: 飲みますか is not shown 飲みましたか.
fn same_end(a: &str, b: &str) -> bool {
    let end = |s: &str| s.chars().rev().take(4).collect::<String>();
    end(a) == end(b)
}

impl ExampleBank {
    pub fn len(&self) -> usize {
        self.ja.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ja.list.is_empty()
    }

    /// A pair for both directions, or for one (the ja>ne / ne>ja lines).
    pub fn add(&mut self, ja: &str, ne: &str, ja_to_ne_only: bool, ne_to_ja_only: bool) {
        let (ja, ne) = (j::trim(ja), j::trim(ne));
        if ja.is_empty() || ne.is_empty() {
            return;
        }
        if !ne_to_ja_only {
            self.ja.add(key_ja(ja), ja, ne);
        }
        if !ja_to_ne_only {
            self.ne.add(key_ne(ne), ne, ja);
        }
    }

    /// Up to `k` examples (source, target) for `text` in direction `src` ("ja" or
    /// "ne"), most similar first, each at least `min` similar; the input itself and
    /// a second copy of one sentence are left out. Equally similar ones in the
    /// order the book has them (the user's lines first). `whole`: from Japanese, those of the
    /// `k` that are not a part of `text` are left out; one that shares only an ending or a
    /// word led the model astray, and so did a less similar one in its place.
    pub fn similar(
        &self,
        text: &str,
        src: &str,
        k: usize,
        min: f64,
        whole: bool,
    ) -> Vec<(String, String)> {
        let ja = src == "ja";
        let key = if ja { key_ja(text) } else { key_ne(text) };
        if len16(&key) < MIN_KEY_CHARS || k == 0 {
            return Vec::new();
        }
        let side = if ja { &self.ja } else { &self.ne };
        let q = grams(&key);
        let mut hits: HashMap<usize, usize> = HashMap::new();
        for g in &q {
            let Some(ids) = side.index.get(g) else {
                continue;
            };
            // a bigram in most entries (です) says nothing
            if ids.len() > side.list.len() / 4 + 50 {
                continue;
            }
            for &id in ids {
                *hits.entry(id).or_insert(0) += 1;
            }
        }
        let mut scored: Vec<(f64, usize)> = hits
            .into_iter()
            .map(|(id, h)| (2.0 * h as f64 / (q.len() + side.sizes[id]) as f64, id))
            .filter(|&(d, _)| d >= min)
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut taken = 0;
        for (d, id) in scored {
            let (s, t, pk) = &side.list[id];
            if *pk == key || !seen.insert(pk.as_str()) {
                continue;
            }
            // and the closest one when it is very much alike (one word of
            // it changed), its end the same
            let alike = taken == 0 && d >= NEAR && same_end(&key, pk);
            let shown = if ja {
                !whole || key.contains(pk.as_str()) || alike && same_sense(&key, pk)
            } else {
                same_sense_ne(text, s)
            };
            if shown {
                out.push((s.clone(), t.clone()));
            }
            taken += 1;
            if taken >= k {
                break;
            }
        }
        out
    }
}

// ---------------- Japanese -> Vietnamese (ViPhrases) ----------------

/// Whole-sentence Japanese -> Vietnamese phrases, under the phrase book's key.
#[derive(Default)]
pub struct ViPhrases {
    ja_vi: HashMap<String, String>,
    /// in the usual spelling (`phrase_key`)
    usual: HashMap<String, String>,
    /// by `near::key`
    near: HashMap<String, String>,
    pub duplicates: usize,
}

impl ViPhrases {
    /// Lines "japanese TAB vietnamese"; # comments and blank lines left out; of two
    /// equal keys the first is kept.
    pub fn load(text: &str) -> ViPhrases {
        let mut v = ViPhrases::default();
        v.add(text, true);
        v
    }

    /// The built-in phrases.
    pub fn builtin() -> ViPhrases {
        ViPhrases::load(&BUILTIN_VI.get())
    }

    /// The user's phrases, then the built-in ones for the sentences the user's do
    /// not have.
    pub fn with_builtin(mut self) -> ViPhrases {
        self.add(&BUILTIN_VI.get(), false);
        self
    }

    fn add(&mut self, text: &str, count: bool) {
        let v = self;
        for line in text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(tab) = line.find('\t').filter(|&t| t > 0) else {
                continue;
            };
            let ja = j::trim(&line[..tab]);
            let mut vi = j::trim(&line[tab + 1..]);
            if let Some(t2) = vi.find('\t') {
                vi = j::trim(&vi[..t2]);
            }
            if ja.is_empty() || vi.is_empty() {
                continue;
            }
            v.usual
                .entry(phrase_key(ja))
                .or_insert_with(|| vi.to_string());
            v.near
                .entry(near::key(ja))
                .or_insert_with(|| vi.to_string());
            match v.ja_vi.entry(key_ja(ja)) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(vi.to_string());
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    if count {
                        v.duplicates += 1;
                    }
                }
            }
        }
    }

    pub fn lookup_ja_vi(&self, ja: &str) -> Option<String> {
        if j::trim(ja).is_empty() {
            return None;
        }
        self.ja_vi
            .get(&key_ja(ja))
            .or_else(|| self.usual.get(&phrase_key(ja)))
            .cloned()
            .or_else(|| greeting(ja, |t| self.lookup_ja_vi(t), ". "))
            .or_else(|| match near::key(ja) {
                k if k.is_empty() => None,
                k => self.near.get(&k).cloned(),
            })
            .or_else(|| sentences(ja, |t| self.lookup_ja_vi(t), "."))
    }

    pub fn len(&self) -> usize {
        self.ja_vi.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ja_vi.is_empty()
    }
}

mod near;
pub use near::key as near_key;

#[cfg(test)]
mod tests;
