//! A page or a screen photographed from the side, made straight. The points it goes by are
//! found in each picture: the ruled lines (of a table, a notebook), the lines of print, and
//! their starts, which stand below each other as Japanese is written from the left. First one projective
//! transform (lines level, columns upright), then a smooth map of what is left (a curled
//! page). Without enough points it does less, or nothing.
use crate::overlay::Picture;
use crate::page::{runs, Gray, Read};
use crate::paste::Boxed;

type V = [f32; 3];

/// Points along one line that should be level (or upright), from one end to the other.
#[derive(Clone, Debug)]
struct Line {
    at: Vec<(f32, f32)>,
}

impl Line {
    /// v = slope * u + start, by least squares; u along the line
    fn fit(&self) -> (f32, f32) {
        let n = self.at.len() as f32;
        let mu = self.at.iter().map(|p| p.0).sum::<f32>() / n;
        let mv = self.at.iter().map(|p| p.1).sum::<f32>() / n;
        let uu: f32 = self.at.iter().map(|p| (p.0 - mu).powi(2)).sum();
        let uv: f32 = self.at.iter().map(|p| (p.0 - mu) * (p.1 - mv)).sum();
        let m = uv / uu.max(1e-9);
        (m, mv - m * mu)
    }

    fn long(&self) -> f32 {
        match (self.at.first(), self.at.last()) {
            (Some(a), Some(b)) => (b.0 - a.0).abs(),
            _ => 0.0,
        }
    }
}

/// The ruled lines along the rows of `ink` (`w` wide), even when they climb or fall: strips of
/// `strip` pixels that are dark from end to end, joined to chains.
fn chains(ink: &[bool], w: usize, strip: usize) -> Vec<Line> {
    let h = ink.len() / w.max(1);
    let mut open: Vec<Line> = Vec::new();
    let mut done: Vec<Line> = Vec::new();
    for s in 0..w / strip {
        let x0 = s * strip;
        let mid = x0 as f32 + strip as f32 / 2.0;
        // the rows of this strip with a stroke through nearly all of it; a sloping line
        // changes its row on the way, so two rows together
        let mut hits: Vec<(f32, f32)> = Vec::new(); // middle, height
        let mut y = 0;
        while y + 1 < h {
            let full = |y: usize| {
                let n = (x0..x0 + strip)
                    .filter(|x| ink[y * w + x] || ink[(y + 1) * w + x])
                    .count();
                10 * n >= 9 * strip
            };
            let from = y;
            while y + 1 < h && full(y) {
                y += 1;
            }
            if y > from {
                hits.push(((from + y) as f32 / 2.0, (y - from) as f32));
            }
            y += 1;
        }
        hits.retain(|t| t.1 <= strip as f32 / 2.0);
        let mut next = Vec::new();
        for mut l in open {
            let &(u, v) = &l.at[l.at.len() - 1];
            // one strip may be missing where lines cross
            let reach = 0.35 * (mid - u);
            let best = hits
                .iter()
                .map(|t| t.0)
                .filter(|t| (t - v).abs() <= reach.max(2.0))
                .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()));
            match best {
                Some(t) => {
                    hits.retain(|k| k.0 != t);
                    l.at.push((mid, t));
                    next.push(l);
                }
                None if mid - u < 2.5 * strip as f32 => next.push(l),
                None => done.push(l),
            }
        }
        next.extend(hits.into_iter().map(|t| Line {
            at: vec![(mid, t.0)],
        }));
        open = next;
    }
    done.extend(open);
    done.retain(|l| l.at.len() >= 5 && l.long() > 0.2 * w as f32);
    done
}

