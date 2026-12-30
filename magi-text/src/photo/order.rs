//! The order in which the pieces of a photo are read: a table row by row, a list or a panel beside the main part after
//! or before it, vertical writing in its tiers. Any other page keeps the order it came in (PhotoOrder.java).
use super::marks::same_lines;
use super::{lines, round, Char, Line, Row};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A table: at least this many rows with two cells or more.
const TABLE_ROWS: usize = 3;
/// A side part: it is at least this share of the page's height.
const PART_HEIGHT: f64 = 0.5;
/// Lines of one cell are closer than this part of a line; cells of a table read column by column, further.
const CELL_GAP: f64 = 0.15;
/// A page more askew than this (about 5 degrees) is not put in order.
const MOST_SLOPE: f64 = 0.09;
/// A line this far (1.5 degrees) from the slant of the page goes its own way.
const OWN_WAY: f64 = 0.026;
/// Beside the lines of running text only this near counts.
const LINE_NEAR: f64 = 0.3;
/// A gap narrower than this (in line heights) is a space between two words of one cell.
const SPACE: f64 = 0.3;

/// A line and its box as it would be on a level page.
#[derive(Clone)]
struct Placed {
    row: Row,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Placed {
    fn height(&self) -> i32 {
        (self.bottom - self.top).max(1)
    }
}

/// A piece of the page read as one: a cell, a paragraph, the lines of one block close together.
struct Unit {
    rows: Vec<Placed>,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    /// where it came in
    first: usize,
}

type Units = Vec<Rc<Unit>>;

impl Unit {
    fn new(rows: &[Placed], first: usize) -> Rc<Unit> {
        Rc::new(Unit {
            left: rows.iter().map(|r| r.left).min().unwrap_or(0),
            top: rows.iter().map(|r| r.top).min().unwrap_or(0),
            right: rows.iter().map(|r| r.right).max().unwrap_or(0),
            bottom: rows.iter().map(|r| r.bottom).max().unwrap_or(0),
            rows: rows.to_vec(),
            first,
        })
    }

