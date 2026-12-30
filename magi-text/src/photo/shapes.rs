//! Readings whose shape gives them away, from the text alone (PhotoShapes.java): times without their colon, measurements
//! no body has, units, half-width katakana, a "ない" that lost a letter. Each is offered, never changed without a tap.
use super::fix::{units, Candidate};
use super::utf16;
use crate::check::jregex as j;
use crate::retry::java_is_whitespace;
use fancy_regex::{Captures, Regex};
use std::collections::HashSet;
use std::sync::LazyLock;

/// At most this many places, not to bury the offers of the sentence.
const MAX: usize = 6;

macro_rules! patterns {
    ($($(#[$doc:meta])* $name:ident = $how:path, $java:expr;)*) => {
        $($(#[$doc])* static $name: LazyLock<Regex> = LazyLock::new(|| $how($java));)*
    };
}

patterns! {
    /// two digits, a mark that stood for the colon or the rule between two boxes, two digits; each the whole cell
    TIME_MARK = j::p, "([0-2]?[0-9])[ 　]*[|｜lI!.．・,、;；][ 　]*([0-5][0-9])";
    TIME_SPACE = j::full, "([0-2][0-9])[ 　]+([0-5][0-9])";
    TIME_FOUR = j::full, "([0-2][0-9])([0-5][0-9])";
    /// the colon read as a letter in a photo of a screen ("16F00"), with the clock icon before it read as a figure
    TIME_LETTER = j::full, "[0-9]?([0-2][0-9])[ 　]*[FfＦｆ][ 　]*([0-9]{2})";
    /// a page of rooms: "12F10" on it is the tenth room of the twelfth floor
    ROOMS = j::p, "部屋|居室|病室|号室|[0-9０-９]階|(?<![0-9A-Za-z])[1-9][FfＦｆ][0-9]{2}(?![0-9])";
    /// 164.836円: the comma of thousands read as a point; yen have no thousandths
    YEN = j::p, "(?<![0-9.,])[1-9][0-9]{0,2}(?:[.,][0-9]{3})+(?=[ 　]*円)";
    TIME = j::p, "(?<![0-9])[0-2]?[0-9][:：][0-5][0-9](?![0-9])";
    TEMPERATURE = j::p, r"(体温|KT|BT)[^0-9A-Za-z\n]{0,6}([0-9A-Za-z][0-9A-Za-z.．]{0,5})";
    PRESSURE = j::p, r"(血圧)[^0-9\n]{0,10}([0-9]{2,7}(?:[ 　]*[/／][ 　]*[0-9]{1,3})?)|([0-9]{2,7}(?:[ 　]*[/／][ 　]*[0-9]{1,3})?)[ 　]*mmHg";
    OXYGEN = j::p, r"(?i)(sp[o0]2|ｓｐｏ２|SPO２)[^0-9\n]{0,6}([0-9]{1,5})";
    PULSE = j::p, r"(脈拍|脈|P)[^0-9A-Za-z\n]{0,6}([0-9]{1,4})(?=[ 　]*(?:回|bpm|/分|\n|$))";
    HALF_KANA = j::p, "[ｦ-ﾟ]+";
    /// the S of SpO2 read as another character
    SPO2 = j::p, r"(?<![A-Za-zＡ-Ｚａ-ｚ])[^ 　\tA-Za-zＡ-Ｚａ-ｚ、。,.:：()（）](?=[PpＰｐ][OoＯｏ0][2２])";
    /// the / of 回/分 as a figure
    PER_MINUTE = j::p, r"(?:脈拍?|呼吸数?)[^0-9\n]{0,4}[0-9]{1,3}回([71lI|])分";
    /// the rule beside a time as a bar
    BAR_TIME = j::p, r"(?:^|\t)[ 　]*([|｜])[ 　]*(?=[0-9][:：][0-5][0-9])";
    /// ml with its l read as a figure or a mark
    ML = j::p, "[0-9][ 　]*([mｍ][1I!]|rn[l1I])(?![0-9A-Za-z])";
    /// an amount that is drunk: "138し飲", "138m [飲"; metres are not drunk
    DRUNK = j::p, r"[0-9][ 　]*(し|レ|[mｍ][ 　]*[\[\]［］|｜]|[mｍ]|mi|nl)(?=[ 　]*(?:飲[みむまんめも]|摂取|注入|排尿))";
    MG = j::p, "[0-9][ 　]*(mq|m9|rng|rnq)(?![0-9A-Za-z])";
    /// 05mg: its point is gone, ten times too much
    NO_POINT = j::p, r"(?<![0-9.,:：/／\-])(0[1-9][0-9]?)(?=[ 　]*(?:mg|㎎|g|ml|mL|㎖|L|錠|単位)(?![A-Za-z]))";
    FOUR = j::full, "[0-9]{4}";
    WRITTEN_TIME = j::full, "(?:|.*[^0-9])[0-2]?[0-9][:：][0-5][0-9](?:[^0-9].*|)";
    /// the name of a column of numbers that are no times: 部屋, 居室番号, 内線, ID, No.
    NUMBER_COLUMN = j::full, "(?i)(?:部屋|居室|病室|号室|室|内線|コード|ID|N[oO][.．]?|№)|.{0,8}番号|.{0,8}(?:部屋|居室|病室)(?:No[.．]?|名)?";
    /// a time or a range of two at the start of a line, with words after it
    LEADING_TIME = j::p, r"^([^ 　\t]+(?:[ 　]*[~〜～\-－][ 　]*[^ 　\t]+)?)[ 　\t]+[^ 　\t]";
    LEADING_WORD = j::p, r"^([^ 　\t]+)[ 　\t]+[^ 　\t]";
    AFTER_DATE = j::ahead, r"[ 　\t]+([0-9]{2,3}[ 　]*[/／][ 　]*[0-9]{1,3})(?![0-9])";
    DATE = j::full, "([0-9]{1,2})[/／]([0-9]{1,2})";
    HIRAGANA_FIRST = j::p, "^[ぁ-ん]";
    /// words that only look so: 平らなこと, 新たなこと, さかなでください, ひらがなでください
    NOT_LOST = j::p, "(?:平ら|新た|柔ら|さか|らが|りが|みが|平が|振が|仮名が)な$";
    /// the word the letter is missing from, from its kanji on
    WORD_END = j::p, "(?:[一-龥々]{1,3}[ぁ-ん]{0,3}|[ぁ-ん]{1,2})$";
    /// 08:圓 is 08:00 and nothing else; not where a word follows (10:圓形)
    SURE_TIME = j::p, r"(?<![0-9])([01]?[0-9]|2[0-4])([:：])[圓園囗](?![\p{L}\p{N}])";
}

/// A ない, ません or ずに that lost a letter ("置かなでください", "予約がなとできません"): translated as read, the sentence can
/// turn into its opposite. {K}: a kanji, {E}: the end of a line or of its sentence.
const LOST_NOT: [(&str, &str); 13] = [
    ("(?:(?<=[かがさただばまらわしせてけげべめれえじね])|(?<={K}))な(?=で(?:くだ|くた|下さ))", "ない"),
    ("(?:(?<={K}[がたばまらわれ])|(?<=[てで]い)|(?<=[なか]ら)|(?<=[見出着寝来]))な(?=こと|よう[に注気お])", "ない"),
    ("(?:(?<={K}[がばまらわ])|(?<=[ばは]なら)|(?<=[てで]い)|(?<=分から))な{E}", "ない"),
    ("(?:(?<=[見出着寝来])|(?<=すぎ)|(?<={K}[たべけせてめれえげ]))な{E}", "ない"),
    ("(?:(?<={K}が)|(?<=痛みが))なと(?=[きこす、で])", "ないと"),
    ("(?:(?<={K}[かがたばまらわ])|(?<=[てで]い))なし、(?=。?$|こと|で|よう)", "ない"),
    ("(?:(?<={K}わ)|(?<=つかまら))(?<![合交]わ)すに(?![はも])", "ずに"),
    ("(?<=[てで]い)な(?={K})", "ない"),
    ("(?<=ませ)(?:ho|h|N|n)(?![A-Za-z])", "ん"),
    ("(?<=でき|いけ|あり|なり|要り|開き)ませ{E}", "ません"),
    ("(?<={K}が)なば", "なければ"),
    ("(?<=異常が|用が|必要が|問題が|痛みが|熱が|変化が|指示が|許可が)なれば", "なければ"),
    ("(?<={K}[かがさたばまらわ])い(?=で(?:くだ|くた|下さ))", "ない"),
];
static LOST_NOT_READ: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let read = |p: &str| p.replace("{K}", "[一-龥々]").replace("{E}", "(?=[。.]?$)");
    LOST_NOT.iter().map(|(p, _)| j::p(&read(p))).collect()
});

/// One line of the text, and what is found in it.
struct Line<'a> {
    text: &'a str,
    /// where it begins in the whole text, in UTF-16 units
    at: usize,
    out: &'a mut Vec<Candidate>,
}

impl Line<'_> {
    /// `before` at byte `from` of the line becomes `after`.
    fn change(&mut self, from: usize, before: &str, after: &str, number: bool) {
        let to = from + before.len();
        let left: Vec<char> = self.text[..from].chars().rev().take(3).collect();
        let head: String = left.into_iter().rev().collect();
        let tail: String = self.text[to..].chars().take(3).collect();
        self.out.push(Candidate {
            start: self.at + utf16(&self.text[..from]),
            before: before.to_string(),
            after: after.to_string(),
            shown_before: format!("{head}{before}{tail}"),
            shown_after: format!("{head}{after}{tail}"),
            number,
            head: utf16(&head),
        });
    }

    /// Only to be looked at.
    fn look(&mut self, from: usize, word: &str) {
        self.change(from, word, word, true);
    }

    /// Group `g` of each match becomes `after`.
    fn each(&mut self, r: &Regex, g: usize, number: bool, after: impl Fn(&str) -> String) {
        for m in r.captures_iter(self.text).flatten() {
            if let Some(m) = m.get(g) {
                self.change(m.start(), m.as_str(), &after(m.as_str()), number);
            }
        }
    }
}

