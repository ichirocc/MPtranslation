//! NeEnglishNumbers: English number words written in Nepali letters in digits, before the Nepali ones
//! (फाइभ हन्ड्रेड -> 500, थर्टी सेभेन पोइन्ट फाइभ -> 37.5, वान ट्वेन्टी बाइ एटी -> 120/80), decimals
//! of both languages, parts with a unit (डेढ एमजी -> 1.5), and after them the units that the model reads
//! as something else (300 सिसी -> 300 एमएल). The same order of cases as the Java, which says why.
use super::ne_numbers::word as nepali_word;
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

struct Tables {
    value: HashMap<&'static str, i64>,
    point: HashSet<&'static str>,
    by: HashSet<&'static str>,
    half: HashSet<&'static str>,
    and: HashSet<&'static str>,
    to: HashSet<&'static str>,
    oh: HashSet<&'static str>,
    quarter: HashSet<&'static str>,
    zero: HashSet<&'static str>,
    scale: HashSet<&'static str>,
    or: HashSet<&'static str>,
    times: HashMap<&'static str, i64>,
    nth: HashMap<&'static str, i64>,
    endings: Vec<&'static str>,
    units: Vec<&'static str>,
    counted: Vec<&'static str>,
    amount: Vec<&'static str>,
    part: HashMap<&'static str, i64>,
    time: Vec<&'static str>,
    label: HashSet<&'static str>,
    taken: HashSet<&'static str>,
    clock: HashSet<&'static str>,
    own: Vec<&'static str>,
    cc: Regex,
    bottles: Regex,
    micro: Regex,
    iu: Regex,
    powder: Regex,
    drop: Regex,
    body: Regex,
    each: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let n = |s: &str| format!("NeEnglishNumbers.{s}");
    let words = |s: &str| tables::words(&n(s));
    let list = |s: &str| tables::list(&n(s));
    let numbers = |s: &str| tables::numbers(&n(s));
    let p = |s: &str| tables::pattern(&n(s));
    Tables {
        value: numbers("VALUE"),
        point: words("POINT"),
        by: words("BY"),
        half: words("HALF"),
        and: words("AND"),
        to: words("TO"),
        oh: words("OH"),
        quarter: words("QUARTER"),
        zero: words("ZERO"),
        scale: words("SCALE"),
        or: words("OR"),
        times: numbers("TIMES"),
        nth: numbers("NTH"),
        endings: list("ENDINGS"),
        units: list("UNITS"),
        counted: list("COUNTED"),
        amount: list("AMOUNT"),
        part: numbers("PART"),
        time: list("TIME"),
        label: words("LABEL"),
        taken: words("TAKEN"),
        clock: words("CLOCK"),
        own: list("OWN"),
        cc: p("CC"),
        bottles: p("BOTTLES"),
        micro: p("MICRO"),
        iu: p("IU"),
        powder: p("POWDER"),
        drop: p("DROP"),
        body: p("BODY"),
        each: p("EACH"),
    }
});

fn value_of(s: &str) -> Option<i64> {
    T.value.get(s).copied()
}

/// ट्वेन्टीफाइभ: tens and ones written as one word
fn glued(s: &str) -> Option<i64> {
    let n = s.chars().count();
    s.char_indices()
        .enumerate()
        .filter(|(k, _)| *k >= 5 && k + 2 < n)
        .find_map(|(_, (at, _))| {
            let tens = value_of(&s[..at]).filter(|v| (20..=90).contains(v))?;
            let one = value_of(&s[at..]).filter(|v| (1..=9).contains(v))?;
            Some(tens + one)
        })
}

fn known(s: &str) -> bool {
    value_of(s).is_some()
        || glued(s).is_some()
        || T.point.contains(s)
        || T.by.contains(s)
        || T.half.contains(s)
        || T.times.contains_key(s)
        || T.nth.contains_key(s)
}

fn starts(s: &str, any: &[&str]) -> bool {
    any.iter().any(|u| s.starts_with(u))
}

fn letter(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{963}' | '\u{970}'..='\u{97F}' | '\u{200C}' | '\u{200D}')
}

/// One word: where it stands, the number word in it and the ending written on it.
struct W {
    from: usize,
    to: usize,
    all: String,
    /// where the ending begins
    cut: Cell<usize>,
}

