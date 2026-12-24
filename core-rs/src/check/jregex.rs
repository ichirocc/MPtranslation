//! java.util.regex patterns with the same meaning in Rust (port of MagiCheck's JRegex).
//!
//! The pattern strings are copied from the Java sources unchanged; only what
//! differs is rewritten: Java's `\d`, `\s`, `\S`, `\D` are ASCII-only, and
//! Java's `$` also matches before a final line break.
use fancy_regex::{Captures, Regex};

const SPACE: &str = r"\x20\t\n\x0B\x0C\r";

/// Compiles a Java pattern. Panics on a pattern error (all patterns are constants).
pub fn p(java: &str) -> Regex {
    Regex::new(&convert(java)).unwrap_or_else(|e| panic!("bad pattern {java}: {e}"))
}

pub fn convert(java: &str) -> String {
    let mut sb = String::with_capacity(java.len() + 16);
    let mut in_class = false;
    // where the open groups begin in sb, and whether they are lookarounds
    let mut groups: Vec<(usize, bool)> = Vec::new();
    let mut it = java.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                match n {
                    'd' => sb.push_str(if in_class { "0-9" } else { "[0-9]" }),
                    's' => {
                        if in_class {
                            sb.push_str(SPACE)
                        } else {
                            sb.push('[');
                            sb.push_str(SPACE);
                            sb.push(']');
                        }
                    }
                    'D' => {
                        assert!(!in_class, "\\D in a class: {java}");
                        sb.push_str("[^0-9]")
                    }
                    'S' => {
                        assert!(!in_class, "\\S in a class: {java}");
                        sb.push_str("[^");
                        sb.push_str(SPACE);
                        sb.push(']');
                    }
                    'w' | 'W' | 'b' | 'B' => panic!("unported escape \\{n}: {java}"),
                    'u' => {
                        // \uXXXX -> \x{XXXX}
                        let hex: String = (0..4).filter_map(|_| it.next()).collect();
                        sb.push_str("\\x{");
                        sb.push_str(&hex);
                        sb.push('}');
                    }
                    'p' | 'P' if it.peek() == Some(&'{') => {
                        // \p{IsHan} (Java: script or binary property) -> \p{Han}
                        it.next();
                        let name: String = it.by_ref().take_while(|&c| c != '}').collect();
                        sb.push('\\');
                        sb.push(n);
                        sb.push('{');
                        sb.push_str(name.strip_prefix("Is").unwrap_or(&name));
                        sb.push('}');
                    }
                    // \Q...\E: as written
                    'Q' => {
                        let rest: String = it.clone().collect();
                        let text = rest.split("\\E").next().unwrap_or("");
                        sb.push_str(&quote(text));
                        it.nth(text.chars().count() + 1);
                    }
                    _ => {
                        sb.push('\\');
                        sb.push(n);
                    }
                }
                continue;
            }
        }
        if c == '[' && !in_class {
            in_class = true;
        } else if c == ']' && in_class {
            in_class = false;
        } else if c == '$' && !in_class {
            sb.push_str(r"(?=\n?\z)");
            continue;
        } else if c == '(' && !in_class {
            let next: String = it.clone().take(3).collect();
            let look = ["?=", "?!", "?<=", "?<!"]
                .iter()
                .any(|l| next.starts_with(l));
            groups.push((sb.len(), look));
        } else if c == ')' && !in_class {
            // (?= ...)? asks for nothing, and fancy-regex refuses it
            if let (Some((start, true)), Some('?')) = (groups.pop(), it.peek()) {
                sb.truncate(start);
                it.next();
                continue;
            }
        }
        sb.push(c);
    }
    sb
}

#[test]
fn java_only_syntax() {
    assert!(is_match(&p(r"^(?:\Qके.सी.\E|x)$"), "के.सी."));
    assert!(!is_match(&p(r"^(?:\Qके.सी.\E|x)$"), "केxसीx"));
    assert!(is_match(&p("a(?= b)?(?= c)"), "a c"));
}

/// Compiles a Java pattern for `Matcher.matches()`: the whole text must match.
pub fn full(java: &str) -> Regex {
    Regex::new(&format!("\\A(?:{})\\z", convert(java)))
        .unwrap_or_else(|e| panic!("bad pattern {java}: {e}"))
}