/// `cells`: the rows of the table the text was read from (`order::cells`).
pub fn find(text: &str, offered: &[Candidate], cells: Option<&[Vec<String>]>) -> Vec<Candidate> {
    let numbers = cells.map(numbers).unwrap_or_default();
    // a page of times: one written right, or several cells of four digits that could each be one
    let four = text.split(['\t', '\n']).map(j::trim);
    let four = four
        .filter(|c| four_time(c) && !numbers.contains(*c))
        .count();
    let page = Page {
        has_time: four >= 3 || j::is_match(&TIME, text),
        rooms: j::is_match(&ROOMS, text),
        numbers,
    };
    let mut found = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut each = |f: &mut dyn FnMut(usize, &mut Line)| {
        let mut at = 0;
        for (i, text) in lines.iter().enumerate() {
            f(
                i,
                &mut Line {
                    text,
                    at,
                    out: &mut found,
                },
            );
            at += units(text).len() + 1;
        }
    };
    each(&mut |_, line| {
        page.times(line);
        measures(line);
        line.each(&SPO2, 0, false, |_| "S".to_string());
        line.each(&PER_MINUTE, 1, true, |_| "/".to_string());
        line.each(&BAR_TIME, 1, true, |_| String::new());
        line.each(&ML, 1, true, |_| "ml".to_string());
        line.each(&DRUNK, 1, true, |_| "ml".to_string());
        line.each(&MG, 1, true, |_| "mg".to_string());
        line.each(&NO_POINT, 1, true, |v| format!("0.{}", &v[1..]));
        for m in YEN.find_iter(line.text).flatten() {
            if m.as_str().contains('.') {
                line.change(m.start(), m.as_str(), &m.as_str().replace('.', ","), true);
            }
        }
    });
    each(&mut |i, line| {
        // the next line may be the rest of the sentence, so the end of this one proves nothing
        let next = lines.get(i + 1);
        lost_not(line, next.is_some_and(|l| j::is_match(&HIRAGANA_FIRST, l)));
    });
    // last: a column of names in half-width kana would leave no place for a wrong time or value
    each(&mut |_, line| {
        for m in HALF_KANA.find_iter(line.text).flatten() {
            let whole = j::nfkc(m.as_str());
            if whole != m.as_str() {
                line.change(m.start(), m.as_str(), &whole, false);
            }
        }
    });
    let mut kept: Vec<Candidate> = Vec::new();
    for c in found {
        if kept.len() < MAX && !offered.iter().chain(&kept).any(|o| c.meets(o)) {
            kept.push(c);
        }
    }
    kept
}

