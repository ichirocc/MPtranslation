//! java.util.regex patterns with the same meaning in Rust (port of MagiCheck's JRegex).
//!
//! The pattern strings are copied from the Java sources unchanged; only what
//! differs is rewritten: Java's `\d`, `\s`, `\S`, `\D` are ASCII-only, and
//! Java's `$` also matches before a final line break.
use fancy_regex::{Captures, Regex};
use std::sync::Mutex;

const SPACE: &str = r"\x20\t\n\x0B\x0C\r";

/// The patterns that could not be read (none, says the test `every_pattern_compiles`).
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Compiles a Java pattern. One that cannot be read finds nothing, as in the Android app
/// (Patterns.java): its rule is left out and the others of its table go on working.
pub fn p(java: &str) -> Regex {
    read(java).unwrap_or_else(|e| never(java, &e))
}

pub fn read(java: &str) -> Result<Regex, String> {
    Regex::new(&convert(java)?).map_err(|e| e.to_string())
}

fn never(java: &str, why: &str) -> Regex {
    eprintln!("rule left out, pattern not readable: {java}: {why}");
    if let Ok(mut r) = REFUSED.lock() {
        r.push(java.to_string());
    }
    Regex::new("(?!)").expect("a pattern that finds nothing")
}

/// What `p` could not read so far (for the tests).
pub fn refused() -> Vec<String> {
    REFUSED.lock().map(|r| r.clone()).unwrap_or_default()
}

fn convert(java: &str) -> Result<String, String> {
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
                        if in_class {
                            return Err("\\D in a class".to_string());
                        }
                        sb.push_str("[^0-9]")
                    }
                    'S' => {
                        if in_class {
                            return Err("\\S in a class".to_string());
                        }
                        sb.push_str("[^");
                        sb.push_str(SPACE);
                        sb.push(']');
                    }
                    'w' | 'W' | 'b' | 'B' => return Err(format!("unported escape \\{n}")),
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
        if c == '[' && !in_class && it.clone().take(5).eq(r"\s\S]".chars()) {
            // any character, a line break too
            sb.push_str("(?s:.)");
            it.nth(4);
            continue;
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
    Ok(sb)
}

#[test]
fn java_only_syntax() {
    assert!(is_match(&p(r"^(?:\Qके.सी.\E|x)$"), "के.सी."));
    assert!(!is_match(&p(r"^(?:\Qके.सी.\E|x)$"), "केxसीx"));
    assert!(is_match(&p("a(?= b)?(?= c)"), "a c"));
    assert!(is_match(&p(r"^a[\s\S]*b$"), "a\n b"));
}

/// One bad row of a table: that row finds nothing, those beside it still do.
#[test]
fn unreadable_pattern_leaves_out_one_rule() {
    for bad in ["(unreadable", r"\bunreadable", r"[\Sunreadable]"] {
        assert!(read(bad).is_err());
        let table = [p("a"), p(bad), p("b")];
        let found: Vec<bool> = table
            .iter()
            .map(|r| is_match(r, "ab (unreadable"))
            .collect();
        assert_eq!(found, [true, false, true]);
        assert_eq!(replace_java(&table[1], "ab", "$1", 0), "ab");
        assert!(refused().iter().any(|r| r == bad));
        assert!(!is_match(&full(bad), "unreadable"));
    }
}

/// Compiles a Java pattern for `Matcher.matches()`: the whole text must match.
pub fn full(java: &str) -> Regex {
    convert(java)
        .and_then(|c| Regex::new(&format!("\\A(?:{c})\\z")).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| never(java, &e))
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
                        return group(c, 0).to_string(); // no such replacement: as it was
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
                    if g >= groups {
                        return group(c, 0).to_string();
                    }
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