impl W {
    fn new(from: usize, to: usize, s: &str) -> W {
        let all = s.replace(['\u{200C}', '\u{200D}'], "");
        let mut cut = all.len();
        if !known(&all) {
            let on = |e: &&&str| all.len() > e.len() && all.ends_with(**e);
            if let Some(e) = T
                .endings
                .iter()
                .filter(on)
                .find(|e| known(&all[..all.len() - e.len()]))
            {
                cut -= e.len();
            }
        }
        W {
            from,
            to,
            all,
            cut: Cell::new(cut),
        }
    }
    fn word(&self) -> &str {
        &self.all[..self.cut.get()]
    }
    fn ending(&self) -> &str {
        &self.all[self.cut.get()..]
    }
    fn plain(&self) -> bool {
        self.cut.get() == self.all.len()
    }
    /// -1: no English number
    fn value(&self) -> i64 {
        value_of(self.word())
            .or_else(|| glued(self.word()))
            .unwrap_or(-1)
    }
    fn digit(&self) -> bool {
        (0..=9).contains(&self.value())
    }
    /// a number word of Nepali itself (0-99), -1 for any other word
    fn nepali(&self) -> i64 {
        if T.zero.contains(self.word()) {
            return 0;
        }
        nepali_word(self.word()).unwrap_or(-1)
    }
    /// पाँचको: the ending comes off a number word of Nepali too
    fn split(&self) -> &W {
        if self.value() < 0 && self.plain() && self.nepali() < 0 {
            for e in &T.endings {
                if self.all.len() > e.len() && self.all.ends_with(e) {
                    self.cut.set(self.all.len() - e.len());
                    if self.nepali() >= 0 {
                        return self;
                    }
                    self.cut.set(self.all.len());
                }
            }
        }
        self
    }
    fn ten(&self) -> bool {
        (10..=19).contains(&self.value())
    }
    fn tens(&self) -> bool {
        let v = self.value();
        (20..=90).contains(&v) && v % 10 == 0
    }
}

/// What is written for the words up to `end`. `whole`: the ending of the last word is in it or left out.
/// `glued`: written on the digits in front (2 पोइन्ट फाइभ).
struct Read {
    digits: String,
    end: usize,
    whole: bool,
    glued: bool,
}

fn read(digits: impl Into<String>, end: usize) -> Option<Read> {
    Some(Read {
        digits: digits.into(),
        end,
        whole: false,
        glued: false,
    })
}

fn read_whole(digits: String, end: usize) -> Option<Read> {
    read(digits, end).map(|r| Read { whole: true, ..r })
}

/// A value and the word after it.
type Number = Option<(i64, usize)>;

struct Said<'a> {
    t: &'a str,
    w: Vec<W>,
}

/// A digit as Java's `Character.isDigit` reads the ones said here: ASCII, Devanagari, full-width
fn digit(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '०'..='९' | '０'..='９')
}