    fn line_height(&self) -> i32 {
        self.rows[0].height()
    }
}

/// The rows in the order to read; None when the page has none of the shapes above and keeps its order.
pub fn order(rows: &[Row]) -> Option<Vec<Row>> {
    if rows.len() < 3 {
        return None;
    }
    if rows.iter().filter(|r| down(&r.line)).count() * 2 > rows.len() {
        return tiers(rows);
    }
    let parts = parts(&units(&level(rows)?, true));
    let mut changed = parts.len() > 1;
    let mut ordered: Units = Vec::new();
    for part in parts {
        if let Some(table) = table(&part) {
            changed = true;
            ordered.extend(table.into_iter().flatten());
        } else {
            ordered.extend(in_order(&part));
        }
    }
    let within = |(block, u): (i32, &Rc<Unit>)| -> Vec<Row> {
        u.rows.iter().map(|r| r.row.within(block)).collect()
    };
    changed.then(|| (1..).zip(&ordered).flat_map(within).collect())
}

/// The tables of the page as rows of cells, for a copy that keeps them; the rest of the page as rows of one cell each,
/// in the order of `order`. None when the page has no table.
pub fn cells(rows: &[Row]) -> Option<Vec<Vec<String>>> {
    if rows.len() < 3 || rows.iter().any(|r| down(&r.line)) {
        return None;
    }
    let mut out = Vec::new();
    let mut any = false;
    for part in parts(&units(&level(rows)?, true)) {
        // also a table whose cells already come row by row, which `order` leaves as it is
        let table = grid(&units(&placed(&in_order(&part)), false)).or_else(|| grid(&part));
        let Some(table) = table.filter(|t| !prose(t)) else {
            out.extend(in_order(&part).iter().map(|u| vec![text(&[Rc::clone(u)])]));
            continue;
        };
        any = true;
        let starts = starts(&table);
        for row in table {
            let mut by_column: Vec<Units> = Vec::new();
            for u in row {
                let begun = |s: &i32| *s <= u.left + u.line_height();
                let col = starts.iter().rposition(begun).unwrap_or(0);
                // a unit that begins under its left neighbour's column goes on with its cell
                let col = col.max(by_column.len().saturating_sub(1));
                by_column.resize_with(col + 1, Vec::new);
                by_column[col].push(u);
            }
            out.push(by_column.iter().map(|c| text(c)).collect());
        }
    }
    any.then_some(out)
}

/// Columns of running text side by side, not a table: in a column, most lines go on with the sentence of the line above.
fn prose(table: &[Units]) -> bool {
    let mut by_start: BTreeMap<i32, Vec<Rc<Line>>> = BTreeMap::new();
    for u in table.iter().flatten() {
        let near = |s: &&i32| (**s - u.left).abs() <= u.line_height();
        let at = by_start.keys().rev().find(near).copied();
        let column = by_start.entry(at.unwrap_or(u.left)).or_default();
        column.extend(u.rows.iter().map(|r| Rc::clone(&r.row.line)));
    }
    by_start.into_values().any(|column| {
        let n = column.len();
        n >= TABLE_ROWS && (lines::pieces(&[column]).len() as f64) < 0.7 * n as f64
    })
}

/// Where the columns of a table begin, from the left: places where a cell begins in at least `TABLE_ROWS` rows, with a
/// gap before it.
fn starts(table: &[Units]) -> Vec<i32> {
    struct Start {
        at: i32,
        apart: usize,
        close: usize,
    }
    let mut starts: Vec<Start> = Vec::new();
    for row in table {
        let mut previous: Option<&Rc<Unit>> = None;
        for u in row {
            let near = |s: &Start| (s.at - u.left).abs() <= u.line_height();
            let i = starts.iter().rposition(near).unwrap_or_else(|| {
                let (at, apart, close) = (u.left, 0, 0);
                starts.push(Start { at, apart, close });
                starts.len() - 1
            });
            let close = previous.is_some_and(|p| {
                let h = f64::from(p.line_height());
                f64::from((u.top - p.top).abs()) < 0.6 * h
                    && u.left > p.left
                    && f64::from(u.left - p.right) < SPACE * h
            });
            if close {
                starts[i].close += 1;
            } else {
                starts[i].apart += 1;
            }
            previous = Some(u);
        }
    }
    let column = |s: &Start| (s.apart >= TABLE_ROWS && s.apart > s.close).then_some(s.at);
    let mut out: Vec<i32> = starts.iter().filter_map(column).collect();
    out.sort_unstable();
    // what begins left of the first column is in it
    match out.first_mut() {
        Some(first) => *first = i32::MIN,
        None => out.push(i32::MIN),
    }
    out
}

fn placed(units: &[Rc<Unit>]) -> Vec<Placed> {
    units.iter().flat_map(|u| u.rows.iter().cloned()).collect()
}

/// The text of units read one after the other, each from the top.
fn text(units: &[Rc<Unit>]) -> String {
    let of: Vec<_> = placed(units).into_iter().map(|r| r.row.line).collect();
    lines::text(&of)
}

/// A line of the page for its slant.
#[derive(Clone, Copy)]
struct Slant {
    height: f64,
    slope: f64,
    length: f64,
}

/// The lines with their boxes as on a level page: moved by the slant of the page where they stand, and as high as the
/// line itself. None when the page has no common slant, or more than `MOST_SLOPE`.
fn level(rows: &[Row]) -> Option<Vec<Placed>> {
    let mut of: Vec<Slant> = Vec::new();
    let mut middle = 0.0;
    for r in rows {
        let l = &r.line;
        middle += f64::from(l.left + l.right) / 2.0 / rows.len() as f64;
        if l.vertical() || l.chars.len() < 2 {
            continue;
        }
        let (dx, dy) = l.way();
        if dx > 0.0 {
            of.push(Slant {
                height: f64::from(l.top + l.bottom) / 2.0,
                slope: dy / dx,
                length: dx / 2.0,
            });
        }
    }
    let all = slope(&of);
    let (mut length, mut own) = (0.0, 0.0);
    for l in &of {
        length += l.length;
        // the corners of a short line are not that exact
        if (l.slope - all).abs() > OWN_WAY + 6.0 / l.length {
            own += l.length;
        }
    }
    if all.abs() > MOST_SLOPE || own > 0.4 * length {
        return None;
    }
    // seen from the side, the slant changes down the page: that of its upper and of its lower half
    let (mut y0, mut y1, mut s0, mut s1) = (0.0, 1.0, all, all);
    of.sort_by(|a, b| a.height.total_cmp(&b.height));
    let half = of.len() / 2;
    if half >= 4 {
        let (upper, lower) = (&of[..half], &of[of.len() - half..]);
        y0 = upper[half / 2].height;
        y1 = lower[half / 2].height.max(y0 + 1.0);
        s0 = slope(upper);
        s1 = slope(lower);
    }
    // turned with the lines, or not (a page seen from the side): the way that puts more lines at the same left edge
    let (mut turned, mut upright) = (0, 0);
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[..i] {
            let (a, b) = (&a.line, &b.line);
            let near = 0.25 * f64::from((a.bottom - a.top).min(b.bottom - b.top).max(1));
            let dx = f64::from(a.left - b.left);
            if dx.abs() <= near {
                upright += 1;
            }
            if (dx + all * f64::from(a.top - b.top)).abs() <= near {
                turned += 1;
            }
        }
    }
    let lean = if turned > upright { all } else { 0.0 };
    let place = |r: &Row| {
        let l = &r.line;
        let x = f64::from(l.left + l.right) / 2.0;
        let y = f64::from(l.top + l.bottom) / 2.0;
        let slope = s0 + (s1 - s0) * ((y - y0) / (y1 - y0)).clamp(0.0, 1.0);
        let (dx, dy) = l.way();
        let height = f64::from(l.bottom - l.top);
        let line = if l.vertical() || dx <= 0.0 {
            height
        } else {
            (height / 5.0).max(height - (dy / dx).abs() * f64::from(l.right - l.left))
        };
        let at = y - slope * (x - middle);
        let (aside, top) = (round(lean * y), round(at - line / 2.0));
        Placed {
            row: r.clone(),
            left: l.left + aside,
            top,
            right: l.right + aside,
            bottom: top + round(line),
        }
    };
    Some(rows.iter().map(place).collect())
}

