//! A photo's rows as the app hands them over and takes them back (PhotoPage.java): texts with separators, a float as the
//! bits of its value.
use super::fix::{self, Candidate};
use super::grid::{Grid, Rule};
use super::{lines, marks, order, second, shapes, Char, Line, Row};
use std::fmt::Write;

/// between the fields of a row, the rows of a list, the parts of an answer
const FIELD: char = '\u{1f}';
const ROW: char = '\u{1e}';
const PART: &str = "\u{1d}";

/// block, text, left, top, right, bottom, 8 corners; then for each character its text, box, sureness and 1 crossed out
/// + 2 perhaps
fn read_row(row: &str) -> Option<Row> {
    let mut f = row.split(FIELD);
    let int = |f: &mut std::str::Split<char>| f.next()?.parse::<i32>().ok();
    let block = int(&mut f)?;
    let text = f.next()?;
    let place = [int(&mut f)?, int(&mut f)?, int(&mut f)?, int(&mut f)?];
    let mut corners = [0.0; 8];
    for c in &mut corners {
        *c = float(int(&mut f)?);
    }
    let mut chars = Vec::new();
    while let Some(text) = f.next() {
        let [left, top, right, bottom] = [int(&mut f)?, int(&mut f)?, int(&mut f)?, int(&mut f)?];
        let (sure, marks) = (float(int(&mut f)?), int(&mut f)?);
        let text = text.to_string();
        let (struck, maybe) = (marks & 1 != 0, marks & 2 != 0);
        chars.push(Char {
            text,
            left,
            top,
            right,
            bottom,
            sure,
            struck,
            maybe,
        });
    }
    let line = Line::new(text, place, chars).with(corners);
    Some(Row::new(block, line))
}

fn float(bits: i32) -> f32 {
    f32::from_bits(bits as u32)
}

pub fn read_rows(rows: &str) -> Option<Vec<Row>> {
    if rows.is_empty() {
        return Some(Vec::new());
    }
    rows.split(ROW).map(read_row).collect()
}

pub fn write_rows(rows: &[Row]) -> String {
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push(ROW);
        }
        let l = &r.line;
        let _ = write!(out, "{}{FIELD}{}", r.block, l.text);
        for n in [l.left, l.top, l.right, l.bottom] {
            let _ = write!(out, "{FIELD}{n}");
        }
        for c in l.corners {
            let _ = write!(out, "{FIELD}{}", c.to_bits() as i32);
        }
        for c in &l.chars {
            let marks = i32::from(c.struck) + 2 * i32::from(c.maybe);
            let _ = write!(out, "{FIELD}{}", c.text);
            for n in [
                c.left,
                c.top,
                c.right,
                c.bottom,
                c.sure.to_bits() as i32,
                marks,
            ] {
                let _ = write!(out, "{FIELD}{n}");
            }
        }
    }
    out
}

/// The lines across, then those down: at, lean, length, and a "1" or "0" for each piece.
pub fn write_grid(g: &Grid) -> String {
    let rule = |r: &Rule| {
        let drawn: String = r.drawn.iter().map(|d| if *d { '1' } else { '0' }).collect();
        format!(
            "{}{FIELD}{}{FIELD}{}{FIELD}{drawn}",
            r.at.to_bits() as i64,
            r.lean.to_bits() as i64,
            r.length
        )
    };
    let list = |of: &[Rule]| of.iter().map(rule).collect::<Vec<_>>().join("\u{1e}");
    [list(&g.across), list(&g.down)].join(PART)
}

fn read_grid(grid: &str) -> Option<Grid> {
    let rule = |r: &str| {
        let f: Vec<&str> = r.split(FIELD).collect();
        let [at, lean, length, drawn] = f[..] else {
            return None;
        };
        let of = |bits: &str| Some(f64::from_bits(bits.parse::<i64>().ok()? as u64));
        let drawn: Vec<bool> = drawn.bytes().map(|b| b == b'1').collect();
        Some(Rule {
            at: of(at)?,
            lean: of(lean)?,
            length: length.parse().ok().filter(|n| *n > 0)?,
            drawn: drawn.try_into().ok()?,
        })
    };
    let list = |of: &str| match of {
        "" => Some(Vec::new()),
        of => of.split(ROW).map(rule).collect(),
    };
    let (across, down) = grid.split_once(PART)?;
    Some(Grid {
        across: list(across)?,
        down: list(down)?,
    })
}

/// From the rows as recognised (what is crossed out marked) to the text: `order` "1" to put them in order, `grid` the
/// ruled lines ("" none looked for) and `scale` the bits of the scale they were measured at. The parts of the answer:
/// "1" when the order changed; all rows; the cell of each block ("block,entry,column;"); then for what the writer left,
/// for all of it, and for it without the doubtful characters: the rows, the text, what was left out; the doubtful words.
/// The last but one is only "-" when nothing is doubtful.
pub fn read(rows: &str, order: bool, grid: &str, scale: &str) -> Option<String> {
    let split = marks::without_rules(&marks::split(&read_rows(rows)?));
    let mut cells = String::new();
    let mut ordered = None;
    if !grid.is_empty() {
        let scale = f64::from_bits(scale.parse::<i64>().ok()? as u64);
        if let Some(c) = read_grid(grid)?.order(&split, scale) {
            for (block, (entry, column)) in &c.cells {
                let _ = write!(cells, "{block},{entry},{column};");
            }
            ordered = Some(c.rows);
        }
    }
    if ordered.is_none() && order {
        ordered = order::order(&split);
    }
    let reordered = if ordered.is_some() { "1" } else { "" };
    let all = ordered.unwrap_or(split);
    let text = |rows: &[Row]| lines::join(&lines::blocks(rows));
    let words = |w: &[String]| w.join("\u{1f}");
    let kept = |rows: &[Row]| {
        let k = marks::apply(rows);
        [write_rows(&k.rows), text(&k.rows), words(&k.removed)].join(PART)
    };
    let less = marks::with_maybe(&all).map_or("-".to_string(), |r| kept(&r));
    let parts = [
        reordered.to_string(),
        write_rows(&all),
        cells,
        kept(&all),
        text(&all),
        words(&marks::maybe(&all)),
        less,
    ];
    Some(parts.join(PART))
}