/// Four digits of a table that are a room or another number, not a time without its colon: their column has the name of
/// such numbers, holds four digits that are no time (1265, 3001), or never has a colon where the times of another column
/// have theirs. Digits that also stand in another kind of column are left out.
fn numbers(cells: &[Vec<String>]) -> HashSet<String> {
    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
    let of = |c: usize| cells.iter().filter_map(move |r| Some(j::trim(r.get(c)?)));
    // times with their colon
    let written = |c: usize| of(c).filter(|t| j::is_match(&WRITTEN_TIME, t)).count();
    let written: Vec<usize> = (0..columns).map(written).collect();
    let (mut numbers, mut others) = (HashSet::new(), HashSet::new());
    for c in 0..columns {
        let digits: Vec<&str> = of(c).filter(|t| j::is_match(&FOUR, t)).collect();
        let named = of(c).any(|t| j::is_match(&NUMBER_COLUMN, t));
        let no_time = digits.iter().any(|t| !four_time(t));
        let beside = (0..columns).filter(|o| *o != c).map(|o| written[o]).max();
        let never = digits.len() >= 3 && beside.unwrap_or(0) >= 3;
        let number = written[c] == 0 && (named || no_time || never);
        let set = if number { &mut numbers } else { &mut others };
        set.extend(digits.into_iter().map(str::to_string));
    }
    &numbers - &others
}