/// The slope of most of the lines, the long ones counting more (weighted median); 0 when there are none.
fn slope(of: &[Slant]) -> f64 {
    let mut sorted = of.to_vec();
    sorted.sort_by(|a, b| a.slope.total_cmp(&b.slope));
    let length: f64 = sorted.iter().fold(0.0, |n, l| n + l.length);
    let mut sum = 0.0;
    for l in &sorted {
        sum += l.length;
        if sum >= length / 2.0 {
            return l.slope;
        }
    }
    0.0
}

/// Each block, cut where its lines are far apart, or (`cells`), when most of its lines begin at the height of a line of
/// two other blocks, before each such line: a recogniser's block can be a whole column of a table.
fn units(rows: &[Placed], cells: bool) -> Units {
    // two columns of running text also have their lines side by side, so two blocks are not enough
    let level = |r: &Placed| {
        let beside = |o: &&Placed| o.row.block != r.row.block && same_height(r, o);
        let mut others = rows.iter().filter(beside).map(|o| o.row.block);
        let first = others.next();
        first.is_some_and(|f| others.any(|o| o != f))
    };
    let level: Vec<bool> = rows.iter().map(level).collect();
    let mut out = Vec::new();
    let mut i = 0;
    for block in rows.chunk_by(|a, b| a.row.block == b.row.block) {
        let levelled = level[i..i + block.len()].iter().filter(|l| **l).count();
        let column = cells && block.len() >= 2 && levelled * 2 >= block.len();
        let mut from = 0;
        for k in 1..=block.len() {
            let apart = block.get(k).is_none_or(|r| {
                let previous = &block[k - 1];
                let gap = f64::from(r.top - previous.bottom);
                let h = f64::from(previous.height());
                column && level[i + k] && gap > CELL_GAP * h
                    || gap > 0.6 * h
                    || r.top < previous.top
            });
            if apart {
                out.push(Unit::new(&block[from..k], i + from));
                from = k;
            }
        }
        i += block.len();
    }
    out
}

