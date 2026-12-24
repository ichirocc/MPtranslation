//! NeNumberNormalizer: Nepali number words in digits before ne -> ja (सत्तरी मिनेट -> 70 मिनेट,
//! सवा दुई बजे -> 2:15 बजे, अठतीस करोड -> 380000000), and a few set phrases beside numbers. The
//! model read सत्तरी as 77 or 17; it copies digits reliably. The phrase book, the glossary, the
//! model and the checks all read this text.
//!
//! Single digits alone stay words (छ is also "is"). Halves that are no clock time (साढे तीन
//! घण्टा, डेढ घण्टा) stay words too: the model reads them right.
use super::num::Num;
use super::tables;
use crate::check::jregex as j;
use crate::retry::java_is_whitespace;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

struct Tables {
    /// 1-99
    num: HashMap<&'static str, i64>,
    word_11_99: HashSet<&'static str>,
    units: Vec<&'static str>,
    hours: Vec<&'static str>,
    measures: Vec<&'static str>,
    pressure: Vec<&'static str>,
    every: HashSet<&'static str>,
    not_every: HashSet<&'static str>,
    you_ending: HashSet<&'static str>,
    answer: HashSet<&'static str>,
    first_person: HashSet<&'static str>,
    medicine: HashSet<&'static str>,
    point: HashSet<&'static str>,
    /// several hundred, about a hundred: not one hundred and ...
    many: HashSet<&'static str>,
    ending_on: Regex,
    endings: Vec<&'static str>,
    now: HashSet<&'static str>,
    before: HashSet<&'static str>,
    more: HashSet<&'static str>,
    time_ending: HashSet<&'static str>,
    ordinal: HashSet<&'static str>,
    after_ending: HashSet<&'static str>,
    p: HashMap<&'static str, Regex>,
}

/// The patterns of NeNumberNormalizer by name; `full` ones for Matcher.matches().
const PATTERNS: [&str; 21] = [
    "ONE_BY_ONE",
    "CALLED",
    "CALLS",
    "OTHER_WORD",
    "AMOUNT",
    "MEDICINE_WORD",
    "TAKE",
    "DOSE",
    "DOSE_UNIT",
    "ROOM",
    "PRICE",
    "HARDLY",
    "BODY",
    "NO_BODY",
    "NO_FEVER",
    "FEVER",
    "READING",
    "READING_NOW",
    "READ_THING",
    "COUNTED",
    "CLOCK",
];

static T: LazyLock<Tables> = LazyLock::new(|| {
    let n = |s: &str| format!("NeNumberNormalizer.{s}");
    let words = |s: &str| tables::words(&n(s));
    Tables {
        num: tables::numbers(&n("NUM")),
        word_11_99: words("WORD_11_99"),
        units: tables::list(&n("UNITS")),
        hours: tables::list(&n("HOURS")),
        measures: tables::list(&n("MEASURES")),
        pressure: tables::list(&n("PRESSURE")),
        every: words("EVERY"),
        not_every: words("NOT_EVERY"),
        you_ending: words("YOU_ENDING"),
        answer: words("ANSWER"),
        first_person: words("FIRST_PERSON"),
        medicine: words("MEDICINE"),
        point: words("POINT"),
        many: words("MANY"),
        ending_on: tables::pattern(&n("ENDING_ON")),
        endings: tables::list(&n("ENDINGS")),
        now: words("NOW"),
        before: words("BEFORE"),
        more: words("MORE"),
        time_ending: words("TIME_ENDING"),
        ordinal: words("ORDINAL"),
        after_ending: words("AFTER_ENDING"),
        p: PATTERNS
            .iter()
            .map(|&name| (name, tables::pattern(&n(name))))
            .chain([
                ("AND", j::full(tables::text(&n("AND")))),
                ("CLOCK_ALL", j::full(tables::text(&n("CLOCK")))),
            ])
            .collect(),
    }
});

const SCALES: [(&str, i64); 4] = [
    ("करोड", 10_000_000),
    ("लाख", 100_000),
    ("हजार", 1000),
    ("सय", 100),
];
/// Keeps an ending written on the last word of a number (2 हजार 11मा, 2 हजार 5 सयको) apart
/// while the number is read.
const HAIR: char = '\u{200A}';
const QUARTER: Num = Num { m: 25, s: 2 };

fn all_digits(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit())
}

fn p(name: &str) -> &'static Regex {
    &T.p[name]
}

fn found(name: &str, s: &str) -> bool {
    j::is_match(p(name), s)
}

/// One form for the spellings of a number word: long and short i, the nasal sign, ट्ठ and
/// ठ्ठ, न्नब्बे and नब्बे (पैंतीस, पैँतिस and पैतिस are all 35).
fn fold(t: &str) -> String {
    t.replace('ी', "ि")
        .replace('ई', "इ")
        .replace(['ँ', 'ं'], "")
        .replace("ठ्ठ", "ट्ठ")
        .replace("न्नब्बे", "नब्बे")
}

/// The value of a number word, None for any other word.
fn word(t: &str) -> Option<i64> {
    if let Some(&v) = T.num.get(t) {
        return Some(v);
    }
    if t.chars().count() > 20 {
        return None;
    }
    let f = fold(t);
    if T.word_11_99.contains(f.as_str()) {
        T.num.get(f.as_str()).copied()
    } else {
        None
    }
}