/// 0645
fn four_time(cell: &str) -> bool {
    j::captures(&TIME_FOUR, cell).is_some_and(|m| hour(j::group(&m, 1)))
}

fn hour(h: &str) -> bool {
    h.parse::<u32>().is_ok_and(|h| h <= 23)
}

/// What is known of the whole page.
struct Page {
    has_time: bool,
    rooms: bool,
    numbers: HashSet<String>,
}

impl Page {
    /// Cells of a time read without its colon: "13|15" and "13 15" become "13:15", also beside an icon read as one
    /// character; "0645" alone is only to be looked at, when the page has other times.
    fn times(&self, line: &mut Line) {
        let mut from = 0;
        for cell in line.text.split('\t') {
            let bare = j::trim(cell);
            let place = from + cell.find(bare).unwrap_or(0);
            from += cell.len() + 1;
            if !bare.is_empty() {
                self.time(line, bare, place);
            }
        }
    }

    fn time(&self, line: &mut Line, bare: &str, place: usize) {
        let misread = misread_time_end(bare);
        if misread > 0 {
            let time = &bare[..misread];
            let sure = j::replace_all_with(&SURE_TIME, time, |m| {
                format!("{}{}00", j::group(m, 1), j::group(m, 2))
            });
            if misread_time(&sure) || sure == time {
                line.look(place, time);
            } else {
                line.change(place, time, &sure, true);
            }
            return;
        }
        let written = |m: &Captures<str>| format!("{}:{}", j::group(m, 1), j::group(m, 2));
        let of = |r: &Regex| j::captures(r, bare).filter(|m| hour(j::group(m, 1)));
        if let Some(m) = of(&TIME_LETTER) {
            if self.rooms {
                // a room more likely than a time: at most to be looked at
                if self.has_time {
                    line.look(place, bare);
                }
            } else if j::group(&m, 2) <= "59" {
                line.change(place, bare, &written(&m), true);
            } else {
                line.look(place, bare); // 14F90: the minutes are misread too
            }
            return;
        }
        if let Some(m) = of(&TIME_SPACE) {
            line.change(place, bare, &written(&m), true);
            return;
        }
        let mut marked = false;
        for m in TIME_MARK.captures_iter(bare).flatten() {
            let whole = m.get(0).expect("the match");
            let h = j::group(&m, 1);
            let icons = only_icons(&bare[..whole.start()], &bare[whole.end()..]);
            if hour(h) && icons && !amount(bare, &m) {
                let time = format!("{h:0>2}:{}", j::group(&m, 2));
                line.change(place + whole.start(), whole.as_str(), &time, true);
                marked = true;
            }
        }
        if !marked && self.has_time && four_time(bare) && !self.numbers.contains(bare) {
            line.look(place, bare);
        }
    }
}