fn same_height(a: &Placed, b: &Placed) -> bool {
    f64::from((a.top - b.top).abs()) < 0.6 * f64::from(a.height().max(b.height()))
}

/// The page cut at an empty stripe from top to bottom, when there is writing on both sides over at least `PART_HEIGHT`
/// of the page's height. The parts are read from the left.
fn parts(units: &[Rc<Unit>]) -> Vec<Units> {
    let mut by_left = units.to_vec();
    by_left.sort_by_key(|u| u.left);
    let tall = PART_HEIGHT * f64::from(height(units).max(1));
    let mut parts = Vec::new();
    let mut from = 0;
    let mut edge = i32::MIN;
    for (i, u) in by_left.iter().enumerate() {
        let (cur, rest) = (&by_left[from..i], &by_left[i..]);
        if !cur.is_empty()
            && u.left > edge + u.line_height()
            && f64::from(height(cur)) >= tall
            && f64::from(height(rest)) >= tall
            && !aligned(cur, rest, 0.6)
            && !aligned(rest, cur, 0.3)
        {
            parts.push(cur.to_vec());
            from = i;
        }
        edge = edge.max(u.right);
    }
    parts.push(by_left[from..].to_vec());
    parts
}

fn height(units: &[Rc<Unit>]) -> i32 {
    let top = units.iter().map(|u| u.top).min().unwrap_or(0);
    let bottom = units.iter().map(|u| u.bottom).max().unwrap_or(0);
    bottom - top
}

/// Most units of `side` begin at the height (`near`: part of a line) of a unit of `other`: the two are columns of one
/// table. A side of two columns or more is also matched with the lines inside the units of `other`.
fn aligned(side: &[Rc<Unit>], other: &[Rc<Unit>], near: f64) -> bool {
    let within = columns(side) >= 2;
    let n = side.iter().filter(|a| beside(a, other, near, within));
    n.count() * 2 > side.len()
}

/// A unit of `other` begins at the height of `a`; with `within` any line of it does.
fn beside(a: &Unit, other: &[Rc<Unit>], near: f64, within: bool) -> bool {
    let h = a.line_height();
    let at = |top: i32, height: i32, near: f64| {
        f64::from((a.top - top).abs()) < near * f64::from(h.max(height))
    };
    if within {
        let mut rows = other.iter().flat_map(|b| &b.rows);
        rows.any(|r| at(r.top, r.height(), near.min(LINE_NEAR)))
    } else {
        other.iter().any(|b| at(b.top, b.line_height(), near))
    }
}

/// How many places the units begin at, one line height apart or more.
fn columns(units: &[Rc<Unit>]) -> usize {
    let mut starts: Vec<i32> = Vec::new();
    for u in units {
        if !starts.iter().any(|s| (s - u.left).abs() <= u.line_height()) {
            starts.push(u.left);
        }
    }
    starts.len()
}

/// The units as the rows of a table, each row from the left; None when they are no table, or when its cells come row by
/// row already.
fn table(units: &[Rc<Unit>]) -> Option<Vec<Units>> {
    // with the blocks whole first: a cell of several lines, cut into its lines, goes back up to the next cell also in a
    // table read row by row
    let whole = self::units(&placed(&in_order(units)), false);
    if climbs(&whole) < 2 {
        if let Some(rows) = grid(&whole) {
            return (backwards(&whole, &rows) >= TABLE_ROWS).then_some(rows);
        }
    }
    if climbs(units) < 2 {
        return None;
    }
    grid(units)
}

