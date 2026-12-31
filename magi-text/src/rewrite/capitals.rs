//! ViCapitals: the capital letters of names and places, put back into Vietnamese that has none,
//! as speech recognition may write it. The model reads them as the words they also are (chị lan
//! ơi as お姉さん, từ hồ chí minh as "from Minnesota").
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

static RULES: LazyLock<(Vec<Regex>, j::Near)> = LazyLock::new(|| {
    let p = |n: &str| tables::text(&format!("ViCapitals.{n}"));
    let mut v: Vec<&str> = ["PLACES", "CONTINENTS", "PLACES_AFTER", "HUE", "COUNTRY"]
        .into_iter()
        .map(p)
        .collect();
    v.extend(tables::list("ViCapitals.names"));
    v.push(p("OWN_NAME"));
    let near = j::Near::new(v.iter().copied());
    (v.into_iter().map(j::p).collect(), near)
});

/// `t` with the capitals of its names and places.
pub fn restore(t: &str) -> String {
    let (rules, near) = &*RULES;
    near.fold(rules, t, |r, t| capitals(r, &t))
}

/// A letter as the Java sees one, a `char` at a time: half of a character outside the BMP is none.
pub(super) fn letter(c: char) -> bool {
    (c as u32) < 0x1_0000 && c.is_alphabetic()
}

/// A capital for every word of what `r` finds, or of its group "name".
fn capitals(r: &Regex, t: &str) -> String {
    let named = r.capture_names().flatten().any(|n| n == "name");
    let mut out = String::with_capacity(t.len() + 4);
    let mut done = 0;
    for c in r.captures_iter(t).flatten() {
        let Some(m) = (if named { c.name("name") } else { c.get(0) }) else {
            continue;
        };
        out.push_str(&t[done..m.start()]);
        let mut before = t[..m.start()].chars().next_back();
        for x in m.as_str().chars() {
            if letter(x) && !before.is_some_and(letter) {
                out.extend(x.to_uppercase());
            } else {
                out.push(x);
            }
            before = Some(x);
        }
        done = m.end();
    }
    out.push_str(&t[done..]);
    out
}

#[cfg(test)]
mod outside_the_bmp {
    #[test]
    fn a_letter_after_a_character_outside_the_bmp_starts_a_word() {
        assert_eq!(
            super::restore("tôi tên là trầ𠮷n văn đức"),
            "tôi tên là Trầ𠮷N Văn Đức"
        );
    }
}
