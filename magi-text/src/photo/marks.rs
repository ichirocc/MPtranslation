//! The text as the writer left it: characters crossed out are left out, a correction written small beside them takes
//! their place, furigana are no sentence of their own (PhotoMarks.java).
use super::lines::MIN_WRAPPED_CHARS;
use super::{digit, find, han, hiragana, katakana, utf16, Char, Line, Row};
use std::rc::Rc;

/// The rows without what was crossed out, and what was left out, "→" and the correction after it where there is one.
pub struct Kept {
    pub rows: Vec<Row>,
    pub removed: Vec<String>,
}

/// The same rows with the doubtful characters taken as crossed out too; None when there are none.
pub fn with_maybe(rows: &[Row]) -> Option<Vec<Row>> {
    let doubted = |c: &Char| c.maybe && !c.struck;
    if !rows.iter().any(|r| r.line.chars.iter().any(doubted)) {
        return None;
    }
    let taken = |r: &Row| {
        if !r.line.chars.iter().any(doubted) {
            return r.clone();
        }
        let mut line = Line::clone(&r.line);
        line.chars.iter_mut().for_each(|c| c.struck |= c.maybe);
        Row::new(r.block, line)
    };
    Some(rows.iter().map(taken).collect())
}

/// The words perhaps crossed out.
pub fn maybe(rows: &[Row]) -> Vec<String> {
    let doubted = |c: &Char| c.maybe && !c.struck;
    rows.iter()
        .flat_map(|r| r.line.chars.chunk_by(|a, b| doubted(a) == doubted(b)))
        .filter(|w| doubted(&w[0]))
        .map(word)
        .collect()
}

fn word(chars: &[Char]) -> String {
    chars.iter().map(|c| c.text.as_str()).collect()
}

/// Characters crossed out: the first, the last, and the row that corrects them.
struct Run {
    from: usize,
    to: usize,
    by: Option<usize>,
}

pub fn apply(rows: &[Row]) -> Kept {
    let mut kept = Kept {
        rows: Vec::new(),
        removed: Vec::new(),
    };
    let mut gone: Vec<bool> = (0..rows.len()).map(|i| furigana(rows, i)).collect();
    let mut runs: Vec<Vec<Run>> = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let mut of = Vec::new();
        let chars = &row.line.chars;
        let mut from = 0;
        while !gone[i] && from < chars.len() {
            if !chars[from].struck {
                from += 1;
                continue;
            }
            let more = chars[from..].iter().take_while(|c| c.struck).count();
            let to = from + more - 1;
            let by = correction(rows, &gone, i, from, to);
            if let Some(by) = by {
                gone[by] = true;
            }
            of.push(Run { from, to, by });
            from = to + 1;
        }
        runs.push(of);
    }
    for (i, row) in rows.iter().enumerate() {
        if gone[i] {
            continue;
        }
        if runs[i].is_empty() {
            kept.rows.push(row.clone());
            continue;
        }
        if let Some(line) = without(rows, &row.line, &runs[i], &mut kept.removed) {
            kept.rows.push(Row::new(row.block, line));
        }
    }
    kept
}

/// The line without its characters crossed out; None when nothing is left.
fn without(rows: &[Row], line: &Line, runs: &[Run], removed: &mut Vec<String>) -> Option<Line> {
    let mut text = String::new();
    let mut chars: Vec<Char> = Vec::new();
    let mut runs = runs.iter().peekable();
    let mut at = 0; // the text has spaces between words that are no characters
    for (k, c) in line.chars.iter().enumerate() {
        let mut space = "";
        if let Some(found) = find(&line.text, &c.text, at) {
            space = &line.text[at..found];
            at = found + c.text.len();
        }
        let Some(run) = runs.next_if(|r| k == r.to).or(runs.peek().copied()) else {
            text += space;
            text += &c.text;
            chars.push(c.clone());
            continue;
        };
        if k < run.from {
            text += space;
            text += &c.text;
            chars.push(c.clone());
        }
        if k != run.to {
            continue;
        }
        let mut old = word(&line.chars[run.from..=run.to]);
        if let Some(by) = run.by {
            let by = &rows[by].line;
            text += &by.text;
            chars.extend(by.chars.iter().cloned());
            old = format!("{old}→{}", by.text);
        }
        removed.push(old);
    }
    if chars.is_empty() {
        return None;
    }
    // a correction's characters are taken as they stand: nothing in the new line is crossed out
    for c in &mut chars {
        (c.struck, c.maybe) = (false, false);
    }
    let place = [line.left, line.top, line.right, line.bottom];
    Some(Line::new(&text, place, chars).with(line.corners))
}

