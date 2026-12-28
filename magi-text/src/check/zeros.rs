//! A slip in the count of zeros put right (NumberRepair.java of magi.511): 50万人 written
//! ५० लाख, ten times too much, becomes ५ लाख. Only when one number of the Japanese is gone and
//! one that differs in its last zeros alone stands in its place, and nothing is wrong after it.
//! A number before a unit of measure is left: 1000ミリリットル written १ लिटर is right.
use super::jregex::{self as j, p};
use super::numbers;
use super::{Issue, Kind};
use fancy_regex::Regex;
use std::sync::LazyLock;

/// a run of digits as `numbers::of` reads it (a comma before 3 digits groups)
static RUN: LazyLock<Regex> = LazyLock::new(|| p("[0-9०-९]+(?:,(?=[0-9०-९]{3})[0-9०-९]+)*"));
static SCALE: LazyLock<Regex> = LazyLock::new(|| {
    p("^\\s*(?:सय|हजार|लाख|करोड|अर्ब|खर्ब|मिलियन|बिलियन)(?![\\u0900-\\u0963\\u0966-\\u097F])")
});
static UNIT: LazyLock<Regex> = LazyLock::new(|| {
    p("(?i)^[\\s-]*(?:किलो|केजी|के\\.?जी|ग्राम|मिलि|मि\\.|लिटर|लीटर|मिटर|मीटर|सेन्टि|सेमी|से\\.|टन|माइक्रो|दशक|शताब्दी|(?:kg|g|mg|µg|mcg|km|m|cm|mm|l|ml|dl|cc|t)(?![a-z]))")
});
const SCALES: [(&str, u64); 4] = [
    ("अर्ब", 1_000_000_000),
    ("करोड", 10_000_000),
    ("लाख", 100_000),
    ("हजार", 1_000),
];

/// `out` with the number as it was said, or None when that is not what is wrong, or when more
/// is. `small`: numbers under five digits too (a setting of the Android app, off there).
pub fn repair(src: &str, out: &str, small: bool) -> Option<String> {
    let fixed = replaced(out, &super::validate_ja_to_ne(src, out, &[]), small)?;
    let after = super::validate_ja_to_ne(src, &fixed, &[]);
    (super::hard_count(&after) == 0).then_some(fixed)
}

/// NumberRepair.repair: `out` with its one wrong number as it was said, not checked again.
pub fn replaced(out: &str, issues: &[Issue], small: bool) -> Option<String> {
    let of = |k: Kind| issues.iter().filter(move |i| i.kind == k);
    let (mut lost, mut added) = (of(Kind::NUMBER_LOST), of(Kind::NUMBER_ADDED));
    let (gone, new) = (lost.next()?, added.next()?);
    if lost.next().is_some() || added.next().is_some() || !gone.hard {
        return None;
    }
    let (lost, added) = (gone.detail.as_deref()?, new.detail.as_deref()?);
    let whole = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let same = lost != added && significant(lost) == significant(added);
    if !whole(lost) || !whole(added) || !same || !small && lost.len() < 5 {
        return None;
    }
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit() || is_devanagari(c));
    let mut at = None;
    for m in RUN.find_iter(out).flatten() {
        let mut before = out[..m.start()].chars().rev();
        // the decimals of a number seen already
        if before.next() == Some('.') && digit(before.next()) {
            continue;
        }
        let mut to = m.end();
        let mut after = out[to..].chars();
        let decimal = after.next() == Some('.') && digit(after.next());
        if decimal {
            let rest = &out[to + 1..];
            to += 1 + rest.find(|c| !digit(Some(c))).unwrap_or(rest.len());
        }
        let scale = SCALE.find(&out[to..]).ok().flatten();
        let scaled = scale.is_some();
        let read = match scale {
            Some(s) => {
                to += s.end();
                numbers::of(&out[m.start()..to])
            }
            None if decimal => continue,
            None => vec![value(m.as_str())],
        };
        if read != [added] {
            continue;
        }
        // twice there: which one is not known
        if at.is_some() || j::is_match(&UNIT, &out[to..]) {
            return None;
        }
        at = Some((m.start(), to, scaled));
    }
    let (from, to, scaled) = at?;
    let number = if scaled {
        with_scale(lost)
    } else {
        devanagari(lost)
    };
    Some(format!("{}{number}{}", &out[..from], &out[to..]))
}

/// 500000 -> ५ लाख, 85000000 -> ८.५ करोड, 45000 -> ४५ हजार; digits alone when it is no round
/// number of a scale.
fn with_scale(digits: &str) -> String {
    let Some(v) = digits.parse::<u64>().ok().filter(|_| digits.len() <= 15) else {
        return devanagari(digits);
    };
    for (name, unit) in SCALES {
        if v < unit || v % (unit / 10) != 0 {
            continue;
        }
        let number = match v % unit / (unit / 10) {
            0 => format!("{}", v / unit),
            tenths => format!("{}.{tenths}", v / unit),
        };
        return format!("{} {name}", devanagari(&number));
    }
    devanagari(digits)
}

