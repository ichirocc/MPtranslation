//! ViAmounts: amounts and readings said in Vietnamese words in digits, before `vi_input` reads the rest
//! (không phẩy hai lăm miligam -> 0,25 mg, một trăm ba mươi tám mươi -> 130/80 mmHg, ba tám rưỡi -> 38,5 độ,
//! ba bốn ngày -> 3-4 ngày). What could be two things stays as it was said. The same order of cases as the
//! Java, which says why.
use super::tables;
use super::vi_numbers::letter_or_digit;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

struct Tables {
    digit: HashMap<&'static str, i64>,
    /// the words of a unit and how it is written, the longest first
    unit: Vec<(Vec<&'static str>, &'static str)>,
    sets: HashMap<&'static str, HashSet<&'static str>>,
    oxygen_given: Regex,
    degrees: Regex,
}

const SETS: &[&str] = &[
    "BEHIND",
    "POINT",
    "HALF",
    "ODD",
    "THOUSAND",
    "COUNTED",
    "OVER",
    "AFTER_DOT",
    "YEARS",
    "PERSON",
    "NO_IF",
    "WHEN",
    "SOME",
    "NOT_FEW",
    "MONEY",
    "ROOM",
    "PERIOD",
    "NOT_EVERY",
    "AFTER_TENTH",
    "PULSE",
    "TITLE",
    "RANK",
    "SAID",
    "TO_WHOM",
    "NEXT",
    "DOWN",
    "FEEL",
    "NOT_BODY",
    "NO_BE",
    "GIVEN",
    "LIQUID",
    "DRUNK",
    "NTH",
    "BED",
    "AFTER_ROOM",
    "MEASURED",
    "OTHERWISE",
    "TO_DAD",
    "HOW_MANY",
    "WEIGHS",
    "ON_DAY",
    "THAT_MONTH",
    "MONTH",
    "SMALL",
    "SPOONS",
    "NOT_KILO",
];

static T: LazyLock<Tables> = LazyLock::new(|| Tables {
    digit: tables::numbers("ViAmounts.DIGIT"),
    unit: tables::pairs("ViAmounts.UNIT")
        .into_iter()
        .map(|(said, written)| (said.split(' ').collect(), written))
        .collect(),
    sets: SETS
        .iter()
        .map(|n| (*n, tables::words(&format!("ViAmounts.{n}"))))
        .collect(),
    oxygen_given: tables::pattern("ViAmounts.OXYGEN_GIVEN"),
    degrees: j::full("3[5-9][.,][0-9]|4[0-2][.,][0-9]"),
});

fn is(set: &str, w: &str) -> bool {
    T.sets[set].contains(w)
}

/// The value of a digit word, 0 for any other word.
fn digit_of(w: &str) -> i64 {
    T.digit.get(w).copied().unwrap_or(0)
}

fn is_digit(w: &str) -> bool {
    T.digit.contains_key(w)
}

/// A digit word that begins a number: not lăm, mốt, tư.
fn first(w: &str) -> bool {
    is_digit(w) && !is("BEHIND", w)
}

fn figure(w: &str) -> bool {
    w.starts_with(|c: char| c.is_ascii_digit())
}

fn figures(w: &str, most: usize) -> bool {
    w.len() <= most && w.bytes().all(|c| c.is_ascii_digit())
}

fn number(w: &str) -> bool {
    is_digit(w)
        || figure(w)
        || matches!(
            w,
            "mười" | "mươi" | "trăm" | "chục" | "nghìn" | "ngàn" | "lẻ" | "linh"
        )
}

/// The word may begin a number: a digit word, ten, a hundred, digits.
fn begins(w: &str) -> bool {
    is_digit(w) || matches!(w, "mười" | "trăm") || figure(w)
}

/// mg, ml, insulin: nothing is counted loosely in them.
fn dose(unit: Option<(&str, usize)>) -> bool {
    unit.is_some_and(|u| is("SMALL", u.0) || u.0 == "đơn vị")
}

/// năm -> Năm
fn name(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// A number that was read: how it is written, the word after it, its value.
struct Num {
    value: f64,
    text: String,
    end: usize,
    /// `vi_numbers` does not read it
    odd: bool,
    /// 120 or 102, read only where an amount is sure
    loose: bool,
    point: bool,
}

impl Num {
    fn new(value: i64, end: usize) -> Num {
        Num {
            value: value as f64,
            text: value.to_string(),
            end,
            odd: false,
            loose: false,
            point: false,
        }
    }

    fn odd(self) -> Num {
        Num { odd: true, ..self }
    }

    fn odd_if(self, odd: bool) -> Num {
        Num {
            odd: self.odd || odd,
            ..self
        }
    }

    fn loose(self) -> Num {
        Num {
            odd: true,
            loose: true,
            ..self
        }
    }

    fn like(self, o: &Num) -> Num {
        Num {
            odd: self.odd || o.odd,
            loose: self.loose || o.loose,
            ..self
        }
    }

    fn whole(&self) -> i64 {
        self.value as i64
    }

    fn within(&self, low: i64, high: i64) -> bool {
        self.value >= low as f64 && self.value <= high as f64
    }
}

/// The word a reading was announced by.
#[derive(Default)]
struct Told {
    pressure: Option<usize>,
    fever: Option<usize>,
    reading: Option<usize>,
    weight: Option<usize>,
}

struct Run<'a> {
    s: &'a str,
    /// where a word begins and ends
    at: Vec<(usize, usize)>,
    /// the words in lower case
    tok: Vec<String>,
    /// only white space or a hyphen between word k-1 and word k
    joined: Vec<bool>,
    out: String,
    done: usize,
    /// something was to be written twice: the text stays
    twice: bool,
}