/// A plain number: a known word (1-99), up to 12 digits, or digits with a decimal part.
fn number(t: &str) -> Option<Num> {
    if let Some(v) = word(t) {
        return Some(Num::int(v));
    }
    if t.chars().count() > 15 {
        return None;
    }
    let ok = match t.split_once('.') {
        None => t.len() <= 12 && all_digits(t),
        Some((a, b)) => all_digits(a) && all_digits(b),
    };
    ok.then(|| Num::parse(t)).flatten()
}

fn scale(t: &str) -> i64 {
    SCALES.iter().find(|(w, _)| *w == t).map_or(0, |s| s.1)
}

/// दुईसय: a number with its scale written on.
fn attached(t: &str) -> Option<(Num, i64)> {
    let (u, v) = SCALES
        .iter()
        .find(|(u, _)| t.ends_with(u) && t.len() > u.len())?;
    Some((number(&t[..t.len() - u.len()])?, *v))
}

/// सवा +1/4, साढे +1/2, पौने -1/4: in quarters, 0 when not one of them.
fn fraction_quarters(t: &str) -> i64 {
    match t {
        "सवा" => 1,
        "साढे" | "साढ़े" | "साडे" => 2,
        "पौने" => -1,
        _ => 0,
    }
}

/// `n` and `q` quarters of `unit`: सवा दुई घण्टा -> 2 घण्टा 15 मिनेट, सवा दुई किलो -> 2.25 किलो.
/// A half only of a temperature. None for any other unit or number.
fn quarter(n: Num, q: i64, unit: Option<&str>) -> Option<String> {
    let unit = unit?;
    let hs = n.whole()?;
    if hs.len() > 3 || n.m <= 0 || (q == 2 && !unit.starts_with("डिग्री")) {
        return None;
    }
    if let Some(h) = T.hours.iter().find(|h| unit.starts_with(*h)) {
        let m = hs.parse::<i64>().ok()? * 60 + q * 15;
        let hours = if m >= 60 {
            format!("{} {h} ", m / 60)
        } else {
            String::new()
        };
        return Some(format!("{hours}{} मिनेट{}", m % 60, &unit[h.len()..]));
    }
    T.measures.iter().find(|u| unit.starts_with(*u)).map(|_| {
        let v = n.add(QUARTER.mul(Num::int(q))).strip();
        format!("{} {unit}", v.plain())
    })
}

/// डेढ 1.5, अढाई 2.5
fn half_word(t: &str) -> Option<Num> {
    match t {
        "डेढ" => Some(Num { m: 15, s: 1 }),
        "अढाई" | "अढाइ" | "ढाई" | "ढाइ" => Some(Num { m: 25, s: 1 }),
        _ => None,
    }
}

fn unit_or_scale(t: &str) -> bool {
    !t.is_empty() && (scale(t) > 0 || T.units.iter().any(|u| t.starts_with(u)))
}

fn word_char(c: char) -> bool {
    c.is_ascii_digit()
        || (('\u{0900}'..='\u{097F}').contains(&c) && !matches!(c, '\u{0964}' | '\u{0965}'))
}

/// What is written on a number word: पच्चिसदेखि, बिसभन्दा, दुई हजार पाँचमा. Any other rest
/// makes another word (चालिसा, बाह्रमासे, असिना).
fn ending(t: &str) -> bool {
    T.endings.iter().any(|e| {
        t.strip_prefix(e)
            .is_some_and(|r| T.after_ending.contains(r))
    })
}

/// A half or a quarter whose unit is not said. साढे with 35 to 42 is a temperature: साढे
/// सैंतीसभन्दा माथि was read as "above 35/150" -> 37.5भन्दा. Up to twelve with an ending of
/// time it is the clock: साढे आठमा was read as 5:30 -> 8:30मा; but सुगर साढे सातमा झर्यो is a
/// value (`valued`). साढे बाह्र किलो (18キロ) -> 12.5 किलो. None for anything else.
fn unsaid(n: Option<String>, q: i64, after: Option<&str>, value: bool) -> Option<String> {
    let h: i64 = match n {
        Some(n) if n.chars().count() <= 2 => n.parse().ok()?,
        _ => 0,
    };
    if h < 1 {
        return None;
    }
    if value {
        return Some(match q {
            1 => format!("{h}.25"),
            2 => format!("{h}.5"),
            _ => format!("{}.75", h - 1),
        });
    }
    let a = after.unwrap_or("");
    if q == 2
        && h > 10
        && after.is_some()
        && [
            "किलो",
            "केजी",
            "लिटर",
            "मिटर",
            "ग्राम",
            "मिलि",
            "सेन्टि",
            "प्रतिशत",
        ]
        .iter()
        .any(|u| a.starts_with(u))
    {
        return Some(format!("{h}.5"));
    }
    if q == 2 && (35..=42).contains(&h) && !unit_or_scale(a) {
        return Some(format!("{h}.5"));
    }
    if h > 12 || after.is_none() || !(T.time_ending.contains(a) || a.starts_with("बज्")) {
        return None;
    }
    Some(match q {
        1 => format!("{h}:15"),
        2 => format!("{h}:30"),
        _ => format!("{}:45", if h == 1 { 12 } else { h - 1 }),
    })
}

/// एउटा, दुईवटा, आधा: how many; "" for none. एक alone was read as one o'clock, one day, one
/// time.
fn pieces(t: &str) -> String {
    if t == "आधा" {
        return t.to_string();
    }
    let v = if t.len() == 1 && t.as_bytes()[0].is_ascii_digit() {
        t.parse().ok()
    } else {
        word(t)
    };
    match v {
        Some(1) => "एउटा".to_string(),
        Some(v @ 2..=4) => format!("{}वटा", ["दुई", "तीन", "चार"][v as usize - 2]),
        _ => String::new(),
    }
}