/// `order::cells`, a line for each row of the table; "-" none.
pub fn cells(rows: &str) -> Option<String> {
    let rows = order::cells(&read_rows(rows)?);
    let line = |r: Vec<String>| r.join("\u{1f}");
    Some(rows.map_or("-".to_string(), |r| {
        r.into_iter().map(line).collect::<Vec<_>>().join("\u{1e}")
    }))
}

fn write_candidates(of: &[Candidate]) -> String {
    let one = |c: &Candidate| {
        let texts = [&c.before, &c.after, &c.shown_before, &c.shown_after].map(String::as_str);
        let texts = texts.join("\u{1f}");
        format!(
            "{}{FIELD}{texts}{FIELD}{}{FIELD}{}",
            c.start,
            i32::from(c.number),
            c.head
        )
    };
    of.iter().map(one).collect::<Vec<_>>().join("\u{1e}")
}

fn read_candidates(of: &str) -> Option<Vec<Candidate>> {
    let one = |c: &str| {
        let f: Vec<&str> = c.split(FIELD).collect();
        let [start, before, after, shown_before, shown_after, number, head] = f[..] else {
            return None;
        };
        Some(Candidate {
            start: start.parse().ok()?,
            before: before.to_string(),
            after: after.to_string(),
            shown_before: shown_before.to_string(),
            shown_after: shown_after.to_string(),
            number: number == "1",
            head: head.parse().ok()?,
        })
    };
    match of {
        "" => Some(Vec::new()),
        of => of.split(ROW).map(one).collect(),
    }
}

/// The characters of a text: each its text, its row and how sure it is.
fn read_chars(chars: &str) -> Option<Vec<(usize, Char)>> {
    if chars.is_empty() {
        return Some(Vec::new());
    }
    let one = |c: &str| {
        let f: Vec<&str> = c.split(FIELD).collect();
        let [text, row, sure] = f[..] else {
            return None;
        };
        let c = Char {
            text: text.to_string(),
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
            sure: float(sure.parse().ok()?),
            struck: false,
            maybe: false,
        };
        Some((row.parse().ok()?, c))
    };
    chars.split(ROW).map(one).collect()
}

/// The questions for Gemini Nano: "1" when they leave out the end of the text, then each {from, to, characters, text}.
pub fn chunks(text: &str) -> String {
    let (chunks, short) = fix::chunks(text);
    let mut out = if short { "1" } else { "" }.to_string();
    for c in chunks {
        let _ = write!(
            out,
            "{ROW}{}{FIELD}{}{FIELD}{}{FIELD}{}",
            c.from, c.to, c.chars, c.prompt
        );
    }
    out
}

/// What its answer about the lines `from` to `to` changes.
pub fn candidates(text: &str, from: &str, to: &str, answer: &str) -> Option<String> {
    let (from, to) = (from.parse().ok()?, to.parse().ok()?);
    Some(write_candidates(&fix::candidates(text, from, to, answer)?))
}

/// `reads`: the second reading of each row, "+" before it, "-" where there is none.
pub fn second(text: &str, chars: &str, reads: &str, offered: &str) -> Option<String> {
    let reads: Vec<Option<&str>> = reads.split(ROW).map(|r| r.strip_prefix('+')).collect();
    let (chars, offered) = (read_chars(chars)?, read_candidates(offered)?);
    Some(write_candidates(&second::find(
        text, &chars, &reads, &offered,
    )))
}

/// PhotoPhrases.find: the text of the photo, the Japanese of the phrase books by line.
pub fn phrases(text: &str, books: &str) -> String {
    write_candidates(&super::phrases::find(text, books.split('\n')))
}

/// `cells`: the table as `cells` writes it, "-" none.
pub fn shapes(text: &str, offered: &str, cells: &str) -> Option<String> {
    let row = |r: &str| r.split(FIELD).map(str::to_string).collect();
    let cells: Option<Vec<Vec<String>>> =
        (cells != "-").then(|| cells.split(ROW).map(row).collect());
    let found = shapes::find(text, &read_candidates(offered)?, cells.as_deref());
    Some(write_candidates(&found))
}

pub fn doubtful(text: &str, chars: &str, offered: &str) -> Option<String> {
    let chars: Vec<Char> = read_chars(chars)?.into_iter().map(|c| c.1).collect();
    let found = fix::doubtful(text, &chars, &read_candidates(offered)?);
    Some(write_candidates(&found))
}
