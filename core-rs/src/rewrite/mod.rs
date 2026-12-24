//! Set expressions the translation model misreads, and hints for the words it does not
//! know: the Android app's JaNumberPhrases, JaRequests, NeRequests, SourceWords,
//! NeSpelling, NePunctuation, NeNumberNormalizer, ViDialect, ViNormalizer, ViRequests, CountingNumbers, FixedTerms, HintSkip
//! and HintWords (package jane).
//!
//! What the model reads is written anew with the same meaning (8時10分前 -> 7時50分, सत्तरी
//! -> 70, thứ ba -> thứ Ba); the screen and the history keep what was said. Words are
//! given as glossary hints beside the text.
//!
//! The rule tables are in `rules/*.tsv`, written from the Android sources by
//! tools/android/sync_rules.sh; only the code that applies them is ported by hand.
pub mod counting;
pub mod hints;
pub mod ja_subject;
pub mod ne_calls;
mod ne_numbers;
mod ne_quotes;
mod ne_spelling;
mod ne_stops;
mod ne_verb_hint;
mod num;
pub mod person_names;
mod requests;
mod source_words;
pub mod tables;
mod vi_capitals;
mod vi_numbers;
mod vi_requests;

pub use ne_numbers::normalize as ne_numbers;
pub use ne_quotes::mark as ne_quotes;
pub use ne_spelling::{restore as ne_punctuation, usual as ne_spelling};
pub use requests::{ja as ja_requests, ne as ne_requests};
pub use source_words::{ja as ja_words, ne as ne_words, vi as vi_words};
pub use vi_requests::rewrite as vi_requests;

use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

static PHRASES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    tables::pairs("JaNumberPhrases.WORDS")
        .into_iter()
        .map(|(r, with)| (j::p(r), with))
        .collect()
});
// 8時10分前 = 7時50分, as the clock is read; 8時10分前後 is about ten past eight
static BEFORE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.BEFORE"));
static SHARE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.SHARE"));

/// JaNumberPhrases.apply: Japanese for ja -> ne and ja -> vi. Casual requests (〜てもらって
/// いい？ -> 〜てもらえますか？), misread words, days, clock times and fractions.
pub fn ja_input(ja: &str) -> String {
    // idioms and older words in plain Japanese: done for Nepali before this, for Vietnamese
    // only here (顔が広い, 耳が遠い, 手が離せません)
    let mut t = ja_words(&ja_requests(&crate::prep::rewrite(
        &crate::prep::modernize(ja),
    )));
    for (r, with) in PHRASES.iter() {
        t = j::replace_java(r, &t, with, 0);
    }
    let num = |s: &str| s.parse::<u32>().unwrap_or(0);
    let t = j::replace_all_with(&BEFORE, &t, |c| {
        let (h, m) = (num(j::group(c, 1)), num(j::group(c, 2)));
        // only the round minutes that are said this way (8時13分前 is a moment before 8:13)
        if (1..=24).contains(&h) && matches!(m, 5 | 10 | 15 | 20) {
            format!("{}時{}分", if h == 1 { 12 } else { h - 1 }, 60 - m)
        } else {
            j::group(c, 0).to_string()
        }
    });
    j::replace_all_with(&SHARE, &t, |c| {
        let (of, n) = (num(j::group(c, 1)), num(j::group(c, 2)));
        if n >= 1 && n < of {
            format!("{n}/{of}")
        } else {
            j::group(c, 0).to_string()
        }
    })
}

/// JaNumberPhrases.forVietnamese: `ja_input`, and for Vietnamese also who acts in an offer
/// (窓を閉めましょうか -> 私が窓を閉めましょうか), what one may do, warnings with ないと.
pub fn ja_vi_input(ja: &str) -> String {
    let t = ja_input(ja);
    if t.is_empty() {
        return t;
    }
    ja_subject::add(&requests::ja_for_vi(&t), None, &[])
}

/// PlamoTranslator.written: Nepali as the model knows it, in the usual spelling (हिड्ने ->
/// हिँड्ने, तपाई -> तपाईं) and with the final mark, which the speech recognition leaves out
/// (a question came out as a statement).
pub fn ne_written(ne: &str) -> String {
    // धन्यवाद दिदी: the person spoken to at the end is left out, as Japanese does
    ne_punctuation(&ne_calls::without_last(&ne_spelling(ne)))
}

/// Nepali requests that were read as something past, and misread words
/// (PlamoTranslator.neToJa after the number words).
pub fn ne_input(ne: &str) -> String {
    ne_words(&ne_requests(ne))
}

/// ViNormalizer.normalize: Vietnamese for vi -> ja. Misread words, requests with hãy,
/// weekdays, numbers, times. The text as given when nothing changes.
pub fn vi_input(vi: &str) -> String {
    let nfc = j::nfc(vi);
    let t = vi_numbers::readings(&vi_numbers::normalize(&vi_requests(&vi_words(
        &vi_numbers::every_other(&vi_numbers::one_by_one(&vi_capitals::restore(&nfc))),
    ))));
    if t == nfc {
        vi.to_string()
    } else {
        t
    }
}

#[cfg(test)]
mod tests;