const DIGIT_WORDS: [&str; 10] = [
    "शून्य",
    "एक",
    "दुई",
    "तीन",
    "चार",
    "पाँच",
    "छ",
    "सात",
    "आठ",
    "नौ",
];

/// एक एक नौमा फोन गर्नुहोस् -> 119मा, कोठा दुई शून्य तीन -> 203: digits said one by one were
/// read as "one person each", "the room of 2 and 0 and 3". Only of a room or a call: औषधि एक
/// शून्य एक is a dose, एक दुई तीन and तीन दुई एक count.
fn one_by_one(s: &str) -> String {
    let mut b = String::new();
    let mut from = 0;
    for m in p("ONE_BY_ONE").find_iter(s).flatten() {
        let w: Vec<&str> = m
            .as_str()
            .split(|c: char| java_is_ascii_space(c))
            .filter(|t| !t.is_empty())
            .collect();
        let mut d = String::new();
        for t in &w {
            if t.as_bytes()[0].is_ascii_digit() {
                d.push_str(t);
            } else if *t == "जिरो" {
                d.push('0');
            } else {
                let i = DIGIT_WORDS
                    .iter()
                    .position(|x| x == t)
                    .map_or(-1, |i| i as i64);
                d.push_str(&i.to_string());
            }
        }
        let mut end = m.end();
        let rest = &s[end..];
        if w.last() == Some(&"छ")
            && (end == s.len()
                || !["को", "मा", "लाई", "बाट", "ले"]
                    .iter()
                    .any(|e| rest.starts_with(e)))
        {
            // the last छ is "is"
            d.pop();
            end = m.start() + m.as_str().rfind("छ").unwrap();
            while end > m.start() && s[..end].chars().next_back().is_some_and(java_is_whitespace) {
                end -= s[..end].chars().next_back().unwrap().len_utf8();
            }
        }
        let dc: Vec<char> = d.chars().collect();
        let (mut up, mut down) = (true, true);
        for i in 1..dc.len() {
            up &= dc[i] as u32 == dc[i - 1] as u32 + 1;
            down &= dc[i] as u32 + 1 == dc[i - 1] as u32;
        }
        let after = j::trim(&s[end..]);
        let number = d == "119"
            || (!up && !down && (found("CALLED", &s[..m.start()]) || found("CALLS", after)));
        if dc.len() < 3 || !number || unit_or_scale(after) {
            continue;
        }
        b.push_str(&s[from..m.start()]);
        b.push_str(&d);
        from = end;
    }
    b.push_str(&s[from..]);
    b
}

/// Java's \s
fn java_is_ascii_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

/// A number word with something written on it, set apart with a hair space so that it can be
/// read: पच्चिसदेखि -> 25देखि, सत्रजना -> 17 जना, दुई हजार पाँचमा -> दुई हजार 5मा, साढे
/// सैंतीसभन्दा, अढाई सयभन्दा.
fn apart(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let n = c.len();
    let mut b = String::with_capacity(s.len() + 8);
    // the word in front of this one and the one in front of that; "" when more than white
    // space stands between
    let (mut before, mut first) = (String::new(), String::new());
    let mut i = 0;
    while i < n {
        if !word_char(c[i]) {
            if !java_is_whitespace(c[i]) {
                before.clear();
            }
            b.push(c[i]);
            i += 1;
            continue;
        }
        let mut k = i;
        while k < n && word_char(c[k]) {
            k += 1;
        }
        let t: String = c[i..k].iter().collect();
        let after: String = c[k..n.min(k + 12)].iter().collect();
        b.push_str(&apart_word(&t, &before, &first, &after));
        first = std::mem::replace(&mut before, t);
        i = k;
    }
    b
}

fn apart_word(t: &str, before: &str, first: &str, after: &str) -> String {
    if word(t).is_some() || scale(t) > 0 || found("OTHER_WORD", &format!("{t}{after}")) {
        return t.to_string();
    }
    let decade = after.starts_with(" दशक");
    let fraction = fraction_quarters(before) != 0 || half_word(before).is_some();
    let scaled = (scale(before) > 0 && (number(first).is_some() || half_word(first).is_some()))
        || attached(before).is_some();
    let tc: Vec<char> = t.chars().collect();
    let hair = HAIR.to_string();
    for h in (1..tc.len().saturating_sub(1)).rev() {
        let head: String = tc[..h].iter().collect();
        let rest: String = tc[h..].iter().collect();
        let unit = (unit_or_scale(&rest) && scale(&rest) == 0) || rest.starts_with("चोटि");
        let end = ending(&rest);
        let gap = if unit { " " } else { hair.as_str() };
        // a half in front (अढाई सयभन्दा was read as 2500), or 25 सयको (25セント): दुई सयमा, 45
        // हजारको are read right
        if scale(&head) > 0
            && (unit || end)
            && (fraction
                || (fraction_quarters(first) != 0 && number(before).is_some())
                || (head == "सय"
                    && number(before).is_some()
                    && word(before).is_none_or(|v| v > 10)))
        {
            return format!("{head}{gap}{rest}");
        }
        if half_word(&head).is_some() && end {
            return format!("{head}{HAIR}{rest}");
        }
        let Some(v) = word(&head) else {
            continue;
        };
        if T.ordinal.contains(rest.as_str()) {
            // सत्रौँ was read as the 70th, एक सय पाँचौँ as 150. बीसौँ and पचासौँ are also
            // "scores of"
            return if !fraction && (scaled || (v > 10 && v != 20 && v != 50)) {
                format!("{v}{HAIR}औँ")
            } else {
                t.to_string()
            };
        }
        if !unit && !end {
            continue;
        }
        if fraction {
            return format!("{head}{gap}{rest}");
        }
        // पाँचजना, दुईलाई are read right. सत्रमा: in the session; असीमा: a name; सत्तरीको दशक:
        // the seventies
        if !scaled
            && (v < 11
                || (!unit
                    && (head == "सत्र"
                        || (decade && rest == "को")
                        || (head.starts_with("अस")
                            && !head.starts_with("अस्")
                            && (rest == "मा" || rest == "ले")))))
        {
            return t.to_string();
        }
        return format!("{v}{gap}{rest}");
    }
    t.to_string()
}

