//! Small rules only the translator asks: the items of a list (jane/ListItems), degrees below zero
//! (JaBelowZero), the next number counted aloud (CountingNumbers.followNe), registered names and
//! everyday words among the hints (PlamoTranslator).
use crate::check::jregex as j;
use crate::glossary::Term;
use crate::rewrite::{counting, kana_devanagari::transliterate, tables};
use fancy_regex::Regex;
use std::sync::LazyLock;

/// The number of items of a Japanese list sentence (マカオ、マニラ、トマト。: three or more), 0 for any
/// other text.
fn items(ja: &str) -> usize {
    static ITEM: LazyLock<Regex> =
        LazyLock::new(|| j::full("[^、。！!？?\\s,はがをにでとてたすまもよねかるい]{1,12}"));
    static END: LazyLock<Regex> = LazyLock::new(|| j::p("[。！!]+$"));
    let t = j::replace(&END, j::trim(ja), "", 0);
    let parts: Vec<&str> = t.split('、').collect();
    let list = parts.len() >= 3 && parts.iter().all(|p| j::is_match(&ITEM, j::trim(p)));
    if list {
        parts.len()
    } else {
        0
    }
}

fn output_items(ne: &str, sep: &Regex) -> usize {
    static END: LazyLock<Regex> = LazyLock::new(|| j::p("[।.!?？。]+\\s*$"));
    let t = j::replace(&END, j::trim(ne), "", 0);
    let parts = j::split(&t, sep);
    parts.into_iter().filter(|p| !j::blank(p)).count()
}

/// The Nepali has fewer items than the Japanese list (金銀銅 may give more: not a loss).
pub fn item_dropped(ja: &str, ne: &str) -> bool {
    static SEP: LazyLock<Regex> = LazyLock::new(|| j::p("\\s*[,、،]\\s*|\\s+र\\s+|\\s+तथा\\s+"));
    output_items(ne, &SEP) < items(ja)
}

/// The same for a Vietnamese translation.
pub fn vi_item_dropped(ja: &str, vi: &str) -> bool {
    static SEP: LazyLock<Regex> = LazyLock::new(|| j::p("\\s*[,、]\\s*|\\s+và\\s+"));
    output_items(vi, &SEP) < items(ja)
}

/// 氷点下5度 -> -5度, so that the sign is read and checked; a range is left as it is.
pub fn below_zero(ja: &str) -> String {
    static BELOW: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(?:氷点下|零下)\\s?(\\d+(?:\\.\\d+)?|[〇一二三四五六七八九十百]+)\\s?度(?!\\s*(?:から|〜|~|～|-|－|ー|より)\\s*\\d)")
    });
    j::replace_all_with(&BELOW, ja, |c| {
        let n = j::group(c, 1);
        let digits = !n.starts_with(|c| "〇一二三四五六七八九十百".contains(c));
        match crate::check::numbers::parse(n) {
            _ if digits => format!("-{n}度"),
            v if v >= 0 => format!("-{v}度"),
            _ => j::group(c, 0).to_string(),
        }
    })
}

/// A full stop for a sentence that ends in a closed form without one (JaNumberPhrases.closed).
pub fn closed(ja: &str) -> String {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaNumberPhrases.OPEN"));
    let stop = if j::is_match(&OPEN, ja) { "。" } else { "" };
    format!("{ja}{stop}")
}

/// 1-99 read in hiragana (に, じゅうはち, にじゅう), or 0
fn kana_value(k: &str) -> i32 {
    let one = |s: &str| match s {
        "いち" => 1,
        "に" => 2,
        "さん" => 3,
        "よん" | "し" => 4,
        "ご" => 5,
        "ろく" => 6,
        "なな" | "しち" => 7,
        "はち" => 8,
        "きゅう" | "く" => 9,
        _ => 0,
    };
    let Some((a, b)) = k.split_once("じゅう") else {
        return one(k);
    };
    let tens = if a.is_empty() { 1 } else { one(a) };
    let ones = if b.is_empty() { 0 } else { one(b) };
    if tens == 0 || tens == 1 && !a.is_empty() || !b.is_empty() && ones == 0 {
        0
    } else {
        tens * 10 + ones
    }
}

/// A short part heard as one hiragana number (「さん。」) while counting aloud, in Nepali digits: only
/// the number after `before`, so that a particle is never taken for a number.
pub fn follow(ja: &str, before: i32) -> Option<String> {
    let k: String = j::trim(ja)
        .chars()
        .filter(|&c| !"、。・，．,. 　!！".contains(c))
        .collect();
    let v = kana_value(&k);
    let next = before >= 0 && k.chars().count() <= 6 && v > 0 && v == before + 1;
    next.then(|| counting::devanagari(&v.to_string()) + "।")
}

/// The names registered with a reading (名前・よく使う言葉: 漢字=カナ): written, katakana.
pub fn user_names(setting: &str) -> Vec<(String, String)> {
    static BETWEEN: LazyLock<Regex> = LazyLock::new(|| j::p("[,，、・\\n\\s]+"));
    let mut out = Vec::new();
    for e in j::split(setting, &BETWEEN) {
        let Some(at) = e.find('=').max(e.find('＝')).filter(|at| *at > 0) else {
            continue;
        };
        let ja = j::trim(&e[..at]);
        let reading = e[at..].chars().skip(1).collect::<String>();
        let reading = reading.split(['/', '／']).next().unwrap_or_default();
        let kana: String = j::trim(reading)
            .chars()
            .map(|c| match c {
                'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
                c => c,
            })
            .collect();
        if !ja.is_empty() && !kana.is_empty() {
            out.push((ja.to_string(), kana));
        }
        if out.len() >= 32 {
            break;
        }
    }
    out
}

/// A registered name before an honorific, with its reading in Devanagari, as a hint; an entry that
/// holds the name wins.
pub fn with_user_names(
    ja: &str,
    names: &[(String, String)],
    mut terms: Vec<(Term, bool)>,
) -> Vec<(Term, bool)> {
    const AFTER: [&str; 8] = ["さん", "様", "さま", "くん", "君", "ちゃん", "氏", "先生"];
    let known = terms.len();
    for (name, kana) in names {
        let called = ja
            .match_indices(name.as_str())
            .any(|(i, m)| AFTER.iter().any(|a| ja[i + m.len()..].starts_with(a)));
        let known = terms[..known].iter().any(|(t, _)| t.source.contains(name));
        if !called || known {
            continue;
        }
        if let Some(ne) = transliterate(kana).filter(|ne| !ne.is_empty()) {
            let source = name.clone();
            terms.push((Term { source, target: ne }, false));
        }
    }
    terms
}
