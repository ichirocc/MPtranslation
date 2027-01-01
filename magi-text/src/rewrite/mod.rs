//! Set expressions the translation model misreads, and hints for the words it does not
//! know: the Android app's JaNumberPhrases, JaRequests, NeRequests, SourceWords,
//! NeSpelling, NePunctuation, NeStops, NeCalls, NeQuotes, NeNumberNormalizer, NeEnglishNumbers, NeNumberPairs, ViDialect,
//! ViCapitals, ViNormalizer, ViRequests, JaSubject, CountingNumbers, FixedTerms, PersonNames,
//! NeVerbHint, HintSkip, HintWords, JapaneseSurnames and KanaDevanagari (package jane).
//!
//! What the model reads is written anew with the same meaning (8時10分前 -> 7時50分, सत्तरी
//! -> 70, thứ ba -> thứ Ba); the screen and the history keep what was said. Words are
//! given as glossary hints beside the text.
//!
//! The rule tables are in `rules/*.tsv`, written from the Android sources by
//! tools/android/sync_rules.sh; only the code that applies them is ported by hand.
pub mod bans;
mod calls;
mod capitals;
pub mod counting;
pub mod hints;
pub mod kana_devanagari;
pub mod names;
mod ne_english_numbers;
mod ne_number_pairs;
mod ne_numbers;
mod ne_spelling;
mod num;
mod pieces;
mod quotes;
pub mod requests;
pub(crate) mod source_words;
mod stops;
pub mod subject;
pub mod surnames;
pub mod tables;
mod verb_hint;
mod vi_amounts;
mod vi_ends;
mod vi_names;
mod vi_numbers;
mod vi_requests;
mod vi_stops;
mod vi_told;

pub use calls::{split as ne_call, without_last as ne_without_last};
pub use ne_numbers::normalize as ne_numbers;
pub use ne_spelling::{restore as ne_punctuation, usual as ne_spelling};
pub use pieces::{as_digits as ne_pieces, for_model as ne_counts, unnamed as ja_unnamed};
pub use quotes::mark as ne_quotes;
pub use requests::{ja as ja_requests, ne as ne_requests};
pub(crate) use requests::{not_but_do, not_without};
pub use source_words::{ja as ja_words, ne as ne_words, vi as vi_words};
pub(crate) use source_words::{rules, Rules};
pub use vi_amounts::to_digits as vi_amounts;
pub use vi_requests::rewrite as vi_requests;

use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// All that is done with the numbers of a Nepali sentence before ne -> ja (NeNumberNormalizer.forNeJa).
pub fn ne_said_numbers(t: &str) -> String {
    let t = ne_number_pairs::write(&ne_english_numbers::to_digits(t));
    ne_english_numbers::units(&ne_numbers(&t))
}

static PHRASES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    tables::pairs("JaNumberPhrases.WORDS")
        .into_iter()
        .map(|(r, with)| (j::p(r), with))
        .collect()
});
// 8時10分前 = 7時50分, as the clock is read; 8時10分前後 is about ten past eight
static BEFORE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.BEFORE"));
static KANJI_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| tables::pattern("JaNumberPhrases.KANJI_BEFORE"));
static PRESSURE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.PRESSURE"));
static NOT_YET: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.NOT_YET"));
static TENTHS: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.TENTHS"));
static SHARE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.SHARE"));
static SHARE_OF_ONE: LazyLock<Regex> =
    LazyLock::new(|| tables::pattern("JaNumberPhrases.SHARE_OF_ONE"));
static HALVED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.HALVED"));
static HALVED_NE: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.HALVED_NE"));

/// JaNumberPhrases.halves: 3錠半 -> 3.5錠, 一杯半 -> 1.5杯, 1分半 -> 1分30秒.
fn halves(t: &str, r: &Regex) -> String {
    if !t.contains('半') {
        return t.to_string();
    }
    j::replace_all_with(r, t, |c| {
        let (n, of) = (j::group(c, 1), j::group(c, 2));
        let kanji = "一二三四五六七八九".chars().position(|k| n.starts_with(k));
        let n = kanji.map_or_else(|| n.to_string(), |i| (i + 1).to_string());
        if of == "分" {
            format!("{n}分30秒")
        } else {
            format!("{n}.5{of}")
        }
    })
}