/// Amounts told by the time of the day. यो औषधि बिहान 1, बेलुका 1 खानुहोस् was read as "take
/// it at one in the morning and at one in the evening" -> बिहान एउटा, बेलुका एउटा. When only the
/// last has its unit, the others get it. औषधि एक शून्य एक was read as "one each".
fn amounts(s: &str) -> String {
    let mut s = s.to_string();
    if let Some(m) = p("DOSE").captures(&s).ok().flatten() {
        let all = m.get(0).unwrap();
        let g = |i: usize| m.get(i).map(|x| x.as_str());
        let text = all.as_str();
        if (text.contains('-') || ["शून्य", "जिरो", "0"].iter().any(|z| text.contains(z)))
            && !found("CALLED", &s[..all.start()])
            && (found("MEDICINE_WORD", &s) || found("TAKE", &s[all.end()..]))
        {
            let mut b = String::new();
            for i in 1..=3 {
                let part = g(i).unwrap_or("");
                let many = match g(4) {
                    Some(u) if !pieces(part).is_empty() => format!("{part} {u}"),
                    _ => pieces(part),
                };
                if !many.is_empty() {
                    if !b.is_empty() {
                        b.push_str(", ");
                    }
                    b.push_str(["बिहान", "दिउँसो", "बेलुका"][i - 1]);
                    b.push(' ');
                    b.push_str(&many);
                }
            }
            if !b.is_empty() {
                s = format!("{}{b}{}", &s[..all.start()], &s[all.end()..]);
            }
        }
    }
    let s = s.as_str();
    let found_all: Vec<_> = p("AMOUNT").captures_iter(s).flatten().collect();
    let mut out = String::new();
    let mut from = 0;
    let mut i = 0;
    while i < found_all.len() {
        // start and end of each number, true when it has its unit
        let mut run: Vec<(usize, usize, bool)> = Vec::new();
        let mut unit: Option<&str> = None;
        let mut few = String::new();
        let mut end = found_all[i].get(0).unwrap().start();
        while i < found_all.len() {
            let m = &found_all[i];
            let m0 = m.get(0).unwrap();
            let g2 = m.get(2).unwrap();
            if !((run.is_empty() || j::is_match(p("AND"), &s[end..m0.start()]))
                && (number(g2.as_str()).is_some() || g2.as_str() == "आधा"))
            {
                break;
            }
            unit = m.get(3).map(|u| u.as_str());
            run.push((g2.start(), g2.end(), unit.is_some()));
            if !(unit.is_none() && !pieces(g2.as_str()).is_empty()) {
                few.push('-');
            }
            end = m0.end();
            i += 1;
        }
        if run.is_empty() {
            i += 1;
            continue;
        }
        let medicine = found("MEDICINE_WORD", s);
        let count = (few.is_empty() && found("TAKE", &s[end..]) && (medicine || run.len() > 1))
            || (few.is_empty() && medicine && run.len() > 1);
        let skip = match unit {
            None => !count,
            // इन्सुलिन बिहान दस, बेलुका आठ बजे 6 युनिट: is the ten an hour?
            Some(u) => j::is_match(p("CLOCK_ALL"), u) && found("DOSE_UNIT", &s[end..]),
        };
        if skip {
            continue;
        }
        for &(a, b, has) in &run {
            if has {
                continue;
            }
            let t = &s[a..b];
            out.push_str(&s[from..a]);
            if count {
                out.push_str(&pieces(t));
            } else {
                out.push_str(t);
                out.push(' ');
                out.push_str(unit.unwrap_or("null"));
            }
            from = b;
        }
    }
    out.push_str(&s[from..]);
    out
}

/// राति 38.5 थियो was read as 夜中の1時45分, 36.5 as 36時5分: a body temperature whose degree
/// is not said -> 38.5 डिग्री थियो.
fn degree(t: &str) -> String {
    if !t.contains('.') || found("NO_BODY", t) {
        return t.to_string();
    }
    let mut b = String::new();
    let mut from = 0;
    for m in p("BODY").find_iter(t).flatten() {
        if let Some(other) = j::find(p("NO_FEVER"), &t[..m.start()]) {
            if !found("FEVER", other) {
                continue; // अक्सिजन 40.5 छ
            }
        }
        b.push_str(&t[from..m.end()]);
        b.push_str(" डिग्री");
        from = m.end();
    }
    b.push_str(&t[from..]);
    b
}

/// बिहान 97 थियो was read as 午前97時, राति 150 थियो as 夜中の1時50分: a reading that cannot be
/// an hour, right after a time of the day. नाप्दा (when measured) keeps it a number.
fn reading(t: &str) -> String {
    let reading = p("READING");
    let all: Vec<_> = reading.find_iter(t).flatten().collect();
    let Some(first) = all.first() else {
        return t.to_string();
    };
    if found("COUNTED", t) {
        return t.to_string();
    }
    let named = found("READ_THING", &t[..first.start()]);
    let now = found("READING_NOW", t);
    if named && !now && all.len() < 2 {
        return t.to_string();
    }
    let t = j::replace_java(reading, t, "$1 नाप्दा$2", 0);
    if now {
        j::replace_java(p("READING_NOW"), &t, "$1 नाप्दा$2", 0)
    } else {
        t
    }
}