impl Said<'_> {
    fn between(&self, i: usize) -> &str {
        &self.t[self.w[i - 1].to..self.w[i].from]
    }

    /// The words i-1 and i stand side by side, nothing written on the first.
    fn joined(&self, i: usize) -> bool {
        i > 0
            && i < self.w.len()
            && self.w[i - 1].plain()
            && matches!(self.between(i), " " | "-" | "  ")
    }

    fn unit(&self, i: usize) -> bool {
        if i < 1 || i >= self.w.len() || !j::blank(self.between(i)) {
            return false;
        }
        let x = self.w[i].all.as_str();
        // दिन्छु: gives, not days
        !starts(x, &["दिनु", "दिन्"]) && starts(x, &T.units)
    }

    fn counted(&self, i: usize) -> bool {
        self.unit(i) && starts(&self.w[i].all, &T.counted)
    }

    fn amount(&self, i: usize) -> bool {
        self.unit(i) && !self.w[i].all.starts_with("मिलिय") && starts(&self.w[i].all, &T.amount)
    }

    /// "point" at word i, with a word on both sides
    fn point(&self, i: usize) -> bool {
        self.joined(i) && T.point.contains(self.w[i].word()) && self.joined(i + 1)
    }

    /// The number in digits right in front of a place in the text.
    fn in_front(&self, at: usize) -> Option<i64> {
        let head = self.t[..at].trim_end_matches(' ');
        let spaces = at - head.len();
        let rest = head.trim_end_matches(digit);
        let digits: Vec<i64> = head[rest.len()..]
            .chars()
            .map(|c| {
                i64::from(
                    c as u32 % 0x10
                        - if c.is_ascii() || matches!(c, '０'..='９') {
                            0
                        } else {
                            6
                        },
                )
            })
            .collect();
        if digits.is_empty()
            || !(1..=2).contains(&spaces)
            || digits.len() > 3
            || rest.ends_with(['.', ',', ':', '/', '-'])
        {
            return None;
        }
        Some(digits.iter().fold(0, |v, d| v * 10 + d))
    }

    fn by(&self, i: usize) -> bool {
        self.joined(i) && T.by.contains(self.w[i].word())
    }

    fn followed_by_scale(&self, i: usize) -> bool {
        self.joined(i + 1)
            && (matches!(self.w[i + 1].value(), 100 | 1000)
                || T.scale.contains(self.w[i + 1].all.as_str()))
    }

    fn scale(&self, i: usize) -> bool {
        self.joined(i) && matches!(self.w[i].value(), 100 | 1000)
    }

    fn read(&self, i: usize) -> Option<Read> {
        let (w, t) = (&self.w, &*T);
        let a = &w[i];
        let before = (i > 0 && j::blank(self.between(i))).then(|| &w[i - 1]);
        let label = before.is_some_and(|b| t.label.contains(b.all.as_str()));
        let taken = before.is_some_and(|b| t.taken.contains(b.all.as_str()));
        if t.half.contains(a.word()) {
            return (a.plain() && (self.unit(i + 1) || taken)).then(|| read("आधा", i + 1))?;
        }
        if t.quarter.contains(a.word()) {
            return (a.plain() && (self.counted(i + 1) || taken)).then(|| read("1/4", i + 1))?;
        }
        if t.part.contains_key(a.all.as_str()) {
            return self.part(i);
        }
        // दुई पोइन्ट फाइभ, शून्य दशमलव एक दुई पाँच. सैंतीस दशमलव पाँच is left to ne_numbers
        let own = if a.value() < 0 { self.nepali(i) } else { None };
        if let Some((v, at)) = own.filter(|_| !self.scale(i + 1)) {
            let f = self.point(at).then(|| self.fraction(at + 1, v)).flatten()?;
            let left = v > 0
                && f.end - at == 2
                && w[at + 1].value() < 0
                && !f.digits.starts_with('0')
                && !f.digits.ends_with(',')
                && !w[at].word().starts_with("दस");
            return (!left).then(|| read(format!("{v}.{}", f.digits), f.end))?;
        }
        if own.is_none()
            && a.value() < 0
            && !t.times.contains_key(a.word())
            && !t.point.contains(a.word())
        {
            return None;
        }
        // a string of single digits: a telephone number, a code, a year read digit by digit
        let (mut s, mut k, mut count, mut twice) = (String::new(), i, 0, false);
        while k < w.len() && (k == i || self.joined(k)) {
            let x = &w[k];
            let next = self.joined(k + 1) && w[k + 1].digit();
            if let Some(&n) = t.times.get(x.word()).filter(|_| x.plain() && next) {
                for _ in 0..n {
                    s += &w[k + 1].value().to_string();
                }
                (count, k, twice) = (count + n, k + 2, true);
                continue;
            }
            let oh = k > i && t.oh.contains(x.all.as_str()) && next;
            if !oh && !x.digit() || self.followed_by_scale(k) {
                break;
            }
            s += &(if oh { 0 } else { x.value() }).to_string();
            (count, k) = (count + 1, k + 1);
        }
        let run: i64 = if (2..=3).contains(&count) && !twice {
            s.parse().ok()?
        } else {
            -1
        };
        let middle_to = run >= 0 && count == 3 && t.to.contains(w[i + 1].word());
        let range = middle_to && a.value() < w[i + 2].value(); // one to three
        if run >= 0 && self.point(k) {
            let f = self.fraction(k + 1, if range { w[i + 2].value() } else { run });
            if let Some(f) = f.filter(|_| range || (30..=250).contains(&run)) {
                return if range {
                    let to = w[i + 2].value();
                    read(format!("{}-{to}.{}", a.value(), f.digits), f.end)
                } else {
                    read(format!("{run}.{}", f.digits), f.end)
                };
            }
            if count == 2 {
                return None; // टु | थ्री पोइन्ट फाइभ
            }
        }
        if run >= 50 && self.by(k) {
            if let Some((m, end)) = self.lower(k + 1) {
                return read(format!("{run}/{m}"), end);
            }
        }
        if count >= 3 || twice {
            if range && self.unit(i + 3) {
                return read(format!("{}-{}", a.value(), w[i + 2].value()), i + 3);
            }
            if middle_to && a.value() == w[i + 2].value() {
                return read(format!("{0}対{0}", a.value()), i + 3);
            }
            return read(s, k);
        }
        if t.times.contains_key(a.word()) {
            return None;
        }
        if t.point.contains(a.word()) {
            return self.point_first(i, before);
        }
        self.counted_number(i, label)
    }

    /// point five; 2 पोइन्ट फाइभ. After a number that was not read it is no "0."
    fn point_first(&self, i: usize, before: Option<&W>) -> Option<Read> {
        if !self.joined(i + 1) {
            return None;
        }
        let digits = self.in_front(self.w[i].from);
        let f = self.fraction(i + 1, digits.unwrap_or(0))?;
        if digits.is_some() {
            return (f.end - i > 2 || self.w[i + 1].value() >= 0).then(|| Read {
                digits: format!(".{}", f.digits),
                end: f.end,
                whole: false,
                glued: true,
            });
        }
        let alone = before
            .is_none_or(|b| b.value() < 0 && b.nepali() < 0 && !T.scale.contains(b.all.as_str()));
        let from = before.map_or(self.w[i].from, |b| b.from);
        (self.unit(f.end) && self.in_front(from).is_none() && alone)
            .then(|| read(format!("0.{}", f.digits), f.end))?
    }

    fn counted_number(&self, i: usize, label: bool) -> Option<Read> {
        let (w, t) = (&self.w, &*T);
        let a = &w[i];
        let (v, e) = self.number(i)?;
        let sure = e - i >= 2 || v >= 11 && !matches!(v, 80 | 100 | 1000);
        // thirty seven point five
        if self.point(e) {
            if let Some(f) = self.fraction(e + 1, v) {
                return read(format!("{v}.{}", f.digits), f.end);
            }
        }
        // one and a half tablets: never "half a tablet"
        if self.joined(e) && t.and.contains(w[e].all.as_str()) {
            let article = self.joined(e + 1) && matches!(w[e + 1].all.as_str(), "अ" | "ए");
            let q = if article { e + 2 } else { e + 1 };
            if self.joined(q) && t.half.contains(w[q].word()) {
                return read(format!("{v}.5"), q + 1);
            }
        }
        if e - i == 1 && self.joined(e) {
            // one fourth, three fourths, one third
            if let Some(nth) = t.nth.get(w[e].word()) {
                if matches!((nth, v), (4, 1 | 3) | (3, 1 | 2)) {
                    return read(format!("{v}/{nth}"), e + 1);
                }
            }
            if (1..=12).contains(&v) {
                if let Some(r) = self.o_clock(e, v).or_else(|| self.half_day(e, v, "")) {
                    return Some(r);
                }
            }
        }
        // one twenty by eighty
        let (mut upper, mut by) = (v, e);
        if (1..=2).contains(&v) && self.joined(e) {
            if let Some((m, end)) = self.number(e).filter(|m| (10..=99).contains(&m.0)) {
                (upper, by) = (v * 100 + m, end);
            }
        }
        if upper >= 50 && self.by(by) {
            if let Some((m, end)) = self.lower(by + 1) {
                return read(format!("{upper}/{m}"), end);
            }
        }
        // twenty to thirty minutes
        if self.joined(e) && t.to.contains(w[e].word()) && w[e].plain() && self.joined(e + 1) {
            if let Some((m, end)) = self.said(e + 1) {
                if m > v && (v >= 10 || m >= 10) && (self.unit(end) || v >= 11) {
                    return read(format!("{v}-{m}"), end);
                }
            }
        }
        if self.joined(e) && !self.followed_by_scale(e) {
            if let Some((m, end)) = self.number(e) {
                if let Some(r) = self.beside(i, label, v, m, end) {
                    return Some(r);
                }
            }
        }
        // on the thirty first
        if e - i == 2 && t.nth.contains_key(w[e - 1].word()) && w[e - 1].ending() == "मा" {
            return read(format!("{v} तारिख"), e);
        }
        (sure || label || self.unit(e) || matches!(a.ending(), "वटा" | "जना" | "ओटा") || self.or(e))
            .then(|| read(v.to_string(), e))?
    }

    /// eight o'clock
    fn o_clock(&self, e: usize, v: i64) -> Option<Read> {
        let w = &self.w;
        let apart = T.oh.contains(w[e].all.as_str())
            && self.joined(e + 1)
            && w[e + 1].all.starts_with("क्लक");
        let q = if apart { e + 1 } else { e };
        let x = if apart {
            format!("ओ{}", w[q].all)
        } else {
            w[e].all.clone()
        };
        let rest = tail(x.strip_prefix("ओक्लक")?)?;
        let ma = rest.is_empty() && self.joined(q + 1) && w[q + 1].all == "मा";
        read_whole(format!("{v} बजे{rest}"), if ma { q + 2 } else { q + 1 })
    }

    /// Two numbers side by side: five, six days / nineteen ninety six / seven thirty.
    fn beside(&self, i: usize, label: bool, v: i64, m: i64, end: usize) -> Option<Read> {
        let w = &self.w;
        let ending = w[end - 1].ending();
        let units = self.unit(end);
        if (1..=12).contains(&v) && matches!(m, 15 | 30 | 45) && !label {
            if let Some(r) = self.half_day(end, v, &format!(":{m}")) {
                return Some(r);
            }
            let next = w.get(end).map_or("", |x| x.all.as_str());
            if T.clock.contains(ending) || T.clock.contains(next) && ending.is_empty() {
                let said = ending.is_empty() && next.starts_with("बजे");
                let hour = if said { "" } else { " बजे" };
                let on = if ending == "मा" { "" } else { ending };
                return read_whole(format!("{v}:{m}{hour}{on}"), end);
            }
            if !units && !self.labelled(i) && (v > 2 || self.of_time()) {
                return read(format!("{v}:{m} बजे"), end);
            }
        }
        // two tablets each
        if v <= 9 && m == v && self.counted(end) {
            let own = T.own[v as usize];
            return read(format!("{own} {own}"), end);
        }
        if v <= 9 && m <= 10 && m == v + 1
            || matches!((v, m), (5, 10) | (10, 12) | (10, 15) | (10, 20))
        {
            return read(format!("{v}-{m}"), end);
        }
        let two_digits = (10..=99).contains(&m);
        if matches!(v, 19 | 20) && two_digits {
            return read((v * 100 + m).to_string(), end);
        }
        // six, nineteen eighty three
        let year =
            matches!(m, 19 | 20) && self.joined(end) && self.number(end).is_some_and(|n| n.0 >= 10);
        if (1..=9).contains(&v) && two_digits && !year {
            // two ten mg tablets: 10 mg, twice; 210 mg is no dose people say
            if v >= 2
                && !label
                && matches!(m, 10 | 15 | 20)
                && self.joined(end)
                && starts(&w[end].all, &["एमजी", "मिग्रा", "मिलिग्राम"])
            {
                return read(format!("{} {m}", T.own[v as usize]), end);
            }
            let one = v * 100 + m; // one ten to one forty
            let to = (self.joined(end) && T.to.contains(w[end].word()) && self.joined(end + 1))
                .then(|| self.said(end + 1))
                .flatten();
            return match to {
                Some((to, end)) if to > one => read(format!("{one}-{to}"), end),
                _ => read(one.to_string(), end),
            };
        }
        if units && !label && v < m && m <= 9 {
            return read(format!("{v}-{m}"), end); // five seven days
        }
        (v <= 9 && m <= 9 && v != m && (label || units)).then(|| read(format!("{v}{m}"), end))?
    }

    /// The sentence speaks of a time: वान थर्टी is 130 (blood pressure, sugar) in any other.
    fn of_time(&self) -> bool {
        self.w.iter().any(|x| starts(&x.all, &T.time))
    }

    /// डेढ एमजी, सवा दुई एमजी, पौने दुई एमजी, साढे सात एमजी
    fn part(&self, i: usize) -> Option<Read> {
        let w = &self.w;
        let more = T.part[w[i].all.as_str()]; // in quarters
        if more >= 5 || w[i].all == "आधा" {
            const LARGE: [&str; 5] = ["लिटर", "किलो", "केजी", "ग्राम", "मिटर"];
            let as_said = more == 2 && w.get(i + 1).is_some_and(|x| starts(&x.all, &LARGE));
            let n = match more {
                2 => "0.5",
                6 => "1.5",
                _ => "2.5",
            };
            return (self.amount(i + 1) && !as_said).then(|| read(n, i + 1))?;
        }
        let next = self.joined(i + 1);
        let n = next.then(|| self.number(i + 1)).flatten().or_else(|| {
            let v = if next { w[i + 1].nepali() } else { 0 };
            (v > 0).then_some((v, i + 2))
        });
        let Some((n, end)) = n else {
            let one = if more > 0 { "1.25" } else { "0.75" };
            return (more != 2 && self.amount(i + 1)).then(|| read(one, i + 1))?;
        };
        if !(1..=99).contains(&n) || !self.amount(end) {
            return None;
        }
        read(
            match more {
                2 => format!("{n}.5"),
                1.. => format!("{n}.25"),
                _ => format!("{}.75", n - 1),
            },
            end,
        )
    }

    fn labelled(&self, i: usize) -> bool {
        self.w[i.saturating_sub(4)..i]
            .iter()
            .any(|x| T.label.contains(x.all.as_str()))
    }

    /// The word e joins the number before it to another number of the same thing (टु देखि थ्री ट्याब्लेट).
    fn or(&self, e: usize) -> bool {
        let w = &self.w;
        let on = w[e - 1].ending() == "देखि" && e < w.len() && self.between(e) == " ";
        let q = if on { e } else { e + 1 };
        if !on && !(self.joined(e) && T.or.contains(w[e].all.as_str()) && self.joined(q)) {
            return false;
        }
        self.number(q)
            .is_some_and(|(m, end)| m >= 11 || self.unit(end))
    }

    /// a.m. or p.m. at word i, written with the word for the part of the day: नाइन पिएम -> राति 9 बजे
    fn half_day(&self, i: usize, hour: i64, minutes: &str) -> Option<Read> {
        if !self.joined(i) {
            return None;
        }
        let (mut x, mut e) = (self.w[i].all.clone(), i + 1);
        if matches!(x.as_str(), "ए" | "पी" | "पि") && self.joined(e) {
            x += &self.w[e].all;
            e += 1;
        }
        let am = x.strip_prefix("एएम");
        let rest = am
            .or_else(|| x.strip_prefix("पीएम"))
            .or_else(|| x.strip_prefix("पिएम"))?;
        let rest = tail(rest)?;
        let part = match (am.is_some(), hour) {
            (true, 12 | ..=3) => "राति",
            (true, _) => "बिहान",
            (false, 12 | ..=4) => "दिउँसो",
            (false, ..=7) => "बेलुका",
            _ => "राति",
        };
        if rest.is_empty() && self.joined(e) && self.w[e].all == "मा" {
            e += 1;
        }
        read_whole(format!("{part} {hour}{minutes} बजे{rest}"), e)
    }

    /// The second number of a blood pressure: eighty, eight zero.
    fn lower(&self, i: usize) -> Number {
        if !self.joined(i) {
            return None;
        }
        let w = &self.w;
        let one = |k: usize| (self.joined(k) && w[k].digit()).then(|| w[k].value());
        let mut m = self.number(i)?;
        if m.0 < 20 && w[i].digit() {
            if let Some(d) = one(i + 1) {
                m = (w[i].value() * 10 + d, i + 2);
                if let Some(d) = one(i + 2).filter(|_| m.0 < 20) {
                    m = (m.0 * 10 + d, i + 3);
                }
            }
        }
        Some(m).filter(|m| (20..=200).contains(&m.0))
    }

    /// A number of Nepali itself up to 999: दुई, सैंतीस, एक सय एक.
    fn nepali(&self, i: usize) -> Number {
        let w = &self.w;
        let (mut v, mut e) = (w[i].nepali(), i + 1);
        if w[i].all == "सय" {
            v = 100;
        } else if (1..=9).contains(&v) && self.joined(e) && w[e].all == "सय" {
            v *= 100;
            e += 1;
        } else {
            return (v >= 0).then_some((v, e));
        }
        let r = if self.joined(e) { w[e].nepali() } else { -1 };
        Some(if r > 0 { (v + r, e + 1) } else { (v, e) })
    }

    /// What is said after "point", in either language: digit by digit (one two five), or one number
    /// (twenty five). `whole`: the number before the point. A last digit that counts what follows, or begins
    /// the next number, is no part of it: 37.5 | टु घण्टा अघि, 37.5 | वान ट्वेन्टी बाइ एटी.
    fn fraction(&self, i: usize, whole: i64) -> Option<Read> {
        let w = &self.w;
        let body = (34..=43).contains(&whole) || (94..=108).contains(&whole);
        let (mut f, mut q) = (String::new(), i);
        while q < w.len() && (q == i || self.joined(q)) && f.len() < 4 {
            let x = w[q].split();
            let d = if x.digit() { x.value() } else { x.nepali() };
            let next_number = || {
                whole > 0
                    && (body || d == 1 || d == 2)
                    && self.joined(q + 1)
                    && self.two(q + 1).is_some()
            };
            if !(0..=9).contains(&d)
                || self.followed_by_scale(q)
                || q > i && (x.word() == "छ" || next_number())
            {
                break;
            }
            f += &d.to_string();
            q += 1;
        }
        if f.len() > 1 && (self.counted(q) && (body || !f.ends_with('5')) || self.point(q)) {
            f.pop();
            return read(f + ",", q - 1);
        }
        // point one twenty five
        if f.len() == 1 && whole == 0 && self.joined(q) {
            if let Some((m, end)) = self.two(q) {
                if self.unit(end) && !self.counted(end) {
                    f += &m.to_string();
                    q = end;
                }
            }
        }
        if !f.is_empty() {
            return read(f, q);
        }
        if i >= w.len() {
            return None;
        }
        // दशमलव एक सय पच्चीस
        let hundreds = || self.nepali(i).filter(|m| whole == 0 && m.0 >= 100);
        let (m, end) = self.two(i).or_else(hundreds)?;
        read(m.to_string(), end)
    }

    /// A number of two digits in either language.
    fn two(&self, i: usize) -> Number {
        self.small(i)
            .or_else(|| {
                let v = self.w[i].split().nepali();
                (v >= 0).then_some((v, i + 1))
            })
            .filter(|m| (10..=99).contains(&m.0))
    }

    /// One number from word i on. Sums only: 5 100 -> 500, 2 1000 11 -> 2011, 20 5 -> 25.
    fn number(&self, i: usize) -> Number {
        let h = self.hundreds(i)?;
        if h.0 < 1000 && self.joined(h.1) && self.w[h.1].value() == 1000 {
            let e = h.1 + 1;
            let rest = self.joined(e).then(|| self.hundreds(e)).flatten();
            return Some(match rest.filter(|r| r.0 < 1000) {
                Some(r) => (h.0 * 1000 + r.0, r.1),
                None => (h.0 * 1000, e),
            });
        }
        Some(h)
    }

    fn hundreds(&self, i: usize) -> Number {
        let Some(s) = self.small(i) else {
            return match self.w.get(i)?.value() {
                1000 => Some((1000, i + 1)),
                100 => Some(self.rest(100, i + 1)),
                _ => None,
            };
        };
        let hundred = s.0 > 0 && s.0 < 100 && self.joined(s.1) && self.w[s.1].value() == 100;
        Some(if hundred {
            self.rest(s.0 * 100, s.1 + 1)
        } else {
            s
        })
    }

    /// a hundred twenty five, a hundred and two; but 500 | two tablets, 100 | to two hundred
    fn rest(&self, v: i64, e: usize) -> (i64, usize) {
        let w = &self.w;
        let and = self.joined(e) && T.and.contains(w[e].all.as_str());
        let q = if and { e + 1 } else { e };
        if !self.joined(q) {
            return (v, e);
        }
        let to = (T.to.contains(w[q].word()) && self.joined(q + 1))
            .then(|| self.number(q + 1))
            .flatten();
        let mut r = if to.is_some_and(|t| t.0 >= 10) || self.up_to(q) {
            None
        } else {
            self.small(q)
        };
        if r.is_none() && to.is_none() && w[q].all != "छ" && w[q].nepali() > 0 {
            r = Some((w[q].nepali(), q + 1));
        }
        match r {
            Some(r) if r.0 > 9 || !self.counted(r.1) => (v + r.0, r.1),
            _ => (v, e),
        }
    }

    fn small(&self, i: usize) -> Number {
        let x = self.w.get(i)?;
        let v = x.value();
        if x.digit() || x.ten() || v > 20 && v < 100 && !x.tens() {
            return Some((v, i + 1));
        }
        // दुई हन्ड्रेड
        if v < 0 && (1..=9).contains(&x.nepali()) && x.all != "छ" && self.scale(i + 1) {
            return Some((x.nepali(), i + 1));
        }
        if !x.tens() {
            return None;
        }
        if self.joined(i + 1) {
            let y = &self.w[i + 1];
            let hundred = self.joined(i + 2) && self.w[i + 2].value() == 100;
            if y.digit() && y.value() > 0 && !hundred && !self.up_to(i + 1) {
                return Some((v + y.value(), i + 2));
            }
            if let Some(nth) = T.nth.get(y.word()) {
                return Some((v + nth, i + 2));
            }
            // ट्वेन्टी पाँच एमजी is 25; but फिफ्टी | एक पटक
            if (1..=9).contains(&y.nepali())
                && y.all != "छ"
                && (self.amount(i + 2) || self.point(i + 2))
            {
                return Some((v + y.nepali(), i + 2));
            }
        }
        Some((v, i + 1))
    }

    /// A number the way it is said: one twenty is 120.
    fn said(&self, i: usize) -> Number {
        let n = self.number(i)?;
        if (1..=9).contains(&n.0) && n.1 == i + 1 && self.joined(i + 1) {
            if let Some(m) = self.number(i + 1).filter(|m| (10..=99).contains(&m.0)) {
                return Some((n.0 * 100 + m.0, m.1));
            }
        }
        Some(n)
    }

    /// The word i is "to", not a two: फिफ्टी टु हन्ड्रेड, सेभेन्टी टु वान टेन; but सेभेन्टी टु |
    /// वान ट्वेन्टी बाइ एटी.
    fn up_to(&self, i: usize) -> bool {
        if !T.to.contains(self.w[i].word()) || !self.joined(i + 1) {
            return false;
        }
        let next = self.w[i + 1].value();
        if next >= 10 {
            return next != 1000;
        }
        next == 1
            && self
                .said(i + 1)
                .is_some_and(|(m, end)| m >= 100 && !self.by(end))
    }
}

