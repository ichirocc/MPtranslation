//! SourceWords: spellings and expressions the model reads as another word, written the way
//! it reads them right (月の費用 -> 毎月の費用, सिद्धियो -> सकियो, Ăn cơm thôi -> Chúng ta ăn
//! cơm nhé).
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

const RULES: &str = include_str!("../rules/source_words.tsv");

/// Patterns and what is written for them, one after another.
pub struct Rules {
    rows: Vec<(Regex, &'static str)>,
    near: j::Near,
}

impl Rules {
    pub fn new(rows: Vec<(&'static str, &'static str)>) -> Rules {
        Rules {
            near: j::Near::new(rows.iter().map(|r| r.0)),
            rows: rows.iter().map(|(from, to)| (j::p(from), *to)).collect(),
        }
    }

    pub fn fold(&self, t: &str, f: impl Fn(&Regex, &str, &str) -> String) -> String {
        self.near.fold(&self.rows, t, |(r, to), t| f(r, &t, to))
    }
}

pub fn rules(lang: &str) -> Rules {
    Rules::new(rows(lang).collect())
}

/// The patterns as written, to put other words into them.
pub fn rows(lang: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    tables::lines(RULES).filter_map(move |l| {
        let c: Vec<&'static str> = l.split('\t').collect();
        (c[0] == lang).then(|| (c[1], c[2]))
    })
}

static JA: LazyLock<Rules> = LazyLock::new(|| rules("ja"));
static NE: LazyLock<Rules> = LazyLock::new(|| rules("ne"));
/// the words of the south and the centre in the standard ones (ViDialect: hổng -> không)
static VI_DIALECT: LazyLock<Rules> = LazyLock::new(|| rules("vi-dialect"));
static VI: LazyLock<Rules> = LazyLock::new(|| rules("vi"));

pub fn ja(t: &str) -> String {
    apply(&JA, &may_happen(t))
}

static NOT_SURELY_NOT: LazyLock<Regex> =
    LazyLock::new(|| tables::pattern("SourceWords.NOT_SURELY_NOT"));

/// 立ち上がらないとは限りません came out as "need not stand up": said with one negative less,
/// 立ち上がる可能性があります
fn may_happen(t: &str) -> String {
    if !t.contains("ないとは限") {
        return t.to_string();
    }
    j::replace_all_with(&NOT_SURELY_NOT, t, |c| {
        let plain = if c.get(1).is_some() {
            let not_form = j::group(c, 1);
            "かがさたなばまわら"
                .chars()
                .zip("くぐすつぬぶむうる".chars())
                .find(|(a, _)| not_form.starts_with(*a))
                .map_or(String::new(), |(_, b)| b.to_string())
        } else if c.get(2).is_some() {
            "する".to_string()
        } else {
            "る".to_string()
        };
        let end = if j::group(c, 3) == "ない" {
            "ある"
        } else {
            "あります"
        };
        format!("{plain}可能性が{end}")
    })
}

pub fn ne(t: &str) -> String {
    apply(&NE, t)
}

pub fn vi(t: &str) -> String {
    apply(&VI, &apply(&VI_DIALECT, t))
}

fn apply(rules: &Rules, t: &str) -> String {
    rules.fold(t, anew)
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