/// What `big` read: the digits, or up to where the words are left as written.
enum Big {
    Number(String, usize),
    /// scales out of order or no whole number: all words up to this one stay
    Left(usize),
    /// no scale word
    None,
}

/// The text in words: maximal runs of Devanagari letters (not the danda) and digits.
struct Run {
    s: Vec<char>,
    spans: Vec<(usize, usize)>,
    tok: Vec<String>,
    /// only white space between word k-1 and word k
    joined: Vec<bool>,
    /// the replacement of words k..=end
    repl: Vec<Option<(String, usize)>>,
}

impl Run {
    fn new(text: &str) -> Run {
        // Devanagari digits in ASCII, zero-width joiners left out
        let digits: String = text
            .chars()
            .filter(|c| !matches!(c, '\u{200C}' | '\u{200D}'))
            .map(|c| match c {
                '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
                c => c,
            })
            .collect();
        let digits = apart(&one_by_one(&amounts(&j::replace(
            p("HARDLY"),
            &digits,
            "थोरै मात्र ",
            0,
        ))));
        let s: Vec<char> = j::replace_all_with(&T.ending_on, &digits, |c| {
            format!("{}{HAIR}", j::group(c, 0))
        })
        .chars()
        .collect();
        let word = word_char;
        let digit = |i: usize| s.get(i).is_some_and(char::is_ascii_digit);
        let mut spans = Vec::new();
        let mut i = 0;
        while i < s.len() {
            if !word(s[i]) {
                i += 1;
                continue;
            }
            let mut e = i;
            // 37.5 stays one word
            while e < s.len() && (word(s[e]) || (s[e] == '.' && digit(e - 1) && digit(e + 1))) {
                e += 1;
            }
            spans.push((i, e));
            i = e;
        }
        let tok: Vec<String> = spans
            .iter()
            .map(|&(a, b)| s[a..b].iter().collect())
            .collect();
        let joined = (0..spans.len())
            .map(|k| {
                k > 0
                    && s[spans[k - 1].1..spans[k].0]
                        .iter()
                        .all(|&c| java_is_whitespace(c))
            })
            .collect();
        let repl = vec![None; tok.len()];
        Run {
            s,
            spans,
            tok,
            joined,
            repl,
        }
    }

    /// Word k when only white space stands between it and word k-1, "" otherwise.
    fn at(&self, k: usize) -> &str {
        if k > 0 && k < self.tok.len() && self.joined[k] {
            &self.tok[k]
        } else {
            ""
        }
    }

    fn put(&mut self, from: usize, to: usize, with: String) {
        self.repl[from] = Some((with, to));
    }

    /// A number with scale words from word `at`: करोड > लाख > हजार each at most once and
    /// falling, सय once per group after a number below 100 (दुई सय तीन हजार = 203000, एक हजार
    /// पाँच = 1005). `first` stands for the value of word `at` (साढे तीन -> 3.5).
    fn big(&self, at: usize, first: Option<Num>) -> Big {
        const ZERO: Num = Num::int(0);
        let (mut total, mut cur) = (ZERO, ZERO);
        let mut last_big = i64::MAX;
        let (mut hundred, mut units, mut last_num) = (false, false, false);
        let (mut scales, mut end) = (0, at);
        for k in at..self.tok.len() {
            if k > at && !self.joined[k] {
                break;
            }
            let t = self.tok[k].as_str();
            let mut sc = scale(t);
            if sc == 0 {
                let given = if k == at { first } else { None };
                let (v, on) = match given.or_else(|| number(t)) {
                    Some(v) => (v, 0),
                    None => match attached(t) {
                        Some(a) => a,
                        None => break,
                    },
                };
                if last_num {
                    break; // two numbers in a row: the number ended before
                }
                if k > at && t == "छ" && !unit_or_scale(self.at(k + 1)) {
                    break; // सुगर दुई सय छ = 200 (is), not 206
                }
                if cur.m != 0 {
                    if !hundred || units || !v.lt(100) {
                        break;
                    }
                    cur = cur.add(v);
                    units = true;
                } else {
                    cur = v;
                }
                last_num = true;
                end = k;
                if on == 0 {
                    continue;
                }
                sc = on;
            }
            // a scale word (or one written on the number)
            let ok = cur.m > 0
                && if sc == 100 {
                    !hundred && cur.lt(100)
                } else {
                    sc < last_big
                };
            if !ok {
                return Big::Left(k);
            }
            if sc == 100 {
                cur = cur.mul(Num::int(100));
                hundred = true;
            } else {
                total = total.add(cur.mul(Num::int(sc)));
                cur = ZERO;
                last_big = sc;
                hundred = false;
            }
            units = false;
            last_num = false;
            scales += 1;
            end = k;
        }
        if scales == 0 {
            return Big::None;
        }
        let sum = total.add(cur);
        match sum.whole() {
            Some(d) if sum.m > 0 && sum.lt(1_000_000_000_000_000) => Big::Number(d, end),
            _ => Big::Left(end),
        }
    }

