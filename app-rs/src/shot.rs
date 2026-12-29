//! The tables of a screen shot. A program draws its lines exactly: however pale one is, it
//! changes the colour at one single row or column all along. So rows are found that evened
//! print (`page::tables`) loses, and each row gets the columns it has itself: in a record
//! program a long note begins where another row has its values.
use crate::overlay::Picture;
use crate::page::{runs, Rules};

/// How much one colour differs from the next across a line. White beside (244, 246, 250) counts.
const STEP: u8 = 5;

struct Shot<'a> {
    p: &'a Picture,
}

type Span = (usize, usize);

impl Shot<'_> {
    fn differ(&self, a: (usize, usize), b: (usize, usize)) -> bool {
        let at = |(x, y): (usize, usize)| &self.p.px[4 * (y * self.p.w + x)..][..3];
        at(a).iter().zip(at(b)).any(|(a, b)| a.abs_diff(*b) >= STEP)
    }

    /// The long lines across: place and extent. A stroke of print may
    /// break one for `gap` (tables side by side are further apart); its parts may stand up to two
    /// rows apart.
    fn across(&self, letter: f32) -> Vec<(usize, Span)> {
        let (gap, least) = ((0.5 * letter) as usize, (10.0 * letter) as usize);
        let mut out: Vec<(usize, Span)> = Vec::new();
        let own = |y: usize| {
            runs(self.p.w, |x| self.differ((x, y), (x, y - 1)))
                .into_iter()
                // letters of one height begin at one row too, but no stroke is so long
                .filter(|r| (r.1 - r.0) as f32 >= 1.5 * letter)
                .collect::<Vec<Span>>()
        };
        let rows: Vec<Vec<Span>> = (0..self.p.h)
            .map(|y| if y == 0 { Vec::new() } else { own(y) })
            .collect();
        for y in 1..self.p.h {
            if rows[y].is_empty() {
                continue;
            }
            let mut all: Vec<Span> = rows[y..(y + 3).min(self.p.h)].concat();
            all.sort_unstable();
            let mut line: Vec<(Span, usize)> = Vec::new();
            for r in all {
                match line.last_mut() {
                    Some((l, n)) if r.0 <= l.1 + gap => {
                        *n += (r.1 + 1).saturating_sub(r.0.max(l.1 + 1));
                        l.1 = l.1.max(r.1);
                    }
                    _ => line.push((r, r.1 + 1 - r.0)),
                }
            }
            for (l, n) in line {
                let long = l.1 + 1 - l.0;
                if long < least || 10 * n < 8 * long {
                    continue;
                }
                let same = |o: &&mut (usize, Span)| {
                    y <= o.0 + 3 && o.1 .0.abs_diff(l.0) <= gap && o.1 .1.abs_diff(l.1) <= gap
                };
                match out.iter_mut().rev().take(8).find(same) {
                    Some(o) => o.1 = (o.1 .0.min(l.0), o.1 .1.max(l.1)),
                    None => out.push((y, l)),
                }
            }
        }
        out
    }

    /// The upright lines and sides of coloured fields that run through all of the rows `y`.
    fn down(&self, x: Span, y: Span) -> Vec<usize> {
        let (from, to) = (y.0 + 2, y.1.saturating_sub(2));
        if to <= from + 4 {
            return Vec::new();
        }
        let least = 95 * (to - from) / 100;
        let on = |x: usize| {
            (from..to)
                .filter(|&y| self.differ((x, y), (x - 1, y)))
                .count()
                >= least
        };
        let all = runs(x.1 - x.0, |i| x.0 + i > 0 && on(x.0 + i));
        all.into_iter().map(|r| x.0 + r.0).collect()
    }

    /// No print within `free` dots of the column `x` on both sides together: a note that runs
    /// over the place of a column is one text.
    fn is_free(&self, x: usize, y: Span, free: usize) -> bool {
        let (from, to) = (y.0 + 2, y.1.saturating_sub(2));
        let plain = |x: usize| (from + 1..to).all(|y| !self.differ((x, y), (x, y - 1)));
        let left = (1..=free).take_while(|d| x > *d && plain(x - d)).count();
        let right = (1..=free)
            .take_while(|d| x + d < self.p.w && plain(x + d))
            .count();
        left + right >= free
    }
}

/// Tables of three rows and more, from the left where they stand side by side: for each run of
/// rows with the same columns its lines. Empty where there are none (`page::grids` looks then).
pub fn tables(p: &Picture, letter: f32) -> Vec<Rules> {
    // the finer reader's places are up to twice as high as the print
    let small = with_letters(p, 0.55 * letter);
    let own = with_letters(p, letter);
    let cells = |t: &[Rules]| -> usize {
        let of = |r: &Rules| (r.across.len() - 1) * (r.down.len() - 1);
        t.iter().map(of).sum()
    };
    match cells(&small) > cells(&own) {
        true => small,
        false => own,
    }
}

