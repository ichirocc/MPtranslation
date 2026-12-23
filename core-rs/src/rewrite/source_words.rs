//! SourceWords: spellings and expressions the model reads as another word, written the way
//! it reads them right (月の費用 -> 毎月の費用, सिद्धियो -> सकियो, Ăn cơm thôi -> Chúng ta ăn
//! cơm nhé).
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

const RULES: &str = include_str!("../rules/source_words.tsv");

pub type Rules = Vec<(Regex, &'static str)>;

pub fn rules(lang: &str) -> Rules {
    tables::lines(RULES)
        .filter_map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            (c[0] == lang).then(|| (j::p(c[1]), c[2]))
        })
        .collect()
}

static JA: LazyLock<Rules> = LazyLock::new(|| rules("ja"));
static NE: LazyLock<Rules> = LazyLock::new(|| rules("ne"));
/// the words of the south and the centre in the standard ones (ViDialect: hổng -> không)
static VI_DIALECT: LazyLock<Rules> = LazyLock::new(|| rules("vi-dialect"));
static VI: LazyLock<Rules> = LazyLock::new(|| rules("vi"));

pub fn ja(t: &str) -> String {
    apply(&JA, t)
}

pub fn ne(t: &str) -> String {
    apply(&NE, t)
}

pub fn vi(t: &str) -> String {
    apply(&VI, &apply(&VI_DIALECT, t))
}

fn apply(rules: &Rules, t: &str) -> String {
    rules
        .iter()
        .fold(t.to_string(), |t, (r, with)| anew(r, &t, with))
}

fn first(s: &str, f: impl Fn(char) -> String) -> String {
    let mut it = s.chars();
    match it.next() {
        Some(c) => f(c) + it.as_str(),
        None => String::new(),
    }
}

/// replaceAll, but a capital stays at the head: Mình ... -> Chúng ta ...
fn anew(r: &Regex, text: &str, by: &str) -> String {
    j::replace_all_with(r, text, |c| {
        let start = c.get(0).map_or(0, |m| m.start());
        let capital = text[start..].chars().next().is_some_and(char::is_uppercase);
        let mut out = by.to_string();
        for g in 1..c.len() {
            let mut s = j::group(c, g).to_string();
            if capital && c.get(g).is_some_and(|m| m.start() == start) {
                s = first(&s, |c| c.to_lowercase().collect());
            }
            out = out.replace(&format!("${g}"), &s);
        }
        if capital {
            out = first(&out, |c| c.to_uppercase().collect());
        }
        out
    })
}