    /// सय 18: one hundred and eighteen with एक left out (speech recognition writes what is
    /// said), and its last word; not सय 2 सय (one or two hundred).
    fn lone_hundred(&self, k: usize) -> Option<(i64, usize)> {
        let n = self.at(k + 1);
        let ok = self.tok.get(k).is_some_and(|t| t == "सय")
            && n.len() <= 2
            && all_digits(n)
            && scale(self.at(k + 2)) == 0
            && !self.counted(k);
        ok.then(|| n.parse().ok())
            .flatten()
            .map(|n: i64| (100 + n, k + 1))
    }

    /// हजार 5 सय: one thousand five hundred, said without एक and read as 500.
    fn lone_thousand(&self, k: usize) -> Option<(i64, usize)> {
        if self.tok[k] != "हजार" || self.counted(k) {
            return None;
        }
        let (rest, end) = self.small(k + 1)?;
        (rest >= 100 && scale(self.at(end + 1)) == 0).then_some((1000 + rest, end))
    }

    /// डेढदेखि दुई वर्ष: from one and a half to two years, no clock; साढे सातदेखि आठ बजेसम्म is
    /// one. Word k is देखि.
    fn range(&self, k: usize) -> bool {
        let mut to = k + 1;
        if fraction_quarters(self.at(to)) != 0 {
            to += 1;
        }
        let unit = self.at(to + 1);
        (number(self.at(to)).is_some() || half_word(self.at(to)).is_some())
            && unit_or_scale(unit)
            && !unit.starts_with("बजे")
    }

    /// The half before word `verb` is a value, no clock: सुगर साढे सातमा झर्यो, अक्सिजन साढे
    /// दुईमा छ. Pulse, pressure and temperature are never so small.
    fn valued(&self, k: usize, verb: usize) -> bool {
        let Some(v) = self.tok.get(verb) else {
            return false;
        };
        let moves = [
            "झर",
            "झार",
            "पुग",
            "पुर",
            "बढ",
            "घट",
            "ओर्ल",
            "उक्ल",
            "खस",
            "अड",
        ];
        if !(moves.iter().any(|m| v.starts_with(m))
            || matches!(v.as_str(), "छ" | "छन्" | "थियो" | "भयो"))
        {
            return false;
        }
        let things = [
            "सुगर",
            "चिनी",
            "तौल",
            "वजन",
            "हिमोग्लोबिन",
            "अक्सिजन",
            "दाम",
            "भाउ",
            "मूल्य",
        ];
        self.tok[..k]
            .iter()
            .any(|t| things.iter().any(|w| t.starts_with(w)))
    }

    /// The scale word k has its number, or केही, करिब, in front of it.
    fn counted(&self, k: usize) -> bool {
        if k == 0 || !self.joined[k] {
            return false;
        }
        let b = self.tok[k - 1].as_str();
        number(b).is_some()
            || half_word(b).is_some()
            || fraction_quarters(b) != 0
            || scale(b) > 0
            || T.many.contains(b)
    }

    /// The value of a whole number of at most three digits from word k (एक सय चालीस = 140) and
    /// its last word.
    fn small(&self, k: usize) -> Option<(i64, usize)> {
        if k >= self.tok.len() || (k > 0 && !self.joined[k]) {
            return None;
        }
        if let Some(lone) = self.lone_hundred(k) {
            return Some(lone);
        }
        let t = self.tok[k].as_str();
        let plain = number(t);
        let read = if plain.is_some() || attached(t).is_some() {
            self.big(k, None)
        } else {
            Big::None
        };
        let (d, end) = match read {
            Big::Number(d, end) => (d, end),
            Big::Left(_) => return None,
            Big::None => (plain?.whole()?, k),
        };
        (d.len() <= 3)
            .then(|| d.parse().ok())
            .flatten()
            .map(|v| (v, end))
    }

    /// Set phrases that start at word k and that the model misreads: the last word and the
    /// replacement.
    fn phrase(&self, k: usize, pressure: bool) -> Option<(usize, String)> {
        if self.tok[k] == "आधा" {
            if let Some(rest) = self.at(k + 1).strip_prefix("लिटर") {
                return Some((k + 1, format!("500 मिलिलिटर{rest}")));
            }
        }
        let (a, e) = self.small(k)?;
        let (u, u2) = (self.at(e + 1), self.at(e + 2));
        if a <= 10 && (u.starts_with("तारिख") || u.starts_with("गते")) {
            return Some((e, a.to_string()));
        }
        if a < 10 {
            for (word, of) in [("चौथाइ", 4), ("चौथाई", 4), ("तिहाइ", 3), ("तिहाई", 3)]
            {
                if let Some(rest) = u.strip_prefix(word) {
                    return (a < of).then(|| (e + 1, format!("{a}/{of}{rest}")));
                }
            }
        }
        if T.point.contains(u) {
            // अठतीस दशमलव दुई -> 38.2
            let f = number(u2)?.whole()?;
            return (f.len() <= 2).then(|| (e + 2, format!("{a}.{f}")));
        }
        if u == "बज्न" && (1..=24).contains(&a) {
            // आठ बज्न दस मिनेट बाँकी -> 7:50 बजे
            let (m, z) = self.small(e + 2)?;
            if !(1..=59).contains(&m)
                || !self.at(z + 1).starts_with("मिनेट")
                || self.at(z + 2) != "बाँकी"
            {
                return None;
            }
            let h = if a == 1 { 12 } else { a - 1 };
            return Some((z + 2, format!("{h}:{:02} बजे", 60 - m)));
        }
        if pressure && (60..=260).contains(&a) {
            // एक सय चालीस नब्बे, एक सय चालीस बाइ नब्बे -> 140/90
            let by = matches!(u, "बाइ" | "बाई" | "बाय");
            let (low, z) = self.small(if by { e + 2 } else { e + 1 })?;
            if !(30..=160).contains(&low) || low >= a || unit_or_scale(self.at(z + 1)) {
                return None;
            }
            return Some((z, format!("{a}/{low}")));
        }
        None
    }

