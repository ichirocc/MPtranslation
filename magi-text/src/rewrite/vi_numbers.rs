//! ViNormalizer: set expressions of Vietnamese that the model misreads, before vi -> ja:
//! weekdays (thứ ba was read as Wednesday, thứ Ba is read right), clock times (2 giờ kém 10
//! -> 1 giờ 50), kilos, numbers from 11 in digits, dates, "not yet" (khoan ... đã). An uncertain
//! reading (hai trăm hai = 202 or 220) stays in words.
use super::num::Num;
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

struct Tables {
    digit: HashMap<&'static str, i64>,
    scale: HashMap<&'static str, i64>,
    weekday: HashMap<&'static str, &'static str>,
    sets: HashMap<&'static str, HashSet<&'static str>>,
    race: Regex,
    first_last: Regex,
    a_thing: Regex,
    a_thing_after: Regex,
    a_day: Regex,
    every_other: Regex,
    birth_year: Regex,
    tens: Regex,
    tens_one: Regex,
    tens_five: Regex,
    five_or_ten: Regex,
    clock_word: Regex,
    year_oh_five: Regex,
    year_tens_five: Regex,
    surely_year: Regex,
    five: Regex,
    more_digits: Regex,
    one_by_one: Regex,
    going: Regex,
    reading: Regex,
    reading_now: Regex,
    read_thing: Regex,
    body: Regex,
    body_half: Regex,
    no_body: Regex,
    limit: Regex,
    no_fever: Regex,
    other_unit: Regex,
    by_time: Regex,
    and: Regex,
    medicine: Regex,
    drink: Regex,
    clock: Regex,
    dose_unit: Regex,
    not_at_night: Regex,
    units_at: Regex,
    insulin: Regex,
    inject: Regex,
}

const SETS: &[&str] = &[
    "BEFORE_WEEKDAY",
    "COUNTED",
    "AFTER_WEEKDAY",
    "KILO",
    "AMOUNT",
    "FIVE_OF",
    "YEAR",
    "PERIOD",
    "NOT_EVERY",
    "NOT_BETWEEN",
    "NOT_PER_DAY",
    "PER_DAY_VERB",
    "PER_DAY",
    "PERSON",
    "BEFORE_TOMORROW",
    "AFTER_TOMORROW",
    "DONE",
    "NOT_YET_VERB",
    "NOT_YET_END",
    "DRILLED",
    "HOLDER",
    "NOT_TOMORROW",
    "POLITE_END",
    "LINK",
    "BEFORE_DAY",
    "LINK_DAY",
    "MAKES_NOUN",
    "BEFORE_DAY_PAIR",
    "ONLY_THEN",
    "BETTER_DAY",
    "MEETS",
    "IN_ORDER",
    "JOINS",
    "PART_OF_DAY",
    "EMERGENCY",
];

fn table(n: &str) -> &'static str {
    tables::text(&format!("ViNormalizer.{n}"))
}

static T: LazyLock<Tables> = LazyLock::new(|| Tables {
    digit: tables::numbers("ViNormalizer.DIGIT"),
    scale: tables::numbers("ViNormalizer.SCALE"),
    weekday: tables::map("ViNormalizer.WEEKDAY"),
    sets: SETS
        .iter()
        .map(|n| (*n, tables::words(&format!("ViNormalizer.{n}"))))
        .collect(),
    race: j::p(table("RACE")),
    first_last: j::p(table("FIRST_LAST")),
    a_thing: j::p(table("A_THING")),
    a_thing_after: j::ahead(table("A_THING_AFTER")),
    a_day: j::full(table("A_DAY")),
    every_other: j::p(table("EVERY_OTHER")),
    birth_year: j::p(table("BIRTH_YEAR")),
    tens: j::p(table("TENS")),
    tens_one: j::p(table("TENS_ONE")),
    tens_five: j::p(table("TENS_FIVE")),
    five_or_ten: j::p(table("FIVE_OR_TEN")),
    clock_word: j::p(table("CLOCK_WORD")),
    year_oh_five: j::p(table("YEAR_OH_FIVE")),
    year_tens_five: j::p(table("YEAR_TENS_FIVE")),
    surely_year: j::p(table("SURELY_YEAR")),
    five: j::p(table("FIVE")),
    more_digits: j::p(table("MORE_DIGITS")),
    one_by_one: j::p(table("ONE_BY_ONE")),
    going: j::p(table("GOING")),
    reading: j::p(table("READING")),
    reading_now: j::p(table("READING_NOW")),
    read_thing: j::p(table("READ_THING")),
    body: j::p(table("BODY")),
    body_half: j::p(table("BODY_HALF")),
    no_body: j::p(table("NO_BODY")),
    limit: j::p(table("LIMIT")),
    no_fever: j::p(table("NO_FEVER")),
    other_unit: j::p(table("OTHER_UNIT")),
    by_time: j::p(table("BY_TIME")),
    and: j::full(table("AND")),
    medicine: j::p(table("MEDICINE")),
    drink: j::p(table("DRINK")),
    clock: j::full(table("CLOCK")),
    dose_unit: j::p(table("DOSE_UNIT")),
    not_at_night: j::p(table("NOT_AT_NIGHT")),
    units_at: j::p(table("UNITS_AT")),
    insulin: j::p(table("INSULIN")),
    inject: j::p(table("INJECT")),
});

fn is(set: &str, w: &str) -> bool {
    T.sets[set].contains(w)
}

fn digit_of(w: &str) -> Option<i64> {
    T.digit.get(w).copied()
}

fn starts_with_digit(w: &str) -> bool {
    w.starts_with(|c: char| c.is_ascii_digit())
}

/// One character that is a digit.
fn figure(w: &str) -> Option<i64> {
    (w.len() == 1 && starts_with_digit(w)).then(|| w.parse().ok())?
}

/// Character.isLetterOrDigit of one UTF-16 unit: a character outside the BMP is two units, neither a letter
pub(super) fn letter_or_digit(c: char) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| j::p(r"[\p{L}\p{Nd}]"));
    if c > '\u{FFFF}' {
        false
    } else if c.is_ascii() {
        c.is_ascii_alphanumeric()
    } else {
        j::is_match(&R, c.encode_utf8(&mut [0; 4]))
    }
}

/// A number and the word after it.
type Read = (Num, usize);

/// 0..999 read from some word.
enum Below {
    None,
    /// a number whose reading is not certain
    Unsure,
    Value(i64, usize),
}

struct Run<'a> {
    text: &'a str,
    s: Vec<char>,
    spans: Vec<(usize, usize)>,
    /// the words in lower case
    tok: Vec<String>,
    /// only white space between word k-1 and word k
    joined: Vec<bool>,
    /// the replacement of words k..=end
    repl: Vec<Option<(String, usize)>>,
    /// up to this word: weekdays told in a row; the second, the third ... told in a row
    run_to: usize,
    ordinal_to: usize,
}