fn significant(digits: &str) -> &str {
    digits.trim_start_matches('0').trim_end_matches('0')
}

fn is_devanagari(c: char) -> bool {
    ('०'..='९').contains(&c)
}

fn value(run: &str) -> String {
    let ascii = |c: char| match c {
        '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
        c => c,
    };
    let v: String = run.chars().filter(|c| *c != ',').map(ascii).collect();
    match v.trim_start_matches('0') {
        "" => "0".into(),
        t => t.into(),
    }
}

fn devanagari(digits: &str) -> String {
    let own = |c: char| match c.to_digit(10) {
        Some(d) => char::from_u32('०' as u32 + d).unwrap_or(c),
        None => c,
    };
    digits.chars().map(own).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NumberRepairTest.java, all of it.
    #[test]
    fn as_the_android_app() {
        for (ja, ne, want) in [
            (
                "850000000円です。",
                "८५००००००००० येन हो।",
                Some("८५००००००० येन हो।"),
            ),
            ("5000円です。", "५०० येन हो।", Some("५००० येन हो।")),
            ("5000円です。", "5,00,000 येन हो।", None),
            ("5000円です。", "50,000 येन हो।", Some("५००० येन हो।")),
            ("3時です。", "४ बजे हो।", None),
            ("5000円です。", "५००० येन हो।", None),
            (
                "人口は50万人です。",
                "जनसंख्या ५० लाख छ।",
                Some("जनसंख्या ५ लाख छ।"),
            ),
            (
                "費用は4万5千円です。",
                "खर्च ४५ लाख येन हो।",
                Some("खर्च ४५ हजार येन हो।"),
            ),
            (
                "売り上げは8億5000万円です。",
                "बिक्री ८.५ करोड येन हो।",
                Some("बिक्री ८५ करोड येन हो।"),
            ),
            (
                "売り上げは8500万円です。",
                "बिक्री ८५ करोड येन हो।",
                Some("बिक्री ८.५ करोड येन हो।"),
            ),
            (
                "給料は20万円です。",
                "तलब २० हजार येन हो।",
                Some("तलब २ लाख येन हो।"),
            ),
            ("人口は50万人です。", "जनसंख्या ५ लाख छ।", None),
            ("人口は50万人です。", "जनसंख्या ५ लाख ५० हजार छ।", None),
            ("人口は50万人です。", "जनसंख्या ६ लाख छ।", None),
            // the English scale words, and अर्ब
            (
                "人口は215万人です。",
                "जनसंख्या २१.५ मिलियन छ।",
                Some("जनसंख्या २१.५ लाख छ।"),
            ),
            ("人口は2150万人です。", "जनसंख्या २१.५ मिलियन छ।", None),
            ("人口は200万人です。", "जनसंख्या २ मिलियन छ।", None),
            ("人口は215万人です。", "जनसंख्या २२.५ मिलियन छ।", None),
            ("売り上げは12億円です。", "बिक्री १ अर्ब २० करोड येन हो।", None),
            (
                "売り上げは12億円です。",
                "बिक्री १२ अर्ब येन हो।",
                Some("बिक्री १.२ अर्ब येन हो।"),
            ),
            // the unit may have been changed, which is right
            ("水を1000ミリリットル飲みました。", "१ लिटर पानी पिएँ।", None),
            ("水を1000ミリリットル飲みました。", "1 L पानी पिएँ।", None),
            ("米を10000グラム買いました。", "१० किलो चामल किनेँ।", None),
        ] {
            assert_eq!(repair(ja, ne, true).as_deref(), want, "{ja} {ne}");
        }
        let (ja, ne) = ("人口は50万人です。", "जनसंख्या ५० लाख छ।");
        assert_eq!(repair(ja, ne, false).as_deref(), Some("जनसंख्या ५ लाख छ।"));
        assert_eq!(repair("5000円です。", "५०० येन हो।", false), None);
        let two = super::super::validate_ja_to_ne("5000と500", "५०० र ५०", &[]);
        assert_eq!(replaced("५०० र ५००", &two, true), None);
        assert_eq!(with_scale("123456"), "१२३४५६");
        assert_eq!(significant("8500"), "85");
        assert_eq!(value("८५,०००"), "85000");
        let v = numbers::of("३ खर्ब, २ बिलियन, अरब, १ अर्ब २० करोड ५ लाख");
        assert_eq!(v, ["300000000000", "2000000000", "1200500000"]);
        let right =
            super::super::validate_ja_to_ne("人口は2150万人です。", "जनसंख्या २१.५ मिलियन छ।", &[]);
        assert_eq!(super::super::hard_count(&right), 0);
    }

    /// Doses and what has another mistake stay as they are, for the check to mark.
    #[test]
    fn leaves_the_rest() {
        for (ja, ne) in [
            ("水分は10000ミリリットルです。", "पानी १०० लिटर हो।"),
            ("50万人が来ませんでした。", "५० लाख मानिस आए।"),
            ("50万人と20万人です。", "५० लाख र २० लाख मानिस।"),
        ] {
            assert_eq!(repair(ja, ne, false), None, "{ja}");
        }
    }
}
