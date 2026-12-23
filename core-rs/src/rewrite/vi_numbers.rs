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
];

static T: LazyLock<Tables> = LazyLock::new(|| Tables {
    digit: tables::numbers("ViNormalizer.DIGIT"),
    scale: tables::numbers("ViNormalizer.SCALE"),
    weekday: tables::map("ViNormalizer.WEEKDAY"),
    sets: SETS
        .iter()
        .map(|n| (*n, tables::words(&format!("ViNormalizer.{n}"))))
        .collect(),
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

/// Character.isLetterOrDigit
fn letter_or_digit(c: char) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| j::p(r"[\p{L}\p{Nd}]"));
    if c.is_ascii() {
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
        }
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
            .or_else(|| self.tablets(k, v, e))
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
        let (mut before, after) = (self.before(k), self.at(k + 2));
        // the first word of a sentence, or after a comma
        let listed = before.is_empty();
        if listed && (self.text.contains("thứ nhất") || self.text.contains("Thứ nhất")) {
            return None;
        }
        // "Thứ ba, ..." goes through a list (third); after another weekday "và thứ tư," is
        // Wednesday
        let comma = matches!(self.s.get(self.spans[k + 1].1), Some(',' | ':'));
        let paired =
            before == "và" && k >= 3 && self.repl[k - 3].as_ref().is_some_and(|r| r.1 == k - 2);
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
        if before == "ngày" && self.before(k - 1) == "vào" && after != "sau" {
            before = "vào"; // vào ngày thứ ba
        }
        if is("COUNTED", before) {
            return None;
        }
        // after another word only with "of the week": lần nỗ lực thứ ba này is the third
        if !listed && !is("BEFORE_WEEKDAY", before) && !is("AFTER_WEEKDAY", after) {
            return None;
        }
        Some(self.put(k, k + 1, &format!("thứ {day}")))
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
            let t = format!("ngày {d}");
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
        if (!nay && self.tok[k] != "mốt") || !self.before(k).is_empty() {
            return None;
        }
        let (a, c) = (self.at(k + 1), self.at(k + 2));
        let after = if nay {
            is("AFTER_TOMORROW", a)
        } else {
            a == "mới" && is("AFTER_TOMORROW", c)
        };
        if !(is("PERSON", a) || matches!(a, "ai" | "cụ") || after) {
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

pub fn normalize(text: &str) -> String {
    Run::new(text).result()
}