    /// Numbers and clock times from word k; the last word looked at.
    fn read(&mut self, k: usize, pressure: bool) -> usize {
        if let Some((end, with)) = self.phrase(k, pressure) {
            self.put(k, end, with);
            return end;
        }
        let t = self.tok[k].clone();
        let next = self.at(k + 1).to_string();
        let q = fraction_quarters(&t);
        if !next.is_empty() && number(&next).is_none() && (q == 1 || q == -1 || t == "पौन") {
            // no number of its own: सवा घण्टा = one and a quarter, सवा सय = 125
            if let Some(r) = quarter(Num::int(1), if q == 1 { 1 } else { -1 }, Some(&next)) {
                self.put(k, k + 1, r);
                return k + 1;
            }
            if q == 1 && scale(&next) > 0 {
                if let Big::Number(r, end) = self.big(k, Some(QUARTER.add(Num::int(1)))) {
                    self.put(k, end, r);
                    return end;
                }
            }
            return k;
        }
        let half = half_word(&t);
        if q != 0 || half.is_some() {
            let at = if q != 0 { k + 1 } else { k };
            let Some(v) = (if q != 0 { number(&next) } else { half }) else {
                return k;
            };
            let after = Some(self.at(at + 1).to_string()).filter(|a| !a.is_empty());
            if after.as_ref().is_some_and(|a| a.starts_with("बजे")) {
                // a clock time: डेढ 1:30, अढाई 2:30
                let r = if q == 0 {
                    Some(format!("{}:30", v.int_value()))
                } else {
                    v.whole()
                        .filter(|h| h.len() <= 2)
                        .and_then(|h| h.parse::<i64>().ok())
                        .filter(|h| (1..=24).contains(h))
                        .map(|h| match q {
                            1 => format!("{h}:15"),
                            2 => format!("{h}:30"),
                            _ => format!("{}:45", if h == 1 { 12 } else { h - 1 }),
                        })
                };
                if let Some(r) = r {
                    self.put(k, at, r);
                }
                return at;
            }
            // डेढ = one and two quarters
            let (n, quarters) = if q != 0 {
                (v, q)
            } else {
                (Num::int(v.int_value().into()), 2)
            };
            if let Some(r) = quarter(n, quarters, after.as_deref()) {
                self.put(k, at + 1, r);
                return at + 1;
            }
            let ahead = self.at(at + 2).to_string();
            let than = after.as_deref() == Some("भन्दा");
            let mut bare = if self.at(at + 1) == "देखि" && self.range(at + 1) {
                None
            } else {
                unsaid(
                    n.whole(),
                    quarters,
                    if than && T.before.contains(ahead.as_str()) {
                        Some("अघि")
                    } else {
                        after.as_deref()
                    },
                    (!unit_or_scale(after.as_deref().unwrap_or("")) && self.valued(k, at + 2))
                        || (than && T.more.contains(ahead.as_str())),
                )
            };
            if bare.is_none()
                && q != 2
                && after
                    .as_ref()
                    .is_some_and(|a| a.starts_with("भयो") || a.starts_with("भइ"))
                && (k == 0 || !self.joined[k] || T.now.contains(self.tok[k - 1].as_str()))
            {
                // पौने नौ भयो was read as 59 years old; साढे सात भयो is read right
                bare = unsaid(n.whole(), quarters, Some("मा"), false);
            }
            if let Some(r) = bare {
                self.put(k, at, r);
                return at;
            }
            let first = if q != 0 {
                v.add(QUARTER.mul(Num::int(q)))
            } else {
                v
            };
            // not a clock, not a whole number: the words stay (no 2.25, no "1.5 सय")
            return match self.big(at, Some(first)) {
                Big::Number(r, end) => {
                    self.put(k, end, r);
                    at.max(end)
                }
                Big::Left(end) => at.max(end),
                Big::None => at,
            };
        }
        if let Some((v, end)) = self.lone_hundred(k).or_else(|| self.lone_thousand(k)) {
            self.put(k, end, v.to_string());
            return end;
        }
        if number(&t).is_none() && attached(&t).is_none() {
            return k;
        }
        match self.big(k, None) {
            Big::Number(r, end) => {
                self.put(k, end, r);
                end
            }
            Big::Left(end) => end,
            Big::None => {
                // सत्र is also "session": a number only before a unit
                if let Some(v) = word(&t).filter(|&v| v >= 11) {
                    if t != "सत्र" || unit_or_scale(&next) {
                        self.put(k, k, v.to_string());
                    }
                }
                k
            }
        }
    }

    /// The word as it reads now, when it is not part of a longer replacement.
    fn written(&self, k: usize) -> String {
        self.repl[k]
            .as_ref()
            .map_or_else(|| self.tok[k].clone(), |r| r.0.clone())
    }

    fn gap(&self, k: usize) -> String {
        self.s[self.spans[k].1..self.spans[k + 1].0]
            .iter()
            .collect()
    }