/// How many rows were given with a cell after one on its right (a page askew, read by the height of its lines).
fn backwards(units: &[Rc<Unit>], rows: &[Units]) -> usize {
    let given = in_order(units);
    let has = |row: &Units, u: &Rc<Unit>| row.iter().any(|r| Rc::ptr_eq(r, u));
    let back = |row: &&Units| {
        given.windows(2).any(|p| {
            p[1].left < p[0].left - p[0].line_height() && has(row, &p[0]) && has(row, &p[1])
        })
    };
    rows.iter().filter(back).count()
}

fn in_order(units: &[Rc<Unit>]) -> Units {
    let mut given = units.to_vec();
    given.sort_by_key(|u| u.first);
    given
}

/// How often the units, read as given, go back up: at least twice in a table read column by column.
fn climbs(units: &[Rc<Unit>]) -> usize {
    let up = |p: &&[Rc<Unit>]| p[1].top < p[0].top - p[0].line_height();
    in_order(units).windows(2).filter(up).count()
}

/// The rows of a table, or None. A row begins with the highest unit left; the units whose top is within most of its
/// first line belong to it.
fn grid(units: &[Rc<Unit>]) -> Option<Vec<Units>> {
    if units.len() < 2 * TABLE_ROWS {
        return None;
    }
    let mut by_top = units.to_vec();
    by_top.sort_by_key(|u| u.top);
    let mut rows: Vec<Units> = Vec::new();
    for u in by_top {
        match rows.last_mut() {
            Some(last)
                if f64::from(u.top)
                    < f64::from(last[0].top) + 0.6 * f64::from(last[0].line_height()) =>
            {
                last.push(u);
            }
            _ => rows.push(vec![u]),
        }
    }
    rows.iter_mut().for_each(in_row);
    // the places where cells begin, and how many rows use each
    let mut starts: Vec<(i32, usize)> = Vec::new();
    let wide: Vec<&Units> = rows.iter().filter(|r| r.len() >= 2).collect();
    for u in wide.iter().copied().flatten() {
        match starts
            .iter_mut()
            .rev()
            .find(|s| (s.0 - u.left).abs() <= u.line_height())
        {
            Some(s) => s.1 += 1,
            None => starts.push((u.left, 1)),
        }
    }
    // most units stand in rows of two cells or more: two columns of running text meet only now and then
    let in_wide: usize = wide.iter().map(|r| r.len()).sum();
    if wide.len() < TABLE_ROWS || (in_wide as f64) < 0.7 * units.len() as f64 {
        return None;
    }
    let columns = starts.iter().filter(|s| s.1 >= TABLE_ROWS).count();
    (columns >= 2).then_some(rows)
}

/// A row of a table from the left; the units that begin at the same place (lines of one cell) from the top.
fn in_row(row: &mut Units) {
    row.sort_by_key(|u| u.left);
    let near = |a: &Rc<Unit>, b: &Rc<Unit>| b.left - a.left <= a.line_height();
    for cell in row.chunk_by_mut(near) {
        cell.sort_by_key(|u| u.top);
    }
}

/// The line runs down. Two characters one below the other are not twice as high as wide, so `vertical` does not say so.
fn down(l: &Line) -> bool {
    match &l.chars[..] {
        [a, b] if !l.vertical() => {
            b.top + b.bottom - a.top - a.bottom > 2 * (b.left + b.right - a.left - a.right).abs()
                && b.top > (a.top + a.bottom) / 2
        }
        _ => l.vertical(),
    }
}

/// On a page of vertical writing: a line that runs down, or of one character (the last of a sentence).
fn column(l: &Line) -> bool {
    !l.chars.is_empty() && (l.chars.len() == 1 || down(l))
}

