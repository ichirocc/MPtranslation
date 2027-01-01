//! ViNames: the people named in a Vietnamese sentence (bà Yamada, Yamada san). The rows know a
//! person by the bare word (bà ngất năm phút rồi), so a text is read without its names, and each
//! name goes back to where its person is said first.
use super::tables;
use crate::check::jregex as j;
use fancy_regex::{Captures, Regex};
use std::collections::HashSet;
use std::sync::LazyLock;

static SMALL: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.SMALL"));
static SAN: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.SAN"));
static NAMED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.NAMED"));
static BEFORE_CALL: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.BEFORE_CALL"));
static OTHER_CALL: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.OTHER_CALL"));
static HELP_ME: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.HELP_ME"));
static ASKS_ANOTHER: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.ASKS_ANOTHER"));
static ASKED_IF: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.ASKED_IF"));
static INVITED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViNames.INVITED"));

/// `rules` of a text with names in it
pub fn read(text: &str, rules: impl Fn(&str) -> String) -> String {
    let mut t = spelled(text);
    if unnamed(&t).is_some_and(|u| !u.others) {
        t = called_first(&HELP_ME, &t, said_first);
    }
    let Some(u) = unnamed(&t) else {
        return rules(&t);
    };
    let r = read_bare(t, &u, &rules);
    if j::is_match(&OTHER_CALL, &r) {
        return r;
    }
    let r = called_first(&ASKED_IF, &r, |c| format!("{} thì ", said_first(c)));
    called_first(&INVITED, &r, |c| match c.get(4) {
        Some(_) => "mời ".to_string(),
        None => format!("mời {} ", j::group(c, 2).to_lowercase()),
    })
}

fn read_bare(t: String, u: &Unnamed, rules: &impl Fn(&str) -> String) -> String {
    if u.unclear {
        return as_named(&t, rules);
    }
    let mut r = rules(&u.text);
    if r == u.text {
        return t;
    }
    for n in &u.names {
        // Yamada san may be a man: no bà is left behind
        let again = n.san && !u.more;
        let Some(mut at) = said(&n.who, &r, 0) else {
            // đi ngủ thôi bà, con xin phép thay tã cho bà nhé: the rows leave out the one spoken to
            if !u.called {
                let named = as_named(&t, rules);
                if named != t {
                    return named;
                }
            }
            if u.names.len() > 1 || u.others || !r.contains(' ') {
                return t;
            }
            let who = if n.san {
                String::new()
            } else {
                capital(&n.who)
            };
            return format!("{who}{} ơi, {}", n.name, small(&r));
        };
        loop {
            let rest = r[at..].strip_prefix(" ấy").unwrap_or(&r[at..]);
            let head = &r[..if n.san { at - n.who.len() } else { at }];
            let from = head.len() + n.name.len();
            r = format!("{head}{}{rest}", n.name);
            match said(&n.who, &r, from) {
                Some(next) if again => at = next,
                _ => break,
            }
        }
    }
    r
}