/// The picture without the ruled lines along its rows, level or climbing; `h`: the height of
/// the print. A letter that crosses one keeps its strokes.
pub fn without_lines(g: &Gray, h: f32) -> Gray {
    let ink: Vec<bool> = g.px.iter().map(|&p| p < 200).collect();
    let strip = (1.2 * h).max(12.0);
    let thin = 3.max((0.15 * h) as usize);
    let mut out = g.clone();
    for l in chains(&ink, g.w, strip as usize) {
        for p in l.at.windows(2) {
            let slope = (p[1].1 - p[0].1) / (p[1].0 - p[0].0);
            // the ends reach a strip and a half further
            let first = p[0] == l.at[0];
            let last = p[1] == l.at[l.at.len() - 1];
            let from = p[0].0 - if first { 1.5 * strip } else { 0.0 };
            let to = p[1].0 + if last { 1.5 * strip } else { 0.0 };
            for x in from.max(0.0) as usize..(to as usize + 1).min(g.w) {
                let y = p[0].1 + slope * (x as f32 - p[0].0);
                let rows = (y - 3.0).max(0.0) as usize..((y + 4.0).max(0.0) as usize).min(g.h);
                let on = |y: usize| ink[y * g.w + x];
                for (a, b) in runs(g.h, on) {
                    if b + 1 - a <= thin && rows.contains(&((a + b) / 2)) {
                        // with the soft edge of the line
                        for y in a.saturating_sub(1)..(b + 2).min(g.h) {
                            out.px[y * g.w + x] = 255;
                        }
                    }
                }
            }
        }
    }
    out
}

/// Lines of print that begin below each other: upright lines (y, x). `starts`: (y, x).
fn margins(mut starts: Vec<(f32, f32)>, near: f32, least: f32) -> Vec<Line> {
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    while out.len() < 4 {
        let mut best: Vec<(f32, f32)> = Vec::new();
        for (i, a) in starts.iter().enumerate() {
            for b in &starts[i + 1..] {
                let m = (b.1 - a.1) / (b.0 - a.0).max(1.0);
                if b.0 - a.0 < least || m.abs() > 0.35 {
                    continue;
                }
                let on = |p: &&(f32, f32)| (p.1 - a.1 - m * (p.0 - a.0)).abs() < near;
                let own: Vec<_> = starts.iter().filter(on).copied().collect();
                if own.len() > best.len() {
                    best = own;
                }
            }
        }
        if best.len() < 5 {
            break;
        }
        starts.retain(|p| !best.contains(p));
        out.push(Line { at: best });
    }
    out
}

/// The point all lines run to (at infinity: they are parallel), of lines a*x + b*y + c = 0.
fn meeting(lines: &[(V, f32)]) -> V {
    let mut a = [[0.0f32; 3]; 3];
    for (l, weight) in lines {
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += weight * l[i] * l[j];
            }
        }
    }
    // the smallest eigenvector, by Jacobi's turns
    let mut e = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0f32]];
    for _ in 0..20 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-12 {
                continue;
            }
            let t = 0.5 * (2.0 * a[p][q]).atan2(a[q][q] - a[p][p]);
            let (s, c) = t.sin_cos();
            for row in a.iter_mut().chain(e.iter_mut()) {
                let (x, y) = (row[p], row[q]);
                (row[p], row[q]) = (c * x - s * y, s * x + c * y);
            }
            let (x, y) = (a[p], a[q]);
            a[p] = [0, 1, 2].map(|k| c * x[k] - s * y[k]);
            a[q] = [0, 1, 2].map(|k| s * x[k] + c * y[k]);
        }
    }
    let i = (0..3)
        .min_by(|&i, &j| a[i][i].total_cmp(&a[j][j]))
        .unwrap_or(0);
    [e[0][i], e[1][i], e[2][i]]
}

