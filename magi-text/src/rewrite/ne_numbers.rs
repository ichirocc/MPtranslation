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
    halves_of: Vec<&'static str>,
    /// छ is also "is"; six of these it is, never of days or times
    six_of: Vec<&'static str>,
    pressure: Vec<&'static str>,
    every: HashSet<&'static str>,
    not_every: HashSet<&'static str>,
    you_ending: HashSet<&'static str>,
    answer: HashSet<&'static str>,
    first_person: HashSet<&'static str>,
    asking: HashSet<&'static str>,
    polite: Regex,
    polite_next: Regex,
    medicine: HashSet<&'static str>,
    point: HashSet<&'static str>,
    /// several hundred, about a hundred: not one hundred and ...
    many: HashSet<&'static str>,
    ending_on: Regex,
    /// what is written on a number word (पच्चिसदेखि, बिसभन्दा) and what may follow it
    endings: Vec<&'static str>,
    after_ending: HashSet<&'static str>,
    ordinal: HashSet<&'static str>,
    now: HashSet<&'static str>,
    before: HashSet<&'static str>,
    more: HashSet<&'static str>,
    time_ending: HashSet<&'static str>,
    value_verb: Regex,
    value_thing: Regex,
    one_by_one: Regex,
    called: Regex,
    calls: Regex,
    other_word: Regex,
    amount: Regex,
    and: Regex,
    medicine_word: Regex,
    take: Regex,
    dose: Regex,
    clock: Regex,
    dose_unit: Regex,
    room: Regex,
    price: Regex,
    hardly: Regex,
    body: Regex,
    no_body: Regex,
    no_fever: Regex,
    fever: Regex,
    reading: Regex,
    reading_now: Regex,
    read_thing: Regex,
    counted: Regex,
    ten_thousands: Regex,
    measured_value: Regex,
    price_before: Regex,
    price_after: Regex,
    thousands: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let n = |s: &str| format!("NeNumberNormalizer.{s}");
    let words = |s: &str| tables::words(&n(s));
    let p = |s: &str| tables::pattern(&n(s));
    Tables {
        num: tables::numbers(&n("NUM")),
        word_11_99: words("WORD_11_99"),
        units: tables::list(&n("UNITS")),
        hours: tables::list(&n("HOURS")),
        measures: tables::list(&n("MEASURES")),
        halves_of: tables::list(&n("HALVES_OF")),
        six_of: tables::list(&n("SIX_OF")),
        pressure: tables::list(&n("PRESSURE")),
        every: words("EVERY"),
        not_every: words("NOT_EVERY"),
        you_ending: words("YOU_ENDING"),
        answer: words("ANSWER"),
        first_person: words("FIRST_PERSON"),
        asking: words("ASKING"),
        polite: p("POLITE"),
        polite_next: p("POLITE_NEXT"),
        medicine: words("MEDICINE"),
        point: words("POINT"),
        many: words("MANY"),
        ending_on: p("ENDING_ON"),
        endings: tables::list(&n("ENDINGS")),
        after_ending: words("AFTER_ENDING"),
        ordinal: words("ORDINAL"),
        now: words("NOW"),
        before: words("BEFORE"),
        more: words("MORE"),
        time_ending: words("TIME_ENDING"),
        value_verb: j::full("(?:झर|झार|पुग|पुर|बढ|घट|ओर्ल|उक्ल|खस|अड).*|छ|छन्|थियो|भयो"),
        value_thing: j::full("(?:सुगर|चिनी|तौल|वजन|हिमोग्लोबिन|अक्सिजन|दाम|भाउ|मूल्य).*"),
        one_by_one: p("ONE_BY_ONE"),
        called: p("CALLED"),
        calls: p("CALLS"),
        other_word: p("OTHER_WORD"),
        amount: p("AMOUNT"),
        and: j::full(tables::text(&n("AND"))),
        medicine_word: p("MEDICINE_WORD"),
        take: p("TAKE"),
        dose: p("DOSE"),
        clock: j::full(tables::text(&n("CLOCK"))),
        dose_unit: p("DOSE_UNIT"),
        room: p("ROOM"),
        price: p("PRICE"),
        hardly: p("HARDLY"),
        body: p("BODY"),
        no_body: p("NO_BODY"),
        no_fever: p("NO_FEVER"),
        fever: p("FEVER"),
        reading: p("READING"),
        reading_now: p("READING_NOW"),
        read_thing: p("READ_THING"),
        counted: p("COUNTED"),
        ten_thousands: p("TEN_THOUSANDS"),
        measured_value: p("MEASURED_VALUE"),
        price_before: p("PRICE_BEFORE"),
        price_after: p("PRICE_AFTER"),
        thousands: p("THOUSANDS"),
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

/// One form for the spellings of a number word: long and short i, the nasal sign, ट्ठ and ठ्ठ,
/// न्नब्बे and नब्बे (पैंतीस, पैँतिस and पैतिस are all 35).
fn fold(t: &str) -> String {
    t.replace('ी', "ि")
        .replace('ई', "इ")
        .replace(['ँ', 'ं'], "")
        .replace("ठ्ठ", "ट्ठ")
        .replace("न्नब्बे", "नब्बे")
}

/// The value of a number word (1-99).
pub(super) fn word(t: &str) -> Option<i64> {
    if let Some(&v) = T.num.get(t) {
        return Some(v);
    }
    if t.chars().count() > 20 {
        return None;
    }
    let f = fold(t);
    T.word_11_99
        .contains(f.as_str())
        .then(|| T.num.get(f.as_str()).copied())
        .flatten()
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
/// A half only of a measure and of `halves_of` (साढे तीन चक्की, read as 35 tablets, -> 3.5 चक्की;
/// not डेढ चक्की). None for any other unit or number.
fn quarter(n: Num, q: i64, unit: Option<&str>) -> Option<String> {
    let unit = unit?;
    let hs = n.whole()?;
    if hs.len() > 3 || n.m <= 0 {
        return None;
    }
    if q == 2 && hs != "1" && T.halves_of.iter().any(|u| unit.starts_with(*u)) {
        return Some(format!("{hs}.5 {unit}"));
    }
    if let Some(h) = T.hours.iter().find(|h| unit.starts_with(*h)) {
        if q == 2 {
            return None;
        }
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

fn six_of(t: &str) -> bool {
    T.six_of.iter().any(|u| t.starts_with(u))
}

fn unit_or_scale(t: &str) -> bool {
    !t.is_empty() && (scale(t) > 0 || T.units.iter().any(|u| t.starts_with(u)))
}

/// A half or a quarter whose unit is not said: with 35 to 42 a temperature (साढे सैंतीसभन्दा माथि ->
/// 37.5भन्दा), up to twelve with an ending of time the clock (साढे आठमा -> 8:30मा) unless it is a
/// `value` (सुगर साढे सातमा झर्यो); साढे बाह्र किलो -> 12.5 किलो.
fn unsaid(n: Option<String>, q: i64, after: Option<&str>, value: bool) -> Option<String> {
    let h: i64 = n.filter(|n| n.len() <= 2)?.parse().ok()?;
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
    const WHOLE: [&str; 8] = [
        "किलो",
        "केजी",
        "लिटर",
        "मिटर",
        "ग्राम",
        "मिलि",
        "सेन्टि",
        "प्रतिशत",
    ];
    if q == 2
        && ((h > 10 && after.is_some_and(|a| WHOLE.iter().any(|u| a.starts_with(u))))
            || ((35..=42).contains(&h) && !unit_or_scale(after.unwrap_or(""))))
    {
        return Some(format!("{h}.5"));
    }
    let time = after.is_some_and(|a| T.time_ending.contains(a) || a.starts_with("बज्"));
    if h > 12 || !time {
        return None;
    }
    Some(match q {
        1 => format!("{h}:15"),
        2 => format!("{h}:30"),
        _ => format!("{}:45", if h == 1 { 12 } else { h - 1 }),
    })
}

fn ending(t: &str) -> bool {
    T.endings.iter().any(|e| {
        t.strip_prefix(e)
            .is_some_and(|r| T.after_ending.contains(r))
    })
}

/// एक एक नौमा फोन गर्नुहोस् -> 119मा, कोठा दुई शून्य तीन -> 203: digits said one by one, only of a
/// room or a call (औषधि एक शून्य एक is a dose, एक दुई तीन counts).
fn one_by_one(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut from = 0;
    for m in T.one_by_one.find_iter(s).flatten() {
        let w = super::stops::words(m.as_str());
        let mut d: String = w
            .iter()
            .map(|t| match *t {
                "शून्य" | "जिरो" => "0".to_string(),
                t if t.starts_with(|c: char| c.is_ascii_digit()) => t.to_string(),
                t => word(t).map_or("-1".to_string(), |v| v.to_string()),
            })
            .collect();
        let mut end = m.end();
        // the last छ is "is"
        if w.last() == Some(&"छ")
            && !["को", "मा", "लाई", "बाट", "ले"]
                .iter()
                .any(|e| s[end..].starts_with(e))
        {
            d.pop();
            let cut = m.as_str().rfind("छ").unwrap_or(0);
            end = m.start() + m.as_str()[..cut].trim_end_matches(java_is_whitespace).len();
        }
        let step = |by: i32| {
            d.as_bytes()
                .windows(2)
                .all(|p| i32::from(p[1]) - i32::from(p[0]) == by)
        };
        let after = j::trim(&s[end..]);
        let number = d == "119"
            || (!step(1)
                && !step(-1)
                && (j::is_match(&T.called, &s[..m.start()]) || j::is_match(&T.calls, after)));
        if d.len() < 3 || !number || unit_or_scale(after) {
            continue;
        }
        out.push_str(&s[from..m.start()]);
        out.push_str(&d);
        from = end;
    }
    out.push_str(&s[from..]);
    out
}

/// A number word with something written on it, set apart so that it can be read: पच्चिसदेखि ->
/// 25देखि, सत्रजना -> 17 जना, दुई हजार पाँचमा -> दुई हजार 5मा.
fn apart(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    // the word in front of this one and the one in front of that
    let (mut before, mut first) = (String::new(), String::new());
    let mut i = 0;
    while i < c.len() {
        if !word_char(c[i]) {
            if !java_is_whitespace(c[i]) {
                before.clear();
            }
            out.push(c[i]);
            i += 1;
            continue;
        }
        let end = (i..c.len()).find(|&e| !word_char(c[e])).unwrap_or(c.len());
        let t: String = c[i..end].iter().collect();
        let after: String = c[end..c.len().min(end + 12)].iter().collect();
        out.push_str(&apart_word(&t, &before, &first, &after));
        first = std::mem::replace(&mut before, t);
        i = end;
    }
    out
}

fn apart_word(t: &str, before: &str, first: &str, after: &str) -> String {
    let same = || t.to_string();
    if word(t).is_some() || scale(t) > 0 || j::is_match(&T.other_word, &format!("{t}{after}")) {
        return same();
    }
    let decade = after.starts_with(" दशक");
    let fraction = fraction_quarters(before) != 0 || half_word(before).is_some();
    let scaled = (scale(before) > 0 && (number(first).is_some() || half_word(first).is_some()))
        || attached(before).is_some();
    let point = T.point.contains(before);
    let ends: Vec<usize> = t.char_indices().map(|(i, _)| i).collect();
    for h in (1..ends.len().saturating_sub(1)).rev() {
        let (head, rest) = t.split_at(ends[h]);
        let unit = (unit_or_scale(rest) && scale(rest) == 0) || rest.starts_with("चोटि");
        let ending = ending(rest);
        let gap = if unit { ' ' } else { HAIR };
        // a half in front (अढाई सयभन्दा was read as 2500), or 25 सयको; दुई सयमा is read right
        if scale(head) > 0
            && (unit || ending)
            && (fraction
                || (fraction_quarters(first) != 0 && number(before).is_some())
                || (head == "सय"
                    && number(before).is_some()
                    && word(before).is_none_or(|v| v > 10)))
        {
            return format!("{head}{gap}{rest}");
        }
        if half_word(head).is_some() && ending {
            return format!("{head}{HAIR}{rest}");
        }
        let Some(v) = (if point { after_point(head) } else { word(head) }) else {
            continue;
        };
        if T.ordinal.contains(rest) {
            // सत्रौँ was read as the 70th; बीसौँ and पचासौँ are also "scores of"
            return if !fraction && (scaled || (v > 10 && v != 20 && v != 50)) {
                format!("{v}{HAIR}औँ")
            } else {
                same()
            };
        }
        if !unit && !ending {
            continue;
        }
        // सैँतीस दशमलव पाँचभन्दा was read as "37 degrees 500"
        if fraction || point {
            return format!("{head}{gap}{rest}");
        }
        // पाँचजना, दुईलाई are read right. सत्रमा: in the session; असीमा: a name; सत्तरीको दशक: the
        // seventies
        let other = head == "सत्र"
            || (decade && rest == "को")
            || (head.starts_with("अस") && !head.starts_with("अस्") && matches!(rest, "मा" | "ले"));
        if !scaled && (v < 11 || (!unit && other)) {
            return same();
        }
        return format!("{v}{gap}{rest}");
    }
    same()
}

/// What is said after दशमलव: a number of one or two figures, शून्य too.
fn after_point(t: &str) -> Option<i64> {
    match t {
        "शून्य" | "जिरो" => Some(0),
        _ if t.len() <= 2 && all_digits(t) => t.parse().ok(),
        _ => word(t),
    }
}

/// एउटा, दुईवटा, आधा: how many; "" for none.
fn pieces(t: &str) -> &'static str {
    if t == "आधा" {
        return "आधा";
    }
    let digit = (t.len() == 1).then(|| t.parse().ok()).flatten();
    match digit.or_else(|| word(t)) {
        Some(1) => "एउटा",
        Some(2) => "दुईवटा",
        Some(3) => "तीनवटा",
        Some(4) => "चारवटा",
        _ => "",
    }
}

/// Amounts told by the time of the day: औषधि बिहान 1, बेलुका 1 खानुहोस् was read as "at one in the
/// morning" -> बिहान एउटा, बेलुका एउटा. When only the last has its unit, the others get it. औषधि एक
/// शून्य एक: one in the morning, none at noon, one in the evening.
fn amounts(s: &str) -> String {
    let t = &*T;
    let mut s = s.to_string();
    if let Some(c) = j::captures(&t.dose, &s) {
        let (from, to) = c.get(0).map_or((0, 0), |m| (m.start(), m.end()));
        let all = j::group(&c, 0);
        if ["-", "शून्य", "जिरो", "0"].iter().any(|z| all.contains(z))
            && !j::is_match(&t.called, &s[..from])
            && (j::is_match(&t.medicine_word, &s) || j::is_match(&t.take, &s[to..]))
        {
            let doses: Vec<String> = ["बिहान", "दिउँसो", "बेलुका"]
                .iter()
                .enumerate()
                .filter_map(|(i, when)| {
                    let n = j::group(&c, i + 1);
                    match (pieces(n), c.get(4)) {
                        ("", _) => None,
                        (_, Some(unit)) => Some(format!("{when} {n} {}", unit.as_str())),
                        (many, None) => Some(format!("{when} {many}")),
                    }
                })
                .collect();
            if !doses.is_empty() {
                s = format!("{}{}{}", &s[..from], doses.join(", "), &s[to..]);
            }
        }
    }
    struct Amount {
        all: (usize, usize),
        number: (usize, usize),
        unit: Option<String>,
    }
    let found: Vec<Amount> = t
        .amount
        .captures_iter(&s)
        .flatten()
        .filter_map(|c| {
            let (m, n) = (c.get(0)?, c.get(2)?);
            Some(Amount {
                all: (m.start(), m.end()),
                number: (n.start(), n.end()),
                unit: c.get(3).map(|u| u.as_str().to_string()),
            })
        })
        .collect();
    let mut out = String::with_capacity(s.len());
    let (mut from, mut i) = (0, 0);
    while i < found.len() {
        let mut run: Vec<&Amount> = Vec::new();
        while let Some(a) = found.get(i) {
            let n = &s[a.number.0..a.number.1];
            let next = run
                .last()
                .is_none_or(|p| j::is_match(&t.and, &s[p.all.1..a.all.0]));
            if !next || (number(n).is_none() && n != "आधा") {
                break;
            }
            run.push(a);
            i += 1;
        }
        let Some(last) = run.last() else {
            i += 1;
            continue;
        };
        let few = run
            .iter()
            .all(|a| a.unit.is_none() && !pieces(&s[a.number.0..a.number.1]).is_empty());
        let rest = &s[last.all.1..];
        let medicine = j::is_match(&t.medicine_word, &s);
        let count = few
            && ((j::is_match(&t.take, rest) && (medicine || run.len() > 1))
                || (medicine && run.len() > 1));
        let skip = match &last.unit {
            None => !count,
            // इन्सुलिन बिहान दस, बेलुका आठ बजे 6 युनिट: is the ten an hour?
            Some(u) => j::is_match(&t.clock, u) && j::is_match(&t.dose_unit, rest),
        };
        if skip {
            continue;
        }
        for a in run.iter().filter(|a| a.unit.is_none()) {
            let n = &s[a.number.0..a.number.1];
            out.push_str(&s[from..a.number.0]);
            if count {
                out.push_str(pieces(n));
            } else {
                out.push_str(&format!("{n} {}", last.unit.as_deref().unwrap_or("")));
            }
            from = a.number.1;
        }
    }
    out.push_str(&s[from..]);
    out
}

/// राति 38.5 थियो was read as half past one: a body temperature whose degree is not said ->
/// 38.5 डिग्री थियो.
fn degree(t: &str) -> String {
    if !t.contains('.') || j::is_match(&T.no_body, t) {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len() + 16);
    let mut from = 0;
    for m in T.body.find_iter(t).flatten() {
        // अक्सिजन 40.5 छ
        if j::find(&T.no_fever, &t[..m.start()]).is_some_and(|o| !j::is_match(&T.fever, o)) {
            continue;
        }
        out.push_str(&t[from..m.end()]);
        out.push_str(" डिग्री");
        from = m.end();
    }
    out.push_str(&t[from..]);
    out
}

/// अठार मान: 180000 yen, as those who work in Japan say it (万); right after a number मान is hardly
/// anything else. पाँच सेन: 5000 yen.
fn ten_thousands(t: &str) -> String {
    let mut t = t.to_string();
    if t.contains("मान") {
        let measured = j::is_match(&T.measured_value, &t);
        let (mut out, mut from) = (String::with_capacity(t.len() + 16), 0);
        for m in T.ten_thousands.captures_iter(&t).flatten() {
            let g = |i: usize| m.get(i).map(|g| g.as_str());
            let all = m.get(0).unwrap();
            let said = all.as_str();
            // सुगर 120 मान छ, औषधि दिनुहोस्: a reading, whatever is said after it
            if measured
                && !said.ends_with("येन")
                && !said.contains("सेन")
                && !j::is_match(&T.price_before, &t[..all.start()])
                && !j::is_match(&T.price_after, &t[all.end()..])
            {
                continue;
            }
            let more = match (g(6), g(7)) {
                (Some(d), _) => Num::parse(d),
                (_, Some(d)) => number(d).map(|n| n.mul(Num::int(1000))),
                _ => Some(Num::int(0)),
            };
            let much = match (g(5), g(4)) {
                (Some(_), _) => Some(Num { m: 15, s: 1 }),
                (_, Some(d)) => number(d)
                    .map(|n| n.add(QUARTER.mul(Num::int(g(3).map_or(0, fraction_quarters))))),
                _ => None,
            };
            let (Some(more), Some(much)) = (more, much) else {
                continue;
            };
            let Some(yen) = much.mul(Num::int(10_000)).add(more).whole() else {
                continue;
            };
            if !much.gt(0) {
                continue;
            }
            out.push_str(&t[from..all.start()]);
            if let (Some(first), Some(between)) = (g(1), g(2)) {
                // बीस पच्चीस मान, 20-25 मान: from 200000 to 250000; any other number in front stays
                let least = number(first).unwrap_or(Num::int(0));
                let range = least.gt(0)
                    && least.cmp(much).is_lt()
                    && (!between.trim().is_empty() || much.cmp(least.mul(Num::int(2))).is_le());
                match least.mul(Num::int(10_000)).whole().filter(|_| range) {
                    Some(least) => {
                        out.push_str(&least);
                        out.push_str(" देखि ");
                    }
                    None => {
                        out.push_str(first);
                        out.push_str(between);
                    }
                }
            }
            out.push_str(&yen);
            out.push_str(" येन");
            from = all.end();
        }
        out.push_str(&t[from..]);
        t = out;
    }
    if !t.contains("सेन") {
        return t;
    }
    let (mut out, mut from) = (String::with_capacity(t.len() + 16), 0);
    for m in T.thousands.captures_iter(&t).flatten() {
        let yen = m
            .get(1)
            .and_then(|d| number(d.as_str()))
            .and_then(|n| n.mul(Num::int(1000)).whole());
        let (Some(yen), Some(all)) = (yen, m.get(0)) else {
            continue;
        };
        out.push_str(&t[from..all.start()]);
        out.push_str(&yen);
        out.push_str(" येन");
        from = all.end();
    }
    out.push_str(&t[from..]);
    out
}

/// बिहान 97 थियो was read as 午前97時: a reading that cannot be an hour, right after a time of the
/// day; नाप्दा (when measured) keeps it a number.
fn reading(t: &str) -> String {
    let mut found = T.reading.find_iter(t).flatten();
    let Some(first) = found.next().filter(|_| !j::is_match(&T.counted, t)) else {
        return t.to_string();
    };
    let named = j::is_match(&T.read_thing, &t[..first.start()]);
    let now = j::is_match(&T.reading_now, t);
    if named && !now && found.next().is_none() {
        return t.to_string();
    }
    let out = j::replace_java(&T.reading, t, "$1 नाप्दा$2", 0);
    if now {
        j::replace_java(&T.reading_now, &out, "$1 नाप्दा$2", 0)
    } else {
        out
    }
}

fn word_char(c: char) -> bool {
    c.is_ascii_digit()
        || (('\u{0900}'..='\u{097F}').contains(&c) && !matches!(c, '\u{0964}' | '\u{0965}'))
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
        // उन्नाइस बीसको फरक (nineteen or twenty) is next to no difference
        let t = j::replace(&T.hardly, &digits, "थोरै मात्र ", 0);
        let t = apart(&one_by_one(&amounts(&t)));
        let s: Vec<char> =
            j::replace_all_with(&T.ending_on, &t, |c| format!("{}{HAIR}", j::group(c, 0)))
                .chars()
                .collect();
        let digit = |i: usize| s.get(i).is_some_and(char::is_ascii_digit);
        let mut spans = Vec::new();
        let mut i = 0;
        while i < s.len() {
            if !word_char(s[i]) {
                i += 1;
                continue;
            }
            let mut e = i;
            // 37.5 stays one word
            while e < s.len() && (word_char(s[e]) || (s[e] == '.' && digit(e - 1) && digit(e + 1)))
            {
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
        let mut next = at;
        while next < self.tok.len() {
            let mut k = next;
            next += 1;
            if k > at && !self.joined[k] {
                break;
            }
            let t = self.tok[k].as_str();
            let mut sc = scale(t);
            if sc == 0 {
                let mut given = if k == at { first } else { None };
                let q = fraction_quarters(t);
                if k > at && cur.m == 0 && !last_num && (q != 0 || half_word(t).is_some()) {
                    // एक हजार डेढ सय = 1150, दुई हजार सवा तीन सय = 2325
                    let alone = q == 0 || scale(self.at(k + 1)) > 0;
                    let whole = match (q, alone) {
                        (0, _) => half_word(t),
                        (1, true) => Some(Num::int(1)),
                        (_, true) => None,
                        _ => number(self.at(k + 1)),
                    };
                    let on = if alone { k + 1 } else { k + 2 };
                    let Some(v) = whole.filter(|_| scale(self.at(on)) > 0) else {
                        break;
                    };
                    given = Some(v.add(QUARTER.mul(Num::int(q))));
                    if !alone {
                        k += 1;
                        next += 1;
                    }
                }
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
                if k > at && t == "छ" && !unit_or_scale(self.at(k + 1)) && !six_of(self.at(k + 1))
                {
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
        let (t, after) = (self.at(k + 1), self.at(k + 2));
        if self.tok.get(k).is_none_or(|t| t != "सय") || scale(after) > 0 || self.counted(k) {
            return None;
        }
        if t.len() <= 2 && all_digits(t) {
            return t.parse().ok().map(|n: i64| (100 + n, k + 1));
        }
        // in words (सय अठार): not एक ("a"), nor छ ("is": सुगर सय छ), nor one of two small numbers
        // (सय दुई तीन)
        let n = word(t).filter(|n| (2..=99).contains(n) && t != "छ")?;
        (n >= 10 || after == "छ" || number(after).is_none()).then_some((100 + n, k + 1))
    }

    /// हजार 5 सय: one thousand five hundred, said without एक and read as 500.
    fn lone_thousand(&self, k: usize) -> Option<(i64, usize)> {
        if self.tok[k] != "हजार" || self.counted(k) {
            return None;
        }
        let (rest, end) = self.small(k + 1)?;
        (rest >= 100 && scale(self.at(end + 1)) == 0).then_some((1000 + rest, end))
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

    /// डेढ सय 150, सवा सय 125, पौने दुई सय 175: said of blood pressure (डेढ सय बाइ एक सय), and
    /// its last word.
    fn quarter_hundred(&self, k: usize) -> Option<(i64, usize)> {
        let (half, n) = (half_word(&self.tok[k]), number(self.at(k + 1)));
        let q = fraction_quarters(&self.tok[k]);
        let (v, hundreds) = match (half, n) {
            (Some(v), _) => (v, k + 1),
            (None, Some(n)) if q != 0 => (n.add(QUARTER.mul(Num::int(q))), k + 2),
            (None, None) if q == 1 => (QUARTER.add(Num::int(1)), k + 1),
            _ => return None,
        };
        (self.at(hundreds) == "सय").then(|| (i64::from(v.mul(Num::int(100)).int_value()), hundreds))
    }

    /// Set phrases that start at word k and that the model misreads: the last word and the
    /// replacement.
    fn phrase(&self, k: usize, pressure: bool) -> Option<(usize, String)> {
        if self.tok[k] == "आधा" {
            if let Some(rest) = self.at(k + 1).strip_prefix("लिटर") {
                return Some((k + 1, format!("500 मिलिलिटर{rest}")));
            }
        }
        let (a, e) = self
            .small(k)
            .or_else(|| pressure.then(|| self.quarter_hundred(k)).flatten())?;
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
            return Some((e + 2, format!("{a}.{}", after_point(u2)?)));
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
            let (low, z) = self
                .small(if by { e + 2 } else { e + 1 })
                .or_else(|| (by && u2 == "सय").then_some((100, e + 2)))?;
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
            if let Some(r) = self.bare(k, at, n.whole(), quarters, after.as_deref()) {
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
                Big::None => {
                    // अढाई घण्टा lost its half on PLaMo 8B; साढे दुई घण्टा is read right
                    if q == 0 && v.int_value() == 2 && scale(after.as_deref().unwrap_or("")) == 0 {
                        self.put(k, k, "साढे दुई".to_string());
                    }
                    at
                }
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
                if t == "छ" && six_of(&next) {
                    self.put(k, k, "6".to_string());
                }
                // सत्र is also "session": a number only before a unit
                if let Some(v) = word(&t).filter(|&v| v > 10) {
                    if t != "सत्र" || unit_or_scale(&next) {
                        self.put(k, k, v.to_string());
                    }
                }
                k
            }
        }
    }

    /// `unsaid` for the half or quarter from word k whose number is word `at`.
    fn bare(
        &self,
        k: usize,
        at: usize,
        n: Option<String>,
        q: i64,
        after: Option<&str>,
    ) -> Option<String> {
        let than = after == Some("भन्दा");
        let beyond = self.at(at + 2);
        let bare = if self.range(at + 1) {
            None
        } else {
            let value = (!unit_or_scale(after.unwrap_or("")) && self.valued(k, at + 2))
                || (than && T.more.contains(beyond));
            let when = if than && T.before.contains(beyond) {
                Some("अघि")
            } else {
                after
            };
            unsaid(n.clone(), q, when, value)
        };
        // पौने नौ भयो was read as 59 years old; साढे सात भयो is read right
        let struck = after.is_some_and(|a| a.starts_with("भयो") || a.starts_with("भइ"))
            && fraction_quarters(&self.tok[k]) != 2
            && (k == 0 || !self.joined[k] || T.now.contains(self.tok[k - 1].as_str()));
        bare.or_else(|| struck.then(|| unsaid(n, q, Some("मा"), false)).flatten())
    }

    /// डेढदेखि दुई वर्ष: from one and a half to two years, no clock; साढे सातदेखि आठ बजेसम्म is one.
    fn range(&self, k: usize) -> bool {
        if self.at(k) != "देखि" {
            return false;
        }
        let to = if fraction_quarters(self.at(k + 1)) != 0 {
            k + 2
        } else {
            k + 1
        };
        let unit = self.at(to + 1);
        (number(self.at(to)).is_some() || half_word(self.at(to)).is_some())
            && unit_or_scale(unit)
            && !unit.starts_with("बजे")
    }

    /// The half before word `verb` is a value, no clock: सुगर साढे सातमा झर्यो, अक्सिजन साढे दुईमा छ.
    fn valued(&self, k: usize, verb: usize) -> bool {
        self.tok
            .get(verb)
            .is_some_and(|v| j::is_match(&T.value_verb, v))
            && self.tok[..k].iter().any(|t| j::is_match(&T.value_thing, t))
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
                // at the head with no polite verb and no question after it, it is the answer "yes"; as तपाईं it was read as "you"
                let yes = ending.is_empty()
                    && (k == 0 || !self.joined[k] || self.tok[k - 1] == "हजुर")
                    && !self.asks_you(k + 1);
                self.put(
                    k,
                    k,
                    if yes {
                        "हजुर,".to_string()
                    } else {
                        format!("तपाईं{ending}")
                    },
                );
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

    /// a polite verb (…नुहुन्छ, …नुभयो, सम्झिनु भयो) or a question among the words from k to the end of the sentence
    fn asks_you(&self, k: usize) -> bool {
        let mut j = k;
        while j < self.tok.len() && self.joined[j] {
            let t = &self.tok[j];
            if T.polite.is_match(t).unwrap_or(false) || T.asking.contains(t.as_str()) {
                return true;
            }
            if t.ends_with("नु")
                && j + 1 < self.tok.len()
                && self.joined[j + 1]
                && T.polite_next.is_match(&self.tok[j + 1]).unwrap_or(false)
            {
                return true;
            }
            j += 1;
        }
        j > k
            && self.s[self.spans[j - 1].1..]
                .iter()
                .find(|c| !java_is_whitespace(**c))
                == Some(&'?')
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
        out.replace(HAIR, "")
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
    let t = ten_thousands(&r.result());
    // 205मा जानुहोस् was read as "go in the year 205": a room; not a price
    let t = if j::is_match(&T.price, &t) {
        t
    } else {
        j::replace_java(&T.room, &t, "$1 नम्बर कोठामा ", 0)
    };
    reading(&degree(&t))
}