impl<'a> Run<'a> {
    fn new(s: &'a str) -> Run<'a> {
        let c: Vec<(usize, char)> = s.char_indices().collect();
        let digit = |i: usize| c.get(i).is_some_and(|c| c.1.is_ascii_digit());
        let end = |i: usize| c.get(i).map_or(s.len(), |c| c.0);
        let (mut at, mut i) = (Vec::new(), 0);
        while i < c.len() {
            if !letter_or_digit(c[i].1) {
                i += 1;
                continue;
            }
            let mut e = i;
            // 38,5 stays one word
            while e < c.len()
                && (letter_or_digit(c[e].1)
                    || (matches!(c[e].1, '.' | ',') && digit(e - 1) && digit(e + 1)))
            {
                e += 1;
            }
            at.push((end(i), end(e)));
            i = e;
        }
        let tok: Vec<String> = at.iter().map(|&(a, b)| s[a..b].to_lowercase()).collect();
        let joined = (0..at.len())
            .map(|k| {
                let gap = if k > 0 { &s[at[k - 1].1..at[k].0] } else { "." };
                j::trim(gap).is_empty() || gap == "-"
            })
            .collect();
        Run {
            s,
            at,
            tok,
            joined,
            out: String::new(),
            done: 0,
            twice: false,
        }
    }

    /// Word k when it follows word k-1 with only a space between, "" otherwise.
    fn at(&self, k: usize) -> &str {
        if k > 0 && k < self.tok.len() && self.joined[k] {
            &self.tok[k]
        } else {
            ""
        }
    }

    fn word(&self, k: usize) -> &str {
        self.tok.get(k).map_or("", String::as_str)
    }

    fn before(&self, k: usize) -> &str {
        if k > 0 && self.joined[k] {
            &self.tok[k - 1]
        } else {
            ""
        }
    }

    /// The third word before word k, when all three stand together.
    fn third_before(&self, k: usize) -> &str {
        match k.checked_sub(2) {
            Some(q) if !self.before_last(k).is_empty() => self.before(q),
            _ => "",
        }
    }

    /// `before` the word in front of word k.
    fn before_last(&self, k: usize) -> &str {
        k.checked_sub(1).map_or("", |k| self.before(k))
    }

    fn said(&self, k: usize) -> &str {
        &self.s[self.at[k].0..self.at[k].1]
    }

    fn capital(&self, k: usize) -> bool {
        self.said(k).starts_with(char::is_uppercase)
    }

    /// mạch nhanh | 110, mạch nhanh quá | 120
    fn pulse(&self, k: usize) -> bool {
        is("PULSE", self.before(k)) || self.before(k) == "quá" && is("PULSE", self.before_last(k))
    }

    /// bác hai uống thuốc: called by the place among the children.
    fn rank(&self, k: usize) -> bool {
        let up = self.before_last(k);
        if !is("RANK", &self.tok[k])
            || !is("TITLE", self.before(k))
            || number(up)
            || is("TITLE", up)
        {
            return false;
        }
        match self.at(k + 1) {
            "" => is("TO_WHOM", up),
            b => {
                is("SAID", b)
                    && !(number(self.at(k + 2))
                        && matches!(
                            b,
                            "đến" | "tới" | "hay" | "hoặc" | "và" | "rồi" | "còn" | "là"
                        ))
            }
        }
    }

    /// bác Hai, bà Năm: a person called by a number. oxy bà năm chín lăm is 95, not 59.
    fn named(&self, k: usize) -> bool {
        if !is("PERSON", self.before(k)) {
            return false;
        }
        let a = self.word(k);
        if a == "tư" {
            return true;
        }
        if !first(a) || matches!(a, "không" | "một") || self.tens_after(k + 1) {
            return false;
        }
        let (b, c) = (self.at(k + 1), self.at(k + 2));
        self.capital(k)
            || matches!(b, "mười" | "trăm")
            || first(b) && (is_digit(c) || self.tens_after(k + 2) || is("POINT", c))
    }

    /// The word in front of word k is such a name.
    fn named_before(&self, k: usize) -> bool {
        k > 0 && self.named(k - 1)
    }

    fn put(&mut self, from: usize, to: usize, text: &str) {
        let Some(kept) = self.s.get(self.done..self.at[from].0) else {
            self.twice = true;
            return;
        };
        self.out += kept;
        self.out += text;
        self.done = self.at[to - 1].1;
    }

    fn put_to(&mut self, from: usize, to: usize, text: &str) -> usize {
        self.put(from, to, text);
        to
    }

    /// Nothing from word k on is written yet.
    fn free(&self, k: usize) -> bool {
        self.done <= self.at[k].0
    }

    fn result(mut self) -> Option<String> {
        let mut told = Told::default();
        // the last pressure, or huyết áp: sáng 120/70 chiều 130/80
        let (mut last, mut k) = (0, 0);
        while k < self.tok.len() && !self.twice {
            if k > 0
                && !self.joined[k]
                && self.s[self.at[k - 1].1..].starts_with(['.', '!', '?', ';'])
            {
                told = Told::default();
            }
            let (a, b) = (self.tok[k].clone(), self.at(k + 1).to_string());
            let (a, b) = (a.as_str(), b.as_str());
            // 140/90 mmHg mạch 82: one after the other
            if k > 0
                && self.done == self.at[k - 1].1
                && self.joined[k]
                && (told.pressure.is_some() || told.fever.is_some() || told.reading.is_some())
                && (is("NEXT", &format!("{a} {b}")) || is("NEXT", a))
            {
                self.out.push(',');
            }
            if (a, b) == ("huyết", "áp") {
                told = Told {
                    pressure: Some(k),
                    ..Told::default()
                };
                last = k;
                k += 2;
                continue;
            }
            if a == "sốt" || matches!((a, b), ("nhiệt", "độ") | ("cặp" | "thân", "nhiệt"))
            {
                told = Told {
                    fever: Some(k),
                    ..Told::default()
                };
                k += if a == "sốt" { 1 } else { 2 };
                continue;
            }
            if self.rank(k) {
                k = self.put_to(k, k + 1, &name(a));
                continue;
            }
            let oxygen = matches!(a, "oxy" | "oxi" | "ôxy");
            if oxygen && is("GIVEN", self.before(k)) {
                told.reading = None;
                k += 1;
                continue;
            }
            if oxygen && b != "spo2" && !matches!(self.before(k), "hòa" | "hoà") {
                self.saturation(k);
            }
            if oxygen
                || matches!(a, "mạch" | "spo2")
                || matches!((a, b), ("nhịp", "tim") | ("đường", "huyết"))
            {
                told = Told {
                    reading: Some(k),
                    ..Told::default()
                };
                k += if matches!(a, "nhịp" | "đường") {
                    2
                } else {
                    1
                };
                continue;
            }
            if a == "nặng" {
                told = Told {
                    weight: Some(k),
                    ..Told::default()
                };
                k += 1;
                continue;
            }
            let near = |from: Option<usize>, most: usize| from.filter(|f| k - f <= most);
            let mut e = 0;
            if let Some(named) = told.pressure.filter(|_| k.saturating_sub(last) <= 9) {
                e = self.pressure(k, named);
                if e > 0 {
                    last = e;
                }
            }
            if let Some(named) = near(told.fever, 7).filter(|_| e == 0) {
                e = self.fever(k, named);
            }
            if e == 0 {
                e = self.half(k);
            }
            if e == 0 {
                e = self.amount(
                    k,
                    near(told.reading, 7).is_some(),
                    near(told.weight, 5).is_some(),
                );
            }
            k = if e > k { e } else { k + 1 };
        }
        (!self.twice).then(|| self.out + &self.s[self.done..])
    }

    /// oxy chín tám -> SpO2 98; not of oxygen that is given: thở oxy hai lít.
    fn saturation(&mut self, k: usize) {
        if matches!(self.at(k + 1), "trên" | "dưới") && j::is_match(&T.oxygen_given, self.s) {
            return;
        }
        for q in k + 1..=k + 6 {
            if self.at(q).is_empty() {
                return;
            }
            if self.named(q) {
                continue;
            }
            let Some(n) = self.value(q, true) else {
                continue;
            };
            if n.within(70, 100)
                && self.unit(n.end).is_none_or(|u| u.0 == "%")
                && !is("COUNTED", self.at(n.end))
            {
                self.put(k, k + 1, "SpO2");
            }
            return;
        }
    }

    /// The unit at word k: how it is written, the word after it.
    fn unit(&self, k: usize) -> Option<(&'static str, usize)> {
        if self.at(k).is_empty() {
            return None;
        }
        let said = |x: &[&str]| x.iter().enumerate().all(|(q, x)| self.at(k + q) == *x);
        let (x, written) = T.unit.iter().find(|u| said(&u.0))?;
        let e = k + x.len();
        let other = match *written {
            "kg" => is("NOT_KILO", self.at(e)),
            "độ" => matches!(self.at(e), "tuổi" | "dài" | "cao"),
            _ => false,
        };
        (!other).then_some((*written, e))
    }

    /// nửa miligam -> 0,5 mg (nửa viên, nửa gói, nửa lít nước are read right).
    fn half(&mut self, k: usize) -> usize {
        if self.tok[k] != "nửa" {
            return 0;
        }
        match self.unit(k + 1) {
            Some((u, e)) if is("SMALL", u) || matches!(u, "gam" | "đơn vị" | "cm") => {
                self.put_to(k, e, &format!("0,5 {u}"))
            }
            _ => 0,
        }
    }

    /// The tens and the ones from word k on. `short`: ba bảy is 37 (after a hundred, or where a reading of
    /// two digits is expected).
    fn tens(&self, k: usize, short: bool) -> Option<Num> {
        let (a, b, c) = (self.word(k), self.at(k + 1), self.at(k + 2));
        if a == "mười" {
            let one = is_digit(b)
                && !matches!(b, "không" | "mốt" | "tư")
                && (b != "năm" || self.dosed(k + 2))
                && !self.tens_after(k + 2);
            return Some(match one {
                true => Num::new(10 + digit_of(b), k + 2),
                false => Num::new(10, k + 1),
            });
        }
        if !first(a) || a == "không" {
            return None;
        }
        let d = digit_of(a) * 10;
        if matches!(b, "mươi" | "chục") {
            let dozen = b == "chục";
            if d == 10 && !dozen {
                return None;
            }
            let either = matches!(c, "năm" | "một");
            let one = is_digit(c)
                && c != "không"
                && !self.tens_after(k + 3)
                && (is("BEHIND", c) || !either && !dozen || either && self.dosed(k + 3));
            let n = match one {
                true => Num::new(d + digit_of(c), k + 3),
                false => Num::new(d, k + 2),
            };
            return Some(
                n.odd_if(dozen || one && either || !one && is_digit(c) && self.tens_after(k + 3)),
            );
        }
        ((is("BEHIND", b) || short && is_digit(b)) && !self.tens_after(k + 2))
            .then(|| Num::new(d + digit_of(b), k + 2).odd())
    }

    /// The word k makes a number of the word before it: tám | mươi, hai | trăm.
    fn tens_after(&self, k: usize) -> bool {
        matches!(self.at(k), "mươi" | "trăm" | "chục" | "nghìn" | "ngàn")
    }

    /// Nothing is counted by the digit before word k: một lít hai | rồi, not một lít hai | chai.
    fn tail(&self, k: usize) -> bool {
        self.at(k).is_empty() || is("AFTER_TENTH", self.at(k))
    }

    /// A unit of an amount, or "over" of a blood pressure, comes at word k.
    fn dosed(&self, k: usize) -> bool {
        self.unit(k).is_some() || self.at(k) == "trên"
    }

    /// A whole number from word k on.
    fn whole(&self, k: usize, short: bool) -> Option<Num> {
        let a = self.word(k);
        if a.is_empty() {
            return None;
        }
        if figure(a) {
            return figures(a, 4).then(|| a.parse().ok().map(|v| Num::new(v, k + 1)))?;
        }
        let bare = a == "trăm";
        let hundreds = if bare {
            Some((100, k + 1))
        } else if first(a) && a != "không" && self.at(k + 1) == "trăm" {
            Some((digit_of(a) * 100, k + 2))
        } else {
            None
        };
        let n = match hundreds {
            Some((h, e)) => Some(self.after_hundred(h, e).odd_if(bare)),
            None => self.tens(k, short),
        };
        let n = n.or_else(|| {
            (first(a) && (!self.tens_after(k + 1) || is("THOUSAND", self.at(k + 1))))
                .then(|| Num::new(digit_of(a), k + 1))
        })?;
        if !is("THOUSAND", self.at(n.end)) || !n.within(1, 20) {
            return Some(n);
        }
        let (th, q) = (n.whole() * 1000, n.end + 1);
        let next = self.at(q);
        if is("HALF", next) {
            return Some(Num::new(th + 500, q + 1));
        }
        let r = (!next.is_empty()).then(|| self.whole(q, false)).flatten();
        Some(match r {
            // một ngàn hai: 1200
            Some(r) if first(next) && r.value < 10.0 && r.end == q + 1 => {
                Num::new(th + 100 * r.whole(), r.end).loose()
            }
            Some(r) if r.value >= 100.0 => Num::new(th + r.whole(), r.end).like(&r),
            _ => Num::new(th, q),
        })
    }

    /// What is said after a hundred, from word e on.
    fn after_hundred(&self, h: i64, e: usize) -> Num {
        let b = self.at(e);
        if is("HALF", b) {
            return Num::new(h + 50, e + 1);
        }
        if is("ODD", b) && is_digit(self.at(e + 1)) {
            return Num::new(h + digit_of(self.at(e + 1)), e + 2);
        }
        // trăm mốt: 110
        if matches!(b, "mốt" | "tư") {
            return Num::new(h + 10 * digit_of(b), e + 1).odd();
        }
        if let Some(r) = (!b.is_empty()).then(|| self.tens(e, true)).flatten() {
            return Num::new(h + r.whole(), r.end).like(&r);
        }
        // một trăm hai: 120; hai trăm | một trăm
        if first(b) && b != "không" && !matches!(self.at(e + 1), "mười" | "trăm") {
            return Num::new(h + 10 * digit_of(b), e + 1).loose();
        }
        Num::new(h, e)
    }

    /// The digits after the point: hai lăm and hai mươi lăm 25, một hai lăm and một trăm hai mươi lăm 125,
    /// không năm 05; the digits, the word after them.
    fn fraction(&self, from: usize) -> Option<(String, usize)> {
        let a = self.at(from);
        if a.is_empty() {
            return None;
        }
        if figure(a) {
            return figures(a, 3).then(|| (a.to_string(), from + 1));
        }
        if a == "mười" || first(a) && a != "không" && self.tens_after(from + 1) {
            let n = self.whole(from, false).filter(|n| n.within(10, 999))?;
            return Some((n.text.trim_end_matches('0').to_string(), n.end));
        }
        let (mut f, mut q) = (String::new(), from);
        while is_digit(self.at(q)) && f.len() < 4 && !(q > from && self.tens_after(q + 1)) {
            f += &digit_of(self.at(q)).to_string();
            q += 1;
        }
        if f.len() > 1 && is("COUNTED", self.at(q)) && !is("BEHIND", &self.tok[q - 1]) {
            f.pop();
            q -= 1;
        }
        (!f.is_empty()).then_some((f, q))
    }

    /// A number with what is said after its point. A dot (chấm) or a smear (phết) is a point only before a
    /// unit, after nought, or in a reading.
    fn value(&self, k: usize, short: bool) -> Option<Num> {
        let n = self.whole(k, short || is("POINT", self.at(k + 2)))?;
        let point = self.at(n.end);
        if !is("POINT", point) {
            return Some(n);
        }
        let Some((f, e)) = self.fraction(n.end + 1) else {
            return Some(n);
        };
        let comma = point.starts_with("ph") && point != "phết";
        let dose = || {
            self.unit(e)
                .is_some_and(|u| is("AFTER_DOT", u.0) || point == "chấm" && u.0 == "đơn vị")
        };
        if is("POINT", self.at(e)) || !comma && !short && !dose() {
            return Some(n);
        }
        let whole = n.whole();
        Some(Num {
            value: format!("{whole}.{f}").parse().ok()?,
            text: format!("{whole},{f}"),
            end: e,
            odd: true,
            loose: false,
            point: true,
        })
    }

    /// ... một lần, at most three words further: hai ba tiếng uống một lần.
    fn often(&self, from: usize) -> bool {
        (from..=from + 3)
            .find(|&m| matches!(self.at(m), "một" | "1") && self.at(m + 1) == "lần")
            .is_some_and(|m| self.at(m + 2) != "nữa")
    }

    /// Two numbers side by side: the lower one, the higher one, the word after them.
    fn two(&self, k: usize) -> Option<(i64, i64, usize)> {
        let (a, b, c) = (self.tok[k].as_str(), self.at(k + 1), self.at(k + 2));
        let of = |w: &str| if is("BEHIND", w) { 0 } else { digit_of(w) };
        let d = of(a);
        let f = if b == "mười" && d == 9 { 10 } else { of(b) };
        if d > 0 && f == d + 1 || matches!((d, f), (5, 7) | (3, 5)) {
            let ten = match c {
                "chục" => 10,
                "mươi" if d > 1 => 10,
                "trăm" => 100,
                c if is("THOUSAND", c) => 1000,
                _ => 1,
            };
            if f < 10 && f == d + 1 && ten > 1 && !is_digit(self.at(k + 3)) {
                return Some((d * ten, f * ten, k + 3));
            }
            if ten == 1 {
                return Some((d, f, k + 2));
            }
        }
        let mut x = (a == "mười" || b == "mươi")
            .then(|| self.tens(k, false))
            .flatten()?;
        // hai mươi | hai lăm
        if x.end == k + 3 && first(&self.tok[x.end - 1]) && is("BEHIND", self.at(x.end)) {
            x = Num::new(x.whole() / 10 * 10, x.end - 1);
        }
        let y = (!self.at(x.end).is_empty())
            .then(|| self.tens(x.end, false))
            .flatten()?;
        let (low, high) = (x.whole(), y.whole());
        (high > low && high - low <= 20 && high <= 2 * low).then_some((low, high, y.end))
    }

    /// sốt ba bốn ngày: 3-4; ba bốn mươi phút 30-40, hai ba trăm mi li lít 200-300 ml, mười lăm hai mươi
    /// phút 15-20. thứ hai ba, năm sáu tuổi (56, or 5 and 6) stay.
    fn range(&mut self, k: usize, weight: bool) -> usize {
        let before = self.before(k);
        if is("NOT_FEW", before) || number(before) && !self.named_before(k) {
            return 0;
        }
        let Some((low, high, e)) = self.two(k) else {
            return 0;
        };
        let (next, unit) = (self.at(e), self.unit(e));
        let after = self.at(e + 1);
        let years = next == "năm" && (after.is_empty() || is("YEARS", after));
        let counted = is("SOME", next)
            || years
            || next == "tuổi" && high >= 20
            || is("MONEY", next) && high >= 100
            || unit.is_some();
        if !counted {
            return 0;
        }
        // sụt hai ba ký: 2-3 kg; nặng năm bảy ký: 57
        let kilo = e == k + 2 && unit.is_some_and(|u| u.0 == "kg");
        let body = if weight {
            low > 2 || high > low + 1
        } else {
            self.grown(k)
        };
        if kilo && body {
            return 0;
        }
        if let Some((u, to)) = unit.filter(|u| is("SMALL", u.0) || kilo) {
            return self.put_to(k, to, &format!("{low}-{high} {u}"));
        }
        // hai ba tiếng một lần: vi_numbers puts cứ in front of the second number; not after tới
        let text = if is("PERIOD", next) && self.often(e + 1) {
            let every = if is("NOT_EVERY", before) { "" } else { "cứ " };
            format!("{every}{low} tới {high}")
        } else {
            format!("{low}-{high}")
        };
        self.put_to(k, e, &text)
    }

    /// ngày hai bốn tháng bảy, hai ba tháng chín: the 24th, the 23rd; not hai ba tháng một lần, bé hai bốn tháng
    /// tuổi.
    fn day(&self, k: usize) -> bool {
        let (a, b) = (self.tok[k].as_str(), self.at(k + 1));
        let one = a == "ba" && matches!(b, "một" | "mốt");
        if !(a == "hai" && is_digit(b) && b != "không" || one) {
            return false;
        }
        let named = self.before(k) == "ngày";
        let next = self.at(k + 2);
        if next != "tháng" {
            let follows = next.is_empty() || is("PERSON", next) || is("ON_DAY", next);
            return named && first(b) && b != "năm" && follows;
        }
        let (m, mut after) = (self.at(k + 3), self.at(k + 4));
        if m == "mười" && is_digit(after) {
            after = self.at(k + 5);
        }
        named && is("THAT_MONTH", m)
            || is("MONTH", m)
                && !is("COUNTED", after)
                && !self.tens_after(k + 4)
                && (named || m != "năm" || !is("YEARS", after))
    }

    /// bác bảy tám ký, còn năm sáu ký: what a grown person weighs, as after nặng.
    fn grown(&self, k: usize) -> bool {
        let before = self.before(k);
        digit_of(&self.tok[k]) > 3 && (is("PERSON", before) || is("WEIGHS", before))
    }

    /// hai tám đơn vị is 28 units, hai sáu ngày 26 days: `vi_numbers` made "hai 8 đơn vị" of it and the model
    /// "8 units, twice". With năm (25 written with the word for five) only of a dose. hai hai đơn vị (2, said
    /// twice?), một tám miligam (1.8?), bác hai | sáu ngày and lần hai | bốn giờ stay, and what is no digit at
    /// all: mỗi năm | một lần (a year), ba | tám giờ về (father), chín (done, ripe).
    fn pair(&mut self, k: usize) -> usize {
        let (a, b) = (self.tok[k].as_str(), self.at(k + 1));
        let (c, next) = (self.before(k), self.at(k + 2));
        if !first(a) || !first(b) || a == "không" || number(c) && !self.named_before(k) {
            return 0;
        }
        let unit = self.unit(k + 2);
        // một sáu đơn vị: 16, hai không miligam: 20; not phòng hai | không có ai
        if (a == "một" || b == "không") && !dose(unit) {
            return 0;
        }
        let n = 10 * digit_of(a) + digit_of(b);
        // phòng ba hai
        if is("BED", c) && (next.is_empty() || is("AFTER_ROOM", next)) {
            return self.put_to(k, k + 2, &n.to_string());
        }
        let kilo = unit.is_some_and(|u| u.0 == "kg");
        if unit.is_none() && !is("COUNTED", next) && next != "bước"
            || a == b
            || b == "năm" && !dose(unit)
            || is("PERSON", c) && !dose(unit) && !(kilo && self.grown(k))
            || is("NTH", c)
                && !(c == "phòng" && unit.is_some_and(|u| u.0 == "độ")
                    || c == "vòng" && self.before_last(k) == "trong")
            || a == "ba" && is("TO_DAD", c)
        {
            return 0;
        }
        let measured = dose(unit) || unit.is_some_and(|u| is("MEASURED", u.0));
        let e = unit.map_or(k + 2, |u| u.1);
        let after = self.at(e);
        // hai sáu giọt | một phút
        let each = after == "một" && is("COUNTED", self.at(e + 1));
        if !measured && (is("OTHERWISE", a) && !is("HOW_MANY", c) || b == "một")
            || is("HALF", after)
            || is_digit(after) && !each
        {
            return 0;
        }
        match unit {
            Some((u, e)) => {
                let space = if u == "%" { "" } else { " " };
                self.put_to(k, e, &format!("{n}{space}{u}"))
            }
            None => self.put_to(k, k + 2, &n.to_string()),
        }
    }

    /// So many times a minute, from word k on.
    fn beats(&self, k: usize) -> bool {
        self.at(k) == "lần" && (self.at(k + 1) == "phút" || self.at(k + 2) == "phút")
    }

    /// A reading said digit by digit or without its trăm: một sáu năm, một không hai, một bốn lăm, một hai mươi,
    /// hai bốn tám; not ba bốn năm (three or four years).
    fn digits(&self, k: usize) -> Option<Num> {
        let (a, b, c) = (self.tok[k].as_str(), self.at(k + 1), self.at(k + 2));
        if !first(a) || !first(b) {
            return None;
        }
        let (h, t) = (digit_of(a), digit_of(b));
        let n = if a == "một" && c == "mươi" {
            let r = self.tens(k + 1, true)?;
            Num::new(100 + r.whole(), r.end)
        } else if (1..=4).contains(&h) && is_digit(c) && (t > 0 || first(c)) {
            Num::new(100 * h + 10 * t + digit_of(c), k + 3)
        } else {
            return None;
        };
        let next = self.at(n.end);
        let more = self.tens_after(n.end) || is_digit(next) || is("POINT", next);
        let years = c == "năm" && (t == h + 1 || is("YEARS", next));
        let counted = is("COUNTED", next) || next == "tuổi";
        (!more && !years && (self.beats(n.end) || !counted)).then_some(n)
    }

    /// An amount: a decimal, or a number and its unit. The word after it, 0 when nothing is written.
    fn amount(&mut self, k: usize, reading: bool, weight: bool) -> usize {
        let a = self.tok[k].clone();
        let a = a.as_str();
        if !begins(a)
            || is("BEHIND", a)
            || number(self.before(k))
                && self.done < self.at[k].0 - 1
                && self.before_last(k) != "thứ"
                && !self.named_before(k)
            || reading && self.named(k)
            || a == "trăm" && matches!(self.before(k), "phần" | "vài" | "mấy" | "hàng")
        {
            return 0;
        }
        let b = self.at(k + 1);
        if self.day(k) {
            let the = if self.before(k) == "ngày" {
                ""
            } else {
                "ngày "
            };
            let day = 10 * digit_of(a) + digit_of(b);
            return self.put_to(k, k + 2, &format!("{the}{day}"));
        }
        // nặng bảy tám ký: 78 of a person, 7-8 of a parcel. Of bốn năm the model said 4
        let next_digit = first(a) && first(b) && digit_of(b) == digit_of(a) + 1;
        if next_digit
            && (if weight {
                digit_of(a) > 2
            } else {
                self.grown(k)
            })
        {
            if let Some((_, e)) = self.unit(k + 2).filter(|u| u.0 == "kg") {
                let near = [self.before(k), self.before_last(k), self.third_before(k)];
                let said = match a {
                    "bốn" if near[1] == "cân" || near.iter().any(|w| is("PERSON", w)) => "45",
                    "bốn" => "4-5",
                    _ => &self.s[self.at[k].0..self.at[k + 1].1],
                };
                return self.put_to(k, e, &format!("{said} kg"));
            }
        }
        // mạch bảy tám lần một phút: 78
        if !(reading && self.beats(k + 2)) {
            let e = self.range(k, weight);
            if e > 0 {
                return e;
            }
        }
        if !reading && !weight {
            let e = self.pair(k);
            if e > 0 {
                return e;
            }
        }
        // đường huyết một sáu năm, mạch một không hai: 165, 102
        if let Some(n) = reading.then(|| self.digits(k)).flatten() {
            return self.tell(k, n.end, &n.text);
        }
        // một hai năm miligam, hai năm không miligam: 125, 250; not một hai ba
        let (b, c) = (self.at(k + 1), self.at(k + 2));
        if first(a) && a != "không" && first(b) && is_digit(c) {
            let (x, y, z) = (digit_of(a), digit_of(b), digit_of(c));
            if let Some((u, e)) = self.unit(k + 3).filter(|&u| dose(Some(u))) {
                if y != x + 1 || z != y + 1 {
                    return self.put_to(k, e, &format!("{} {u}", 100 * x + 10 * y + z));
                }
            }
        }
        let Some(n) = self.value(k, reading || weight) else {
            return 0;
        };
        let unit = self.unit(n.end);
        if !n.point {
            let e = match unit {
                Some((u, e)) => self.and_a_part(k, &n, u, e, weight),
                None => self.drink(k, &n),
            };
            if e > 0 {
                return e;
            }
        }
        let e = unit.map_or(n.end, |u| u.1);
        if n.point {
            let text = match unit {
                Some((u, _)) => format!("{}{}{u}", n.text, if u == "%" { "" } else { " " }),
                None => n.text,
            };
            if reading && unit.is_none_or(|u| u.0 == "%") {
                return self.tell(k, e, &text);
            }
            return self.put_to(k, e, &text);
        }
        if n.loose && n.value >= 1000.0 && is("MONEY", self.at(n.end)) {
            return self.put_to(k, n.end, &n.text);
        }
        let kilo = weight && unit.is_some_and(|u| u.0 == "kg");
        let little = dose(unit) || unit.is_some_and(|u| matches!(u.0, "gam" | "kg"));
        if n.loose && !(reading || little) {
            return 0;
        }
        // bảy hai, not bảy lăm: read as 72 only where a reading is told
        let pair = n.end == k + 2 && is_digit(a) && first(&self.tok[k + 1]);
        if pair
            && (if weight {
                !kilo
            } else {
                self.tok[k + 1] == "năm"
            })
        {
            return 0;
        }
        if reading {
            if is_digit(self.at(n.end)) {
                return 0;
            }
            if let Some(e) = self.measured(k, &n, unit) {
                return e;
            }
        }
        if pair && !weight {
            return 0;
        }
        let last = self.tok[n.end - 1].as_str();
        let Some((u, e)) = unit else {
            // hai lăm is 25 and nothing else, whatever comes after it: phòng hai lăm
            let next = self.at(n.end);
            let sure = n.odd
                && !n.loose
                && is("BEHIND", last)
                && (last.ends_with("ăm") && a != "một"
                    || is("COUNTED", next)
                    || next == "tuổi"
                    || is("ROOM", self.before(k)))
                // trăm hai mươi ngày; cả trăm người is no number
                || n.odd
                    && !n.loose
                    && n.value > 100.0
                    && (is("COUNTED", next) || next == "bước" || next == "tuổi");
            return match sure {
                true => self.put_to(k, n.end, &n.text),
                false => 0,
            };
        };
        let half = self.at(n.end - 1).starts_with("rư");
        if !(n.odd || is("SMALL", u) || half) || u == "viên" && !n.odd {
            return 0;
        }
        // năm mi li lít, mười xê xê: vi_numbers writes them, and Hãy cho stays
        let end = self.at(e - 1);
        if !n.odd
            && n.value < 1000.0
            && u == "ml"
            && e > n.end + 1
            && self.at(n.end + 1) != "xi"
            && !half
            && (self.at(n.end) == "xê" || end.starts_with('l') && end != "li")
        {
            return 0;
        }
        let space = if u == "%" { "" } else { " " };
        self.put_to(k, e, &format!("{}{space}{u}", n.text))
    }

    /// uống một trăm rưỡi nước: 150 ml, came out as 150 glasses.
    fn drink(&mut self, k: usize, n: &Num) -> usize {
        let water = n.within(50, 3000)
            && n.whole() % 10 == 0
            && is("LIQUID", self.at(n.end))
            && self.drunk(k, n.end);
        match water {
            true => self.put_to(k, n.end, &format!("{} ml", n.text)),
            false => 0,
        }
    }

    /// uống được một trăm rưỡi | nước, hai trăm | nước tiểu
    fn drunk(&self, k: usize, e: usize) -> bool {
        self.at(e + 1) == "tiểu"
            || (0..6)
                .map(|back| k.checked_sub(back).map_or("", |q| self.before(q)))
                .take_while(|w| !w.is_empty())
                .any(|w| is("DRUNK", w))
    }

    /// The number k with its unit, and a part of it said behind: hai mi li lít rưỡi, một lít hai, một mét bảy.
    fn and_a_part(&mut self, k: usize, n: &Num, u: &str, e: usize, weight: bool) -> usize {
        let next = self.at(e);
        // hai mi li lít rưỡi, một gam rưỡi, bốn đơn vị rưỡi
        if is("HALF", next) && !is("SPOONS", u) {
            return self.put_to(k, e + 1, &format!("{},5 {u}", n.text));
        }
        if !is_digit(next) || next == "không" {
            return 0;
        }
        let d = digit_of(next);
        // một lít hai 1,2 lít, một lít hai trăm 1,2 lít, nặng bốn tám ký tám 48,8 kg
        if u == "lít" || weight && u == "kg" {
            let hundred = u == "lít" && self.at(e + 1) == "trăm" && !number(self.at(e + 2));
            let to = if hundred { e + 2 } else { e + 1 };
            let small = self.unit(to);
            if (hundred || self.tail(to))
                && !is("COUNTED", self.at(to))
                && small.is_none_or(|s| hundred && s.0 == "ml")
            {
                let to = small.map_or(to, |s| s.1);
                return self.put_to(k, to, &format!("{},{d} {u}", n.text));
            }
        }
        // cao một mét sáu lăm 1,65 mét, một mét bảy 1,7 mét
        if u == "mét" && n.value <= 9.0 {
            let cm = self.tens(e, true);
            let to = cm.as_ref().map_or(e + 1, |c| c.end);
            let sure = match &cm {
                Some(c) => c.value > 9.0,
                None => self.tail(to),
            };
            let after = self.at(to);
            if sure && !number(after) && !is("COUNTED", after) && self.unit(to).is_none() {
                let part = cm.map_or(d.to_string(), |c| {
                    c.text.strip_suffix('0').unwrap_or(&c.text).to_string()
                });
                return self.put_to(k, to, &format!("{},{part} mét", n.text));
            }
        }
        0
    }

    /// Pulse, oxygen, blood sugar: the number n at word k as a reading.
    fn measured(&mut self, k: usize, n: &Num, unit: Option<(&str, usize)>) -> Option<usize> {
        let (next, beats) = (self.at(n.end), self.beats(n.end));
        let (counted, old) = (is("COUNTED", next), next == "tuổi");
        let pulse = self.pulse(k);
        if n.odd && !pulse && n.within(40, 600) && (beats || !counted && !old) && !is("YEARS", next)
        {
            return Some(self.tell(k, n.end, &n.text));
        }
        // mạch yếu 50 came out as "a little under 50"
        if n.within(30, 250) && pulse && unit.is_none() && !counted && self.free(k - 1) {
            let text = format!("{}, {}", self.said(k - 1), n.text);
            return Some(self.put_to(k - 1, n.end, &text));
        }
        (n.within(30, 600)
            && self.of_person(k)
            && unit.is_none_or(|u| u.0 == "%")
            && !old
            && (beats || !counted))
            .then(|| self.tell(k, n.end, &n.text))
    }

    /// A reading: Mạch của bác 72 came out as "the pulse of No. 72"; with là the number is a value.
    /// mạch bác 72 -> mạch của bác là 72.
    fn tell(&mut self, k: usize, to: usize, text: &str) -> usize {
        let before = self.before(k);
        let person = if is("PERSON", before) {
            Some(k - 1)
        } else {
            self.named_before(k).then(|| k - 2)
        };
        if let Some(p) = person.filter(|&p| self.free(p)) {
            let of = self.before(p) == "của";
            if !(of && p == k - 1) {
                let mut who = self.tok[p].clone();
                if p != k - 1 {
                    who = format!("{who} {}", name(&self.tok[k - 1]));
                }
                let of = if of { "" } else { "của " };
                return self.put_to(p, to, &format!("{of}{who} là {text}"));
            }
        }
        let up = self.before_last(k);
        let no_be = before.is_empty()
            || (up, before) == ("hôm", "nay")
            || is("NO_BE", before) && (up, before) != ("đo", "được")
            || number(before);
        let be = if no_be { "" } else { "là " };
        self.put_to(k, to, &format!("{be}{text}"))
    }

    /// bác | 72, bác Hai | 72, bác Lan | 72
    fn of_person(&self, k: usize) -> bool {
        let before = self.before(k);
        matches!(before, "spo2" | "oxy")
            || is("PERSON", before)
            || self.named_before(k)
            || is("PERSON", self.before_last(k))
                && !before.is_empty()
                && !is("NO_BE", before)
                && !number(before)
    }

    /// nhiệt độ 36,8 độ came out as the temperature of the air.
    fn body(&mut self, named: usize, k: usize) {
        if self.tok[named] != "nhiệt"
            || self.at(named + 2) == "cơ"
            || !self.free(named)
            || (named + 2..k).any(|q| is("NOT_BODY", &self.tok[q]))
        {
            return;
        }
        let text = if self.capital(named) {
            "Thân nhiệt"
        } else {
            "thân nhiệt"
        };
        self.put(named, named + 2, text);
    }

    /// ba tám rưỡi, ba tám năm, ba tám phẩy năm -> 38,5 độ; ba tám | hai ngày rồi.
    fn fever(&mut self, k: usize, named: usize) -> usize {
        let a = self.tok[k].as_str();
        let numbered = number(self.before(k));
        if !numbered && j::is_match(&T.degrees, a) {
            self.body(named, k);
            return 0;
        }
        if !matches!(a, "ba" | "bốn" | "3" | "38") || numbered && !self.named_before(k) {
            return 0;
        }
        let Some(n) = self.tens(k, true).filter(|n| n.within(35, 42)) else {
            return 0;
        };
        // sốt ba năm trước
        if self.at(k + 1) == "năm" {
            return 0;
        }
        let (e, x) = (n.end, self.at(n.end));
        let next = is("COUNTED", self.at(e + 1));
        // ba tám ba chín, ba chín bốn mươi
        let up = (!x.is_empty()).then(|| self.tens(e, true)).flatten();
        let up = up.filter(|u| u.value == n.value + 1.0 && !is("COUNTED", self.at(u.end)));
        let (to, text) = if let Some(up) = up {
            let to = up.end + usize::from(self.at(up.end) == "độ");
            (to, format!("{}-{} độ", n.text, up.text))
        } else if x == "độ" || is("POINT", x) {
            // vi_numbers and value()
            self.body(named, k);
            return 0;
        } else if is("HALF", x) {
            (e + 1, format!("{},5 độ", n.text))
        } else if is_digit(x) && !self.tens_after(e + 1) && !next {
            (e + 1, format!("{},{} độ", n.text, digit_of(x)))
        } else if is("COUNTED", x) || !n.odd {
            // sốt ba năm ngày
            return 0;
        } else {
            (e, format!("{} độ", n.text))
        };
        self.body(named, k);
        self.put_to(k, to, &text)
    }

    /// A number of a blood pressure: 120, trăm hai, một hai mươi, một ba lăm, mười hai (120).
    fn mm_hg(&self, k: usize) -> Option<Num> {
        let a = self.word(k);
        if !begins(a) {
            return None;
        }
        // one twenty, one three five
        if a == "một" && first(self.at(k + 1)) && self.at(k + 2) != "trăm" {
            if let Some(r) = self.tens(k + 1, true) {
                return Some(Num::new(100 + r.whole(), r.end));
            }
        }
        self.whole(k, true)
    }

    /// một trăm ba mươi tám lăm is 130/85 and một trăm hai chín tám 120/98: the last digit of the upper number
    /// belongs to the lower one.
    fn last_of_high(&self, k: usize, high: &Num, low: Option<&Num>) -> Option<(Num, Num)> {
        let e = high.end;
        if e - 1 <= k {
            return None;
        }
        let (x, y) = (self.tok[e - 1].as_str(), self.at(e));
        let one = digit_of(x);
        let front = self.tok[e - 2].as_str();
        let single = is("BEHIND", y) || low.is_some_and(|l| l.end == e + 1);
        let last = first(x)
            && is_digit(y)
            && y != "không"
            && single
            && high.whole() % 10 == one
            && !is("ODD", front)
            && (high.value >= 100.0 || front == "mươi");
        let (h, l) = (high.whole() - one, 10 * one + digit_of(y));
        (last && l >= 40 && h - l >= 15).then(|| (Num::new(h, e - 1), Num::new(l, e + 1)))
    }

    /// một trăm ba mươi trên tám mươi, một trăm ba mươi tám mươi, mười hai trên tám -> 130/80, 130/80, 120/80.
    fn pressure(&mut self, k: usize, named: usize) -> usize {
        let Some(high) = self.mm_hg(k) else {
            return 0;
        };
        let mut e = high.end;
        let over = is("OVER", self.at(e));
        let slash = e < self.tok.len() && j::trim(&self.s[self.at[e - 1].1..self.at[e].0]) == "/";
        // trên một trăm bốn mươi dưới chín mươi: the upper and the lower one, unless it is a limit (... thì báo)
        let both = self.before(k) == "trên" && self.at(e) == "dưới" && self.free(k - 1);
        if over || both {
            e += 1;
        }
        let low = (slash || !self.at(e).is_empty())
            .then(|| self.mm_hg(e))
            .flatten();
        let shared = (!over && !both)
            .then(|| self.last_of_high(k, &high, low.as_ref()))
            .flatten();
        let Some((high, low)) = shared.or_else(|| Some((high, low?))) else {
            return 0;
        };
        let (mut h, mut l, end) = (high.whole(), low.whole(), low.end);
        if (7..=26).contains(&h) && (4..=16).contains(&l) {
            (h, l) = (h * 10, l * 10);
        } else if h >= 70 && (4..=12).contains(&l) {
            l *= 10;
        }
        let next = self.at(end);
        if !(60..=260).contains(&h)
            || !(30..=160).contains(&l)
            || l >= h
            || !over && is("COUNTED", next)
        {
            return 0;
        }
        let unit = if next.starts_with("mm") || next.starts_with("mi") {
            ""
        } else {
            " mmHg"
        };
        if both {
            if !(40..=110).contains(&l) || h < 80 || next == "là" {
                return 0;
            }
            if next == "thì" {
                return self.put_to(k, end, &format!("{h} hoặc dưới {l}"));
            }
            return self.put_to(k - 1, end, &format!("là {h}/{l}{unit}"));
        }
        let after = self.at(end + 1);
        if next == "thì" && !is("WHEN", after) && !matches!(after, "hôm" | "bây") {
            self.when(named);
        }
        // dưới 90/60, thấp hơn 90/60 came out as "under 60 mmHg", cao quá 170/100 as "over 170/100"
        let (before, up) = (self.before(k), self.before_last(k));
        let from = if (up, before) == ("thấp", "hơn") {
            Some(k - 2)
        } else if before == "dưới" && !is("DOWN", up) {
            Some(k - 1)
        } else {
            None
        };
        if let Some(from) = from.filter(|&f| self.free(f)) {
            self.put(from, k, "là dưới");
        } else if is("FEEL", before) && self.free(k - 1) {
            let text = format!("{},", self.said(k - 1));
            self.put(k - 1, k, &text);
        }
        self.tell(k, end, &format!("{h}/{l}{unit}"))
    }

    /// Huyết áp 80/50 thì gọi bác sĩ came out as "80 of 50"; with nếu it is a limit. uống thuốc huyết áp 80/50
    /// thì ...: the medicine for it.
    fn when(&mut self, named: usize) {
        if !self.joined[named] {
            if self.free(named) {
                let text = if self.capital(named) {
                    "Nếu huyết"
                } else {
                    "nếu huyết"
                };
                self.put(named, named + 1, text);
            }
            return;
        }
        let said = (1..=named).rev().take_while(|&q| self.joined[q]).any(|q| {
            let w = self.tok[q - 1].as_str();
            is("NO_IF", w) && !(w == "khi" && matches!(self.before(q - 1), "trước" | "sau"))
        });
        if !said && named > 0 && self.free(named - 1) {
            let text = format!("{}, nếu huyết", self.said(named - 1));
            self.put(named - 1, named + 1, &text);
        }
    }
}

/// Before `vi_input`: the text itself when there is nothing to do.
pub fn to_digits(vi: &str) -> String {
    let nfc = j::nfc(vi);
    Run::new(&nfc)
        .result()
        .filter(|t| *t != nfc)
        .unwrap_or_else(|| vi.to_string())
}