/// Where lines that should be level go: (rise per step, change of size per step), in units of
/// half the picture; `lines` as v = slope * u + start.
fn direction(lines: &[Line], least: usize) -> Option<(f32, f32)> {
    let mut all: Vec<(f32, f32, f32)> = lines
        .iter()
        .map(|l| {
            let (m, c) = l.fit();
            (m, c, l.long())
        })
        .collect();
    let slope = |all: &[(f32, f32, f32)]| {
        let mut m: Vec<f32> = all.iter().map(|l| l.0).collect();
        m.sort_by(f32::total_cmp);
        m.get(m.len() / 2).copied()
    };
    let middle = slope(&all)?;
    if all.len() < least {
        return None;
    }
    let mut way = (middle, 0.0);
    for _ in 0..3 {
        let c = |f: fn(f32, f32) -> f32, from: f32| all.iter().map(|l| l.1).fold(from, f);
        if all.len() < least + 1 || c(f32::max, f32::MIN) - c(f32::min, f32::MAX) < 0.35 {
            // too near together to tell how they converge
            return Some((slope(&all)?, 0.0));
        }
        let eq: Vec<(V, f32)> = all.iter().map(|l| ([l.0, -1.0, l.1], l.2)).collect();
        let v = meeting(&eq);
        if v[0].abs() < 1e-3 {
            return None;
        }
        way = (v[1] / v[0], v[2] / v[0]);
        // without the lines that go another way: underlines, slanted headings, a photo
        let off = |l: &(f32, f32, f32)| (l.0 - way.0 + l.1 * way.1).abs();
        let mut o: Vec<f32> = all.iter().map(off).collect();
        o.sort_by(f32::total_cmp);
        let most = (3.0 * o[o.len() / 2]).max(0.004);
        all.retain(|l| off(l) <= most);
    }
    Some(way)
}

/// How to take a place in the straight picture back to the one that was photographed.
#[derive(Debug, Clone)]
pub struct Warp {
    // the picture's middle and half its longer side
    mid: (f32, f32),
    half: f32,
    across: (f32, f32),
    down: (f32, f32),
    /// the straight picture: its first corner (in halves) and its size
    from: (f32, f32),
    pub w: usize,
    pub h: usize,
    /// what is left after that: rows of offsets every `STEP` pixels
    map: Vec<f32>,
}

const STEP: usize = 16;

impl Warp {
    /// The straight picture's place for one in the photo (both in halves from the middle).
    fn straight(&self, x: f32, y: f32) -> (f32, f32) {
        // x = (X + Y*d) / (1 + X*a1 + Y*d1), y = (X*a + Y) / (the same)
        let ((a, a1), (d, d1)) = (self.across, self.down);
        let (p, q, r, s) = (1.0 - x * a1, d - x * d1, a - y * a1, 1.0 - y * d1);
        let det = p * s - q * r;
        ((x * s - y * q) / det, (y * p - x * r) / det)
    }

    fn photo(&self, x: f32, y: f32) -> (f32, f32) {
        let ((a, a1), (d, d1)) = (self.across, self.down);
        let z = 1.0 + x * a1 + y * d1;
        ((x + y * d) / z, (x * a + y) / z)
    }

    fn left_over(&self, x: usize, y: usize) -> f32 {
        if self.map.is_empty() {
            return 0.0;
        }
        let cols = self.w / STEP + 2;
        let (cx, cy) = (x / STEP, y / STEP);
        let (fx, fy) = (
            (x % STEP) as f32 / STEP as f32,
            (y % STEP) as f32 / STEP as f32,
        );
        let at = |x: usize, y: usize| self.map[y * cols + x];
        let row = |y: usize| at(cx, y) * (1.0 - fx) + at(cx + 1, y) * fx;
        row(cy) * (1.0 - fy) + row(cy + 1) * fy
    }

    /// The picture made straight; beyond its edges it goes on in the colour of the edge.
    pub fn apply(&self, p: &Picture) -> Picture {
        let mut px = Vec::with_capacity(4 * self.w * self.h);
        let edge = |v: f32, most: usize| v.clamp(0.0, most as f32 - 1.001);
        for y in 0..self.h {
            for x in 0..self.w {
                let v = y as f32 + self.left_over(x, y);
                let (a, b) = self.photo(
                    self.from.0 + x as f32 / self.half,
                    self.from.1 + v / self.half,
                );
                let a = edge(self.mid.0 + a * self.half, p.w);
                let b = edge(self.mid.1 + b * self.half, p.h);
                let (ax, by) = (a as usize, b as usize);
                let (fx, fy) = (a - ax as f32, b - by as f32);
                let i = 4 * (by * p.w + ax);
                for c in 0..4 {
                    let of =
                        |i: usize| p.px[i + c] as f32 * (1.0 - fx) + p.px[i + 4 + c] as f32 * fx;
                    px.push((of(i) * (1.0 - fy) + of(i + 4 * p.w) * fy + 0.5) as u8);
                }
            }
        }
        Picture {
            w: self.w,
            h: self.h,
            px,
        }
    }
}

