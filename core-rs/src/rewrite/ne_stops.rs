//! NeStops: the sentences of a Nepali text written without any mark (speech recognition
//! writes none). A request or what I do after a finished clause begins a new sentence, and a
//! long speech in one breath is cut at its finite verbs (PlamoTranslator cuts a text of more
//! than 150 letters at a space, and in one piece the model repeats itself).
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// From this many words on every finite verb is a stop, unless the next word belongs to it or
/// a piece gets too short to be read alone.
const LONG: usize = 22;
const SHORTEST: usize = 3;

static P: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
    let find = [
        "BREAK",
        "OPEN",
        "WHETHER",
        "POLITE_REQUEST",
        "ASKS",
        "ASKED",
        "WHICH",
        "THAT_ONE",
        "OBJECT_FOLLOWS",
        "SO_LONG",
        "LASTED",
    ];
    let full = ["FINITE", "NO_VERB", "TAG", "GOES_ON", "UNIT"];
    let name = |n: &str| format!("NeStops.{n}");
    find.iter()
        .map(|&n| (n, tables::pattern(&name(n))))
        .chain(full.iter().map(|&n| (n, j::full(tables::text(&name(n))))))
        .collect()
});

fn is(name: &str, s: &str) -> bool {
    j::is_match(&P[name], s)
}

/// Java's String.trim().split("\\s+")
fn split_words(s: &str) -> Vec<&str> {
    let t = j::trim(s);
    if t.is_empty() {
        return vec![""];
    }
    t.split([' ', '\t', '\n', '\u{0B}', '\u{0C}', '\r'])
        .filter(|w| !w.is_empty())
        .collect()
}

/// The sentences of `ne`, a text without any mark.
pub fn split(ne: &str) -> Vec<String> {
    let clear = clear(ne);
    if split_words(ne).len() < LONG {
        return clear;
    }
    let mut all = Vec::new();
    for s in &clear {
        let w = split_words(s);
        let mut from = 0;
        let mut i = SHORTEST - 1;
        while i + SHORTEST <= w.len() {
            if i + 1 - from >= SHORTEST && ends(&w, from, i) {
                all.push(w[from..=i].join(" "));
                from = i + 1;
            }
            i += 1;
        }
        all.push(w[from..].join(" "));
    }
    all
}

/// Does a sentence that began at `from` end with word `i`?
fn ends(w: &[&str], from: usize, i: usize) -> bool {
    let mut verb = i;
    while verb > from
        && (is("TAG", w[verb]) || (w[verb] == "न" && is("POLITE_REQUEST", w[verb - 1])))
    {
        verb -= 1;
    }
    if !is("FINITE", w[verb])
        || is("NO_VERB", w[verb])
        || is("GOES_ON", w[i + 1])
        || (w[i] == "छ" && is("UNIT", w[i + 1]))
    {
        return false;
    }
    if verb > 0 && w[verb - 1] == "कि" {
        return false; // लागेको छ कि छैन जाँच गर्नुहोस्: whether or not
    }
    let mut k = verb;
    while k > from {
        k -= 1;
        if is("FINITE", w[k]) {
            break;
        }
        if w[k] == "जब" || w[k] == "यदि" {
            return false; // जब मास्क भिज्छ: when it gets wet
        }
    }
    let said = w[from..=i].join(" ");
    let next = w[i + 1..w.len().min(i + 5)].join(" ");
    if is("SO_LONG", &said) && is("LASTED", &w[i + 1..w.len().min(i + 12)].join(" ")) {
        return false;
    }
    !is("OBJECT_FOLLOWS", &said)
        && !(is("ASKS", &said) && is("ASKED", &next))
        && !(is("WHICH", &said) && is("THAT_ONE", &next))
}

fn clear(ne: &str) -> Vec<String> {
    for m in P["BREAK"].captures_iter(ne).flatten() {
        let cut = m.get(1).or_else(|| m.get(2)).unwrap().end();
        let first = &ne[..cut];
        if (!first.contains(' ') && !is("POLITE_REQUEST", first)) || is("OPEN", first) {
            continue;
        }
        if whether(ne, first.rfind(' ').map_or(0, |i| i + 1), first.len()) {
            continue;
        }
        let mut all = clear(first);
        all.extend(clear(&ne[m.get(0).unwrap().end()..]));
        return all;
    }
    vec![ne.to_string()]
}

/// Is the word from `start` to `end` one of the two verbs of a "whether or not"?
fn whether(ne: &str, start: usize, end: usize) -> bool {
    P["WHETHER"]
        .find_iter(ne)
        .flatten()
        .any(|m| m.start() <= start && m.end() >= end)
}