/// Vertical writing: each line cut where it runs over a gap between tiers. A gap counts as one between tiers when it is
/// wider than half a character and at least half of the lines have it at the same height, or when no line covers half a
/// character of it. Tiers from the top, the lines of a tier from the right; lines that do not run down come before them
/// when they stand above them all, else after. None when that is the order they came in.
fn tiers(rows: &[Row]) -> Option<Vec<Row>> {
    let running = |r: &&Row| r.line.vertical() && r.line.chars.len() >= 2;
    let mut gaps: Vec<(i32, i32)> = Vec::new();
    for r in rows.iter().filter(running) {
        let size = (r.line.right - r.line.left).max(1);
        let wide =
            |p: &[Char]| (p[1].top - p[0].bottom > size / 2).then_some((p[0].bottom, p[1].top));
        gaps.extend(r.line.chars.windows(2).filter_map(wide));
    }
    let count = rows.iter().filter(running).count();
    if count < 2 {
        return None;
    }
    // the heights that no line covers over half a character (a recogniser that already cut the lines at the tiers)
    let mut by_top: Vec<&Line> = rows
        .iter()
        .map(|r| &*r.line)
        .filter(|l| column(l))
        .collect();
    let widths: i32 = by_top.iter().map(|l| (l.right - l.left).max(1)).sum();
    let size = widths / by_top.len() as i32;
    by_top.sort_by_key(|l| l.top);
    let mut cuts: Vec<i32> = Vec::new();
    let mut reach = by_top[0].bottom;
    for l in &by_top {
        if l.top - reach > size / 2 {
            cuts.push((reach + l.top) / 2);
        }
        reach = reach.max(l.bottom);
    }
    // and those that half of the lines leave empty
    for g in &gaps {
        let mid = (g.0 + g.1) / 2;
        let n = gaps.iter().filter(|h| h.0 <= mid && mid <= h.1).count();
        let known = cuts.iter().any(|c| (c - mid).abs() < g.1 - g.0);
        if n * 2 >= count && !known {
            cuts.push(mid);
        }
    }
    cuts.sort_unstable();
    let tier = |y: i32| cuts.iter().take_while(|c| y > **c).count();
    let mut tiers: Vec<Vec<Row>> = vec![Vec::new(); cuts.len() + 1];
    let (mut above, mut other) = (Vec::new(), Vec::new());
    for r in rows {
        let chars = &r.line.chars;
        if !column(&r.line) {
            let up = r.line.bottom <= by_top[0].top;
            if up { &mut above } else { &mut other }.push(r);
            continue;
        }
        for part in chars.chunk_by(|a, b| tier(a.bottom) == tier(b.top)) {
            tiers[tier(part[0].top)].push(piece(r, part));
        }
    }
    let mut out: Vec<Row> = Vec::new();
    let mut block = 0;
    let mut own = |r: &Row| {
        block += 1;
        r.within(block)
    };
    out.extend(above.into_iter().map(&mut own));
    for mut tier in tiers.into_iter().filter(|t| !t.is_empty()) {
        // where a column stands: the middle of its first character
        let across = |r: &Row| r.line.chars[0].left + r.line.chars[0].right;
        tier.sort_by_key(|r| std::cmp::Reverse(across(r)));
        let block = own(&tier[0]).block;
        out.extend(tier.iter().map(|r| r.within(block)));
    }
    out.extend(other.into_iter().map(&mut own));
    // one tier: only the order of the lines can be wrong
    (!cuts.is_empty() || !same_lines(rows, &out)).then_some(out)
}

/// Characters of a vertical line as a line of their own.
fn piece(r: &Row, part: &[Char]) -> Row {
    if part.len() == r.line.chars.len() {
        return r.clone();
    }
    let place = [
        part.iter().map(|c| c.left).min().unwrap_or(0),
        part.iter().map(|c| c.top).min().unwrap_or(0),
        part.iter().map(|c| c.right).max().unwrap_or(0),
        part.iter().map(|c| c.bottom).max().unwrap_or(0),
    ];
    let text: String = part.iter().map(|c| c.text.as_str()).collect();
    Row::new(r.block, Line::new(&text, place, part.to_vec()))
}