fn mid(b: &Boxed) -> (f32, f32) {
    (b.x + b.w / 2.0, b.y + b.h / 2.0)
}

/// How to make the picture straight; None: it is, or there is too little to go by.
/// `flat`: its paper made white (`Gray::flat`), `read`: its words, in its places.
pub fn find(flat: &Gray, read: &Read) -> Option<Warp> {
    /// lines of a light colour are darker than this
    const PALE: u8 = 222;
    let h = read.word_height();
    if flat.w < 64 || flat.h < 64 || h < 4.0 {
        return None;
    }
    let half = flat.w.max(flat.h) as f32 / 2.0;
    let middle = (flat.w as f32 / 2.0, flat.h as f32 / 2.0);
    let ink: Vec<bool> = flat.px.iter().map(|&p| p < PALE).collect();
    let strip = (1.2 * h).max(12.0) as usize;
    let mut level = chains(&ink, flat.w, strip);
    let turned: Vec<bool> = (0..flat.w)
        .flat_map(|x| (0..flat.h).map(move |y| (x, y)))
        .map(|(x, y)| ink[y * flat.w + x])
        .collect();
    let mut upright = chains(&turned, flat.h, strip);
    let starts = read.lines.iter().filter(|l| l.len() >= 2);
    let starts = starts.map(|l| (mid(&l[0]).1, l[0].x)).collect();
    upright.extend(margins(starts, 0.3 * h, 0.3 * flat.h as f32));
    let print = read.lines.iter().filter(|l| l.len() >= 4).map(|l| Line {
        // low signs (ー 。) do not count: only words nearly as high as the line
        at: l.iter().filter(|w| w.h > 0.7 * h).map(mid).collect(),
    });
    level.extend(print.filter(|l| l.at.len() >= 4 && l.long() > 5.0 * h));
    let to_halves = |l: &mut Line, m: (f32, f32)| {
        let one = |p: &(f32, f32)| ((p.0 - m.0) / half, (p.1 - m.1) / half);
        l.at = l.at.iter().map(one).collect();
    };
    level.iter_mut().for_each(|l| to_halves(l, middle));
    upright
        .iter_mut()
        .for_each(|l| to_halves(l, (middle.1, middle.0)));

    let across = direction(&level, 3)?;
    // without upright lines: at right angles to the level ones
    let square = -across.0;
    let down = direction(&upright, 2).unwrap_or_else(|| match upright.first().map(Line::fit) {
        // one margin only: the middle of the page is taken to stand square
        Some((m, c)) if c.abs() > 0.3 => (square, (square - m) / c),
        _ => (square, 0.0),
    });
    if [across.0, across.1, down.0, down.1]
        .iter()
        .any(|v| v.abs() > 0.4)
    {
        return None;
    }
    let mut warp = Warp {
        mid: middle,
        half,
        across,
        down,
        from: (0.0, 0.0),
        w: 0,
        h: 0,
        map: Vec::new(),
    };
    let (cw, ch) = (middle.0 / half, middle.1 / half);
    let corners =
        [(-cw, -ch), (cw, -ch), (-cw, ch), (cw, ch)].map(|c| (c, warp.straight(c.0, c.1)));
    let most = |f: fn(&(f32, f32)) -> f32| corners.iter().map(|c| f(&c.1)).fold(f32::MIN, f32::max);
    let (r, b) = (most(|c| c.0), most(|c| c.1));
    let (l, t) = (-most(|c| -c.0), -most(|c| -c.1));
    warp.from = (l, t);
    (warp.w, warp.h) = (((r - l) * half) as usize, ((b - t) * half) as usize);
    if warp.w > 2 * flat.w || warp.h > 2 * flat.h {
        return None;
    }
    let bend = curl(&mut warp, &level, h);
    // how far it moves anything: less than this matters neither to the reader nor to the rows
    let move_of =
        |c: &((f32, f32), (f32, f32))| (c.0 .0 - c.1 .0).abs().max((c.0 .1 - c.1 .1).abs());
    let far = corners.iter().map(move_of).fold(0.0, f32::max) * half;
    (far.max(bend) > 0.3 * h).then_some(warp)
}

