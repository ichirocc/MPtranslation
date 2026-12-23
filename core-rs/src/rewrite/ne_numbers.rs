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
}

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

/// A plain number: a known word (1-99), up to 12 digits, or digits with a decimal part.
fn number(t: &str) -> Option<Num> {
    if let Some(&v) = T.num.get(t) {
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
        "साढे" | "साढ़े" => 2,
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
        "अढाई" | "अढाइ" => Some(Num { m: 25, s: 1 }),
        _ => None,
    }
}

fn unit_or_scale(t: &str) -> bool {
    !t.is_empty() && (scale(t) > 0 || T.units.iter().any(|u| t.starts_with(u)))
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
        let s: Vec<char> = j::replace_all_with(&T.ending_on, &digits, |c| {
            format!("{}{HAIR}", j::group(c, 0))
        })
        .chars()
        .collect();
        let word = |c: char| {
            c.is_ascii_digit()
                || (('\u{0900}'..='\u{097F}').contains(&c) && !matches!(c, '\u{0964}' | '\u{0965}'))
        };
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
                if T.word_11_99.contains(t.as_str()) && (t != "सत्र" || unit_or_scale(&next))
                {
                    self.put(k, k, T.num[t.as_str()].to_string());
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
    r.result()
}