/// What may be written on a word of time; मा is left out (बजे मा).
fn tail(x: &str) -> Option<&str> {
    match x {
        "" | "मा" => Some(""),
        x => T.endings.contains(&x).then_some(x),
    }
}

/// Before the numbers of Nepali: what was said as numbers, in digits.
pub fn to_digits(text: &str) -> String {
    let mut w: Vec<W> = Vec::new();
    let mut from = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (from, letter(c)) {
            (None, true) => from = Some(at),
            (Some(f), false) => {
                w.push(W::new(f, at, &text[f..at]));
                from = None;
            }
            _ => {}
        }
    }
    let number_word = |x: &W| {
        x.value() >= 0
            || T.half.contains(x.word())
            || T.point.contains(x.word())
            || T.quarter.contains(x.word())
            || T.part.contains_key(x.all.as_str())
    };
    if !w.iter().any(number_word) {
        return text.to_string();
    }
    let s = Said { t: text, w };
    let w = &s.w;
    let (mut out, mut done, mut number, mut i) = (String::new(), 0, String::new(), 0);
    while i < w.len() {
        // the Japanese test N3
        if w[i].all == "एन"
            && s.joined(i + 1)
            && (1..=5).contains(&w[i + 1].value())
            && !(s.joined(i + 2) && w[i + 2].value() >= 0)
        {
            let level = &w[i + 1];
            out += &text[done..w[i].from];
            out += &format!("N{}{}", level.value(), level.ending());
            done = level.to;
            i += 2;
            continue;
        }
        let Some(r) = s.read(i) else {
            i += 1;
            continue;
        };
        let last = &w[r.end - 1];
        let mut from = w[i].from;
        if r.glued {
            from = done + text[done..from].trim_end_matches(' ').len();
        }
        // 37.5, 2 घण्टा अघि: two numbers side by side were read as one
        let two = done > 0
            && done < from
            && j::blank(&text[done..from])
            && r.digits.starts_with(digit)
            && out.ends_with(digit);
        if two && (number.contains('.') || r.digits.contains('/') || s.unit(r.end)) {
            out.push(',');
        }
        out += &text[done..from];
        out += &r.digits;
        if !r.whole {
            out += last.ending();
        }
        done = last.to;
        i = r.end;
        number = r.digits;
    }
    out + &text[done..]
}

