//! NeStops: the stop between two Nepali sentences said in one breath, which speech recognition
//! leaves out (अक्सिजन सकियो छिटो ल्याउनुहोस् was read as "if the oxygen runs out, bring it early").
//! A finite verb ends a clause; the stop is only set when a request, a first person or another
//! short clause of its own follows, and in a long speech after every finite verb.
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

struct Tables {
    break_: Regex,
    open: Regex,
    whether: Regex,
    polite_request: Regex,
    finite: Regex,
    no_verb: Regex,
    tag: Regex,
    goes_on: Regex,
    unit: Regex,
    asks: Regex,
    asked: Regex,
    which: Regex,
    that_one: Regex,
    object_follows: Regex,
    so_long: Regex,
    lasted: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let t = |n: &str| {
        tables::text(match n {
            "FINITE" => "NeStops.FINITE",
            "NO_VERB" => "NeStops.NO_VERB",
            "TAG" => "NeStops.TAG",
            "GOES_ON" => "NeStops.GOES_ON",
            _ => "NeStops.UNIT",
        })
    };
    let p = |n: &str| tables::pattern(&format!("NeStops.{n}"));
    Tables {
        break_: p("BREAK"),
        open: p("OPEN"),
        whether: p("WHETHER"),
        polite_request: p("POLITE_REQUEST"),
        finite: j::full(t("FINITE")),
        no_verb: j::full(t("NO_VERB")),
        tag: j::full(t("TAG")),
        goes_on: j::full(t("GOES_ON")),
        unit: j::full(t("UNIT")),
        asks: p("ASKS"),
        asked: p("ASKED"),
        which: p("WHICH"),
        that_one: p("THAT_ONE"),
        object_follows: p("OBJECT_FOLLOWS"),
        so_long: p("SO_LONG"),
        lasted: p("LASTED"),
    }
});

/// From this many words on a text is a long speech in one breath.
const LONG: usize = 22;
/// The words of the shortest piece that can be read alone.
const SHORTEST: usize = 3;

/// The sentences of `ne`, a text without any mark.
pub fn split(ne: &str) -> Vec<String> {
    let clear = clear(ne);
    if words(ne).len() < LONG {
        return clear;
    }
    let mut all = Vec::new();
    for s in &clear {
        let w = words(s);
        let mut from = 0;
        let mut i = SHORTEST - 1;
        while i + SHORTEST <= w.len() {
            if i + 1 >= from + SHORTEST && ends(&w, from, i) {
                all.push(w[from..=i].join(" "));
                from = i + 1;
            }
            i += 1;
        }
        all.push(w[from..].join(" "));
    }
    all
}

/// Splits at Java's `\s+`.
pub fn words(s: &str) -> Vec<&str> {
    s.split([' ', '\t', '\n', '\u{B}', '\u{C}', '\r'])
        .filter(|w| !w.is_empty())
        .collect()
}

/// Does a sentence that began at `from` end with word `i`?
fn ends(w: &[&str], from: usize, i: usize) -> bool {
    let t = &*T;
    let is = j::is_match;
    let mut verb = i;
    while verb > from
        && (is(&t.tag, w[verb]) || (w[verb] == "न" && is(&t.polite_request, w[verb - 1])))
    {
        verb -= 1;
    }
    if !is(&t.finite, w[verb])
        || is(&t.no_verb, w[verb])
        || is(&t.goes_on, w[i + 1])
        || (w[i] == "छ" && is(&t.unit, w[i + 1]))
        // लागेको छ कि छैन जाँच गर्नुहोस्: whether or not
        || (verb > 0 && w[verb - 1] == "कि")
    {
        return false;
    }
    // जब मास्क भिज्छ: when it gets wet
    for k in (from..verb).rev() {
        if is(&t.finite, w[k]) {
            break;
        }
        if matches!(w[k], "जब" | "यदि") {
            return false;
        }
    }
    let said = w[from..=i].join(" ");
    let next = |n: usize| w[i + 1..w.len().min(i + n)].join(" ");
    if is(&t.so_long, &said) && is(&t.lasted, &next(12)) {
        return false;
    }
    let next = next(5);
    !is(&t.object_follows, &said)
        && !(is(&t.asks, &said) && is(&t.asked, &next))
        && !(is(&t.which, &said) && is(&t.that_one, &next))
}

fn clear(ne: &str) -> Vec<String> {
    let t = &*T;
    for c in t.break_.captures_iter(ne).flatten() {
        let Some(end) = c.get(1).or_else(|| c.get(2)).map(|m| m.end()) else {
            continue;
        };
        let first = &ne[..end];
        if (!first.contains(' ') && !j::is_match(&t.polite_request, first))
            || j::is_match(&t.open, first)
            || whether(ne, first.rfind(' ').map_or(0, |i| i + 1), end)
        {
            continue;
        }
        let mut all = clear(first);
        all.extend(clear(&ne[c.get(0).map_or(end, |m| m.end())..]));
        return all;
    }
    vec![ne.to_string()]
}

/// Is the word from `start` to `end` one of the two verbs of a "whether or not"?
fn whether(ne: &str, start: usize, end: usize) -> bool {
    T.whether
        .find_iter(ne)
        .flatten()
        .any(|m| m.start() <= start && m.end() >= end)
}