/// The smooth map of what the lines are still off after the transform; how far from the
/// highest to the lowest.
fn curl(warp: &mut Warp, level: &[Line], h: f32) -> f32 {
    let half = warp.half;
    let mut off: Vec<(f32, f32, f32)> = Vec::new(); // x, y in the straight picture; how far
    let (mut before, mut longest) = (0.0, 0.0f32);
    for l in level {
        let at: Vec<(f32, f32)> =
            l.at.iter()
                .map(|p| warp.straight(p.0, p.1))
                .map(|p| ((p.0 - warp.from.0) * half, (p.1 - warp.from.1) * half))
                .collect();
        let mut y: Vec<f32> = at.iter().map(|p| p.1).collect();
        y.sort_by(f32::total_cmp);
        let want = y[y.len() / 2];
        // a line that is far off goes another way
        if at.iter().any(|p| (p.1 - want).abs() > 3.0 * h) {
            continue;
        }
        // paper bends little by little: at a jump it went on to another line, such as from the
        // last line of a table to the edge of the sheet
        let jumps = |p: &[(f32, f32)]| {
            let step = (p[1].1 - p[0].1).abs();
            step > 0.15 * h && step > 0.18 * (p[1].0 - p[0].0)
        };
        if at.windows(2).any(jumps) {
            continue;
        }
        longest = longest.max(l.long() * half);
        before += at.iter().map(|p| (p.1 - want).abs()).sum::<f32>();
        off.extend(at.iter().map(|p| (p.0, want, p.1 - want)));
    }
    let n = off.len() as f32;
    if off.len() < 24 || longest < 0.3 * warp.w as f32 || before / n < 0.08 * h {
        return 0.0;
    }
    let wide = 2.0 * (warp.w.max(warp.h) as f32 / 12.0).powi(2);
    let guess = |off: &[(f32, f32, f32)], x: f32, y: f32| {
        // no points near: nothing is known, nothing is moved
        let (mut sum, mut all) = (0.0, 0.3);
        for p in off {
            let k = (-((p.0 - x).powi(2) + (p.1 - y).powi(2)) / wide).exp();
            sum += k * p.2;
            all += k;
        }
        sum / all
    };
    // what the smooth map leaves is mapped again: one round takes off about two thirds
    let (cols, rows) = (warp.w / STEP + 2, warp.h / STEP + 2);
    let mut map = vec![0.0; cols * rows];
    for _ in 0..3 {
        for (i, m) in map.iter_mut().enumerate() {
            *m += guess(&off, (i % cols * STEP) as f32, (i / cols * STEP) as f32);
        }
        let g: Vec<f32> = off.iter().map(|p| guess(&off, p.0, p.1)).collect();
        off.iter_mut().zip(g).for_each(|(p, g)| p.2 -= g);
    }
    let after = off.iter().map(|p| p.2.abs()).sum::<f32>();
    if after > 0.8 * before {
        return 0.0;
    }
    warp.map = map;
    let end = |f: fn(f32, f32) -> f32| warp.map.iter().copied().fold(0.0, f);
    end(f32::max) - end(f32::min)
}

/// A line that climbs or falls by itself, as in a notebook written by hand.
#[derive(Debug, Clone)]
struct Slanted {
    /// which line of the reading
    line: usize,
    /// its middle: y = slope * x + start
    slope: f32,
    start: f32,
    x: f32,
    /// its row on the sheet
    top: f32,
}

/// The slanted lines of a page laid level below each other, to be read once more.
pub struct Sheet {
    pub page: Gray,
    lines: Vec<Slanted>,
    row: f32,
}