/// The units the model reads as something else, after the numbers are digits.
pub fn units(text: &str) -> String {
    let t = &*T;
    let every = |r: &Regex, s: &str, with: &str| j::replace_java(r, s, with, usize::MAX);
    let mut s = every(&t.bottles, text, "$1 बोतल");
    s = every(&t.cc, &s, "$1 एमएल");
    s = every(&t.micro, &s, "$1 माइक्रोग्राम");
    s = every(&t.iu, &s, "$1 युनिट");
    s = every(&t.powder, &s, "$1 प्याकेट");
    let own = |w: &str| t.own.iter().position(|o| *o == w);
    if j::is_match(&t.body, &s) {
        s = j::replace_all_with(&t.drop, &s, |c| {
            let n = j::group(c, 1);
            format!("{} थोपा", own(n).map_or(n.to_string(), |n| n.to_string()))
        });
    }
    let (mut out, mut from) = (String::new(), 0);
    for c in t.each.captures_iter(s.as_str()).flatten() {
        let (Some(all), Some(second)) = (c.get(0), c.get(2)) else {
            continue;
        };
        let amount = match second.as_str() {
            "दस" => "10",
            a => a,
        };
        let v: f64 = amount.parse().unwrap_or(0.0);
        let n = own(j::group(&c, 1)).unwrap_or(0);
        let range = v == (n + 1) as f64 || n == 5 && v == 10.0;
        if !range && v <= (n + 2) as f64 {
            continue;
        }
        out += &s[from..all.start()];
        if range {
            out += &format!("{n}-{amount}");
            from = second.end();
            continue;
        }
        let g = |i| j::group(&c, i);
        out += &format!("{amount} {}{}{} {} वटा", g(3), g(4), g(5), g(1));
        from = all.end();
    }
    out + &s[from..]
}
