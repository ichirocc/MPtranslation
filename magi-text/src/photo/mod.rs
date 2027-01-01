//! What is read from a photo, in the order to read and as the writer left it: the phone's PhotoLines, PhotoMarks,
//! PhotoOrder and PhotoGrid (app `voice_translation/_text_translation`). The reasons for each number are written there
//! as long as the Java is in use; the answers must be the same (tools/photo_parity.sh).
pub mod fix;
pub mod grid;
pub mod lines;
pub mod marks;
pub mod order;
pub mod page;
pub mod phrases;
pub mod second;
pub mod shapes;
#[cfg(test)]
mod tests;

use crate::check::jregex as j;
use fancy_regex::Regex;
use std::rc::Rc;
use std::sync::LazyLock;

/// One character of a line and its box in the photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Char {
    pub text: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub sure: f32,
    /// crossed out or blacked out
    pub struck: bool,
    /// perhaps crossed out: the user is asked
    pub maybe: bool,
}

/// One printed line and its box in the photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub chars: Vec<Char>,
    /// clockwise from the start of the line, {x0, y0, .. x3, y3}
    pub corners: [f32; 8],
}

/// A line in a block; two rows of one `Rc` are the same line.
#[derive(Clone, Debug)]
pub struct Row {
    pub block: i32,
    pub line: Rc<Line>,
}

impl Line {
    /// Without corners of its own: those of its box.
    pub fn new(text: &str, [left, top, right, bottom]: [i32; 4], chars: Vec<Char>) -> Line {
        let (l, t, r, b) = (left as f32, top as f32, right as f32, bottom as f32);
        let mut line = Line {
            text: j::trim(text).to_string(),
            left,
            top,
            right,
            bottom,
            chars,
            corners: [l, t, r, t, r, b, l, b],
        };
        if line.vertical() {
            line.corners = [r, t, r, b, l, b, l, t];
        }
        line
    }

    pub fn with(self, corners: [f32; 8]) -> Line {
        Line { corners, ..self }
    }

    pub fn vertical(&self) -> bool {
        utf16(&self.text) > 1 && self.bottom - self.top > 2 * (self.right - self.left)
    }

    /// Along the line: how far its corners run to the right and down (twice the way of its middle).
    fn way(&self) -> (f64, f64) {
        let c = &self.corners;
        let x = c[2] - c[0] + c[4] - c[6];
        let y = c[3] - c[1] + c[5] - c[7];
        (f64::from(x), f64::from(y))
    }

    /// The size of its characters: across the line.
    pub fn size(&self) -> i32 {
        let c = &self.corners;
        let x = (c[6] - c[0] + c[4] - c[2]) / 2.0;
        let y = (c[7] - c[1] + c[5] - c[3]) / 2.0;
        round(f64::from(x).hypot(f64::from(y)))
    }

    /// How far the middle of the other line lies beside this one: below, or for vertical writing on the right.
    pub fn beside(&self, other: &Line) -> f64 {
        let (ux, uy) = self.way();
        let u = ux.hypot(uy).max(1.0);
        let dx = f64::from(other.left + other.right - self.left - self.right) / 2.0;
        let dy = f64::from(other.top + other.bottom - self.top - self.bottom) / 2.0;
        if self.vertical() {
            (dx * uy - dy * ux) / u
        } else {
            (dy * ux - dx * uy) / u
        }
    }

    /// Where a character of this line starts, or ends, along it.
    fn along(&self, c: &Char, start: bool) -> i32 {
        match (self.vertical(), start) {
            (true, true) => c.top,
            (true, false) => c.bottom,
            (false, true) => c.left,
            (false, false) => c.right,
        }
    }

    fn any_struck(&self) -> bool {
        self.chars.iter().any(|c| c.struck)
    }
}

impl Row {
    pub fn new(block: i32, line: Line) -> Row {
        let line = Rc::new(line);
        Row { block, line }
    }

    /// The same line in another block.
    pub fn within(&self, block: i32) -> Row {
        let line = Rc::clone(&self.line);
        Row { block, line }
    }
}

/// Math.round, to an int.
fn round(x: f64) -> i32 {
    let down = x.floor();
    (if x - down >= 0.5 { down + 1.0 } else { down }) as i32
}

/// String.length.
fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// String.indexOf from a place on, both in bytes.
fn find(text: &str, what: &str, from: usize) -> Option<usize> {
    Some(from + text.get(from..)?.find(what)?)
}

/// Character.isLetterOrDigit.
fn letter_or_digit(c: char) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| j::p(r"[\p{L}\p{Nd}]"));
    match c {
        _ if c.is_ascii() => c.is_ascii_alphanumeric(),
        '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{4e00}'..='\u{9fff}' => true,
        _ => j::is_match(&R, c.encode_utf8(&mut [0; 4])),
    }
}

/// Character.isDigit of one UTF-16 unit.
fn digit(c: char) -> bool {
    c.is_ascii_digit()
        || !c.is_ascii() && c <= '\u{ffff}' && c.is_numeric() && {
            static R: LazyLock<Regex> = LazyLock::new(|| j::p(r"\p{Nd}"));
            j::is_match(&R, c.encode_utf8(&mut [0; 4]))
        }
}

/// Character.UnicodeScript HIRAGANA.
fn hiragana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{309d}'..='\u{309f}' | '\u{1b001}'..='\u{1b11f}'
        | '\u{1b150}'..='\u{1b152}' | '\u{1f200}')
}

/// Character.UnicodeScript KATAKANA.
fn katakana(c: char) -> bool {
    matches!(c, '\u{30a1}'..='\u{30fa}' | '\u{30fd}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}'
        | '\u{32d0}'..='\u{32fe}' | '\u{3300}'..='\u{3357}' | '\u{ff66}'..='\u{ff6f}'
        | '\u{ff71}'..='\u{ff9d}' | '\u{1b000}' | '\u{1b164}'..='\u{1b167}')
}

/// Character.UnicodeScript HAN.
fn han(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{2e99}' | '\u{2e9b}'..='\u{2ef3}' | '\u{2f00}'..='\u{2fd5}'
        | '\u{3005}' | '\u{3007}' | '\u{3021}'..='\u{3029}' | '\u{3038}'..='\u{303b}'
        | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{fa6d}'
        | '\u{fa70}'..='\u{fad9}' | '\u{20000}'..='\u{2fa1d}' | '\u{30000}'..='\u{323af}')
}
