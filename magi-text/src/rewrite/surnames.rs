//! JapaneseSurnames: kanji surnames (and given names) before さん and the like, with their usual reading,
//! so that a name is written as it sounds (古田さん: フルタ, फुरुता) and not translated word by word.
use super::kana_devanagari::transliterate;
use crate::check::jregex as j;
use crate::glossary::{with_flags, without_flags, Term};
use crate::in_use::InUse;
use std::collections::HashMap;

pub(crate) struct Readings {
    /// kanji -> katakana
    of: HashMap<String, String>,
    /// letters of the longest name
    longest: usize,
}

impl Readings {
    fn get(&self, kanji: &str) -> Option<&String> {
        self.of.get(kanji)
    }

    fn has(&self, kanji: &str) -> bool {
        self.of.contains_key(kanji)
    }
}

/// Both tables can be changed in the app's settings.
pub(crate) static SURNAMES: InUse<Readings> =
    InUse::new(|| read(include_str!("../rules/surnames.txt")));
/// Given names with one usual reading.
pub(crate) static GIVEN: InUse<Readings> =
    InUse::new(|| read(include_str!("../rules/given_names.txt")));

const TITLES: [&str; 8] = ["さん", "様", "さま", "くん", "君", "ちゃん", "氏", "先生"];

/// One 漢字=カナ on a line; what follows a space is a note.
pub(crate) fn read(rows: &str) -> Readings {
    let of: HashMap<String, String> = rows
        .lines()
        .map(j::trim)
        .filter(|l| !l.starts_with('#'))
        .flat_map(|l| l.split(' '))
        .filter_map(|e| e.split_once('='))
        .filter(|(kanji, _)| !kanji.is_empty())
        .map(|(kanji, kana)| (kanji.to_string(), kana.to_string()))
        .collect();
    let longest = of.keys().map(|k| k.chars().count()).max().unwrap_or(0);
    Readings { of, longest }
}

/// A name in a text, by bytes; its title follows it.
struct Found {
    start: usize,
    end: usize,
    title: &'static str,
}

/// The names before a title, from left to right: the longest surname with the longest given name after it
/// (井上優子さん) or alone, else a given name of two kanji or more (優子さん; 進 and 茂 are words too).
fn names(ja: &str) -> Vec<Found> {
    let (surnames, given) = (SURNAMES.get(), GIVEN.get());
    // where the first `n` letters of `ja[from..]` end, the longest first
    let ends = |from: usize, n: usize| {
        let mut e: Vec<usize> = ja[from..]
            .char_indices()
            .take(n)
            .map(|(i, c)| from + i + c.len_utf8())
            .collect();
        e.reverse();
        e
    };
    let title = |at: usize| TITLES.into_iter().find(|t| ja[at..].starts_with(t));
    let name_at = |start: usize| {
        let found = |end: usize| title(end).map(|title| Found { start, end, title });
        for s in ends(start, surnames.longest) {
            if !surnames.has(&ja[start..s]) {
                continue;
            }
            let full = ends(s, given.longest)
                .into_iter()
                .filter(|&e| given.has(&ja[s..e]))
                .find_map(found);
            if let Some(f) = full.or_else(|| found(s)) {
                return Some(f);
            }
        }
        ends(start, given.longest)
            .into_iter()
            .filter(|&e| ja[start..e].encode_utf16().count() >= 2)
            .filter(|&e| given.has(&ja[start..e]))
            .find_map(found)
    };
    let mut out = Vec::new();
    // 大原さん is not 原さん
    let (mut after_kanji, mut from) = (false, 0);
    for (i, c) in ja.char_indices() {
        if i >= from && !after_kanji {
            if let Some(f) = name_at(i) {
                from = f.end + f.title.len();
                out.push(f);
            }
        }
        after_kanji = matches!(c, '\u{4E00}'..='\u{9FFF}' | '々');
    }
    out
}

/// The usual reading in katakana of a surname, a given name or both.
pub fn reading(kanji: &str) -> Option<String> {
    let (surnames, given) = (SURNAMES.get(), GIVEN.get());
    if let Some(r) = surnames.get(kanji).or_else(|| given.get(kanji)) {
        return Some(r.clone());
    }
    // the longest surname, then a given name
    kanji.char_indices().rev().find_map(|(i, _)| {
        let (s, g) = (surnames.get(&kanji[..i])?, given.get(&kanji[i..])?);
        Some(format!("{s}{g}"))
    })
}

/// The names before a title, each once.
pub fn found(ja: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for f in names(ja) {
        let name = &ja[f.start..f.end];
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The names before a title in katakana, but those `keep` knows (the user's dictionary).
pub fn to_katakana(ja: &str, keep: impl Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut from = 0;
    for f in names(ja) {
        let name = &ja[f.start..f.end];
        out.push_str(&ja[from..f.start]);
        match reading(name).filter(|_| !keep(name)) {
            Some(kana) => out.push_str(&kana),
            None => out.push_str(name),
        }
        from = f.end;
    }
    out + &ja[from..]
}

/// `terms` and the names in Devanagari (征矢 -> सोया; without a hint the model guessed सेइया). A term with
/// the same kanji is kept instead (PlamoTranslator.withSurnames).
pub fn add(ja: &str, mut terms: Vec<Term>) -> Vec<Term> {
    let known = terms.len();
    for name in found(ja) {
        if terms[..known].iter().any(|t| t.source.contains(name)) {
            continue;
        }
        if let Some(ne) = reading(name).and_then(|kana| transliterate(&kana)) {
            terms.push(Term {
                source: name.to_string(),
                target: ne,
            });
        }
    }
    terms
}

/// `add` to terms of which the translation must hold some
pub(crate) fn to_given(ja: &str, given: Vec<(Term, bool)>) -> Vec<(Term, bool)> {
    with_flags(add(ja, without_flags(&given)), &given)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_before_a_title() {
        let kana = |s: &str| to_katakana(s, |_| false);
        assert_eq!(kana("田中さんと佐藤様です"), "タナカさんとサトウ様です");
        assert_eq!(kana("田中です"), "田中です");
        assert_eq!(to_katakana("田中さん", |n| n == "田中"), "田中さん");
        assert_eq!(kana("和子さんが来た"), "カズコさんが来た");
        assert_eq!(kana("田中和子さん"), "タナカカズコさん");
        let t = add("田中さん、田中さん", vec![]);
        assert_eq!((t.len(), t[0].target.as_str()), (1, "तानाका"));
    }

    #[test]
    fn a_row_with_a_note() {
        let r = read("# x=y\n 古田=フルタ (長野)\n=ア\n原\n");
        assert_eq!((r.of.len(), r.longest), (1, 2));
        assert_eq!(r.of["古田"], "フルタ");
    }
}