fn with_letters(p: &Picture, letter: f32) -> Vec<Rules> {
    if letter < 4.0 || p.w < 200 || p.h < 200 {
        return Vec::new();
    }
    let shot = Shot { p };
    let near = letter as usize;
    // lines of one width under each other
    let mut found: Vec<(Span, Vec<usize>)> = Vec::new();
    for (y, l) in shot.across(letter) {
        // the window's own
        if 100 * (l.1 - l.0) >= 97 * p.w {
            continue;
        }
        let same = |t: &&mut (Span, Vec<usize>)| {
            t.0 .0.abs_diff(l.0) <= near && t.0 .1.abs_diff(l.1) <= near
        };
        match found.iter_mut().find(same) {
            Some(t) => {
                t.0 = (t.0 .0.min(l.0), t.0 .1.max(l.1));
                t.1.push(y);
            }
            None => found.push((l, vec![y])),
        }
    }
    // a name beside several rows: the lines between those begin at the next column
    let parts: Vec<(Span, Vec<usize>)> = found.clone();
    for (x, ys) in &mut found {
        for (o, more) in &parts {
            let wide = 2 * (o.1 - o.0) >= x.1 - x.0;
            if o.0 > x.0 + near && o.1.abs_diff(x.1) <= near && wide {
                let (top, end) = (ys[0], ys[ys.len() - 1]);
                ys.extend(more.iter().filter(|y| **y > top && **y < end));
            }
        }
        ys.sort_unstable();
    }
    let mut out: Vec<(Span, usize, Vec<Rules>)> = Vec::new();
    for (x, mut ys) in found {
        // both edges of a line, a bevel
        ys.dedup_by(|b, a| (*b - *a) as f32 <= 0.7 * letter);
        if ys.len() < 4 {
            continue;
        }
        let bands: Vec<Span> = ys.windows(2).map(|w| (w[0], w[1])).collect();
        let own: Vec<Vec<usize>> = bands.iter().map(|b| shot.down(x, *b)).collect();
        // columns: those of the heading, or of more than half of the rows
        let mut all: Vec<usize> = own.concat();
        all.sort_unstable();
        all.dedup_by(|b, a| *b - *a <= 3);
        let heading = &own[..own.len().min(3)];
        let is_column = |c: &usize| {
            let has = |o: &Vec<usize>| o.iter().any(|v| v.abs_diff(*c) <= 3);
            heading.iter().any(has) || 2 * own.iter().filter(|o| has(o)).count() > own.len()
        };
        all.retain(is_column);
        let mut rows: Vec<Rules> = Vec::new();
        for (b, own) in bands.iter().zip(&own) {
            let mut cols: Vec<usize> = all
                .iter()
                .copied()
                .filter(|c| shot.is_free(*c, *b, near / 2))
                .chain(own.iter().copied())
                .collect();
            cols.sort_unstable();
            cols.retain(|c| *c > x.0 + near && c + near < x.1);
            // a bar of colour is no column
            cols.dedup_by(|b, a| (*b - *a) as f32 <= 1.2 * letter);
            let mut down = vec![x.0 as f32];
            down.extend(cols.iter().map(|c| *c as f32));
            down.push(x.1 as f32 + 1.0);
            let (top, end) = (b.0 as f32, b.1 as f32);
            match rows.last_mut() {
                Some(r)
                    if r.down.len() == down.len()
                        && r.down.iter().zip(&down).all(|(a, b)| (a - b).abs() <= 3.0) =>
                {
                    r.across.push(end)
                }
                _ => rows.push(Rules {
                    across: vec![top, end],
                    down,
                }),
            }
        }
        // a list or a row of fields is no table
        if rows.iter().filter(|r| r.down.len() > 2).count() == 0 {
            continue;
        }
        out.push((x, ys[0], rows));
    }
    // a frame within a table, or around one
    let all: Vec<(Span, usize, usize)> = out.iter().map(|t| (t.0, t.1, t.2.len())).collect();
    out.retain(|t| {
        let within = |o: &(Span, usize, usize)| {
            o.0 != t.0 && o.0 .0 <= t.0 .0 + near && o.0 .1 + near >= t.0 .1 && o.1 <= t.1
        };
        !all.iter().any(within)
    });
    out.sort_by_key(|t| t.0 .0);
    out.into_iter().flat_map(|t| t.2).collect()
}
