//! NeVerbHint: a hint of a Nepali verb in the form the Japanese asks for. Given as
//! बढार्नु (to sweep) for 掃きました, the model wrote "you swept"; बढारेँ is "I swept".
use super::tables::{self, Pat};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

static P: LazyLock<HashMap<&'static str, Pat>> = LazyLock::new(|| tables::pats("NeVerbHint"));
/// what happens to somebody, not what he does
static HAPPENS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| tables::words("NeVerbHint.HAPPENS"));

fn p(name: &str) -> &'static Pat {
    &P[name]
}

/// `target` as `text` asks for it; `source`: its words in `text`.
pub fn fit(text: &str, source: &str, target: &str) -> String {
    if !target.ends_with("नु") {
        return target.to_string();
    }
    let Some(from) = text.find(source).filter(|_| !source.is_empty()) else {
        return target.to_string();
    };
    let mut at = from + source.len();
    let last = source.chars().next_back().unwrap();
    if "てでただ".contains(last) {
        at -= last.len_utf8(); // 掃いて, 拾った: the ending is in the words
    }
    let end = p("CLAUSE_END")
        .re()
        .find_from_pos(text, at)
        .ok()
        .flatten()
        .map_or(text.len(), |m| m.start());
    let rest = &text[at..end];
    let negative = p("NEGATIVE").found(target);
    if p("HAVING").found(rest) {
        return if negative {
            target.to_string()
        } else {
            stem(target, "ेर", "एर")
        };
    }
    let did = p("DID").found(rest);
    if HAPPENS.contains(target) {
        return if did {
            stem(target, "्यो", "यो")
        } else {
            target.to_string()
        };
    }
    if super::ja_subject::someone_else(text, from)
        || p("HONORIFIC").found(source)
        || p("DOER").found(&text[..from])
    {
        return target.to_string();
    }
    if did {
        return if negative {
            stem(&without_na(target), "िनँ", "इनँ")
        } else {
            stem(target, "ेँ", "एँ")
        };
    }
    if p("DID_NOT").found(rest) && !negative {
        stem(target, "िनँ", "इनँ")
    } else {
        target.to_string()
    }
}

/// replaceFirst("(^| )न(?=\\S+$)", "$1")
fn without_na(t: &str) -> String {
    let word = t.rfind(' ').map_or(0, |i| i + 1);
    match t[word..].strip_prefix('न') {
        Some(rest) if !rest.is_empty() && !rest.contains(char::is_whitespace) => {
            format!("{}{rest}", &t[..word])
        }
        _ => t.to_string(),
    }
}

/// बढार्नु -> बढार + ेँ, लगाउनु -> लगा + एँ, जानु -> ग + एँ
fn stem(verb: &str, after_consonant: &str, after_vowel: &str) -> String {
    let word = verb.rfind(' ').map_or(0, |i| i + 1);
    let (before, last) = verb.split_at(word);
    match last {
        "जानु" => return format!("{before}ग{after_vowel}"),
        "रुनु" => return format!("{before}रो{after_vowel}"),
        "धुनु" => return format!("{before}धो{after_vowel}"),
        "आउनु" => return format!("{before}आ{after_vowel}"),
        _ => {}
    }
    if let Some(s) = last.strip_suffix("्नु") {
        return format!("{before}{s}{after_consonant}");
    }
    if let Some(s) = last.strip_suffix("उनु").filter(|_| last.ends_with("ाउनु")) {
        return format!("{before}{s}{after_vowel}");
    }
    let s: String = {
        let c: Vec<char> = last.chars().collect();
        c[..c.len().saturating_sub(2)].iter().collect()
    };
    format!("{before}{s}{after_vowel}")
}