/// Compiles a Java pattern for `Matcher.lookingAt()`: a match at the start of the text.
pub fn ahead(java: &str) -> Regex {
    p(&format!("^(?:{java})"))
}

pub fn captures<'a>(r: &Regex, s: &'a str) -> Option<Captures<'a, str>> {
    r.captures(s).ok().flatten()
}

/// Group text by the name of the group.
pub fn named<'a>(c: &Captures<'a, str>, name: &str) -> Option<&'a str> {
    c.name(name).map(|m| m.as_str())
}

pub fn is_match(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

/// First match as text.
pub fn find<'a>(r: &Regex, s: &'a str) -> Option<&'a str> {
    r.find(s).ok().flatten().map(|m| m.as_str())
}

/// Group text, "" when the group did not take part (as Java/.NET give it).
pub fn group<'a>(c: &Captures<'a, str>, i: usize) -> &'a str {
    c.get(i).map(|m| m.as_str()).unwrap_or("")
}

/// Replaces every match with what `f` returns.
pub fn replace_all_with(r: &Regex, s: &str, mut f: impl FnMut(&Captures<str>) -> String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for c in r.captures_iter(s).flatten() {
        let m = c.get(0).unwrap();
        out.push_str(&s[last..m.start()]);
        out.push_str(&f(&c));
        last = m.end();
    }
    out.push_str(&s[last..]);
    out
}

/// Matcher.replaceAll(replacement) / replaceFirst (`limit` 1): `$n` is group n (Java reads
/// digits while the number names a group; a group that took no part adds nothing) and a
/// backslash takes the next character as it is.
pub fn replace_java(r: &Regex, s: &str, repl: &str, limit: usize) -> String {
    let groups = r.captures_len();
    let mut n = 0;
    replace_all_with(r, s, |c| {
        n += 1;
        if limit != 0 && n > limit {
            return c.get(0).unwrap().as_str().to_string();
        }
        let mut out = String::new();
        let mut it = repl.chars().peekable();
        while let Some(ch) = it.next() {
            match ch {
                '\\' => {
                    if let Some(x) = it.next() {
                        out.push(x);
                    }
                }
                '$' => {
                    let Some(d) = it.peek().and_then(|d| d.to_digit(10)) else {
                        panic!("bad replacement {repl}");
                    };
                    it.next();
                    let mut g = d as usize;
                    while let Some(d) = it.peek().and_then(|d| d.to_digit(10)) {
                        let next = g * 10 + d as usize;
                        if next >= groups {
                            break;
                        }
                        g = next;
                        it.next();
                    }
                    assert!(g < groups, "no group {g} in {repl}");
                    out.push_str(group(c, g));
                }
                _ => out.push(ch),
            }
        }
        out
    })
}

/// Replaces matches with a literal string (`limit` 0 = all).
pub fn replace(r: &Regex, s: &str, with: &str, limit: usize) -> String {
    let mut n = 0;
    replace_all_with(r, s, |c| {
        n += 1;
        if limit == 0 || n <= limit {
            with.to_string()
        } else {
            c.get(0).unwrap().as_str().to_string()
        }
    })
}

/// String.trim(): only characters up to U+0020.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

pub fn blank(s: &str) -> bool {
    trim(s).is_empty()
}

/// Pattern.quote
pub fn quote(s: &str) -> String {
    fancy_regex::escape(s).into_owned()
}

/// String.split(regex) as Java does it: trailing empty strings removed, no
/// leading empty string for a zero-width match at the start.
pub fn split<'a>(s: &'a str, r: &Regex) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut last = 0;
    for m in r.find_iter(s).flatten() {
        // Java 8+: a zero-width match at the very start gives no leading empty string.
        if m.end() == 0 {
            continue;
        }
        parts.push(&s[last..m.start()]);
        last = m.end();
    }
    parts.push(&s[last..]);
    while parts.len() > 1 && parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    if parts.len() == 1 && parts[0].is_empty() && !s.is_empty() {
        parts.clear();
    }
    parts
}

pub fn nfc(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfc().collect()
}

pub fn nfkc(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfkc().collect()
}

/// Lenient key for containment: NFKC and candrabindu treated as anusvara.
pub fn canon(s: &str) -> String {
    nfkc(s).replace('ँ', "ं")
}