    fn times(&mut self) {
        let w = self.tok.len();
        // 3 चोटि (three times) is read as 35 minutes or a glass; 3 पटक is read right
        for k in 1..w {
            if self.repl[k].is_none() && self.joined[k] {
                if let Some(rest) = self.tok[k].strip_prefix("चोटि") {
                    let before = &self.tok[k - 1];
                    if number(before).is_some() || before == "कति" {
                        let with = format!("पटक{rest}");
                        self.put(k, k, with);
                    }
                }
            }
        }
        // दुई दिनमा एक पटक (once in two days) is read as twice a day; with हरेक before it, it
        // is read right
        for k in 0..w.saturating_sub(3) {
            if self.repl[k].as_ref().is_some_and(|r| r.1 != k) {
                continue;
            }
            let Some(v) = number(&self.tok[k]) else {
                continue;
            };
            let (a, b, c, d) = (
                self.at(k + 1),
                self.at(k + 2),
                self.at(k + 3),
                self.at(k + 4),
            );
            if v.lt(2)
                || v.gt(60)
                || !T.every.contains(a)
                || !matches!(b, "एक" | "1")
                || !(c.starts_with("पटक") || c.starts_with("चोटि"))
                || matches!(d, "मात्र" | "पनि")
            {
                continue;
            }
            if k > 0
                && self.joined[k]
                && (T.not_every.contains(self.tok[k - 1].as_str())
                    || number(&self.tok[k - 1]).is_some())
            {
                continue;
            }
            let with = format!("हरेक {}", self.written(k));
            self.put(k, k, with);
        }
        // दुई-दुई घण्टामा (every two hours) is read as "two hours and two minutes"
        for k in 0..w.saturating_sub(2) {
            let Some(v) = number(&self.tok[k]) else {
                continue;
            };
            let gap = self.gap(k);
            let c = self.at(k + 2);
            if number(&self.tok[k + 1]) != Some(v)
                || v.m <= 0
                || v.gt(60)
                || !matches!(j::trim(&gap), "" | "-" | "–")
                || !(T.every.contains(c) || matches!(c, "मिनेटमा" | "मिनटमा"))
            {
                continue;
            }
            let before = if k > 0 { self.tok[k - 1].as_str() } else { "" };
            let every = self.joined[k] && before == "हरेक";
            if !every
                && k > 0
                && (number(before).is_some() || (self.joined[k] && T.not_every.contains(before)))
            {
                continue;
            }
            let with = format!("{}{}", if every { "" } else { "हरेक " }, self.written(k));
            self.put(k, k + 1, with);
        }
        // औषधि खाएको 2 घण्टा भयो (two hours since the medicine) is read as taking it for two
        // hours; खाएपछि is read right
        for k in 1..w.saturating_sub(3) {
            if self.tok[k] == "खाएको"
                && T.medicine.contains(self.tok[k - 1].as_str())
                && (k..=k + 3).all(|i| self.joined[i])
                && number(&self.tok[k + 1]).is_some()
                && matches!(
                    self.tok[k + 2].as_str(),
                    "घण्टा" | "घन्टा" | "घंटा" | "मिनेट" | "मिनट"
                )
                && self.tok[k + 3].starts_with('भ')
            {
                self.put(k, k, "खाएपछि".to_string());
            }
        }
    }

    /// The polite "you" (हजुर) is read as "the day before yesterday" or "mother-in-law";
    /// तपाईं is read right. As an answer or a call (हुन्छ हजुर।, हजुर, ...) it stays, and so do
    /// हजुरआमा and हजुरबुबा (grandparents). बिहान बेलुका loses the evening; with र both are read.
    fn words(&mut self) {
        let mut k = 0;
        while k < self.tok.len() {
            if let Some((_, end)) = &self.repl[k] {
                k = end + 1;
                continue;
            }
            let t = self.tok[k].clone();
            let next = self.at(k + 1).to_string();
            let mut end = k;
            if let Some(ending) = t.strip_prefix("हजुर").filter(|e| {
                T.you_ending.contains(e)
                    || (e.is_empty()
                        && !next.is_empty()
                        && !T.first_person.contains(next.as_str())
                        && !next.starts_with("आमा")
                        && !next.starts_with("बुबा")
                        && !T.answer.contains(next.as_str()))
            }) {
                self.put(k, k, format!("तपाईं{ending}"));
            } else if (t == "बिहान" && (next.starts_with("बेलुका") || next == "साँझ"))
                || (t == "साँझ" && next == "बिहान")
            {
                let rest = next.strip_prefix("बेलुका").unwrap_or("");
                end = k + 1;
                self.put(k, end, format!("बिहान र बेलुका{rest}"));
            } else if matches!(t.as_str(), "दिउँसो" | "दिउसो") && next.starts_with("बेलुका")
            {
                // morning, noon and evening
                end = k + 1;
                self.put(k, end, format!("दिउँसो र {next}"));
            }
            k = end + 1;
        }
    }

    fn result(&self) -> String {
        let mut out = String::new();
        let (mut pos, mut k) = (0, 0);
        while k < self.tok.len() {
            if let Some((with, end)) = &self.repl[k] {
                out.extend(&self.s[pos..self.spans[k].0]);
                out.push_str(with);
                pos = self.spans[*end].1;
                k = *end;
            }
            k += 1;
        }
        out.extend(&self.s[pos..]);
        let t = out.replace(HAIR, "");
        let t = if found("PRICE", &t) {
            t
        } else {
            j::replace_java(p("ROOM"), &t, "$1 नम्बर कोठामा ", 0)
        };
        reading(&degree(&t))
    }
}

pub fn normalize(text: &str) -> String {
    let mut r = Run::new(text);
    // the text speaks of blood pressure
    let pressure = r
        .tok
        .iter()
        .any(|t| T.pressure.iter().any(|p| t.starts_with(p)));
    let mut k = 0;
    while k < r.tok.len() {
        k = r.read(k, pressure) + 1;
    }
    r.times();
    r.words();
    r.result()
}
