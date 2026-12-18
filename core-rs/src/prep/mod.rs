//! The text the translation model reads: the Android app's input preparation
//! (jane.JaNormalizer, jane.JaAnswer, jane.JaIdioms), ported with the same
//! patterns, copied unchanged from the Java sources (Android commit 5440b1c7).
//!
//! - `normalize`: spoken Japanese cleaned (fillers, long marks, widths, kanji
//!   numerals in digits); only fillers or marks give "".
//! - `ja_model_input`: a short answer written out from the question just
//!   asked (はい after 痛くないですか？), older, dialect and slang forms in
//!   today's Japanese, subjectless set phrases with their subject.
//! - `hindi_to_ne`: Hindi words that Nepali speech recognition wrote.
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

#[cfg(test)]
mod tests;
