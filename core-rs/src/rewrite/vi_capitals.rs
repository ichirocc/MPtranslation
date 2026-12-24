//! ViCapitals: the capital letters of names and places, put back into Vietnamese that has
//! none (the Vietnamese speech model writes small letters only): chị lan ơi -> chị Lan ơi, ở
//! hải phòng -> ở Hải Phòng, tiếng nhật -> tiếng Nhật. The patterns come from the Android
//! class, those built from the names of people too (`ViCapitals.NAMES0` ...).
use super::tables;
use fancy_regex::Regex;
use std::sync::LazyLock;

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let mut names: Vec<String> = ["PLACES", "CONTINENTS", "PLACES_AFTER", "HUE", "COUNTRY"]
        .iter()
        .map(|n| format!("ViCapitals.{n}"))
        .collect();
    let mut i = 0;
    while tables::has(&format!("ViCapitals.NAMES{i}")) {
        names.push(format!("ViCapitals.NAMES{i}"));
        i += 1;
    }
    names.push("ViCapitals.OWN_NAME".to_string());
    names.iter().map(|n| tables::pattern(n)).collect()
});

/// `t` with the capitals of its names and places.
pub fn restore(t: &str) -> String {
    PATTERNS.iter().fold(t.to_string(), |s, p| capitals(p, &s))
}

/// A capital for every word of what `p` finds, or of its group "name".
fn capitals(p: &Regex, t: &str) -> String {
    let named = p.capture_names().any(|n| n == Some("name"));
    let mut ranges = Vec::new();
    for c in p.captures_iter(t).flatten() {
        let m = if named { c.name("name") } else { c.get(0) };
        if let Some(m) = m {
            ranges.push((m.start(), m.end()));
        }
    }
    if ranges.is_empty() {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len());
    let mut before_letter = false;
    let mut r = 0;
    for (i, ch) in t.char_indices() {
        while r < ranges.len() && ranges[r].1 <= i {
            r += 1;
        }
        let inside = r < ranges.len() && ranges[r].0 <= i;
        let letter = ch.is_alphabetic();
        if inside && letter && !before_letter {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        before_letter = letter;
    }
    out
}