/// Every line by the way its letters stand to each other: the shape of a single letter (ノ, く)
/// says nothing about its slant. None: no line is slanted.
pub fn slanted_lines(g: &Gray, read: &Read) -> Option<Sheet> {
    /// about a degree and a half
    const SLANT: f32 = 0.026;
    let h = read.word_height();
    if h < 4.0 || g.px.is_empty() {
        return None;
    }
    let row = (2.4 * h).ceil();
    let mut lines = Vec::new();
    let mut wide = 0.0f32;
    for (i, l) in read.lines.iter().enumerate() {
        let at: Vec<(f32, f32)> = l.iter().filter(|w| w.h > 0.6 * h).map(mid).collect();
        let l = around(l);
        let own = Line { at };
        if own.at.len() < 4 || own.long() < 4.0 * h {
            continue;
        }
        let (slope, start) = own.fit();
        if (SLANT..0.3).contains(&slope.abs()) {
            wide = wide.max(l.1 - l.0 + 2.0 * h);
            lines.push(Slanted {
                line: i,
                slope,
                start,
                x: l.0 - h,
                top: lines.len() as f32 * row,
            });
        }
    }
    // Japanese begins at the left margin: a line found to begin later may have lost its first
    // letters, or its last. The whole row is read, unless something else stands there.
    let left = lines.iter().map(|l| l.x).fold(f32::MAX, f32::min);
    let right = read.lines.iter().map(|l| around(l).1).fold(0.0, f32::max) + 2.0 * h;
    for l in &mut lines {
        let stands = |(i, o): (usize, &Vec<Boxed>)| {
            let beside = |b: &Boxed| {
                let (x, y) = mid(b);
                x > left && (y - l.slope * x - l.start).abs() < 0.8 * h
            };
            i != l.line && o.iter().any(beside)
        };
        if !read.lines.iter().enumerate().any(stands) {
            l.x = left;
            wide = wide.max(right - left);
        }
    }
    if lines.is_empty() {
        return None;
    }
    let (w, high) = (wide as usize, (lines.len() as f32 * row) as usize);
    let mut px = vec![255u8; w * high];
    for l in &lines {
        // print only: 1.7 letters high, the rest of the row stays white between the lines
        for y in 0..(1.7 * h) as usize {
            for x in 0..w {
                let u = l.x + x as f32;
                let v = l.slope * u + l.start + y as f32 - 0.85 * h;
                if u < 0.0 || v < 0.0 || u >= g.w as f32 - 1.0 || v >= g.h as f32 - 1.0 {
                    continue;
                }
                let i = v as usize * g.w + u as usize;
                let (fx, fy) = (u.fract(), v.fract());
                let of = |i: usize| g.px[i] as f32 * (1.0 - fx) + g.px[i + 1] as f32 * fx;
                let to = (l.top + 0.35 * h) as usize + y;
                px[to * w + x] = (of(i) * (1.0 - fy) + of(i + g.w) * fy) as u8;
            }
        }
    }
    Some(Sheet {
        page: Gray { w, h: high, px },
        lines,
        row,
    })
}

/// From where to where the words go.
fn around(l: &[Boxed]) -> (f32, f32) {
    let to = l.iter().map(|b| b.x + b.w).fold(f32::MIN, f32::max);
    (l.iter().map(|b| b.x).fold(f32::MAX, f32::min), to)
}

