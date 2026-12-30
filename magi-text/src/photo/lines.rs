//! The text of a photo as lines to translate one by one: a sentence wrapped over several printed lines whole, the items
//! of a list, a sign or a form apart (PhotoLines.java).
use super::{digit, han, hiragana, katakana, letter_or_digit, utf16, Line, Row};
use std::rc::Rc;

/// A shorter line is taken as wrapped only after a particle.
pub const MIN_WRAPPED_CHARS: usize = 8;
/// A full line this long is running text, whatever it ends with.
const RUNNING_TEXT_CHARS: usize = 16;
const PARTICLES: &str = "をはがにでてのと、";
/// Endings after which a new line is a new item, although nothing marks the end.
const FINISHED: [&str; 10] = [
    "です",
    "ます",
    "ました",
    "ません",
    "ください",
    "下さい",
    "お知らせ",
    "お願い",
    "ご案内",
    "円",
];
const SENTENCE_END: &str = "。．！？!?";
const BULLETS: &str = "・●○◎■□◆◇▶►※★☆•‣→⇒➡⇔∴∵✓✔☑-－*＊①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳";

type Lines = Vec<Rc<Line>>;

/// The rows as blocks of lines.
pub fn blocks(rows: &[Row]) -> Vec<Lines> {
    let same = |a: &Row, b: &Row| a.block == b.block;
    let lines = |b: &[Row]| b.iter().map(|r| Rc::clone(&r.line)).collect();
    rows.chunk_by(same).map(lines).collect()
}

/// The blocks of a photo as text: one line for each sentence run, list item or heading.
pub fn join(blocks: &[Lines]) -> String {
    let out: Vec<String> = pieces(blocks).iter().map(|p| text(p)).collect();
    out.join("\n")
}

/// The printed lines of each line of `join`, in its order.
pub fn pieces(blocks: &[Lines]) -> Vec<Lines> {
    let mut out = Vec::new();
    for block in blocks {
        let right = block.iter().map(|l| l.right).max().unwrap_or(0);
        let bottom = block.iter().map(|l| l.bottom).max().unwrap_or(0);
        let mut cur: Lines = Vec::new();
        for l in block.iter().filter(|l| has_content(&l.text)) {
            if cur
                .last()
                .is_some_and(|before| !goes_on(before, l, right, bottom))
            {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(Rc::clone(l));
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// Printed lines of one sentence run as one line.
pub fn text(piece: &[Rc<Line>]) -> String {
    let mut cur = String::new();
    for l in piece {
        let next = l.text.chars().next();
        if cur.chars().last().is_some_and(latin) && next.is_some_and(latin) {
            cur.push(' ');
        }
        cur.push_str(&l.text);
    }
    cur
}

/// `next` goes on with the sentence of `line`: the line was full (it reached the edge of its block) and its text is
/// unfinished.
fn goes_on(line: &Line, next: &Line, right: i32, bottom: i32) -> bool {
    let (Some(last), Some(first)) = (line.text.chars().last(), next.text.chars().next()) else {
        return false;
    };
    let (v, next_v) = (line.vertical(), next.vertical());
    if v != next_v && !(v && utf16(&next.text) <= 2) {
        return false;
    }
    if !v && !next_v && next.top + next.bottom < 2 * line.top {
        return false;
    }
    if SENTENCE_END.contains(last) || digit(last) || starts_item(&next.text) {
        return false;
    }
    if FINISHED.iter().any(|end| line.text.ends_with(end)) {
        return false;
    }
    let long = utf16(&line.text);
    if long < MIN_WRAPPED_CHARS {
        if !PARTICLES.contains(last) {
            return false;
        }
    } else if long < RUNNING_TEXT_CHARS
        && last != '、'
        && !hiragana(last)
        && !hiragana(first)
        && !(latin(last) && latin(first))
    {
        return false;
    }
    let across = |l: &Line, v: bool| {
        if v {
            l.right - l.left
        } else {
            l.bottom - l.top
        }
    };
    let (size, next_size) = (across(line, v), across(next, next_v));
    let most = f64::from(size.max(next_size));
    if most > 1.8 * f64::from(size.min(next_size)) && !(v || next_v) {
        return false;
    }
    let gap = if v {
        bottom - line.bottom
    } else {
        right - line.right
    };
    gap <= size * 2
}

/// ・item, ①item, 1. item, (2) item, 3）item, and the notes Q. A. 例)
fn starts_item(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    let marked = match c[..] {
        ['例', m, ..] => ")）:：".contains(m),
        [q, m, ..] => "QqAaＱＡ".contains(q) && ".．:：".contains(m),
        _ => false,
    };
    // Java's "." does not match the end of a line
    if marked && !s.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        return true;
    }
    if c.first().is_some_and(|c| BULLETS.contains(*c)) {
        return true;
    }
    let open = usize::from(c.first().is_some_and(|c| "(（".contains(*c)));
    let digits = c[open..].iter().take_while(|c| digit(**c)).count();
    let after = &c[open + digits..];
    if digits == 0 || digits > 2 {
        return false;
    }
    match after {
        [m, rest @ ..] if ".．".contains(*m) => !rest.first().is_some_and(|c| digit(*c)),
        [m, ..] => ")）".contains(*m),
        [] => false,
    }
}

fn latin(c: char) -> bool {
    c < '\u{250}' && letter_or_digit(c)
}

pub fn has_content(s: &str) -> bool {
    s.chars().any(letter_or_digit)
}

/// Kana or kanji in it: there is something to translate.
pub fn has_japanese(s: &str) -> bool {
    s.chars().any(|c| hiragana(c) || katakana(c) || han(c))
}
