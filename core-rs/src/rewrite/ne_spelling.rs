//! NeSpelling: casual and mistyped Nepali spellings in the usual ones (हिड्न -> हिँड्न, ठुलो ->
//! ठूलो, तपाई -> तपाईं): the model reads the others as other words (फेरी "again" as a ship).
//! NePunctuation: the final mark, which the speech recognition leaves out.
use super::source_words::{rules, Rules};
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// spelling TAB usual spelling [TAB `word`: only the bare word, no case ending]
const TABLE: &str = include_str!("../rules/ne_spelling.tsv");

struct Spelling {
    /// decided by the words beside
    sentence: Rules,
    /// on each word
    rules: Rules,
    /// word -> (usual, only alone)
    table: HashMap<&'static str, (&'static str, bool)>,
    word: Regex,
    ending: Regex,
    names: HashSet<&'static str>,
    person: Regex,
}

static S: LazyLock<Spelling> = LazyLock::new(|| {
    let person = tables::text("NeSpelling.PERSON");
    let ending = tables::text("NeSpelling.ENDING");
    Spelling {
        sentence: rules("ne-spelling"),
        rules: tables::pairs("NeSpelling.RULES")
            .into_iter()
            .map(|(r, with)| (j::p(r), with))
            .collect(),
        table: tables::lines(TABLE)
            .filter_map(|l| {
                let c: Vec<&str> = l.split('\t').collect();
                let (from, to) = (*c.first()?, *c.get(1)?);
                (!from.is_empty() && !to.is_empty())
                    .then_some((from, (to, c.get(2) == Some(&"word"))))
            })
            .collect(),
        word: tables::pattern("NeSpelling.WORD"),
        ending: j::p(&format!("^(?:{ending})\\z")),
        names: tables::words("NeSpelling.NAMES"),
        person: j::p(&format!("^(?:{person})")),
    }
});

fn joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// The sentence with the usual spelling.
pub fn usual(ne: &str) -> String {
    let nfc = j::nfc(ne);
    let mut t = nfc.clone();
    for (r, with) in &S.sentence {
        t = j::replace_java(r, &t, with, 0);
    }
    let out = j::replace_all_with(&S.word, &t, |c| {
        let w = j::group(c, 0);
        let start = c.get(0).map_or(0, |m| m.start());
        if is_name(&t, start, w) {
            w.to_string()
        } else {
            word(w)
        }
    });
    if out == nfc {
        ne.to_string()
    } else {
        out
    }
}

/// A person here (Bijay sir, to Ashu): before सर or दिदी, who does or is told something, or
/// after नाम.
fn is_name(t: &str, start: usize, w: &str) -> bool {
    let stem = if S.names.contains(w) {
        w
    } else {
        w.strip_suffix("ले")
            .or_else(|| w.strip_suffix("लाई"))
            .unwrap_or(w)
    };
    S.names.contains(stem)
        && (t[..start].ends_with("नाम ") || j::is_match(&S.person, &t[start + stem.len()..]))
}

fn word(w: &str) -> String {
    let bare: String = w.chars().filter(|&c| !joiner(c)).collect();
    let mut x = bare.clone();
    for (r, with) in &S.rules {
        x = j::replace_java(r, &x, with, 0);
    }
    if let Some((usual, _)) = S.table.get(x.as_str()) {
        return usual.to_string();
    }
    // the word without its case ending: at least two characters, and two of the ending
    let n = x.chars().count();
    for (i, (at, _)) in x.char_indices().enumerate() {
        if i < 2 || i + 1 >= n {
            continue;
        }
        if let Some((usual, false)) = S.table.get(&x[..at]) {
            if j::is_match(&S.ending, &x[at..]) {
                return format!("{usual}{}", &x[at..]);
            }
        }
    }
    // only the joiners differ: left as written
    if x == bare {
        w.to_string()
    } else {
        x
    }
}

struct Punctuation {
    question: Regex,
    embedded: Regex,
    order: Regex,
    yes_no: Regex,
    has_end: Regex,
}

static P: LazyLock<Punctuation> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("NePunctuation.{n}"));
    Punctuation {
        question: p("QUESTION"),
        embedded: p("EMBEDDED"),
        order: p("ORDER"),
        yes_no: p("YES_NO"),
        has_end: p("HAS_END"),
    }
});

/// "?" or the danda at the end of a sentence that has no mark.
pub fn restore(ne: &str) -> String {
    let t = j::trim(ne);
    let devanagari = |c: char| ('\u{0900}'..='\u{097F}').contains(&c);
    if t.is_empty() || j::is_match(&P.has_end, t) || !t.chars().any(devanagari) {
        return ne.to_string();
    }
    // whoever writes marks has set the stops
    if j::is_match(&MARK, t) {
        return end(t);
    }
    super::ne_stops::split(t)
        .iter()
        .map(|s| end(s))
        .collect::<Vec<_>>()
        .join(" ")
}

static MARK: LazyLock<Regex> = LazyLock::new(|| tables::pattern("NePunctuation.MARK"));

fn end(s: &str) -> String {
    let asks = !j::is_match(&P.order, s)
        && (j::is_match(&P.yes_no, s)
            || (j::is_match(&P.question, s) && !j::is_match(&P.embedded, s)));
    format!("{s}{}", if asks { "?" } else { "।" })
}
