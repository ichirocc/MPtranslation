//! `rules/tables.tsv`: the patterns and word lists of the Android classes by name.
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const TABLES: &str = include_str!("../rules/tables.tsv");

/// name -> (kind, values TAB values ...)
static BY_NAME: LazyLock<HashMap<&'static str, (&'static str, &'static str)>> =
    LazyLock::new(|| {
        lines(TABLES)
            .filter_map(|l| {
                let (name, rest) = l.split_once('\t')?;
                Some((name, rest.split_once('\t')?))
            })
            .collect()
    });

/// The rows of a rule file: no comments, no empty lines.
pub fn lines(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn value(name: &str, kind: &str) -> &'static str {
    match BY_NAME.get(name) {
        Some((k, v)) if *k == kind => v,
        _ => panic!("rules/tables.tsv has no {name} ({kind})"),
    }
}

/// A pattern as written, to build another one around it.
pub fn text(name: &str) -> &'static str {
    value(name, "p")
}

pub fn pattern(name: &str) -> Regex {
    j::p(text(name))
}

pub fn list(name: &str) -> Vec<&'static str> {
    value(name, "w").split('\t').collect()
}

pub fn words(name: &str) -> HashSet<&'static str> {
    list(name).into_iter().collect()
}

pub fn pairs(name: &str) -> Vec<(&'static str, &'static str)> {
    value(name, "m")
        .split('\t')
        .filter_map(|p| p.split_once(" => "))
        .collect()
}

pub fn map(name: &str) -> HashMap<&'static str, &'static str> {
    pairs(name).into_iter().collect()
}

pub fn numbers(name: &str) -> HashMap<&'static str, i64> {
    pairs(name)
        .into_iter()
        .map(|(k, v)| (k, v.parse().expect("number")))
        .collect()
}
