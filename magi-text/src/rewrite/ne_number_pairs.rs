//! NeNumberPairs: two number words of Nepali side by side, before ne_numbers: "two or three"
//! (दुई तीन मिनेट -> 2-3 मिनेट, read as "two people for three minutes"), and tens and ones said apart, of a
//! percentage only (नब्बे दुई प्रतिशत -> 92 प्रतिशत).
use super::ne_numbers::word;
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

struct Tables {
    pair: Regex,
    named: Regex,
    number_before: Regex,
    unit: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let n = |s: &str| format!("NeNumberPairs.{s}");
    Tables {
        pair: tables::pattern(&n("PAIR")),
        named: tables::pattern(&n("NAMED")),
        number_before: tables::pattern(&n("NUMBER_BEFORE")),
        unit: tables::pattern(&n("COUNTED")),
    }
});

pub fn write(t: &str) -> String {
    let (mut out, mut done, mut at) = (String::new(), 0, 0);
    while let Ok(Some(c)) = T.pair.captures_from_pos(t, at) {
        let (Some(first), Some(second)) = (c.get(1), c.get(2)) else {
            break;
        };
        let unit = j::group(&c, 3);
        let (x, y) = (value(first.as_str()), value(second.as_str()));
        let mut to = None;
        if x > 0 && y > 0 && !after(&t[done..first.start()]) {
            if range(x, y) && j::is_match(&T.unit, unit) {
                to = Some(format!("{x}-{y}"));
            } else if x >= 20 && x % 10 == 0 && y <= 9 && unit.starts_with("प्रतिशत")
            {
                to = Some((x + y).to_string());
            }
        }
        match to {
            Some(to) => {
                out += &t[done..first.start()];
                out += &to;
                done = second.end();
                at = done;
            }
            None => at = first.end(),
        }
    }
    out + &t[done..]
}

/// एक दुई तीन: counting, or read one by one
fn after(front: &str) -> bool {
    j::is_match(&T.named, front)
        || j::captures(&T.number_before, front).is_some_and(|c| value(j::group(&c, 1)) >= 0)
}

/// What people say for "about": the next number, 5-7, 2-4, or in fives and tens (10-15, 20-30).
fn range(x: i64, y: i64) -> bool {
    y == x + 1
        || matches!((x, y), (5, 7) | (2, 4) | (10, 12))
        || x >= 10 && x % 5 == 0 && (y == x + 5 || y == x + 10 && x % 10 == 0)
}

fn value(s: &str) -> i64 {
    if s.len() <= 3 && !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
        return s.parse().unwrap_or(-1);
    }
    if s == "शून्य" {
        return 0;
    }
    word(s).unwrap_or(-1)
}