impl<'a> Run<'a> {
    fn new(text: &'a str) -> Run<'a> {
        let s: Vec<char> = text.chars().collect();
        let digit = |i: usize| s.get(i).is_some_and(char::is_ascii_digit);
        let mut spans = Vec::new();
        let mut i = 0;
        while i < s.len() {
            if !letter_or_digit(s[i]) {
                i += 1;
                continue;
            }
            let mut e = i;
            // 38,5 and 1.000 stay one word
            while e < s.len()
                && (letter_or_digit(s[e])
                    || (matches!(s[e], '.' | ',') && digit(e - 1) && digit(e + 1)))
            {
                e += 1;
            }
            spans.push((i, e));
            i = e;
        }
        let tok: Vec<String> = spans
            .iter()
            .map(|&(a, b)| s[a..b].iter().collect::<String>().to_lowercase())
            .collect();
        let joined = (0..spans.len())
            .map(|k| k > 0 && s[spans[k - 1].1..spans[k].0].iter().all(|&c| c <= ' '))
            .collect();
        let repl = vec![None; tok.len()];
        Run {
            text,
            s,
            spans,
            tok,
            joined,
            repl,
            run_to: 0,
            ordinal_to: 0,
        }
    }

    /// `before` the word n words before word k.
    fn back(&self, k: usize, n: usize) -> &str {
        k.checked_sub(n).map_or("", |k| self.before(k))
    }

    /// The text from word k on, in small letters.
    fn rest(&self, k: usize) -> String {
        self.spans.get(k).map_or(String::new(), |s| {
            self.s[s.0..].iter().collect::<String>().to_lowercase()
        })
    }

    /// "chủ nhật" at word k, after a comma, và or nothing.
    fn sunday(&self, k: usize) -> bool {
        let and = self.tok.get(k).is_some_and(|t| is("JOINS", t));
        let k = if and { k + 1 } else { k };
        k + 1 < self.tok.len()
            && self.tok[k] == "chủ"
            && self.tok[k + 1] == "nhật"
            && self.gap(k).chars().count() < 2
    }

    /// What stands between word k-1 and word k, trimmed.
    fn gap(&self, k: usize) -> String {
        let t: String = self.s[self.spans[k - 1].1..self.spans[k].0]
            .iter()
            .collect();
        j::trim(&t).to_string()
    }

    /// The last "thứ" of a run of weekdays that starts at k (thứ hai, thứ tư và thứ sáu; also
    /// without commas), k when it stands alone.
    fn run(&self, k: usize) -> usize {
        let mut last = k;
        loop {
            let mut n = last + 2;
            if n >= self.tok.len() || !matches!(self.gap(n).as_str(), "" | "," | "-" | "/") {
                return last;
            }
            if is("JOINS", &self.tok[n]) && !self.at(n + 1).is_empty() {
                n += 1;
            }
            if self.tok[n] != "thứ" || !T.weekday.contains_key(self.at(n + 1)) {
                return last;
            }
            last = n;
        }
    }

    /// No two of the days of a run follow each other: thứ ba, thứ năm.
    fn apart(&self, k: usize, last: usize) -> bool {
        let mut day = 0;
        for i in (k..=last).filter(|&i| self.tok[i] == "thứ") {
            let w = &self.tok[i + 1];
            let d = w
                .chars()
                .next()
                .and_then(|c| c.to_digit(10))
                .map(i64::from)
                .or_else(|| digit_of(w))
                .unwrap_or(0);
            if day > 0 && d - day < 2 {
                return false;
            }
            day = d;
        }
        true
    }

    /// Whether the verb or link before word k tells that a day follows (con về thứ ba, họp thứ
    /// tư), not the third thing.
    fn day_after(&self, k: usize, before: &str, after: &str) -> bool {
        if j::is_match(&T.first_last, self.text) {
            return false;
        }
        let two = self.back(k, 1);
        let thing = j::is_match(&T.a_thing_after, &self.rest(k + 2))
            && (!is("BEFORE_DAY", before) || before == "đi")
            && !(before == "phải" && after == "mới")
            && !(is("BETTER_DAY", before) && after == "tốt");
        if thing {
            return false;
        }
        if is("LINK_DAY", before) || (before == "xong" && after.is_empty()) {
            return true;
        }
        if !is("MAKES_NOUN", two)
            && ((is("BEFORE_DAY", before) && !(before == "về" && j::is_match(&T.race, self.text)))
                || (((before == "chỉ" && two != "địa") || before == "phải")
                    && (is("ONLY_THEN", after) || is("PERSON", after)))
                || (before == "phải" && matches!(two, "không" | "có"))
                || (before == "học" && (is("PERSON", two) || two == "đi"))
                || (is("PERSON", before) && is("MEETS", two)))
        {
            return true;
        }
        k > 1
            && self.joined[k - 1]
            && is("BEFORE_DAY_PAIR", &format!("{} {before}", self.tok[k - 2]))
            && !is("MAKES_NOUN", self.back(k, 2))
    }

    /// Word k when it follows word k-1 with only white space between, "" otherwise.
    fn at(&self, k: usize) -> &str {
        if k > 0 && k < self.tok.len() && self.joined[k] {
            &self.tok[k]
        } else {
            ""
        }
    }

    /// The word before word k, "" when k starts the text or follows a punctuation mark.
    fn before(&self, k: usize) -> &str {
        if k > 0 && self.joined[k] {
            &self.tok[k - 1]
        } else {
            ""
        }
    }

    fn upper(&self, k: usize) -> bool {
        self.s[self.spans[k].0].is_uppercase()
    }

    fn said(&self, from: usize, to: usize) -> String {
        self.s[self.spans[from].0..self.spans[to].1]
            .iter()
            .collect()
    }

    fn put(&mut self, from: usize, to: usize, with: &str) -> usize {
        let mut it = with.chars();
        let with = match it.next() {
            Some(c) if self.upper(from) => c.to_uppercase().chain(it).collect(),
            _ => with.to_string(),
        };
        self.repl[from] = Some((with, to));
        to
    }

    fn result(mut self) -> String {
        let pressure = self.text.to_lowercase().contains("huyết áp");
        let mut k = 0;
        while k < self.tok.len() {
            k = self.read(k, pressure) + 1;
        }
        let mut out = String::new();
        let (mut from, mut k) = (0, 0);
        while k < self.tok.len() {
            if let Some((with, end)) = &self.repl[k] {
                out.extend(&self.s[from..self.spans[k].0]);
                out.push_str(with);
                from = self.spans[*end].1;
                k = *end;
            }
            k += 1;
        }
        out.extend(&self.s[from..]);
        out
    }

    /// The expression at word k; the last word it takes.
    fn read(&mut self, k: usize, pressure: bool) -> usize {
        if let Some(end) = self
            .weekday(k)
            .or_else(|| self.half(k))
            .or_else(|| self.date(k))
            .or_else(|| self.spoken(k))
            .or_else(|| self.per_day(k))
            .or_else(|| self.tomorrow(k))
            .or_else(|| self.today(k))
            .or_else(|| self.yesterday(k))
            .or_else(|| self.not_yet(k))
        {
            return end;
        }
        let Some((v, e)) = self.number(k) else {
            return k;
        };
        if let Some(end) = self
            .clock(k, v, e)
            .or_else(|| self.kilo(k, v, e))
            .or_else(|| self.degrees(k, v, e))
            .or_else(|| self.share(k, v, e))
            .or_else(|| {
                if pressure {
                    self.pressure(k, v, e)
                } else {
                    None
                }
            })
            .or_else(|| self.every(k, v, e))
            .or_else(|| self.tablet_half(k, v, e))
            .or_else(|| self.tablets(k, v, e))
            .or_else(|| self.dose(k, v, e))
            .or_else(|| self.since(k, e))
        {
            return end;
        }
        // năm is also "year": trong năm ngày (five days) is read as 56 hours a day
        let b = self.before(k);
        if self.tok[k] == "năm"
            && e == k + 1
            && is("FIVE_OF", self.at(e))
            && !is("YEAR", b)
            && !counts(b)
        {
            return self.put(k, k, "5");
        }
        // one to ten, and a million and more, are read right as words
        let misread =
            (v.s > 0 || (v.gt(10) && v.lt(1_000_000))) && !T.scale.contains_key(self.at(e));
        if misread && !starts_with_digit(&self.tok[k]) {
            self.put(k, e - 1, &v.plain().replace('.', ","));
        }
        e - 1
    }

    /// vào thứ ba -> vào thứ Ba; lần thứ ba, a "thứ ba," or "thứ ba là" of a list (first,
    /// second, third) stay.
    fn weekday(&mut self, k: usize) -> Option<usize> {
        if self.tok[k] != "thứ" {
            return None;
        }
        let day = *T.weekday.get(self.at(k + 1))?;
        let before = self.before(k).to_string();
        let after = self.at(k + 2).to_string();
        let (mut before, after) = (before.as_str(), after.as_str());
        let two = self.back(k, 1);
        // the first word of a sentence, or after a comma
        let listed = before.is_empty();
        if before == "ngày" && ((two == "vào" && after != "sau") || matches!(two, "các" | "những"))
        {
            before = "vào"; // vào ngày thứ ba, các ngày thứ hai, thứ tư
        }
        if listed && (self.text.contains("thứ nhất") || self.text.contains("Thứ nhất")) {
            return None;
        }
        let write = format!("thứ {day}");
        if k < self.run_to {
            return Some(self.put(k, k + 1, &write));
        }
        if before == "nếu" && j::is_match(&T.a_thing, self.text) {
            return None;
        }
        // ca trực thứ hai trong tuần, lần tắm thứ hai trong tuần này: the second shift, bath of the week
        if after == "trong" && matches!(self.at(k + 3), "tuần" | "tháng") && is("MAKES_NOUN", two)
        {
            return None;
        }
        // đêm thứ ba ở viện, ngày thứ sáu sau mổ: the third night in hospital, the sixth day after the operation
        if matches!(before, "đêm" | "ngày") && in_hospital(after, self.at(k + 3)) {
            return None;
        }
        // con về thứ hai trong lớp, chị là thứ ba trong nhà: a rank, not the day
        if after == "trong"
            && matches!(
                self.at(k + 3),
                "nhà"
                    | "gia"
                    | "lớp"
                    | "trường"
                    | "nhóm"
                    | "đội"
                    | "tổ"
                    | "khối"
                    | "số"
                    | "danh"
                    | "các"
                    | "hàng"
                    | "cuộc"
                    | "giải"
            )
        {
            return None;
        }
        if k < self.ordinal_to {
            return None;
        }
        // Nhưng thứ hai là tốn tiền: secondly; vì thứ hai là ngày lễ: Monday
        if is("LINK", before) && after == "là" && !j::is_match(&T.a_day, &self.rest(k + 3)) {
            return None;
        }
        // Để thứ ba ở đây: the third thing; Ai đi thứ hai? may ask for the order
        if (before == "để"
            && matches!(
                after,
                "ở" | "lại" | "xuống" | "lên" | "vào" | "ra" | "trên" | "dưới" | "trong"
            ))
            || (before == "đi" && two == "ai")
        {
            return None;
        }
        let verb = self.day_after(k, before, after);
        // thứ hai, thứ tư, thứ sáu: read as "the second, the third, the sixth". After another
        // word (giai đoạn thứ hai, thứ ba) only days that do not follow each other
        let last = self.run(k);
        if last > k {
            if !listed
                && (is("COUNTED", before)
                    || (!verb
                        && !is("BEFORE_WEEKDAY", before)
                        && (is("IN_ORDER", before)
                            || !self.apart(k, last)
                            || (last - k < 4 && !(is("PERSON", before) && two == "cho")))))
            {
                self.ordinal_to = last + 1;
                return None;
            }
            self.run_to = last + 1;
            return Some(self.put(k, k + 1, &write));
        }
        // Không phải thứ bảy, chủ nhật cơ is read right as it is
        if self.sunday(k + 2) && !listed && !is("BEFORE_WEEKDAY", before) {
            return None;
        }
        // "Thứ ba, ..." goes through a list (third); after another weekday "và thứ tư," is
        // Wednesday
        let comma = matches!(self.s.get(self.spans[k + 1].1), Some(',' | ':'));
        let paired = is("JOINS", before)
            && k >= 3
            && self.repl[k - 3].as_ref().is_some_and(|r| r.1 == k - 2);
        if comma && (listed || before == "và") && !paired {
            return None;
        }
        // thứ hai và thứ ba: second and third, unless the word before và was a weekday too
        if before == "và" && !paired {
            return None;
        }
        if listed && after == "là" {
            return None; // "Thứ hai là ..." opens a list (secondly)
        }
        if is("COUNTED", before) {
            return None;
        }
        // after another word only with "of the week": lần nỗ lực thứ ba này is the third
        // 9 giờ thứ ba, not giờ thứ ba
        let clock = before == "giờ"
            && k > 1
            && (starts_with_digit(&self.tok[k - 2])
                || digit_of(&self.tok[k - 2]).is_some()
                || self.tok[k - 2] == "mười")
            && after != "của";
        // thứ ba ngày 4
        let dated = after == "ngày" && starts_with_digit(self.at(k + 3));
        if !listed
            && !paired
            && !verb
            && !clock
            && !dated
            && !is("BEFORE_WEEKDAY", before)
            && !is("AFTER_WEEKDAY", after)
        {
            return None;
        }
        Some(self.put(k, k + 1, &write))
    }

    /// nửa tiếng -> 30 phút, nửa cân -> 0,5 kg
    fn half(&mut self, k: usize) -> Option<usize> {
        if self.tok[k] != "nửa" {
            return None;
        }
        let b = self.at(k + 1);
        let hour =
            b == "tiếng" || (b == "giờ" && !matches!(self.at(k + 2), "sáng" | "đêm" | "chiều"));
        if hour {
            Some(self.put(k, k + 1, "30 phút"))
        } else if is("KILO", b) {
            Some(self.put(k, k + 1, "0,5 kg"))
        } else {
            None
        }
    }

    /// 2 giờ kém 10 -> 1 giờ 50 (southern: 2 giờ thiếu 10)
    fn clock(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if self.at(e) != "giờ"
            || !matches!(self.at(e + 1), "kém" | "thiếu")
            || self.at(e + 2).is_empty()
        {
            return None;
        }
        let (m, next) = self.number(e + 2)?;
        if v.s > 0 || m.s > 0 {
            return None;
        }
        let (h, x) = (v.int_value(), m.int_value());
        // kém một khắc / một chút: a quarter or a little before, not minutes
        if !(1..=24).contains(&h)
            || !(1..=59).contains(&x)
            || matches!(self.at(next), "khắc" | "chút" | "tí")
        {
            return None;
        }
        let end = if self.at(next) == "phút" {
            next
        } else {
            next - 1
        };
        let h = if h == 1 { 12 } else { h - 1 };
        Some(self.put(k, end, &format!("{h} giờ {}", 60 - x)))
    }

    /// hai cân rưỡi -> 2,5 kg, 48 ký -> 48 kg; cân nặng, cân lại (to weigh) stay
    fn kilo(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if self.at(e) == "lạng" {
            let g = v.mul(Num::int(100)).strip().plain();
            return Some(self.put(k, e, &format!("{g} g")));
        }
        if v.m == 0
            || !is("KILO", self.at(e))
            || matches!(
                self.at(e + 1),
                "nặng"
                    | "đo"
                    | "lại"
                    | "thử"
                    | "điện"
                    | "bằng"
                    | "tên"
                    | "hiệu"
                    | "vào"
                    | "đối"
                    | "xứng"
                    | "nhắc"
                    | "túc"
                    | "sinh"
            )
        {
            return None;
        }
        let (mut v, mut end) = (v, e);
        if matches!(self.at(e + 1), "lô" | "gam" | "gram") {
            end += 1; // ký lô
        }
        if self.at(end + 1) == "rưỡi" {
            v = v.add(Num { m: 5, s: 1 });
            end += 1;
        }
        Some(self.put(k, end, &format!("{} kg", v.plain().replace('.', ","))))
    }

    /// ba mươi tám độ hai -> 38,2 độ, 38 độ rưỡi -> 38,5 độ
    fn degrees(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if self.at(e) != "độ" || v.s > 0 || !(30..=43).contains(&v.int_value()) {
            return None;
        }
        let d = self.at(e + 1);
        let x = if d == "rưỡi" {
            5
        } else {
            figure(d).or_else(|| digit_of(d))?
        };
        // 38 độ hai lần: twice; 39 độ hai đêm liền: two nights
        let after = self.at(e + 2);
        if is("AMOUNT", after) || matches!(after, "đêm" | "hôm" | "sáng" | "tối" | "bữa") {
            return None;
        }
        Some(self.put(k, e + 1, &format!("{},{x} độ", v.plain())))
    }

    /// ba phần tư -> 3/4
    fn share(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if self.at(e) != "phần" || v.s > 0 || v.int_value() >= 10 {
            return None;
        }
        let d = self.at(e + 1);
        let x = if d == "mười" {
            10
        } else {
            figure(d).or_else(|| digit_of(d))?
        };
        if x <= v.int_value().into() {
            return None;
        }
        Some(self.put(k, e + 1, &format!("{}/{x}", v.plain())))
    }

    /// huyết áp một trăm bốn mươi trên chín mươi -> 140/90
    fn pressure(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if self.at(e) != "trên"
            || v.s > 0
            || !(60..=260).contains(&v.int_value())
            || self.at(e + 1).is_empty()
        {
            return None;
        }
        let (low, next) = self.number(e + 1)?;
        if low.s > 0 || low.int_value() < 30 || low.cmp(v).is_ge() {
            return None;
        }
        Some(self.put(k, next - 1, &format!("{}/{}", v.plain(), low.plain())))
    }

    /// The number of a day or a month at word k, 1..=max, and the word after it.
    fn small(&self, k: usize, max: i64) -> Option<(i32, usize)> {
        if self.at(k).is_empty() {
            return None;
        }
        let (v, next) = self.number(k)?;
        (v.s == 0 && !v.gt(max) && v.m != 0).then(|| (v.int_value(), next))
    }

    /// mùng năm tháng tư -> ngày 5 tháng 4, ngày mười lăm tháng sau -> ngày 15 của tháng sau,
    /// tháng ba -> tháng 3
    fn date(&mut self, k: usize) -> Option<usize> {
        let a = self.tok[k].as_str();
        let b = self.before(k);
        let after_number = digit_of(b).is_some() || b == "mười" || starts_with_digit(b);
        if matches!(a, "mùng" | "mồng") || (a == "ngày" && b != "mỗi") {
            // hai ngày ba tháng tuổi: a number before ngày makes it a duration
            if a == "ngày" && (after_number || b == "mươi") {
                return None;
            }
            let (d, e) = self.small(k + 1, 31)?;
            let month = self.at(e) == "tháng";
            if a == "ngày" && !month {
                return None; // ngày ba lần: three times a day
            }
            // ngày mùng 3
            let t = if a != "ngày" && b == "ngày" {
                d.to_string()
            } else {
                format!("ngày {d}")
            };
            if month {
                if let Some((m, next)) = self.small(e + 1, 12) {
                    if !is("AMOUNT", self.at(next)) {
                        return Some(self.put(k, next - 1, &format!("{t} tháng {m}")));
                    }
                }
                // 1 tháng sau: in a month
                if matches!(self.at(e + 1), "sau" | "trước" | "tới" | "này") {
                    return Some(self.put(k, e, &format!("{t} của tháng")));
                }
            }
            return Some(self.put(k, e - 1, &t));
        }
        if a != "tháng" || matches!(b, "ngày" | "mỗi" | "hàng" | "mấy" | "vài") || after_number
        {
            return None;
        }
        // ba tháng hai lần, mỗi tháng hai lần: a number of months or times
        let (m, next) = self.small(k + 1, 12)?;
        if starts_with_digit(&self.tok[k + 1]) || is("AMOUNT", self.at(next)) {
            return None;
        }
        Some(self.put(k, next - 1, &format!("tháng {m}")))
    }

    /// 2 ngày uống một lần (once in two days) is read as twice a day; with cứ before it, it
    /// is read right.
    fn every(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if v.s > 0
            || !(2..=60).contains(&v.int_value())
            || !is("PERIOD", self.at(e))
            || is("NOT_EVERY", self.before(k))
        {
            return None;
        }
        // at most three words between: 2 ngày thay băng một lần
        let mut m = e + 1;
        while m <= e + 4 && !matches!(self.at(m), "một" | "1") {
            if self.at(m).is_empty() || is("NOT_BETWEEN", self.at(m)) {
                return None;
            }
            m += 1;
        }
        if m > e + 4 || self.at(m + 1) != "lần" || self.at(m + 2) == "nữa" {
            return None;
        }
        let n = if v.gt(10) || e > k + 1 {
            v.plain()
        } else {
            self.tok[k].clone()
        };
        Some(self.put(k, e - 1, &format!("cứ {n}")))
    }

    /// ba viên rưỡi -> 3,5 viên thuốc: read as 35 tablets, một viên rưỡi as a pinch or as half
    /// a tablet (the small models, 2026-12-31).
    fn tablet_half(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if self.at(e) != "viên" || v.s > 0 || v.m == 0 {
            return None;
        }
        let end = if self.at(e + 1) == "thuốc" {
            e + 2
        } else {
            e + 1
        };
        let after = self.at(end + 1);
        if self.at(end) != "rưỡi" || matches!(after, "kẹo" | "đá" | "bi" | "gạch" | "ngói" | "than")
        {
            return None;
        }
        let end = if after == "thuốc" { end + 1 } else { end };
        Some(self.put(k, end, &format!("{},5 viên thuốc", v.plain())))
    }

    /// mỗi lần uống ba viên, mỗi ngày uống hai lần is read as two tablets a day; with 3 viên
    /// both numbers stay in their place.
    fn tablets(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if e != k + 1 || starts_with_digit(&self.tok[k]) || !matches!(self.at(e), "viên" | "gói")
        {
            return None;
        }
        // mỗi lần ba viên, mỗi lần uống ba viên
        let m = if is("PER_DAY_VERB", self.before(k)) {
            k - 1
        } else {
            k
        };
        if self.before(m) != "lần" || !matches!(self.before(m - 1), "mỗi" | "một") {
            return None;
        }
        Some(self.put(k, k, &v.plain()))
    }

    /// Cứ tám tiếng uống một viên (every eight hours) is read as eight tablets, Tiêm tám đơn vị
    /// as eight times, năm ml as five plums; right in digits.
    fn dose(&mut self, k: usize, v: Num, e: usize) -> Option<usize> {
        if e != k + 1 || starts_with_digit(&self.tok[k]) || v.s > 0 || v.m == 0 {
            return None;
        }
        let unit = self.at(e);
        let hours = matches!(unit, "tiếng" | "giờ")
            && v.gt(1)
            && matches!(self.before(k), "cứ" | "mỗi")
            && self.at(e + 1) != "rưỡi";
        let units = unit == "đơn" && self.at(e + 1) == "vị" && {
            let t: String = self.s.iter().collect();
            j::is_match(&T.inject, &t) || j::is_match(&T.insulin, &t)
        };
        if !hours && !units && !matches!(unit, "ml" | "cc" | "mg" | "mm" | "cm") {
            return None;
        }
        Some(self.put(k, k, &v.plain()))
    }

    /// uống thuốc được 2 tiếng rồi (two hours since) is read as two hours of taking it; cách
    /// đây 2 tiếng is read right.
    fn since(&mut self, k: usize, e: usize) -> Option<usize> {
        let unit = self.at(e);
        if self.before(k) != "được"
            || !matches!(unit, "tiếng" | "giờ" | "phút")
            || self.at(e + 1) != "rồi"
        {
            return None;
        }
        // the last words before được; only a deed of a moment, ngủ được 2 tiếng rồi is how long
        let m = k - 1;
        let a = self.before(m);
        let b = if m > 0 { self.before(m - 1) } else { "" };
        let deed = format!("{b} {a}");
        let moment = matches!(
            deed.as_str(),
            "uống thuốc"
                | "đi tiểu"
                | "vệ sinh"
                | "đi ngoài"
                | "thay tã"
                | "thay bỉm"
                | "thay băng"
                | "tiêm thuốc"
                | "tiêm insulin"
        ) || a == "tiêm";
        let meal = unit != "phút"
            && matches!(
                deed.as_str(),
                "ăn sáng" | "ăn trưa" | "ăn tối" | "ăn cơm" | "uống sữa"
            );
        if !moment && !meal {
            return None;
        }
        self.repl[m] = Some(("cách đây".to_string(), m));
        let said = self.said(k, e);
        Some(self.put(k, e + 1, &said))
    }

    /// Mai tôi nghỉ, hẹn mai gặp: mai (tomorrow) is read as May or "mother"; ngày mai is read
    /// right. Mai is a name too (chị Mai, Mai là ...).
    fn tomorrow(&mut self, k: usize) -> Option<usize> {
        if self.tok[k] != "mai" {
            return None;
        }
        let (b, a) = (self.before(k), self.at(k + 1));
        let first = b.is_empty();
        let small = self.s[self.spans[k].0].is_lowercase();
        let other = is("NOT_TOMORROW", a);
        if matches!(b, "trưa" | "đêm" | "khuya") && !other {
            return Some(self.put(k, k, "ngày mai")); // read as the day after tomorrow
        }
        if self.at(k + 2) == "ơi" {
            return None; // Mai em ơi: she is called
        }
        // Mai trực đêm với em hôm qua, Mai bị cảm nên hôm nay nghỉ: the girl called Mai
        static YESTERDAY_TODAY: LazyLock<Regex> =
            LazyLock::new(|| tables::pattern("ViNormalizer.YESTERDAY_TODAY"));
        if !small && j::is_match(&YESTERDAY_TODAY, self.text) {
            return None;
        }
        if (!first && !small) || other || is("NOT_TOMORROW", b) {
            return None;
        }
        let person = is("PERSON", a);
        // Mai đi làm rồi: the girl called Mai has gone to work
        let done = self.tok.last().is_some_and(|t| is("DONE", t));
        let name = !small
            && ((!person && done) || (a == "có" && matches!(self.at(k + 2), "nhà" | "ở" | "đây")));
        let deed = !name
            && !a.is_empty()
            && (first || is("PERSON", b) || is("LINK", b))
            && (is("AFTER_TOMORROW", a) || starts_with_digit(a));
        // Mai với mốt tôi nghỉ; Mai là thứ tư phải không? was read as the 4th of May
        let deed = deed
            || ((first || small)
                && is("JOINS", a)
                && self.at(k + 2) == "mốt"
                && self.at(k + 3) != "mới")
            || (a == "là" && (first || is("LINK", b)) && j::is_match(&T.a_day, &self.rest(k + 2)));
        // hẹn gặp bác mai nhé
        let parting = small && is("PERSON", b) && (a.is_empty() || is("POLITE_END", a));
        if !(person || deed || parting || (small && is("BEFORE_TOMORROW", b))) {
            return None;
        }
        Some(self.put(k, k, "ngày mai"))
    }

    /// Nay tôi mệt, Mốt tôi về quê (spoken: today, the day after tomorrow) are read as "now"
    /// or "the fashion".
    fn today(&mut self, k: usize) -> Option<usize> {
        let nay = self.tok[k] == "nay";
        if !nay && self.tok[k] != "mốt" {
            return None;
        }
        let (a, b) = (self.at(k + 1), self.before(k));
        if !nay {
            // the newest fashion; Mốt mới về
            if matches!(
                a,
                "nhất" | "này" | "đó" | "ấy" | "của" | "hơn" | "nào" | "thời"
            ) || (a == "mới" && !is("AFTER_TOMORROW", self.at(k + 2)))
            {
                return None;
            }
            if is("PART_OF_DAY", b)
                || (is("JOINS", b)
                    && k > 1
                    && self.tok[k - 2] == "mai"
                    && !is("PERSON", self.back(k, 2)))
                || (matches!(b, "hẹn" | "để" | "nghỉ") && is("POLITE_END", a))
                || (b == "để" && matches!(a, "hãy" | "rồi" | "đi" | "làm"))
            {
                return Some(self.put(k, k, "ngày mốt"));
            }
        }
        if !b.is_empty()
            || !(is("PERSON", a) || matches!(a, "ai" | "cụ") || is("AFTER_TOMORROW", a))
        {
            return None;
        }
        Some(self.put(k, k, if nay { "hôm nay" } else { "ngày mốt" }))
    }

    /// trưa qua, tối qua (yesterday) is read as the day before yesterday; chiều qua nhà tôi:
    /// come to my house.
    fn yesterday(&mut self, k: usize) -> Option<usize> {
        if !matches!(self.tok[k].as_str(), "trưa" | "tối")
            || self.at(k + 1) != "qua"
            || matches!(
                self.at(k + 2),
                "nhà"
                    | "đây"
                    | "đó"
                    | "bên"
                    | "phòng"
                    | "khoa"
                    | "chỗ"
                    | "thăm"
                    | "lấy"
                    | "đón"
                    | "tầng"
                    | "khu"
                    | "viện"
                    | "bệnh"
            )
        {
            return None;
        }
        let with = format!("{} hôm qua", self.tok[k]);
        Some(self.put(k, k + 1, &with))
    }

    /// Bác khoan ngủ đã nhé, khoan hãy uống thuốc (not yet) is read as "please do" or as an
    /// injection; đừng ngủ lúc này is read right.
    fn not_yet(&mut self, k: usize) -> Option<usize> {
        if self.tok[k] != "khoan" || !(self.before(k).is_empty() || is("HOLDER", self.before(k))) {
            return None;
        }
        let m = if matches!(self.at(k + 1), "hãy" | "vội") {
            k + 2
        } else {
            k + 1
        };
        if !is("NOT_YET_VERB", self.at(m)) {
            return None;
        }
        // the last word of what is not to be done: at most six words
        let mut e = m;
        while !self.at(e + 1).is_empty() && !is("NOT_YET_END", self.at(e + 1)) {
            e += 1;
            if e > m + 5 || is("DRILLED", self.at(e)) {
                return None;
            }
        }
        let end = if matches!(self.at(e + 1), "đã" | "vội") {
            e + 1
        } else {
            e
        };
        let with = format!("đừng {} lúc này", self.said(m, e));
        Some(self.put(k, end, &with))
    }

    /// đo huyết áp ngày 2 lần, ngày uống 2 lần: the "a day" is lost or read as two days; mỗi
    /// ngày 2 lần is read right.
    fn per_day(&mut self, k: usize) -> Option<usize> {
        let b = self.before(k);
        if self.tok[k] != "ngày" || is("NOT_PER_DAY", b) || counts(b) {
            return None;
        }
        let n = if is("PER_DAY_VERB", self.at(k + 1)) {
            k + 2
        } else {
            k + 1
        };
        let (_, next) = self.small(n, 20)?;
        if !is("PER_DAY", self.at(next)) || self.at(next + 1) == "thứ" {
            return None;
        }
        Some(self.put(k, k, "mỗi ngày"))
    }

    /// A number said digit by digit: ba bảy độ -> 37 độ, sáu tám tuổi -> 68 tuổi (bảy tám
    /// tuổi: 78, or seven or eight).
    fn spoken(&mut self, k: usize) -> Option<usize> {
        let before = self.before(k);
        // năm with nothing before it is "year" (Năm hai tuổi: at two years old), not 5
        if self.tok[k] == "năm" && before.is_empty() {
            return None;
        }
        let (a, b) = (digit_of(&self.tok[k])?, digit_of(self.at(k + 1))?);
        if a == 0 || b == a + 1 || digit_of(before).is_some() {
            return None;
        }
        let v = a * 10 + b;
        let warm = (34..=42).contains(&v);
        let unit = self.at(k + 2);
        if warm && unit == "phẩy" {
            if let Some(x) = digit_of(self.at(k + 3)) {
                return Some(self.put(k, k + 3, &format!("{v},{x}"))); // ba tám phẩy hai
            }
        }
        let heat = warm && unit == "độ";
        if unit != "tuổi" && !heat {
            return None;
        }
        if heat {
            if let Some(end) = self.degrees(k, Num::int(v), k + 2) {
                return Some(end);
            }
        }
        Some(self.put(k, k + 1, &v.to_string()))
    }

    /// The number that starts at word k and the word after it, None when there is none or its
    /// reading is not certain.
    fn number(&self, k: usize) -> Option<Read> {
        let t = self.tok.get(k)?;
        if starts_with_digit(t) {
            if t.chars().count() > 9
                || !t.chars().all(|c| c.is_ascii_digit() || c == ',')
                || t.matches(',').count() > 1
            {
                return None;
            }
            return Some((Num::parse(&t.replace(',', "."))?, k + 1));
        }
        let (mut total, mut last, mut scaled) = (0i64, i64::MAX, false);
        let mut j = k;
        loop {
            let (v, e) = match self.below1000(j, scaled) {
                Below::Unsure => return None,
                Below::None => break,
                Below::Value(v, e) => (v, e),
            };
            let Some(&u) = T.scale.get(self.at(e)) else {
                // hai nghìn hai: 2002 or 2200
                if scaled && v < 10 && !matches!(self.tok[j].as_str(), "lẻ" | "linh" | "không") {
                    return None;
                }
                total += v;
                j = e;
                break;
            };
            if u >= last {
                return None;
            }
            total += v * u;
            last = u;
            scaled = true;
            j = e + 1;
            if self.at(j) == "rưỡi" {
                total += u / 2;
                j += 1;
                break;
            }
            if self.at(j).is_empty() {
                break;
            }
        }
        if j == k || self.at(j) == "mấy" {
            return None;
        }
        if self.at(j) != "phẩy" {
            return Some((Num::int(total), j));
        }
        // ba mươi tám phẩy năm: 38,5
        let mut point = String::new();
        j += 1;
        while point.len() < 3 {
            let Some(d) = digit_of(self.at(j)) else {
                break;
            };
            point.push_str(&d.to_string());
            j += 1;
        }
        if point.is_empty() || point.len() > 2 || digit_of(self.before(k)).is_some() {
            return None;
        }
        Some((Num::parse(&format!("{total}.{point}"))?, j))
    }

    fn below1000(&self, j: usize, after_scale: bool) -> Below {
        let a = match self.tok.get(j) {
            Some(t) if self.joined[j] || !after_scale => t.as_str(),
            _ => "",
        };
        if after_scale && matches!(a, "lẻ" | "linh") {
            return digit_of(self.at(j + 1)).map_or(Below::Unsure, |d| Below::Value(d, j + 2));
        }
        if let Some(d) = digit_of(a) {
            if self.at(j + 1) == "trăm" && !matches!(a, "mốt" | "lăm" | "nhăm" | "tư") {
                let v = d * 100;
                let e = j + 2;
                let b = self.at(e);
                if b == "rưỡi" {
                    return Below::Value(v + 50, e + 1);
                }
                if matches!(b, "lẻ" | "linh") {
                    return digit_of(self.at(e + 1))
                        .map_or(Below::Unsure, |x| Below::Value(v + x, e + 2));
                }
                return match self.below100(e, true) {
                    Some((x, next)) if x >= 10 => Below::Value(v + x, next),
                    // một trăm hai: 102 or 120 (một trăm năm: a hundred years)
                    Some(_) if b != "năm" => Below::Unsure,
                    _ => Below::Value(v, e),
                };
            }
        }
        self.below100(j, after_scale)
            .map_or(Below::None, |(v, e)| Below::Value(v, e))
    }

    fn below100(&self, j: usize, need_join: bool) -> Option<(i64, usize)> {
        let a = match self.tok.get(j) {
            Some(t) if self.joined[j] || !need_join => t.as_str(),
            _ => "",
        };
        let (b, c) = (self.at(j + 1), self.at(j + 2));
        if a == "mười" {
            // mười năm: ten years, fifteen is mười lăm
            return Some(
                match digit_of(b).filter(|_| !matches!(b, "năm" | "không" | "mốt" | "tư")) {
                    Some(x) => (10 + x, j + 2),
                    None => (10, j + 1),
                },
            );
        }
        let d = digit_of(a).filter(|_| !matches!(a, "mốt" | "lăm" | "nhăm"))?;
        if b == "mươi" && d >= 2 && a != "tư" {
            return Some(
                match digit_of(c).filter(|_| !matches!(c, "năm" | "không" | "một")) {
                    Some(x) => (d * 10 + x, j + 3),
                    None => (d * 10, j + 2),
                },
            );
        }
        Some((d, j + 1))
    }
}

/// A word that is a number or a part of one: bốn năm lần (four or five times), hai ngày ba lần.
fn counts(b: &str) -> bool {
    starts_with_digit(b)
        || digit_of(b).is_some()
        || T.scale.contains_key(b)
        || matches!(
            b,
            "mười" | "mươi" | "trăm" | "lẻ" | "linh" | "phẩy" | "rưỡi"
        )
}

/// Before anything else is read: tens as a speech model writes them, digits said one by one, and
/// the days of a timetable.
pub fn spelled_out(t: &str) -> String {
    every_other(&one_by_one(&birth_year(&heard_tens(t))))
}

/// A speech model writes hai mươi mốt as "hai mười một" and mười lăm as "mười năm" (ten years);
/// năm hai nghìn không trăm năm is the year 2005, not "the year 2000, a year" (magi.539, 543).
fn heard_tens(t: &str) -> String {
    let t = j::replace_java(&T.year_oh_five, t, "$1 lẻ năm", 0);
    let t = j::replace_java(&T.year_tens_five, &t, "$1 lăm", 0);
    let mut out = j::replace_all_with(&T.tens, &t, |c| {
        let ten = c.get(1).or(c.get(2)).map_or("", |m| m.as_str());
        format!("{ten} mươi")
    });
    out = j::replace(&T.tens_five, &out, "lăm", 0);
    if out != t {
        out = j::replace(&T.tens_one, &out, "mốt", 0);
    }
    j::replace(&T.five_or_ten, &out, "5-10", 0)
}

/// sinh năm một chín ba lăm -> sinh năm 1935: said without "hundred" the year came out as 1955.
/// Not in a telephone number, where năm is the digit five (magi.527).
fn birth_year(t: &str) -> String {
    let digit = |w: &str| T.digit.get(w.to_lowercase().as_str()).copied().unwrap_or(0);
    j::replace_all_with(&T.birth_year, t, |c| {
        let last = c.get(3).map(|m| digit(m.as_str()));
        let (from, to) = c.get(0).map_or((0, 0), |m| (m.start(), m.end()));
        let year = j::is_match(&T.surely_year, &t[..from])
            || !j::is_match(&T.five, &t[..from]) && !j::is_match(&T.more_digits, &t[to..]);
        if c.get(2).is_none() && last.is_none() || !year {
            return j::group(c, 0).to_string();
        }
        format!("19{}{}", digit(j::group(c, 1)), last.unwrap_or(0))
    })
}

pub fn normalize(text: &str) -> String {
    clock_digits(&readings(&Run::new(text).result()))
}

/// bảy giờ 15 phút -> 7 giờ 15 phút: was read as 15 o'clock.
fn clock_digits(t: &str) -> String {
    j::replace_all_with(&T.clock_word, t, |c| {
        let said = j::group(c, 1).to_lowercase();
        let value = |w: &str| T.digit.get(w).copied().unwrap_or(0);
        let hour = match said.split_once(' ') {
            Some((_, one)) => 10 + value(one),
            None if said == "mười" => 10,
            None => value(&said),
        };
        format!("{hour} giờ")
    })
}

/// thứ hai tư sáu, thứ 3-5-7: every other day of the week.
fn every_other(t: &str) -> String {
    j::replace_all_with(&T.every_other, t, |c| {
        let capital = j::group(c, 1).starts_with(char::is_uppercase);
        let days = if (2..=4).any(|g| c.get(g).is_some()) {
            "hứ hai, thứ tư, thứ sáu"
        } else {
            "hứ ba, thứ năm, thứ bảy"
        };
        format!("{}{days}", if capital { 'T' } else { 't' })
    })
}

/// gọi một một chín -> gọi 119, phòng hai không ba -> phòng 203: digits said one by one (119 was
/// read as a quarter past nine). phòng một hai ba: three rooms, or more.
fn one_by_one(t: &str) -> String {
    static NOT: LazyLock<Regex> = LazyLock::new(|| j::full(r"\s*(?:\?.*|$)"));
    let mut out = String::with_capacity(t.len());
    let mut from = 0;
    for m in T.one_by_one.find_iter(t).flatten() {
        let w: Vec<&str> = m.as_str().split(' ').collect();
        let low: Vec<String> = w.iter().map(|x| x.to_lowercase()).collect();
        let mut d = String::new();
        let mut i = w.len();
        while i > 1 {
            let Some(x) = digit_of(&low[i - 1]) else {
                break;
            };
            d.insert_str(0, &x.to_string());
            i -= 1;
        }
        let mut end = m.end();
        let last = w[w.len() - 1];
        if last == "không" && d != "110" && j::is_match(&NOT, &t[end..]) {
            d.pop(); // phòng hai một không?: a question
            end -= " không".len();
        }
        let emergency = is("EMERGENCY", &d);
        // ở phòng ba năm năm rồi: for five years
        if last == "năm"
            && w[w.len() - 2] != "không"
            && !emergency
            && !j::is_match(&T.going, &t[..m.start()])
        {
            continue;
        }
        let rising = d.as_bytes().windows(2).all(|p| p[1] == p[0] + 1);
        if d.len() < 3 || rising || (!d.contains('0') && !emergency && low[0] != "phòng") {
            continue;
        }
        out.push_str(&t[from..m.start()]);
        out.push_str(&format!("{} {d}", w[..i].join(" ")));
        from = end;
    }
    out.push_str(&t[from..]);
    out
}

/// Amounts told by the time of the day: Thuốc uống sáng 2, tối 1 was read as twice in the
/// morning -> sáng 2 viên, tối 1 viên. When only the last has its unit, the others get it.
fn amounts(t: &str) -> String {
    let t = j::replace_java(&T.not_at_night, t, "$1 uống ", 0);
    struct Amount {
        all: (usize, usize),
        number: (usize, usize),
        unit: Option<String>,
    }
    let found: Vec<Amount> = T
        .by_time
        .captures_iter(&t)
        .flatten()
        .filter_map(|c| {
            let (m, n) = (c.get(0)?, c.get(1)?);
            Some(Amount {
                all: (m.start(), m.end()),
                number: (n.start(), n.end()),
                unit: c.get(2).map(|u| u.as_str().to_string()),
            })
        })
        .collect();
    let mut out = String::with_capacity(t.len() + 16);
    let (mut from, mut i) = (0, 0);
    while i < found.len() {
        let start = i;
        i += 1;
        while i < found.len() && j::is_match(&T.and, &t[found[i - 1].all.1..found[i].all.0]) {
            i += 1;
        }
        let run = &found[start..i];
        let last = &run[run.len() - 1];
        let few = run.iter().all(|a| {
            a.unit.is_none()
                && matches!(
                    t[a.number.0..a.number.1].to_lowercase().as_str(),
                    "1" | "2" | "3" | "4" | "một" | "hai" | "ba" | "bốn"
                )
        });
        let skip = match &last.unit {
            None => !(few && j::is_match(&T.medicine, &t) && !j::is_match(&T.drink, &t)),
            // Sáng 12, chiều 3 giờ tiêm 10 đơn vị: is the twelve an hour?
            Some(u) => j::is_match(&T.clock, u) && j::is_match(&T.dose_unit, &t[last.all.1..]),
        };
        if run.len() < 2 || skip {
            continue;
        }
        for a in run {
            let n = &t[a.number.0..a.number.1];
            let low = n.to_lowercase();
            let d = match digit_of(&low) {
                Some(d) => d.to_string(),
                None if low == "mười" => "10".to_string(),
                None => n.to_string(),
            };
            out.push_str(&t[from..a.number.0]);
            // tám đơn vị was read as 88 units a day
            out.push_str(if d.as_str() > "4" || d.chars().count() > 1 {
                &d
            } else {
                n
            });
            if a.unit.is_none() {
                out.push(' ');
                out.push_str(last.unit.as_deref().unwrap_or("viên"));
            }
            from = a.number.1;
        }
    }
    let verb = if j::is_match(&T.insulin, &t) && !j::is_match(&T.inject, &t) {
        " tiêm"
    } else {
        ""
    };
    out.push_str(&t[from..]);
    // Sáng 12 đơn vị, tối 10 đơn vị insulin was read as the morning of the 12th
    j::replace_all_with(&T.units_at, &out, |c| {
        let capital = j::group(c, 0).starts_with(char::is_uppercase);
        format!(
            "{} {}{verb}",
            if capital { "Buổi" } else { "buổi" },
            j::group(c, 1).to_lowercase()
        )
    })
}

/// Measured values: Sáng 130/80 was read as a date, 36,4 as 36:45, Dưới 90 thì as "under ninety
/// years old".
fn readings(t: &str) -> String {
    let mut t = amounts(t);
    if !j::is_match(&T.no_body, &t) && !j::is_match(&T.no_fever, &t) {
        t = j::replace_java(&T.body_half, &t, "$1,5 độ", 0);
        t = j::replace_java(&T.body, &t, "$1 độ", 0);
    }
    let limit = j::captures(&T.limit, &t).and_then(|c| Some((c.get(1)?.end(), c.get(2)?.end())));
    if let Some((a, b)) = limit {
        let word = &t[a..b];
        let when = if word.starts_with(char::is_uppercase) {
            "Nếu"
        } else {
            "nếu"
        };
        t = format!("{}{when} {}{}", &t[..a], word.to_lowercase(), &t[b..]);
    }
    let mut found = T.reading.find_iter(&t).flatten();
    let Some(first) = found.next().filter(|_| !j::is_match(&T.other_unit, &t)) else {
        return t;
    };
    let named = j::is_match(&T.read_thing, &t[..first.start()]);
    let now = j::is_match(&T.reading_now, &t);
    if named && !now && found.next().is_none() {
        return t;
    }
    let out = j::replace_java(&T.reading, &t, "$1 đo được ", 0);
    if now {
        j::replace_java(&T.reading_now, &out, "$1 đo được ", 0)
    } else {
        out
    }
}

fn in_hospital(a: &str, b: &str) -> bool {
    (a == "ở" && matches!(b, "viện" | "bệnh"))
        || (matches!(a, "nằm" | "nhập") && b == "viện")
        || (a == "sau" && matches!(b, "mổ" | "khi" | "phẫu" | "sinh"))
        || (a == "kể" && b == "từ")
}
