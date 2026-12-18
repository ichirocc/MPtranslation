//! The text the translation model reads: the Android app's input preparation
//! (jane.JaNormalizer, jane.JaAnswer, jane.JaIdioms), ported with the same
//! patterns, copied unchanged from the Java sources (Android commit a91abde4).
//!
//! - `normalize`: spoken Japanese cleaned (fillers, long marks, widths, kanji
//!   numerals in digits); only fillers or marks give "".
//! - `ja_model_input`: a short answer written out from the question just
//!   asked (はい after 痛くないですか？), older, dialect and slang forms in
//!   today's Japanese, subjectless set phrases with their subject.
//! - `hindi_to_ne`: Hindi words that Nepali speech recognition wrote.
//! - `ne_call`, `deliberative`: a call at the start of the Nepali (दिदी,)
//!   taken off and given back in Japanese; के हेर्ने? read as "what should I".
//! - `ne_particles`: है where the Japanese ends in ね, honorifics as जी.
//!
//! Pure functions, no models: every pattern is compiled once and shared by
//! all threads.
mod answer;
mod idioms;
mod modern;
mod normalizer;

pub use answer::{clarify, declines};
pub use idioms::{hindi_to_ne, ne_honorific, ne_particles, rewrite};
pub use normalizer::{modernize, normalize};

use crate::check::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！？!?])"));
static QUESTION_JA: LazyLock<Regex> = LazyLock::new(|| j::full("(?s).*([？?]|か。?)\\s*$"));

/// jane.JaPerson.lastSentence: the last non-blank sentence, trimmed.
pub fn last_sentence(text: &str) -> &str {
    let t = j::trim(text);
    j::split(t, &SENTENCE_END)
        .into_iter()
        .rev()
        .map(j::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
}

/// PlamoTranslator.isQuestionJa: whether a Japanese translation asks something
/// (a short answer to it is then read against it).
pub fn is_question_ja(ja: &str) -> bool {
    j::is_match(&QUESTION_JA, ja)
}

/// The Japanese the model reads (PlamoTranslator.jaToNe): a short answer
/// (はい, 結構です ...) written out from the question just asked, then older
/// and dialect forms in today's Japanese, and subjectless set phrases
/// (手が離せない, お待たせしました) with the subject stated. `norm` is
/// `normalize`'s result.
pub fn ja_model_input(norm: &str, question: Option<&str>) -> String {
    let answered = match question {
        Some(q) => clarify(q, norm),
        None => norm.to_string(),
    };
    rewrite(&modernize(&declines(&answered)))
}

/// The Nepali the model reads (PlamoTranslator.neToJa): NFC, `|` as danda,
/// Hindi words of the speech recognition in Nepali.
pub fn ne_model_input(raw: &str) -> String {
    hindi_to_ne(j::trim(&j::nfc(raw).replace('|', "।")))
}

// A call at the start (ए बाबु, / दिदी,); parents and grandparents (आमा, बुबा) are left
// in (the model gets them right), and so is a bare ए, (an exclamation, not a call)
static NE_LEAD_VOCATIVE: LazyLock<Regex> = LazyLock::new(|| {
    j::p(r"^\s*(ए|हे|ओए|ओइ)?\s*(बाबु|नानी|छोरा|छोरी|दिदी|दाइ|दाजु|भाइ|बहिनी)\s*[,،!]\s*")
});
static NE_ELDER: LazyLock<Regex> = LazyLock::new(|| j::full("दिदी|दाइ|दाजु"));

/// PlamoTranslator's NE_LEAD_VOCATIVE: a call at the start is not part of the
/// sentence (the model wrote ए बाबु as アバブ and दाइ as お父さん). Gives the text
/// without it and the call to put in front of the translation: すみません、 to an
/// elder colleague (दिदी, दाइ), otherwise ねえ、. None when there is no call, or
/// nothing after it.
pub fn ne_call(t: &str) -> Option<(&str, &'static str)> {
    let c = NE_LEAD_VOCATIVE.captures(t).ok().flatten()?;
    let end = c.get(0)?.end();
    if end >= t.len() {
        return None;
    }
    let call = if j::is_match(&NE_ELDER, j::group(&c, 2)) {
        "すみません、"
    } else {
        "ねえ、"
    };
    Some((j::trim(&t[end..]), call))
}

static NE_DELIBERATIVE: LazyLock<Regex> =
    LazyLock::new(|| j::p(r"[\u0915-\u0939\u094D\u093E-\u094C](ने)\s*\?\s*$"));
static NE_QUESTION_WORD: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?<![\u0900-\u0963\u0966-\u097F])(के|कहाँ|कहां|कति|कसरी|कुन|कहिले|किन|कसलाई|कसले)(?![\u0900-\u0963\u0966-\u097F])",
    )
});
static NE_SECOND_PERSON: LazyLock<Regex> = LazyLock::new(|| j::p("तपाई|तपाइ|तिमी|तँ|हजुर"));

/// PlamoTranslator.deliberative: "what should I ...?" asked with the bare -ने
/// form (के हेर्ने? कहाँ लेख्ने?) was read as a question about someone else
/// (何を見るのですか); with -नुपर्छ the model asks what to do (何を見ればいいですか).
/// Only a short question with a question word and no second person (तपाईं जाने?
/// is "are you going?").
pub fn deliberative(ne: &str) -> String {
    if ne.encode_utf16().count() > 80 {
        return ne.to_string();
    }
    let Some(g) = NE_DELIBERATIVE
        .captures(ne)
        .ok()
        .flatten()
        .and_then(|c| c.get(1))
    else {
        return ne.to_string();
    };
    if !j::is_match(&NE_QUESTION_WORD, ne) || j::is_match(&NE_SECOND_PERSON, ne) {
        return ne.to_string();
    }
    format!("{}नुपर्छ{}", &ne[..g.start()], &ne[g.end()..])
}

#[cfg(test)]
mod tests;