/// bà Yamada ơi, có gì thì gọi con nhé: the person of the first match is called before what is
/// asked of her
fn called_first(asked: &Regex, t: &str, what: impl Fn(&Captures<'_, str>) -> String) -> String {
    let Some(c) = j::captures(asked, t) else {
        return t.to_string();
    };
    let m = c.get(0).expect("a match");
    let who = match c.get(4) {
        Some(san) => san.as_str().to_string(),
        None => capital(j::group(&c, 2)) + j::group(&c, 3),
    };
    format!("{}{who} ơi, {}{}", &t[..m.start()], what(&c), &t[m.end()..])
}

/// what is said before the person, no longer the beginning of the sentence
fn said_first(c: &Captures<'_, str>) -> String {
    let what = j::group(c, 1);
    let name = j::captures(&NAMED, what)
        .is_some_and(|n| n.get(0).expect("a match").start() == 0 && n.get(3).is_some());
    if name {
        what.to_string()
    } else {
        small(what)
    }
}

/// the rules with the names left in, or the text itself when that breaks a name (cẩn thận kẻo ngã Yamada)
fn as_named(t: &str, rules: &impl Fn(&str) -> String) -> String {
    let named = rules(t);
    for c in NAMED.captures_iter(t).flatten() {
        let who = j::group(&c, 0);
        let kept = named.contains(who)
            || c.get(3).is_none() && (named.contains(&capital(who)) || named.contains(&small(who)));
        if !kept {
            return t.to_string();
        }
    }
    named
}

fn capital(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn small(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// names in small letters (the speech model writes no others) get their capital, and what was
/// heard for san is written san
fn spelled(t: &str) -> String {
    let t = j::replace_all_with(&SMALL, t, |c| {
        let name: Vec<String> = j::group(c, 2).split(' ').map(capital).collect();
        format!("{}{}", j::group(c, 1), name.join(" "))
    });
    j::replace_all_with(&SAN, &t, |c| format!("{} san", capital(j::group(c, 1))))
}

/// the end of the first `word` said in `t` at or after `from`
fn said(word: &str, t: &str, from: usize) -> Option<usize> {
    let letter = |c: Option<char>| c.is_some_and(super::capitals::letter);
    t[from..].char_indices().find_map(|(i, _)| {
        let i = from + i;
        let mut rest = t[i..].chars();
        let same = |w: char| {
            rest.next()
                .is_some_and(|c| c.to_lowercase().eq(w.to_lowercase()))
        };
        if letter(t[..i].chars().next_back()) || !word.chars().all(same) {
            return None;
        }
        let rest = rest.as_str();
        (!letter(rest.chars().next())).then_some(t.len() - rest.len())
    })
}

struct Named {
    who: String,
    /// " Yamada" goes behind who, "Yamada san" stands in its place
    name: String,
    san: bool,
}

/// a text without its names: bà Yamada tỉnh rồi, Yamada san tỉnh rồi are bà tỉnh rồi
pub struct Unnamed {
    pub text: String,
    names: Vec<Named>,
    ends: HashSet<usize>,
    unclear: bool,
    called: bool,
    more: bool,
    others: bool,
}

impl Unnamed {
    /// the first match of `r` that is not the person alone: that word is the one named (Bà =
    /// おばあさん, Bác ơi = すみません)
    pub fn captures(&self, r: &Regex) -> Option<Captures<'_, str>> {
        r.captures_iter(self.text.as_str()).flatten().find(|c| {
            let m = c.get(0).expect("a match");
            !self.ends.contains(&m.end()) && !m.as_str().ends_with(" ơi")
        })
    }
}

/// None when nobody is named
pub fn unnamed(t: &str) -> Option<Unnamed> {
    let all: Vec<_> = NAMED.captures_iter(t).flatten().collect();
    if all.is_empty() {
        return None;
    }
    let bare = |w: &str| said(w, t, 0).is_some();
    let titled = |w: &str| {
        all.iter()
            .any(|c| c.get(1).is_some_and(|m| m.as_str().to_lowercase() == w))
    };
    let man = bare("ông") && !bare("bà");
    let stand_in = match (man && !titled("ông") || titled("bà"), titled("ông")) {
        (true, true) => "cụ",
        (true, false) => "ông",
        _ => "bà",
    };
    let others = j::is_match(&OTHER_CALL, t);
    let mut u = Unnamed {
        text: String::with_capacity(t.len()),
        names: Vec::new(),
        ends: HashSet::new(),
        unclear: j::is_match(&ASKS_ANOTHER, t),
        called: false,
        more: bare(stand_in),
        others,
    };
    let mut last = 0;
    for c in &all {
        let m = c.get(0).expect("a match");
        let san = c.get(3).is_some();
        let who = if san {
            stand_in.to_string()
        } else {
            j::group(c, 1).to_lowercase()
        };
        let name = j::group(c, if san { 3 } else { 2 });
        match u.names.iter().find(|n| n.who == who) {
            Some(had) => u.unclear |= had.name != name,
            None => {
                // bà ơi, bà Yamada đâu rồi: two people
                u.unclear |= said(&who, &t[..m.start()], 0).is_some();
                u.names.push(Named {
                    who: who.clone(),
                    name: name.to_string(),
                    san,
                });
            }
        }
        if san {
            u.text.push_str(&t[last..m.start()]);
            let head = u.text.trim_end_matches(j::space);
            let begins = u.text.is_empty()
                || head.ends_with(['.', '!', '?'])
                || u.text[head.len()..].contains('\n');
            let word = if begins { capital(&who) } else { who.clone() };
            u.text.push_str(&word);
        } else {
            u.text.push_str(&t[last..c.get(1).expect("a title").end()]);
        }
        u.ends.insert(u.text.len());
        u.called = !others
            && (m.start() == 0
                || j::is_match(&BEFORE_CALL, &t[..m.start()])
                    && t[m.end()..]
                        .chars()
                        .all(|c| j::space(c) || matches!(c, '.' | '!' | '?' | '…')));
        last = m.end();
    }
    u.text.push_str(&t[last..]);
    Some(u)
}
