//! The cells of a ruled table in a photo, so that the words of one cell are never joined to those of the next
//! (PhotoGrid.java). The lines may lean a little, be broken, or end before the edge of the picture.
use super::marks::after;
use super::order;
use super::{round, Char, Line, Row};
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// The paper beside a thin line.
const BESIDE: usize = 4;
/// A line leans at most this much (about 3.5 degrees).
const LEAN: f64 = 0.06;
const STEP: f64 = 0.0025;
/// A line runs over this share of the picture's width, or of its height.
const WIDE: f64 = 0.4;
const HIGH: f64 = 0.3;
/// The pieces a line is measured in.
const PIECES: usize = 48;
/// More lines than this are the pattern of a screen.
const MOST: usize = 80;
/// Counts beside a place that are looked at.
const AROUND: usize = 2;

/// A ruled line: `at + lean * along`; where it is drawn, in pieces of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub at: f64,
    pub lean: f64,
    pub length: usize,
    pub drawn: [bool; PIECES],
}

impl Rule {
    fn place(&self, along: f64) -> f64 {
        self.at + self.lean * along
    }

    fn middle(&self) -> f64 {
        self.place(self.length as f64 / 2.0)
    }

    /// Drawn here, or in a gap of the line: not where two cells are one.
    fn drawn_at(&self, along: f64) -> bool {
        let p = (along * PIECES as f64 / self.length as f64).floor();
        let p = p.clamp(0.0, (PIECES - 1) as f64) as usize;
        let before = self.drawn[..=p].iter().rev().position(|d| *d);
        let after = self.drawn[p..].iter().position(|d| *d);
        before.is_some_and(|b| b <= 1)
            || after.is_some_and(|a| a <= 1)
            || before.zip(after).is_some_and(|(b, a)| b + a <= 5)
    }

    fn from(&self) -> f64 {
        let first = self.drawn.iter().position(|d| *d).unwrap_or(PIECES);
        (first * self.length) as f64 / PIECES as f64
    }

    fn to(&self) -> f64 {
        let last = self.drawn.iter().rposition(|d| *d).map_or(0, |i| i + 1);
        (last * self.length) as f64 / PIECES as f64
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub across: Vec<Rule>,
    pub down: Vec<Rule>,
}

/// The picture as the lines along its rows (or its columns) are looked for: `along` a line, and `over` the lines.
struct View<'a> {
    grey: &'a [u8],
    length: usize,
    wide: usize,
    along: usize,
    over: usize,
    /// the picture's longer side
    side: usize,
}

impl View<'_> {
    fn at(&self, x: usize, y: usize) -> u8 {
        self.grey[y * self.over + x * self.along]
    }
}

/// `grey`: each pixel (0 dark .. 255 light), row by row.
pub fn find(grey: &[u8], w: usize, h: usize) -> Grid {
    if w < PIECES || h < PIECES || grey.len() < w * h {
        return Grid::default();
    }
    let side = w.max(h);
    let rows = View {
        grey,
        length: w,
        wide: h,
        along: 1,
        over: w,
        side,
    };
    let columns = View {
        grey,
        length: h,
        wide: w,
        along: w,
        over: 1,
        side,
    };
    let (across, down) = (rules(&rows, WIDE), rules(&columns, HIGH));
    if across.len() > MOST || down.len() > MOST {
        return Grid::default();
    }
    Grid { across, down }
}