/// What a zero can be read as in a time of an old program's box: 10:圓, 17:0口
const ZERO_SHAPES: &str = "圓園円囗口ロ回〇○◯OoQDΟ";

/// A cell that is a time with a zero misread as a character of its shape: only to be looked at.
pub fn misread_time(t: &str) -> bool {
    let (mut digits, mut odd, mut colon) = (0, 0, false);
    for c in j::trim(t).chars() {
        match c {
            _ if super::digit(c) => digits += 1,
            _ if ZERO_SHAPES.contains(c) => odd += 1,
            ':' | '：' => colon = true,
            _ if " ~〜～-－".contains(c) => {}
            _ => return false,
        }
    }
    digits > 0 && (1..=2).contains(&odd) && colon
}

/// Where (in bytes) the misread time that `t` is or starts with ("10:圓 入浴") ends; 0 without one.
pub fn misread_time_end(t: &str) -> usize {
    if misread_time(t) {
        return t.len();
    }
    let first = |r: &Regex| {
        let end = j::captures(r, t)?.get(1)?.end();
        misread_time(&t[..end]).then_some(end)
    };
    first(&LEADING_TIME)
        .or_else(|| first(&LEADING_WORD))
        .unwrap_or(0)
}

/// 0.25 mg, 0.50, 12.50 円: a point or comma right between figures is a decimal, unless the cell is 9.30 or 13.15 alone
fn amount(cell: &str, m: &Captures<str>) -> bool {
    let (Some(whole), Some(h), Some(min)) = (m.get(0), m.get(1), m.get(2)) else {
        return false;
    };
    let mark = &cell[h.end()..min.start()];
    if ![".", "．", "・", ",", "、"].contains(&mark) {
        return false;
    }
    whole.as_str().len() < cell.len() || h.as_str().len() == 1 && h.as_str() < "6"
}

/// The rest of the cell is nothing or characters standing alone (a clock or a box read as "0", "ロ", "C)").
fn only_icons(before: &str, after: &str) -> bool {
    let apart = |c: Option<char>| c.is_none_or(java_is_whitespace);
    apart(before.chars().last())
        && apart(after.chars().next())
        && [before, after].iter().all(|s| {
            let mut words = j::trim(s).split([' ', '　']);
            words.all(|w| utf16(w) <= 2)
        })
}