/// The line written small right beside the characters crossed out (above, below; for vertical writing right or left).
fn correction(rows: &[Row], gone: &[bool], index: usize, from: usize, to: usize) -> Option<usize> {
    let row = &rows[index].line;
    let size = f64::from(row.size().max(1));
    let mut nearest = size * 0.6;
    let mut best = None;
    let start = row.along(&row.chars[from], true);
    let end = row.along(&row.chars[to], false);
    for (i, r) in rows.iter().enumerate() {
        let r = &r.line;
        if i == index || gone[i] || r.chars.is_empty() || r.any_struck() {
            continue;
        }
        if utf16(&r.text) > 1 && r.vertical() != row.vertical() {
            continue;
        }
        let across = r.size();
        if f64::from(across) > size * 0.8 || r.chars.len() > (to - from + 1) * 2 + 2 {
            continue;
        }
        let (a, b) = extent(row.vertical(), r);
        if f64::from(b.min(end) - a.max(start)) < f64::from(b - a) * 0.5 {
            continue; // most of it is beside them
        }
        let gap = row.beside(r).abs() - f64::from(row.size() + across) / 2.0;
        if gap < -size * 0.5 || gap.max(0.0) >= nearest {
            continue;
        }
        nearest = gap.max(0.0) + 0.5;
        best = Some(i);
    }
    best
}

/// From where to where a line stands, along writing that runs down or to the right.
fn extent(vertical: bool, l: &Line) -> (i32, i32) {
    if vertical {
        (l.top, l.bottom)
    } else {
        (l.left, l.right)
    }
}

/// Small kana right above kanji (for vertical writing on their right): how they are read, not a sentence.
fn furigana(rows: &[Row], index: usize) -> bool {
    let small = &rows[index].line;
    if small.chars.is_empty() || small.any_struck() || !small.chars.iter().all(|c| kana(&c.text)) {
        return false;
    }
    rows.iter().enumerate().any(|(i, r)| {
        let r = &r.line;
        if i == index || r.any_struck() {
            return false;
        }
        let v = r.vertical();
        let (size, across) = (f64::from(r.size()), f64::from(small.size()));
        if across > size * 0.6 {
            return false;
        }
        let beside = if v { r.beside(small) } else { -r.beside(small) };
        let gap = beside - (size + across) / 2.0;
        if gap < -size * 0.4 || gap > size * 0.3 {
            return false;
        }
        let (a, b) = extent(v, small);
        let middle = |c: &Char| match v {
            true => (c.top + c.bottom) / 2,
            false => (c.left + c.right) / 2,
        };
        let under = r.chars.iter().filter(|c| (a..=b).contains(&middle(c)));
        let (kanji, others): (Vec<_>, Vec<_>) =
            under.partition(|c| c.text.chars().next().is_some_and(han));
        kanji.len() > others.len()
    })
}

fn kana(s: &str) -> bool {
    s.chars()
        .all(|c| hiragana(c) || katakana(c) || c == 'ー' || c == '・')
}

/// Lines with a wide gap taken apart there: two columns read as one line, or the cells of a table. Columns of running
/// text are read one after the other, short cells row by row.
pub fn split(rows: &[Row]) -> Vec<Row> {
    let mut out = Vec::new();
    let mut next = 0;
    for block in rows.chunk_by(|a, b| a.block == b.block) {
        let parts: Vec<Vec<Row>> = block.iter().map(cells).collect();
        let (mut apart, mut longer) = (0, 0);
        let (mut low, mut high) = (i32::MIN, i32::MAX);
        for (r, p) in block.iter().zip(&parts) {
            let [a, b] = &p[..] else { continue };
            let (a, b) = (&a.line, &b.line);
            apart += 1;
            if a.chars.len().min(b.chars.len()) >= MIN_WRAPPED_CHARS {
                longer += 1;
            }
            let v = r.line.vertical();
            low = low.max(if v { a.bottom } else { a.right });
            high = high.min(if v { b.top } else { b.left });
        }
        // one gap goes down through all of them
        if apart >= 3 && longer * 2 > apart && low < high {
            for side in 0..2 {
                next += 1;
                for p in &parts {
                    if let [a, b] = &p[..] {
                        out.push([a, b][side].within(next));
                        continue;
                    }
                    for r in p {
                        let start = extent(r.line.vertical(), &r.line).0;
                        if usize::from(start >= low) == side {
                            out.push(r.within(next));
                        }
                    }
                }
            }
            continue;
        }
        next += 1;
        for p in &parts {
            if let [one] = &p[..] {
                out.push(one.within(next));
                continue;
            }
            for r in p {
                next += 1;
                out.push(r.within(next));
            }
            next += 1;
        }
    }
    out
}