/// The lines of the picture one way.
fn rules(v: &View, share: f64) -> Vec<Rule> {
    let mut dark = vec![false; v.length * v.wide];
    let mut points: Vec<(u32, u32)> = Vec::new();
    for y in 1..v.wide - 1 {
        let (above, below) = (y.saturating_sub(BESIDE), (y + BESIDE).min(v.wide - 1));
        for x in 0..v.length {
            let p = v.at(x, y);
            if p > v.at(x, y - 1) || p >= v.at(x, y + 1) {
                continue; // the darkest row of the stroke
            }
            if f64::from(p) >= 0.94 * f64::from(v.at(x, above).min(v.at(x, below))) {
                continue;
            }
            dark[y * v.length + x] = true;
            points.push((x as u32, y as u32));
        }
    }
    let margin = (LEAN * v.length as f64).ceil() as i32 + 1;
    let steps = round(LEAN / STEP);
    let (mut best, mut lean, mut counts) = (-1.0, 0.0, Vec::new());
    for k in 0..=2 * steps {
        // level first: of two as good the more level one
        let s = (k + 1) / 2 * if k % 2 == 0 { 1 } else { -1 };
        let mut c = vec![0i32; v.wide + 2 * margin as usize];
        for (x, y) in &points {
            let at = round(f64::from(*y) - f64::from(s) * STEP * f64::from(*x)) + margin;
            c[at as usize] += 1;
        }
        let long = c.iter().map(|n| f64::from(*n));
        let long = long.filter(|n| *n > 0.2 * v.length as f64);
        let sum = long.fold(0.0, |sum, n| sum + n * n);
        if sum > best {
            (best, lean, counts) = (sum, f64::from(s) * STEP, c);
        }
    }
    let seen = Seen {
        dark: &dark,
        counts: &counts,
        margin,
        lean,
        share,
        v,
    };
    let thick = (v.side / 200).max(6);
    let mut out = Vec::new();
    let mut i = AROUND;
    while i < counts.len() - AROUND {
        let from = i;
        let mut best: Option<(i32, Rule)> = None;
        while i < counts.len() - AROUND {
            let Some(rule) = seen.rule(i) else { break };
            if best.as_ref().is_none_or(|b| seen.near(i) > b.0) {
                best = Some((seen.near(i), rule));
            }
            i += 1;
        }
        // wider: the pattern of a screen
        out.extend(best.filter(|_| i - from <= 2 * thick).map(|b| b.1));
        i = i.max(from + 1);
    }
    clear(out, v)
}

/// Without the stripes of a screen, which are much paler than the lines of its table.
fn clear(rules: Vec<Rule>, v: &View) -> Vec<Rule> {
    let depth: Vec<i32> = rules.iter().map(|r| depth(r, v)).collect();
    let mut sorted = depth.clone();
    sorted.sort_unstable();
    // the fourth clearest: one very dark line (the edge of a window) does not make the others pale
    let clearest = sorted.get(sorted.len().saturating_sub(4)).copied();
    let least = 0.4 * f64::from(clearest.unwrap_or(0));
    let kept = rules.into_iter().zip(depth);
    kept.filter(|(_, d)| f64::from(*d) >= least)
        .map(|(r, _)| r)
        .collect()
}

/// How much darker the line is than the paper beside it, in the palest quarter: writing on a stripe is dark in places.
fn depth(r: &Rule, v: &View) -> i32 {
    let mut of = Vec::new();
    for x in (0..r.length)
        .step_by(3)
        .filter(|x| r.drawn[x * PIECES / r.length])
    {
        let y = round(r.place(x as f64));
        let off = BESIDE + 2;
        let Some(y) = usize::try_from(y)
            .ok()
            .filter(|y| *y >= off && y + off < v.wide)
        else {
            continue;
        };
        let dark = (y - 2..=y + 2).map(|y| v.at(x, y)).min().unwrap_or(255);
        let paper = v.at(x, y - off).min(v.at(x, y + off));
        of.push(i32::from(paper) - i32::from(dark));
    }
    of.sort_unstable();
    of.get(of.len() / 4).copied().unwrap_or(0)
}

/// The dark points of the picture, counted along the way its lines lean.
struct Seen<'a> {
    dark: &'a [bool],
    counts: &'a [i32],
    margin: i32,
    lean: f64,
    share: f64,
    v: &'a View<'a>,
}

impl Seen<'_> {
    fn around(&self, i: usize) -> &[i32] {
        &self.counts[i - AROUND..=i + AROUND]
    }

    fn near(&self, i: usize) -> i32 {
        self.around(i)
            .iter()
            .zip([1, 2, 3, 2, 1])
            .map(|(c, n)| c * n)
            .sum()
    }

    /// The line at this place: dark over most of enough pieces in a row. Writing is not: there are gaps between its
    /// strokes.
    fn rule(&self, i: usize) -> Option<Rule> {
        let length = self.v.length;
        if f64::from(self.around(i).iter().sum::<i32>()) < self.share * length as f64 / 2.0 {
            return None;
        }
        let at = i as i32 - self.margin;
        let (mut dark, mut of) = ([0; PIECES], [0; PIECES]);
        for x in 0..length {
            let p = x * PIECES / length;
            let y = round(f64::from(at) + self.lean * x as f64);
            of[p] += 1;
            let mut near = (y - 2..=y + 2).filter_map(|y| usize::try_from(y).ok());
            if near.any(|y| y < self.v.wide && self.dark[y * length + x]) {
                dark[p] += 1;
            }
        }
        let drawn = std::array::from_fn(|p| f64::from(dark[p]) >= 0.7 * f64::from(of[p]));
        let (mut run, mut longest, mut gap, mut all) = (0, 0, 0, 0);
        for d in drawn {
            if d {
                run += gap + 1;
                gap = 0;
                all += 1;
            } else if run > 0 {
                gap += 1;
                if gap > 3 {
                    (run, gap) = (0, 0); // a short break does not end it
                }
            }
            longest = longest.max(run);
        }
        let long = f64::from(longest);
        let line = long >= self.share * PIECES as f64 && f64::from(all) >= 0.75 * long;
        line.then_some(Rule {
            at: f64::from(at),
            lean: self.lean,
            length,
            drawn,
        })
    }
}