impl Sheet {
    /// Puts the lines of the sheet, read again, in the places of those they come from, where
    /// `better(new, old)` holds.
    pub fn put_back(&self, read: &mut Read, again: &Read, better: impl Fn(&str, &str) -> bool) {
        let text = |l: &[Boxed]| l.iter().map(|b| b.text.as_str()).collect::<String>();
        for l in &self.lines {
            let on = |b: &&Boxed| (l.top..l.top + self.row).contains(&mid(b).1);
            let mut new: Vec<Boxed> = again.lines.iter().flatten().filter(on).cloned().collect();
            new.sort_by(|a, b| a.x.total_cmp(&b.x));
            let old = &mut read.lines[l.line];
            if !better(&text(&new), &text(old)) {
                continue;
            }
            for b in &mut new {
                b.x += l.x;
                b.y = l.slope * (b.x + b.w / 2.0) + l.start - b.h / 2.0;
            }
            *old = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::rules;

    const W: usize = 800;
    const H: usize = 600;

    /// A ruled table as seen through `see` (a place in the photo -> on the paper).
    fn photo(see: impl Fn(f32, f32) -> (f32, f32)) -> Picture {
        let line = |v: f32, from: f32, step: f32, n: i32| {
            let k = ((v - from) / step).round().clamp(0.0, n as f32);
            (v - from - k * step).abs() < 1.5
        };
        let mut px = Vec::new();
        for y in 0..H {
            for x in 0..W {
                let (a, b) = see(x as f32, y as f32);
                let on = (100.0..700.0).contains(&a) && (100.0..500.0).contains(&b);
                let dark = on && (line(b, 101.5, 66.0, 6) || line(a, 101.5, 198.0, 3));
                let c = if dark { 30 } else { 250 };
                px.extend([c, c, c, 255]);
            }
        }
        Picture { w: W, h: H, px }
    }

    /// One short line of print, for the height of the letters.
    fn print() -> Read {
        let word = |k: usize| Boxed {
            text: "字".into(),
            x: 300.0 + 24.0 * k as f32,
            y: 290.0,
            w: 20.0,
            h: 20.0,
        };
        Read {
            lines: vec![(0..3).map(word).collect()],
            angle: 0.0,
            w: W as f32,
            h: H as f32,
            ..Default::default()
        }
    }

    #[test]
    fn a_line_that_jumps_is_no_curl() {
        let page = || Warp {
            mid: (400.0, 300.0),
            half: 400.0,
            across: (0.0, 0.0),
            down: (0.0, 0.0),
            from: (-1.0, -0.75),
            w: W,
            h: H,
            map: Vec::new(),
        };
        let line = |y: f32, off: &dyn Fn(f32) -> f32| Line {
            at: (1..32)
                .map(|k| 24.0 * k as f32)
                .map(|x| ((x - 400.0) / 400.0, (y + off(x) - 300.0) / 400.0))
                .collect(),
        };
        // from the last line of a table on to the edge of the sheet, 40 lower
        let other = |x: f32| {
            if x < 400.0 {
                0.0
            } else {
                (0.33 * (x - 400.0)).min(40.0)
            }
        };
        let jump = [line(300.0, &|_| 0.0), line(500.0, &other)];
        assert_eq!(curl(&mut page(), &jump, 20.0), 0.0);
        // paper that bends as much is made straight
        let bent = |x: f32| 40.0 * (std::f32::consts::PI * x / 800.0).sin();
        let curled = [line(300.0, &bent), line(500.0, &bent)];
        assert!(curl(&mut page(), &curled, 20.0) > 20.0);
    }

    #[test]
    fn from_the_side() {
        let flat = photo(|x, y| (x, y));
        assert!(find(&flat.gray(), &print()).is_none());

        // lines that run together to the right, columns that run together to the top
        let side = photo(|x, y| {
            let (u, v) = (x - 400.0, y - 300.0);
            let z = 1.0 + 0.00025 * u + 0.0003 * v;
            (400.0 + (u + 0.02 * v) / z, 300.0 + (v - 0.04 * u) / z)
        });
        let r = rules(&side.gray());
        assert!(r.across.len() + r.down.len() < 5, "{r:?}");
        let w = find(&side.gray(), &print()).unwrap();
        let r = rules(&w.apply(&side).gray());
        assert_eq!((r.across.len(), r.down.len()), (7, 4), "{w:?} {r:?}");
    }

    /// No line is drawn: the lines of print and where they begin are enough.
    #[test]
    fn a_page_without_lines() {
        let paper = |c: usize, l: usize| (150.0 + 22.0 * c as f32, 90.0 + 45.0 * l as f32);
        let seen = |(x, y): (f32, f32)| {
            let (u, v) = (x - 400.0, y - 300.0);
            let z = 1.0 + 0.0003 * v;
            (400.0 + u / z, 300.0 + (v + 0.05 * u) / z)
        };
        let word = |c: usize, l: usize| {
            let (x, y) = seen(paper(c, l));
            Boxed {
                text: "字".into(),
                x: x - 10.0,
                y: y - 10.0,
                w: 20.0,
                h: 20.0,
            }
        };
        let read = Read {
            lines: (0..10)
                .map(|l| (0..20 - l % 3).map(|c| word(c, l)).collect())
                .collect(),
            angle: 0.0,
            w: W as f32,
            h: H as f32,
            ..Default::default()
        };
        let white = Gray {
            w: W,
            h: H,
            px: vec![255; W * H],
        };
        let w = find(&white, &read).unwrap();
        let back = |c: usize, l: usize| {
            let (x, y) = seen(paper(c, l));
            w.straight((x - w.mid.0) / w.half, (y - w.mid.1) / w.half)
        };
        for l in 0..10 {
            assert!((back(0, l).1 - back(17, l).1).abs() * w.half < 2.0);
            assert!((back(0, l).0 - back(0, 0).0).abs() * w.half < 3.0);
        }
    }

    #[test]
    fn lines_that_slant_by_themselves() {
        let line = |y: f32, slope: f32| {
            let word = |k: usize| {
                let x = 40.0 + 24.0 * k as f32;
                Boxed {
                    text: "字".into(),
                    x,
                    y: y + slope * (x + 10.0) - 10.0,
                    w: 20.0,
                    h: 20.0,
                }
            };
            (0..10).map(word).collect::<Vec<_>>()
        };
        let mut read = Read {
            lines: vec![line(50.0, 0.0), line(100.0, 0.08), line(180.0, -0.06)],
            angle: 0.0,
            w: 400.0,
            h: 240.0,
            ..Default::default()
        };
        let mut g = Gray {
            w: 400,
            h: 240,
            px: vec![255; 400 * 240],
        };
        for x in 40..280 {
            let y = (100.0 + 0.08 * x as f32) as usize;
            g.px[y * 400 + x] = 0;
        }
        let s = slanted_lines(&g, &read).unwrap();
        assert_eq!(s.lines.iter().map(|l| l.line).collect::<Vec<_>>(), [1, 2]);
        // the stroke lies level on the sheet
        let dark: Vec<usize> = (30..250)
            .map(|x| (0..48).min_by_key(|y| s.page.px[y * s.page.w + x]).unwrap())
            .collect();
        assert!(dark.iter().all(|y| y.abs_diff(dark[0]) <= 1), "{dark:?}");

        let again = Read {
            lines: vec![vec![Boxed {
                text: "読めた".into(),
                x: 20.0,
                y: 15.0,
                w: 200.0,
                h: 18.0,
            }]],
            ..read.clone()
        };
        s.put_back(&mut read, &again, |new, _| !new.is_empty());
        let (one, two) = (&read.lines[1], &read.lines[2]);
        assert_eq!(
            (one.len(), one[0].text.as_str(), two.len()),
            (1, "読めた", 10)
        );
        assert_eq!((one[0].x, one[0].y.round()), (40.0, 102.0));
    }

    #[test]
    fn a_curled_page() {
        let curl = photo(|x, y| (x, y + 14.0 * (std::f32::consts::PI * x / W as f32).sin()));
        assert!(rules(&curl.gray()).across.len() < 3);
        let w = find(&curl.gray(), &print()).unwrap();
        assert!(!w.map.is_empty());
        let r = rules(&w.apply(&curl).gray());
        assert_eq!((r.across.len(), r.down.len()), (7, 4), "{r:?}");
    }

    #[test]
    fn lines_go_letters_stay() {
        // a line that climbs, a letter's stroke across it, a short stroke
        let ink = |x: usize, y: usize| {
            let line = y == 30 + x / 40 || y == 31 + x / 40;
            line || (100..103).contains(&x) && (20..45).contains(&y)
                || (150..170).contains(&x) && y == 10
        };
        let g = Gray {
            w: 200,
            h: 60,
            px: (0..200 * 60)
                .map(|i| if ink(i % 200, i / 200) { 0 } else { 255 })
                .collect(),
        };
        let out = without_lines(&g, 20.0);
        let left = |x: usize| (0..60).filter(|y| out.px[y * 200 + x] == 0).count();
        assert_eq!([left(50), left(101), left(160), left(180)], [0, 25, 1, 0]);
    }
}