/// The rule beside a cell, read as a "|" at the edge of its text, is left out.
pub fn without_rules(rows: &[Row]) -> Vec<Row> {
    let cut = |r: &Row| cut_rules(&r.line).map_or_else(|| r.clone(), |l| Row::new(r.block, l));
    rows.iter().map(cut).collect()
}

fn cut_rules(r: &Line) -> Option<Line> {
    let (mut from, mut to) = (0, r.chars.len());
    while from + 1 < to && rule(r, from, from + 1) {
        from += 1;
    }
    while to > from + 1 && rule(r, to - 1, to - 2) {
        to -= 1;
    }
    if from == 0 && to == r.chars.len() || r.vertical() {
        return None;
    }
    let (mut a, mut b) = (0, r.text.len());
    for c in &r.chars[..from] {
        a = find(&r.text, &c.text, a).map_or(0, |at| at + c.text.len());
    }
    for c in r.chars[to..].iter().rev() {
        b = r.text[..b].rfind(c.text.as_str())?;
    }
    if a == 0 && from > 0 || b < a {
        return None;
    }
    let left = if from > 0 { r.chars[from].left } else { r.left };
    let right = if to < r.chars.len() {
        r.chars[to - 1].right
    } else {
        r.right
    };
    let chars = r.chars[from..to].to_vec();
    Some(Line::new(&r.text[a..b], [left, r.top, right, r.bottom], chars).with(r.corners))
}

fn rule(r: &Line, at: usize, beside: usize) -> bool {
    let (c, n) = (&r.chars[at], &r.chars[beside]);
    if !["|", "｜", "│"].contains(&c.text.as_str()) {
        return false;
    }
    if !n.text.chars().next().is_some_and(digit) {
        return true;
    }
    let gap = if at < beside {
        r.along(n, true) - r.along(c, false)
    } else {
        r.along(c, true) - r.along(n, false)
    };
    f64::from(gap) > 0.4 * f64::from(r.size().max(1))
}

/// Before which characters the line is taken apart. The gap is judged by the other gaps of the same line.
fn wide_gaps(row: &Line) -> Vec<bool> {
    let gap = |p: &[Char]| row.along(&p[1], true) - row.along(&p[0], false);
    let gaps: Vec<i32> = row.chars.windows(2).map(gap).collect();
    let mut wide = vec![false; row.chars.len()];
    if gaps.len() < 2 {
        return wide;
    }
    let mut sorted = gaps.clone();
    sorted.sort_unstable();
    let usual = f64::from(sorted[(sorted.len() - 1) / 2].max(0));
    let size = f64::from(row.size().max(1));
    for (w, g) in wide[1..].iter_mut().zip(gaps) {
        *w = f64::from(g) > size * 1.8 && f64::from(g) > usual * 3.0;
    }
    wide
}

/// A line without characters gives none, as in the Java.
fn cells(row: &Row) -> Vec<Row> {
    let line = &row.line;
    let mut starts = wide_gaps(line);
    if let Some(first) = starts.first_mut() {
        *first = true;
    }
    let starts: Vec<usize> = (0..starts.len()).filter(|k| starts[*k]).collect();
    if starts.len() == 1 {
        return vec![row.clone()];
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (i, &from) in starts.iter().enumerate() {
        let to = starts.get(i + 1).copied();
        let chars = &line.chars[from..to.unwrap_or(line.chars.len())];
        let stop = after(&line.text, chars, at);
        let text = &line.text[at..if to.is_none() { line.text.len() } else { stop }];
        let place = [
            chars.iter().map(|c| c.left).min().unwrap_or(0),
            chars.iter().map(|c| c.top).min().unwrap_or(0),
            chars.iter().map(|c| c.right).max().unwrap_or(0).max(0),
            chars.iter().map(|c| c.bottom).max().unwrap_or(0).max(0),
        ];
        let cell = Line::new(text, place, chars.to_vec()).with(line.corners);
        out.push(Row::new(row.block, cell));
        at = stop;
    }
    out
}

/// Where the text goes on after these characters, looked for from `at`.
pub fn after(text: &str, chars: &[Char], at: usize) -> usize {
    chars.iter().fold(at, |at, c| {
        find(text, &c.text, at).map_or(at, |found| found + c.text.len())
    })
}

/// Whether both are the same lines in the same order.
pub fn same_lines(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Rc::ptr_eq(&a.line, &b.line))
}