/// A line of writing (or its piece in one cell), with the cell it is in.
#[derive(Clone)]
struct Placed {
    row: Row,
    height: f64,
    /// where it would stand if the lines did not lean
    level_x: f64,
    level_y: f64,
    band: i32,
    column: i32,
}

/// The rows of a table cell by cell.
pub struct Cells {
    pub rows: Vec<Row>,
    /// for each block in the table: the entry it is in, its column
    pub cells: BTreeMap<i32, (i32, i32)>,
}

impl Grid {
    fn table(&self) -> bool {
        let (a, d) = (self.across.len(), self.down.len());
        a >= 2 && d >= 2 && a + d >= 5
    }

    /// The rows cell by cell: the cells of a band from the left, the bands from the top; what stands above or left of
    /// the table before it, the rest after it. Rows of two cells are never in one block. None when the lines make no
    /// table of these words. `scale`: from a place in the photo to one in the picture that was measured.
    pub fn order(&self, rows: &[Row], scale: f64) -> Option<Cells> {
        if !self.table() || rows.iter().filter(|r| r.line.vertical()).count() * 2 > rows.len() {
            return None;
        }
        let least = |of: &mut dyn Iterator<Item = f64>| of.fold(1e9, f64::min);
        let most = |of: &mut dyn Iterator<Item = f64>| of.fold(0.0, f64::max);
        let (across, down) = (&self.across, &self.down);
        let left = least(&mut across.iter().map(Rule::from));
        let right = most(&mut across.iter().map(Rule::to));
        let top = least(
            &mut across
                .iter()
                .map(Rule::middle)
                .chain(down.iter().map(Rule::from)),
        );
        let bottom = most(
            &mut across
                .iter()
                .map(Rule::middle)
                .chain(down.iter().map(Rule::to)),
        );
        let mut around: [Vec<Row>; 4] = Default::default();
        let mut bands: BTreeMap<i32, Vec<Placed>> = BTreeMap::new();
        for row in rows.iter().flat_map(|r| self.cut(r, scale)) {
            let p = self.place(row, scale);
            let side = if p.level_x < left {
                1
            } else if p.level_x > right {
                2
            } else if p.level_y < top {
                0
            } else if p.level_y > bottom {
                3
            } else {
                bands.entry(p.band).or_default().push(p);
                continue;
            };
            around[side].push(p.row);
        }
        let inside: usize = bands.values().map(Vec::len).sum();
        let filled = bands.values().filter(|b| columns(b).len() >= 2).count();
        if filled < 2 || inside * 2 < rows.len() {
            return None;
        }
        let mut out = Cells {
            rows: Vec::new(),
            cells: BTreeMap::new(),
        };
        let mut block = 0;
        out.add(&around[0], &mut block);
        out.add(&around[1], &mut block);
        for (number, entry) in (0..).zip(bands.into_values().flat_map(entries)) {
            for (column, cell) in columns(&entry) {
                let before = block;
                out.add(&cell, &mut block);
                out.cells
                    .extend((before + 1..=block).map(|b| (b, (number, column))));
            }
        }
        out.add(&around[2], &mut block);
        out.add(&around[3], &mut block);
        Some(out)
    }

    fn place(&self, row: Row, scale: f64) -> Placed {
        let l = &row.line;
        let x = f64::from(l.left + l.right) / 2.0 * scale;
        let y = f64::from(l.top + l.bottom) / 2.0 * scale;
        let (across, down) = (&self.across[0], &self.down[0]);
        // before the first line (-1): the edge of the photo is the edge of the table
        let last = |rules: &[Rule], along: f64, at: f64| {
            let passed = |r: &Rule| r.place(along) <= at && r.drawn_at(along);
            rules.iter().rposition(passed).map_or(-1, |i| i as i32)
        };
        Placed {
            height: f64::from(l.size()) * scale,
            level_x: x - down.lean * (y - down.length as f64 / 2.0),
            level_y: y - across.lean * (x - across.length as f64 / 2.0),
            band: last(&self.across, x, y),
            column: last(&self.down, y, x),
            row,
        }
    }

