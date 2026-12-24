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

/// A pattern for the three ways Java's Matcher uses it.
pub struct Pat {
    find: Regex,
    at: Regex,
    full: Regex,
}

impl Pat {
    pub fn new(java: &str) -> Pat {
        Pat {
            find: j::p(java),
            at: j::p(&format!("\\A(?:{java})")),
            full: j::full(java),
        }
    }
    /// Matcher.find()
    pub fn found(&self, s: &str) -> bool {
        j::is_match(&self.find, s)
    }
    /// Matcher.lookingAt()
    pub fn looking_at(&self, s: &str) -> bool {
        j::is_match(&self.at, s)
    }
    /// Matcher.matches()
    pub fn matches(&self, s: &str) -> bool {
        j::is_match(&self.full, s)
    }
    pub fn re(&self) -> &Regex {
        &self.find
    }
    /// For lookingAt() with the groups.
    pub fn at_start(&self) -> &Regex {
        &self.at
    }
    pub fn whole(&self) -> &Regex {
        &self.full
    }
}

/// Every pattern of a class (`NeCalls.FIRST` ... as `FIRST`).
pub fn pats(class: &str) -> HashMap<&'static str, Pat> {
    let prefix = format!("{class}.");
    BY_NAME
        .iter()
        .filter(|(_, (k, _))| *k == "p")
        .filter_map(|(name, (_, v))| Some((name.strip_prefix(prefix.as_str())?, Pat::new(v))))
        .collect()
}

/// Whether the tables have this name.
pub fn has(name: &str) -> bool {
    BY_NAME.contains_key(name)
}

/// Every pattern of the tables, by name (for the check that all of them compile).
pub fn all_patterns() -> Vec<(&'static str, &'static str)> {
    let mut v: Vec<_> = BY_NAME
        .iter()
        .filter(|(_, (k, _))| *k == "p")
        .map(|(name, (_, java))| (*name, *java))
        .collect();
    v.sort();
    v
}