/// JaNumberPhrases.apply: Japanese for either language. Casual requests (〜てもらって
/// いい？ -> 〜てもらえますか？), misread words, days, clock times and fractions.
pub fn ja_input(ja: &str) -> String {
    // idioms and older words: done for Nepali before this (crate::prep), a second time changes nothing
    let t = crate::prep::rewrite(&crate::prep::modernize(ja));
    let mut t = ja_words(&ja_requests(&t));
    for (r, with) in PHRASES.iter() {
        t = j::replace_java(r, &t, with, 0);
    }
    t = halves(&t, &HALVED);
    let num = |s: &str| s.parse::<u32>().unwrap_or(0);
    // 八時十分前 in kanji: Vietnamese got "before 8:10"
    if t.contains("分前") {
        t = j::replace_all_with(&KANJI_BEFORE, &t, |c| {
            crate::check::numbers::to_digits(j::group(c, 0))
        });
    }
    // 血圧が上百八十、下百十です: the lower one came out as 11
    if t.contains("血圧") {
        t = j::replace_all_with(&PRESSURE, &t, |c| {
            crate::check::numbers::parse(j::group(c, 0)).to_string()
        });
    }
    let t = j::replace_all_with(&BEFORE, &t, |c| {
        let (h, m) = (num(j::group(c, 1)), num(j::group(c, 2)));
        // only the round minutes that are said this way (8時13分前 is a moment before 8:13)
        if (1..=24).contains(&h) && matches!(m, 5 | 10 | 15 | 20) {
            format!("{}時{}分", if h == 1 { 12 } else { h - 1 }, 60 - m)
        } else {
            j::group(c, 0).to_string()
        }
    });
    share(&share(&t, &SHARE_OF_ONE), &SHARE)
}

/// JaNumberPhrases.share: 4分の3 -> 3/4.
fn share(t: &str, r: &Regex) -> String {
    let num = |s: &str| s.parse::<u32>().unwrap_or(0);
    j::replace_all_with(r, t, |c| {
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
    let t = grouped(&halves(&ja_input(&requests::not_but_do(ja)), &HALVED_NE));
    requests::ja_for_ne(&subject::on_a_round(&t))
}

/// JaNumberPhrases.grouped: 30000000円 came out as 300,000,000 येन; 30,000,000円 is read right.
/// An amount of four digits and more only.
static UNGROUPED: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        "(?<![万億千百0-9０-９.,．，:：/\\-])[1-9][0-9]{3,}(?![0-9])(?=円|ドル|ユーロ|ウォン|ルピー|人|名)",
    )
});

fn grouped(t: &str) -> String {
    j::replace_all_with(&UNGROUPED, t, |c| {
        let d = j::group(c, 0);
        let mut out = String::new();
        for (i, ch) in d.chars().enumerate() {
            if i > 0 && (d.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    })
}

/// 私は, where the Java adds it: the Java names the resident (JaSubject.who) first, and a sentence with 利用者さんが
/// takes no 私は, one with 利用者さんに may (I like ... Give the medicine). `who` itself is left to the caller.
fn said_by_me(t: String) -> String {
    let named = subject::who(&t);
    let whole = subject::add(&named, None, &[]);
    if whole == named {
        return t;
    }
    let mine = subject::add(&t, None, &[]);
    match subject::who(&mine) == whole {
        true => mine,
        false => whole,
    }
}

/// JaNumberPhrases.forVietnamese: also says who acts in an offer (窓を閉めましょうか ->
/// 私が窓を閉めましょうか), and まだ of a request not to do something as 今は: まだ外さないでください lost
/// its "yet" in 3 of 7 sentences.
pub fn ja_input_vi(ja: &str) -> String {
    // 37度5分 came out as "five minutes"; for Nepali the numerals are read before this
    let t = j::replace_all_with(
        &TENTHS,
        &ja_input(&crate::prep::amounts::to_digits(ja)),
        |c| crate::check::numbers::to_digits(&j::nfkc(j::group(c, 0))),
    );
    let t = subject::takes_medicine(&requests::ja_for_vi(&subject::on_a_round(&t)));
    let t = said_by_me(t);
    j::replace_java(&NOT_YET, &t, "$1今は$2", 0)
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

/// ViNormalizer.forViJa, what the model reads: amounts and readings in digits, then `vi_input`. The stops come
/// first, because none is put back into a text that has the point of a decimal in it.
pub fn vi_said(vi: &str) -> String {
    vi_input(&vi_amounts(&vi_stops::restore(vi)))
}

/// JaViTranslator.read for vi -> ja: `vi_said`, and for speech the capital letter and the mark at its end.
pub fn vi_read(vi: &str) -> String {
    vi_ends::mark(vi, &vi_said(vi))
}

/// ViNormalizer.normalize: Vietnamese for vi -> ja. Misread words, requests with hãy,
/// weekdays, numbers, times. The text as given when nothing changes.
pub fn vi_input(vi: &str) -> String {
    let nfc = j::nfc(vi);
    let t = vi_names::read(&capitals::restore(&nfc), |t| {
        let t = vi_numbers::spelled_out(&vi_told::numbers(&vi_stops::restore(t)));
        vi_numbers::normalize(&vi_requests(&vi_words(&t)))
    });
    if t == nfc {
        vi.to_string()
    } else {
        t
    }
}

#[cfg(test)]
mod tests;