/// Values beside a label that no body has: only to be looked at, the paper tells which is right.
fn measures(line: &mut Line) {
    let text = line.text;
    for m in TEMPERATURE.captures_iter(text).flatten() {
        let Some(value) = m.get(2) else { continue };
        let mut v = value.as_str();
        // ℃ read as C
        if let Some(n) = v.strip_suffix(['C', 'c']) {
            if n.ends_with(|c: char| c.is_ascii_digit()) {
                v = n;
            }
        }
        if !in_range(v, 34.0, 42.5, true) && !other(&text[value.start() + v.len()..], v) {
            line.look(value.start(), v);
        }
    }
    for m in PRESSURE.captures_iter(text).flatten() {
        let Some(value) = m.get(2).or(m.get(3)) else {
            continue;
        };
        let v = j::trim(value.as_str());
        if m.get(2).is_some() && date(v) {
            // 血圧 12/3 128/76: the day it was taken, then the value
            let next = j::captures(&AFTER_DATE, &text[value.end()..]).and_then(|m| m.get(1));
            if let Some(next) = next {
                if !pressure(next.as_str()) {
                    line.look(value.end() + next.start(), next.as_str());
                }
                continue;
            }
        }
        let short = v.len() < 4 && v.bytes().all(|b| b.is_ascii_digit());
        if !pressure(v) && !short {
            line.look(value.start(), v);
        }
    }
    for m in OXYGEN.captures_iter(text).flatten() {
        let Some(v) = m.get(2) else { continue };
        if !in_range(v.as_str(), 50.0, 100.0, false) && !other(&text[v.end()..], v.as_str()) {
            line.look(v.start(), v.as_str());
        }
    }
    for m in PULSE.captures_iter(text).flatten() {
        let Some(v) = m.get(2) else { continue };
        if j::group(&m, 1) != "P" && !in_range(v.as_str(), 25.0, 220.0, false) {
            line.look(v.start(), v.as_str());
        }
    }
}

/// Not the value of the label: 1日3回, 9:00, 2L
fn other(after: &str, v: &str) -> bool {
    (1..=2).contains(&v.len())
        && v.bytes().all(|b| b.is_ascii_digit())
        && after.starts_with(|c| "日回時月分:：/LlＬ".contains(c))
}

fn in_range(v: &str, low: f64, high: f64, point: bool) -> bool {
    let n = j::nfkc(v);
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let read = match (point, n.split_once('.')) {
        (true, Some((a, b))) => a.len() == 2 && b.len() == 1 && digits(a) && digits(b),
        (true, None) => n.len() == 2 && digits(&n),
        (false, _) => (1..=3).contains(&n.len()) && digits(&n),
    };
    read && n.parse::<f64>().is_ok_and(|d| (low..=high).contains(&d))
}

/// A month and a day.
fn date(v: &str) -> bool {
    let Some(m) = j::captures(&DATE, v) else {
        return false;
    };
    let n = |g: usize| j::group(&m, g).parse::<u32>().unwrap_or(0);
    (1..=12).contains(&n(1)) && (1..=31).contains(&n(2))
}

/// Upper over lower, both in what a body has.
fn pressure(v: &str) -> bool {
    let v = j::nfkc(v).replace(' ', "");
    let Some((high, low)) = v.split_once('/') else {
        return false;
    };
    let read = |s: &str| s.parse::<u32>().ok();
    let (Some(h), Some(l)) = (read(high), read(low)) else {
        return false;
    };
    high.len() <= 3 && (50..=260).contains(&h) && (25..=160).contains(&l) && h > l
}

fn lost_not(line: &mut Line, goes_on: bool) {
    let text = line.text;
    for (r, (_, whole)) in LOST_NOT_READ.iter().zip(LOST_NOT) {
        for m in r.find_iter(text).flatten() {
            let first = m.as_str().chars().next().map_or(0, char::len_utf8);
            if goes_on && m.end() == text.len()
                || j::is_match(&NOT_LOST, &text[..m.start() + first])
            {
                continue;
            }
            let before = &text[..m.start()];
            let word = WORD_END.find(before).ok().flatten();
            let from = word.map_or(m.start(), |w| w.start());
            let head = &before[from..];
            line.change(from, &text[from..m.end()], &format!("{head}{whole}"), false);
        }
    }
}
