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
        }
        sb.push(c);
    }
    sb
}

pub fn is_match(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

/// First match as text.
pub fn find<'a>(r: &Regex, s: &'a str) -> Option<&'a str> {
    r.find(s).ok().flatten().map(|m| m.as_str())
}

/// Group text, "" when the group did not take part (as Java/.NET give it).
pub fn group<'a>(c: &Captures<'a>, i: usize) -> &'a str {
    c.get(i).map(|m| m.as_str()).unwrap_or("")
}

/// Replaces every match with what `f` returns.
pub fn replace_all_with(r: &Regex, s: &str, mut f: impl FnMut(&Captures) -> String) -> String {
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
