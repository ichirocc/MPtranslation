//! Where a second reading of a photo's lines differs in a number, its unit or a negation (PhotoSecond.java): offered,
//! never changed without a tap.
use super::fix::{common, differences, halves, places, shown, string, unit, units, Candidate};
use super::{digit, Char};
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

const MAX: usize = 6;
/// A line the two read less alike than this is another line, a drawing or a stamp: not compared.
const SAME_LINE: f64 = 0.6;
const MAX_CHANGE: usize = 6;
const AROUND: usize = 8;
const KANJI_NUMBERS: &str = "〇一二三四五六七八九十百千半";
/// Differ in shape only; read either way the reader sees the same thing.
const TWINS: [&str; 10] = [
    "一ー", "二ニ", "三ミ", "八ハ", "千チ", "〇○", "〇O", "一-", "一—", "十+",
];

/// How alike two readings of a line are (0 to 1), whatever the width of the characters and the spaces.
pub fn alike(a: &str, b: &str) -> f64 {
    let plain = |s: &str| units(&j::nfkc(s).replace(j::space, ""));
    let (x, y) = (plain(a), plain(b));
    let both = x.len() + y.len();
    if both == 0 {
        return 1.0;
    }
    2.0 * common(&x, &y) as f64 / both as f64
}

/// `chars`: the characters of the text, each with its row, counted from 1; `reads`: the second reading of each row.
pub fn find(
    text: &str,
    chars: &[(usize, Char)],
    reads: &[Option<&str>],
    offered: &[Candidate],
) -> Vec<Candidate> {
    let text = units(text);
    let only: Vec<Char> = chars.iter().map(|c| c.1.clone()).collect();
    // the place of each character in the text
    let mut at = vec![None; chars.len()];
    for (i, k) in places(&text, &only).iter().enumerate().rev() {
        if let Some(k) = k {
            at[*k] = Some(i);
        }
    }
    let mut found: Vec<Candidate> = Vec::new();
    let mut from = 0;
    for row in chars.chunk_by(|a, b| a.0 == b.0) {
        let own = &at[from..from + row.len()];
        from += row.len();
        let read = row[0].0.checked_sub(1).and_then(|n| reads.get(n));
        let Some(Some(read)) = read else { continue };
        // the line, and of each letter its place in the text
        let mut line = Vec::new();
        let mut of = Vec::new();
        let mut known = true;
        for ((_, c), at) in row.iter().zip(own) {
            if j::blank(&c.text) {
                continue;
            }
            let u = units(&c.text);
            known &= at.is_some();
            of.extend((0..u.len()).map(|n| at.unwrap_or(0) + n));
            line.extend(u);
        }
        let read = read.replace(j::space, "");
        if !known || line.is_empty() || alike(&string(&line), &read) < SAME_LINE {
            continue;
        }
        for c in of_line(&text, &line, &of, &units(&read)) {
            if !offered.iter().chain(&found).any(|o| c.meets(o)) {
                found.push(c);
            }
        }
    }
    while found.len() > MAX {
        // numbers stay
        let last = found.iter().rposition(|c| !c.number);
        found.remove(last.unwrap_or(found.len() - 1));
    }
    found
}

fn of_line(text: &[u16], line: &[u16], of: &[usize], read: &[u16]) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (a, b) in differences(line, read) {
        if a.len() > MAX_CHANGE || b.len() > MAX_CHANGE || halves(line, &a) || halves(read, &b) {
            continue;
        }
        let (before, after) = (string(&line[a.clone()]), string(&read[b]));
        let number = number(line, &a, &before, &after);
        if !number && !negation(line, &a, &before, &after) {
            continue;
        }
        // an addition goes behind the letter before it, or before the first
        let mut start = match (a.is_empty(), a.start) {
            (false, i) => of[i],
            (true, 0) => of[0],
            (true, i) => of[i - 1] + 1,
        };
        let end = if a.is_empty() {
            start
        } else {
            of[a.end - 1] + 1
        };
        if end < start {
            continue;
        }
        if !before.is_empty() && after.chars().next().is_some_and(latin) {
            // 138m [ -> 138ml: a space inside a number or its unit goes as well
            let spaces = |u: &&u16| matches!(unit(**u), ' ' | '　');
            let k = start - text[..start].iter().rev().take_while(spaces).count();
            if k > 0 && latin(unit(text[k - 1])) {
                start = k;
            }
        }
        let breaks = |u: &u16| matches!(unit(*u), '\n' | '\t');
        if text[start..end].iter().any(breaks) {
            continue;
        }
        let near = |u: &&u16| !breaks(u);
        let left = text[..start]
            .iter()
            .rev()
            .take(AROUND)
            .take_while(near)
            .count();
        let right = text[end..].iter().take(AROUND).take_while(near).count();
        out.push(shown(
            text,
            start - left,
            start..end,
            end + right,
            &after,
            number,
            0,
        ));
    }
    out
}

/// A figure, a mark between two figures, or the unit behind one.
fn number(line: &[u16], of: &std::ops::Range<usize>, before: &str, after: &str) -> bool {
    static UNIT_END: LazyLock<Regex> =
        LazyLock::new(|| j::full(r".*[0-9][ 　]*[A-Za-z%℃㎎㎖㏄°]{0,3}$"));
    let (b, f) = (j::nfkc(before), j::nfkc(after));
    let one = |s: &str| super::utf16(s) == 1;
    let twins = |t: &&str| t.contains(before) && t.contains(after);
    if b == f || one(before) && one(after) && TWINS.iter().any(twins) {
        return false;
    }
    if figure(&b) || figure(&f) {
        return true;
    }
    let head = j::nfkc(&string(&line[..of.start]));
    if head.is_empty() || !j::is_match(&UNIT_END, &head) {
        return false;
    }
    let figure = |i: usize| line.get(i).is_some_and(|u| digit(unit(*u)));
    if figure(of.end) && figure(of.start - 1) {
        return !(b + &f).replace(',', "").is_empty(); // 1000 and 1,000 are the same
    }
    // a unit has letters of its own: 12個 and 12箇 count, a comma behind a number does not
    static LETTER: LazyLock<Regex> = LazyLock::new(|| j::p(r"[\p{L}%°]"));
    j::is_match(&LETTER, &(b + &f))
}

fn latin(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn figure(s: &str) -> bool {
    s.contains(|c| digit(c) || KANJI_NUMBERS.contains(c))
}

/// The change makes or takes away a negation.
fn negation(line: &[u16], of: &std::ops::Range<usize>, before: &str, after: &str) -> bool {
    static NEGATION: LazyLock<Regex> =
        LazyLock::new(|| j::p("な[いしくかけ]|せん|ず|ぬ|未|不|無|非|禁|否|中止|止め"));
    let head = string(&line[of.start.saturating_sub(3)..of.start]);
    let tail = string(&line[of.end..(of.end + 3).min(line.len())]);
    let count = |s: &str| {
        NEGATION
            .find_iter(&format!("{head}{s}{tail}"))
            .flatten()
            .count()
    };
    count(before) != count(after)
}