    /// The row cut where a line down runs between two of its characters. A line through a character is not one.
    fn cut(&self, row: &Row, scale: f64) -> Vec<Row> {
        let line = &row.line;
        let n = line.chars.len();
        let y = f64::from(line.top + line.bottom) / 2.0 * scale;
        let drawn = |r: &&Rule| !line.vertical() && r.drawn_at(y);
        let places: Vec<f64> = self
            .down
            .iter()
            .filter(drawn)
            .map(|r| r.place(y) / scale)
            .collect();
        let between = |x: f64, a: &Char, b: &Char| {
            let slack = 0.3 * f64::from((a.right - a.left).min(b.right - b.left).max(1));
            x >= f64::from(a.right) - slack
                && x <= f64::from(b.left) + slack
                && x > f64::from(a.left + a.right) / 2.0
                && x < f64::from(b.left + b.right) / 2.0
        };
        let same = |a: &Char, b: &Char| !places.iter().any(|x| between(*x, a, b));
        let mut out = Vec::new();
        let (mut from, mut at) = (0, 0);
        for part in line.chars.chunk_by(same) {
            if part.len() == n {
                break;
            }
            from += part.len();
            let stop = after(&line.text, part, at);
            let text = &line.text[at..if from == n { line.text.len() } else { stop }];
            let place = [
                part[0].left,
                part.iter().map(|c| c.top).min().unwrap_or(0),
                part[part.len() - 1].right,
                part.iter().map(|c| c.bottom).max().unwrap_or(0).max(0),
            ];
            let piece = Line::new(text, place, part.to_vec()).with(line.corners);
            out.push(Row::new(row.block, piece));
            at = stop;
        }
        if out.is_empty() {
            out.push(row.clone());
        }
        out
    }
}

impl Cells {
    /// What is in one cell, or beside the table, in the order `order::order` gives it.
    fn add(&mut self, rows: &[Row], block: &mut i32) {
        let ordered = order::order(rows).unwrap_or_else(|| rows.to_vec());
        for of in ordered.chunk_by(|a, b| a.block == b.block) {
            *block += 1;
            self.rows.extend(of.iter().map(|r| r.within(*block)));
        }
    }
}

fn columns(band: &[Placed]) -> BTreeMap<i32, Vec<Row>> {
    let mut out: BTreeMap<i32, Vec<Row>> = BTreeMap::new();
    for p in band {
        out.entry(p.column).or_default().push(p.row.clone());
    }
    out
}

/// 13:30, 12/29 13:30
fn time(text: &str) -> bool {
    static R: LazyLock<Regex> =
        LazyLock::new(|| j::full(r"(\d{1,2}[/／月]\d{1,2}日?)?\d{1,2}[:：]\d{2}"));
    j::is_match(&R, &text.replace(' ', ""))
}

/// A band cut where a new time begins: the line between two entries was not found. Only when one column holds nothing
/// but times and the first stands level with the first line of its entry (not in the middle of a high cell).
fn entries(band: Vec<Placed>) -> Vec<Vec<Placed>> {
    let mut columns: BTreeMap<i32, Vec<&Placed>> = BTreeMap::new();
    for p in &band {
        columns.entry(p.column).or_default().push(p);
    }
    let times = |c: &&mut Vec<&Placed>| c.len() >= 2 && c.iter().all(|p| time(&p.row.line.text));
    if columns.len() < 2 {
        return vec![band];
    }
    let Some(by_top) = columns.values_mut().find(times) else {
        return vec![band];
    };
    by_top.sort_by(|a, b| a.level_y.total_cmp(&b.level_y));
    let top = band.iter().map(|p| p.level_y).fold(1e9, f64::min);
    let size = by_top[1].level_y - by_top[0].level_y;
    let half = (size / 2.0).min(by_top[0].height * 0.6);
    if by_top[0].level_y - top > half {
        return vec![band];
    }
    let starts: Vec<f64> = by_top.iter().map(|p| p.level_y - half).collect();
    let mut out = vec![Vec::new(); starts.len()];
    for p in band {
        let begun = |s: &f64| p.level_y >= *s;
        let at = starts[1..].iter().rposition(begun).map_or(0, |i| i + 1);
        out[at].push(p);
    }
    out
}
