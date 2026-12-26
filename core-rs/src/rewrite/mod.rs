//! Set expressions the translation model misreads, and hints for the words it does not
//! know: the Android app's JaNumberPhrases, JaRequests, NeRequests, SourceWords,
//! NeSpelling, NePunctuation, NeStops, NeCalls, NeQuotes, NeNumberNormalizer, ViDialect,
//! ViCapitals, ViNormalizer, ViRequests, JaSubject, CountingNumbers, FixedTerms, PersonNames,
//! NeVerbHint, HintSkip and HintWords (package jane).
//!
//! What the model reads is written anew with the same meaning (8時10分前 -> 7時50分, सत्तरी
//! -> 70, thứ ba -> thứ Ba); the screen and the history keep what was said. Words are
//! given as glossary hints beside the text.
//!
//! The rule tables are in `rules/*.tsv`, written from the Android sources by
//! tools/android/sync_rules.sh; only the code that applies them is ported by hand.
mod calls;
mod capitals;
pub mod counting;
pub mod hints;
pub mod names;
mod ne_numbers;
mod ne_spelling;
mod num;
mod pieces;
mod quotes;
mod requests;
pub(crate) mod source_words;
mod stops;
pub mod subject;
pub mod tables;
mod verb_hint;
mod vi_numbers;
mod vi_requests;
mod vi_told;

pub use calls::{split as ne_call, without_last as ne_without_last};
pub use ne_numbers::normalize as ne_numbers;
pub use ne_spelling::{restore as ne_punctuation, usual as ne_spelling};
pub use pieces::{as_digits as ne_pieces, for_model as ne_counts, unnamed as ja_unnamed};
pub use quotes::mark as ne_quotes;
pub use requests::{ja as ja_requests, ne as ne_requests};
pub use source_words::{ja as ja_words, ne as ne_words, vi as vi_words};
pub(crate) use source_words::{rules, Rules};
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
static TENTHS: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.TENTHS"));
static SHARE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.SHARE"));

/// JaNumberPhrases.apply: Japanese for either language. Casual requests (〜てもらって
/// いい？ -> 〜てもらえますか？), misread words, days, clock times and fractions.
pub fn ja_input(ja: &str) -> String {
    // idioms and older words: done for Nepali before this (crate::prep), a second time changes nothing
    let t = crate::prep::rewrite(&crate::prep::modernize(ja));
    let mut t = ja_words(&ja_requests(&t));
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

/// JaNumberPhrases.forNepali: also the requests that only Nepali gets wrong.
pub fn ja_input_ne(ja: &str) -> String {
    requests::ja_for_ne(&ja_input(ja))
}

/// JaNumberPhrases.forVietnamese: also says who acts in an offer (窓を閉めましょうか ->
/// 私が窓を閉めましょうか).
pub fn ja_input_vi(ja: &str) -> String {
    // 37度5分 came out as "five minutes"; for Nepali the numerals are read before this
    let t = j::replace_all_with(&TENTHS, &ja_input(ja), |c| {
        crate::check::numbers::to_digits(&j::nfkc(j::group(c, 0)))
    });
    subject::add(&requests::ja_for_vi(&t), None, &[])
}

/// PlamoTranslator.written: Nepali as the model knows it, in the usual spelling (हिड्ने ->
/// हिँड्ने, तपाई -> तपाईं) and with the final mark, which the speech recognition leaves out
/// (a question came out as a statement); without the person it is said to at its end.
pub fn ne_written(ne: &str) -> String {
    ne_punctuation(&ne_without_last(&ne_spelling(ne)))
}

/// Nepali requests that were read as something past, and misread words
/// (PlamoTranslator.neToJa after the number words).
pub fn ne_input(ne: &str) -> String {
    ne_words(&ne_requests(ne))
}

/// Japanese for the model into Nepali: whom a round found asleep (this app only), then the
/// Android app's rules.
pub fn ja_model_input_ne(ja: &str) -> String {
    ja_input_ne(&subject::on_a_round(ja))
}

/// Japanese for the model into Vietnamese: the Android app's rules, then まだ of a request not to
/// do something as 今は (this app only). まだ外さないでください lost its "yet" in 3 of 7 sentences
/// with the public model, 今は外さないでください in none (2026-12-26).
pub fn ja_model_input_vi(ja: &str) -> String {
    // 車椅子から降りないで is a place, 痛いから a reason
    static NOT_YET: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(^|[。！!？?、]\\s*)((?:(?!ので|(?<![一-龯々ァ-ヶー])から|のに|けど|ため|ても|でも|なら|今|いま)[^。、！!？?まだ]){0,14})まだ",
            "(?=(?:(?!ので|(?<![一-龯々ァ-ヶー])から|のに|けど|ため|ても|でも|なら)[^。、！!？?]){1,14}ないで(?:ください|下さい|ね|よ|[。！!]|$))"
        ))
    });
    j::replace_all_with(&NOT_YET, &ja_input_vi(&subject::on_a_round(ja)), |c| {
        format!("{}今は{}", j::group(c, 1), j::group(c, 2))
    })
}

/// Vietnamese for the model: numbers told digit by digit first (this app only), then the
/// Android app's rules.
pub fn vi_model_input(vi: &str) -> String {
    vi_input(&vi_told::numbers(vi))
}

/// ViNormalizer.normalize: Vietnamese for vi -> ja. Misread words, requests with hãy,
/// weekdays, numbers, times. The text as given when nothing changes.
pub fn vi_input(vi: &str) -> String {
    let nfc = j::nfc(vi);
    let t = vi_numbers::spelled_out(&capitals::restore(&nfc));
    let t = vi_numbers::normalize(&vi_requests(&vi_words(&t)));
    if t == nfc {
        vi.to_string()
    } else {
        t
    }
}

#[cfg(test)]
mod tests;
