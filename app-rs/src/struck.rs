//! What the writer took back: words crossed out with two lines, with one red line, or blacked
//! out. They are neither read nor translated; the user is told which. One dark line alone is
//! only asked about: a letter has long strokes too, and lines are printed on paper.
//! The search in a line of print is that of the phone (`PhotoInk.java`).
use crate::overlay::Picture;
use crate::page::{around, Frame, Page, Read};
use crate::paste::Boxed;

/// A line of print is looked at this high, in pixels.
const H: usize = 64;
/// A stroke this long, in heights of the line, is no part of a letter.
const LONG: f64 = 1.0;
/// One dark line alone has to be longer.
const LONG_SINGLE: f64 = 1.6;
/// Of two lines the longer one counts this far beyond the shorter.
const BEYOND: f64 = 0.05;
/// Words with more ink than this may be white print on a dark box.
const FILLED: f64 = 0.55;
/// Smaller print is too coarse to tell a line from a stroke.
const SMALLEST: f32 = 14.0;

/// From `from` to `to` (pixels along the line) the writing was taken back.
#[derive(Debug, Clone, PartialEq)]
struct Span {
    from: usize,
    to: usize,
    black: bool,
    unsure: bool,
}

/// One straight stroke along the line.
struct Stroke {
    from: usize,
    to: usize,
    /// the height at x = 0
    y: f64,
    slope: f64,
}

impl Stroke {
    fn at(&self, x: f64) -> f64 {
        self.y + self.slope * x
    }

    fn middle(&self) -> f64 {
        self.at((self.from + self.to) as f64 / 2.0)
    }
}

struct Ink {
    w: usize,
    on: Vec<bool>,
}

impl Ink {
    fn at(&self, x: usize, y: usize) -> bool {
        self.on[y * self.w + x]
    }
}

/// A line of print, `H` pixels high; `rgb`: row by row.
fn taken_back(mut rgb: Vec<[u8; 3]>, w: usize) -> Vec<Span> {
    if w < H / 2 || rgb.len() != w * H {
        return Vec::new();
    }
    let light =
        |p: &[u8; 3]| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8;
    let ground: Vec<u8> = rgb.iter().map(light).collect();
    let middle = part_of(&ground, 0.5) as f64;
    let darker = middle - part_of(&ground, 0.02) as f64;
    // light print on a dark ground
    if middle < 128.0 && part_of(&ground, 0.98) as f64 - middle > 1.5 * darker {
        rgb.iter_mut().flatten().for_each(|c| *c = 255 - *c);
    }
    let paper: [f64; 3] = std::array::from_fn(|c| {
        let one: Vec<u8> = rgb.iter().map(|p| p[c]).collect();
        part_of(&one, 0.8).max(1) as f64
    });
    let mut gray = Vec::with_capacity(rgb.len());
    let mut red = Vec::with_capacity(rgb.len());
    for p in &rgb {
        let [r, g, b]: [f64; 3] = std::array::from_fn(|c| (p[c] as f64 / paper[c]).min(1.0));
        let light = r * 0.299 + g * 0.587 + b * 0.114;
        // coloured but light: a marker laid over the writing, no ink
        let marker = light > 0.6 && r.max(g).max(b) - r.min(g).min(b) > 0.12;
        gray.push(if marker {
            255
        } else {
            (light * 255.0).round() as u8
        });
        red.push(!marker && r - g > 0.2 && r - b > 0.15);
    }
    if (part_of(&gray, 0.8) as i32) - (part_of(&gray, 0.02) as i32) < 70 {
        return Vec::new();
    }
    let ink = ink(&gray, w);
    red.iter_mut().zip(&ink.on).for_each(|(r, i)| *r &= i);
    let mut out = blacked_out(&ink);
    for s in crossed_out(&ink, &Ink { w, on: red }, &gray) {
        if !out
            .iter()
            .any(|b| b.black && b.from <= s.from && b.to >= s.to)
        {
            out.push(s);
        }
    }
    out
}

/// The value that `part` of all of them do not pass.
fn part_of(v: &[u8], part: f64) -> u8 {
    let mut count = [0usize; 256];
    v.iter().for_each(|&p| count[p as usize] += 1);
    let mut sum = 0;
    for (i, n) in count.iter().enumerate() {
        sum += n;
        if sum as f64 >= v.len() as f64 * part {
            return i as u8;
        }
    }
    255
}

/// Darker than the paper around it, whose light changes along the line.
fn ink(gray: &[u8], w: usize) -> Ink {
    let mut paper = Vec::new();
    let mut darkest = 255.0f64;
    for b in 0..w.div_ceil(H) {
        // a neighbour on each side: a blacked out block has no paper of its own
        let (from, to) = (b.saturating_sub(1) * H, ((b + 2) * H).min(w));
        let near: Vec<u8> = (0..H)
            .flat_map(|y| &gray[y * w + from..y * w + to])
            .copied()
            .collect();
        paper.push(part_of(&near, 0.8) as f64);
        darkest = darkest.min(part_of(&near, 0.01) as f64);
    }
    // the middle of a long blacked out part: no paper near it either
    let mut sorted = paper.clone();
    sorted.sort_by(f64::total_cmp);
    let least = 0.6 * sorted[sorted.len() * 3 / 4];
    let dark = |(i, &g): (usize, &u8)| {
        let p = paper[i % w / H].max(least);
        (g as f64) < p - ((p - darkest) * 0.4).max(25.0)
    };
    Ink {
        w,
        on: gray.iter().enumerate().map(dark).collect(),
    }
}

/// Columns that are ink nearly from top to bottom, for longer than a stroke is thick.
fn blacked_out(ink: &Ink) -> Vec<Span> {
    let (top, bottom) = (H / 5, H * 4 / 5);
    let full = |x: usize| {
        let n = (top..bottom).filter(|&y| ink.at(x, y)).count();
        n as f64 >= (bottom - top) as f64 * 0.9
    };
    let mut out = Vec::new();
    let (mut start, mut last) = (None, 0);
    for x in 0..=ink.w {
        if x < ink.w && full(x) {
            start.get_or_insert(x);
            last = x;
        } else if let Some(from) = start.filter(|_| x - last > 3 || x == ink.w) {
            if (last - from) as f64 >= H as f64 * 0.65 {
                out.push(Span {
                    from,
                    to: last,
                    black: true,
                    unsure: false,
                });
            }
            start = None;
        }
    }
    out
}

/// Long straight strokes in the band where the letters are.
fn strokes(ink: &Ink) -> Vec<Stroke> {
    let (w, h) = (ink.w, H as f64);
    let shortest = (h * LONG).ceil() as usize;
    // a row is hit by the ink of its neighbours too
    let mut near = vec![false; (H + 2) * w];
    for i in (0..ink.on.len()).filter(|&i| ink.on[i]) {
        (near[i], near[i + w], near[i + 2 * w]) = (true, true, true);
    }
    let hit = |at: f64, x: usize| {
        let y = at.round() as i64 + 1;
        (0..H as i64 + 2).contains(&y) && near[y as usize * w + x]
    };
    let mut out = Vec::new();
    for s in -5..=5 {
        let slope = s as f64 * 0.02;
        for y0 in -(h * 0.2) as i64..(h * 1.2) as i64 {
            // in pieces of the line: a slanted stroke is found anywhere along it
            for origin in (0..w).step_by(H * 2) {
                let end = w.min(origin + H * 8);
                let at = |x: usize| y0 as f64 + slope * (x - origin) as f64;
                let (mut from, mut last, mut x) = (None, 0, origin);
                while x <= end {
                    if from.is_none() {
                        // no long stroke starts before a gap that lies within its length
                        if x + shortest >= end {
                            break;
                        }
                        let mut gap = 0;
                        let gap_at = (x..=x + shortest).rev().find(|&j| {
                            gap = if hit(at(j), j) { 0 } else { gap + 1 };
                            gap == 3
                        });
                        if let Some(j) = gap_at {
                            x = j + 3;
                            continue;
                        }
                    }
                    if x < end && hit(at(x), x) {
                        from.get_or_insert(x);
                        last = x;
                    } else if let Some(a) = from.filter(|_| x - last > 2 || x == end) {
                        let k = Stroke {
                            from: a,
                            to: last,
                            y: y0 as f64 - slope * origin as f64,
                            slope,
                        };
                        let inside = h * 0.2..h * 0.85;
                        if (last - a) as f64 >= h * LONG && inside.contains(&k.middle()) {
                            out.push(k);
                        }
                        from = None;
                    }
                    x += 1;
                }
            }
        }
    }
    out.sort_by_key(|k| std::cmp::Reverse(k.to - k.from));
    out.truncate(400);
    out
}

/// How dark the stroke is: the lines printed in a notebook are lighter than the pen.
fn dark(gray: &[u8], w: usize, k: &Stroke) -> f64 {
    let one = |x: usize| {
        let y = k.at(x as f64).round() as i64;
        let rows = (y - 1..=y + 1).filter(|y| (0..H as i64).contains(y));
        let least = rows.map(|y| gray[y as usize * w + x]).min();
        255.0 - least.unwrap_or(255) as f64
    };
    (k.from..=k.to).map(one).sum::<f64>() / (k.to - k.from + 1) as f64
}

/// Writing sticks out above and below: the strokes go through it. Nothing stands under a line
/// that underlines.
fn through(
    ink: &Ink,
    without: Option<&Ink>,
    a: &Stroke,
    b: &Stroke,
    from: usize,
    to: usize,
) -> bool {
    let (mut above, mut below) = (0, 0);
    for x in from..=to {
        let (ya, yb) = (a.at(x as f64), b.at(x as f64));
        let high = (ya.min(yb) - H as f64 * 0.07) as i64;
        let low = (ya.max(yb) + H as f64 * 0.07) as i64;
        let on = |y: &i64| ink.at(x, *y as usize) && !without.is_some_and(|w| w.at(x, *y as usize));
        above += (0..H as i64).filter(on).any(|y| y < high) as usize;
        below += (0..H as i64).filter(on).any(|y| y > low) as usize;
    }
    let n = (to - from + 1) as f64;
    above as f64 >= n * 0.15 && below as f64 >= n * 0.1
}

/// Two strokes one above the other through the letters; one is enough when it is red and
/// they are not.
fn crossed_out(ink: &Ink, red: &Ink, gray: &[u8]) -> Vec<Span> {
    let (w, h) = (ink.w, H as f64);
    let inked: Vec<u8> = (0..gray.len())
        .filter(|&i| ink.on[i])
        .map(|i| gray[i])
        .collect();
    let pen = 255.0 - part_of(&inked, 0.5) as f64;
    let mut all = strokes(ink);
    // a pen is often paler than the print; two lines through the letters are printed nowhere
    all.retain(|k| dark(gray, w, k) >= pen * 0.5);
    let mut taken = vec![false; w];
    for k in strokes(red) {
        // lower down it is a red underline
        if k.middle() <= h * 0.72 && through(ink, Some(red), &k, &k, k.from, k.to) {
            taken[k.from..=k.to].fill(true);
        }
    }
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            let (from, to) = (a.from.max(b.from), a.to.min(b.to));
            if (to as f64 - from as f64) < h * LONG * 0.8 {
                continue;
            }
            let apart = |x: f64| (a.at(x) - b.at(x)).abs();
            let ends = apart(from as f64).min(apart(to as f64));
            if !(h * 0.09..=h * 0.45).contains(&apart((from + to) as f64 / 2.0)) || ends < h * 0.06
            {
                continue;
            }
            if !taken[from..=to].contains(&false) {
                continue;
            }
            // paper between the two: not one thick stroke
            let between = |x: &usize| {
                let m = ((a.at(*x as f64) + b.at(*x as f64)) / 2.0).round();
                (0.0..h).contains(&m) && ink.at(*x, m as usize)
            };
            let n = (from..=to).filter(between).count();
            if n as f64 > (to - from + 1) as f64 * 0.55 || !through(ink, None, a, b, from, to) {
                continue;
            }
            // one of the two may go on into a stroke of the letter beside it
            let more = (h * BEYOND) as usize;
            let from = a.from.min(b.from).max(from.saturating_sub(more));
            let to = a.to.max(b.to).min(to + more);
            taken[from..=to].fill(true);
        }
    }
    let mut out = spans(&taken);
    for s in &mut out {
        // mostly ink: perhaps white print on a dark box, whose edges look like two lines
        let rows = H / 5..H * 4 / 5;
        let room = (s.to - s.from + 1) * rows.len();
        let n = rows.flat_map(|y| (s.from..=s.to).map(move |x| (x, y)));
        s.unsure = n.filter(|&(x, y)| ink.at(x, y)).count() as f64 > room as f64 * FILLED;
    }
    let mut single = vec![false; w];
    for k in &all {
        let long = (k.to - k.from) as f64 >= h * LONG_SINGLE;
        let inside = (0.28..=0.72).contains(&(k.middle() / h));
        let pen = dark(gray, w, k) >= pen * 0.95;
        if pen && long && inside && through(ink, None, k, k, k.from, k.to) {
            single[k.from..=k.to].fill(true);
        }
    }
    for mut s in spans(&single) {
        s.unsure = true;
        if !taken[s.from..=s.to].contains(&true) {
            out.push(s);
        }
    }
    out
}

fn spans(taken: &[bool]) -> Vec<Span> {
    crate::page::runs(taken.len(), |x| taken[x])
        .into_iter()
        .map(|(from, to)| Span {
            from,
            to,
            black: false,
            unsure: false,
        })
        .collect()
}

/// Words that were taken back.
#[derive(Debug, Clone, PartialEq)]
pub struct Struck {
    pub text: String,
    /// their place in the picture, with the line through them
    pub place: Boxed,
    /// otherwise the user is only asked
    pub sure: bool,
}

/// The words of `read` that were crossed out in `picture`, where they stand level.
pub fn find(picture: &Picture, read: &Read) -> Vec<Struck> {
    let mut out: Vec<Struck> = Vec::new();
    for l in read.lines.iter().filter(|l| !l.is_empty()) {
        let b = around(l);
        if b.h < SMALLEST || b.w < 0.5 * b.h {
            continue;
        }
        let pad = 0.12 * b.h;
        let (x, y, k) = (b.x - pad, b.y - pad, (b.h + 2.0 * pad) / H as f32);
        let w = ((b.w + 2.0 * pad) / k) as usize;
        if w > 6000 {
            continue;
        }
        let mut spans = taken_back(strip(picture, x, y, k, w), w);
        // the end of one line, or the edge of a black box, is no line of its own
        let sure: Vec<Span> = spans.iter().filter(|s| !s.unsure).cloned().collect();
        spans.retain(|s| !s.unsure || sure.iter().all(|t| t.to < s.from || s.to < t.from));
        for s in spans {
            // the letter beside them can have a stroke at the height of the line
            let on = |b: &&Boxed| {
                let (from, to) = ((b.x - x) / k, (b.x + b.w - x) / k);
                to.min(s.to as f32) - from.max(s.from as f32) >= 0.8 * (to - from)
            };
            let words: Vec<Boxed> = l.iter().filter(on).cloned().collect();
            let Some(first) = l.iter().position(|b| on(&b)) else {
                continue;
            };
            // half a number is worse than one that was taken back: 60 is not 0
            let last = l.iter().rposition(|b| on(&b)).unwrap_or(first);
            let numeral = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '/' | ':');
            let halved = |i: usize| {
                let (a, b) = (&l[i - 1], &l[i]);
                let apart = b.x - a.x - a.w > 0.25 * a.h.max(b.h);
                a.text.ends_with(numeral) && b.text.starts_with(numeral) && !apart
            };
            let cut = first > 0 && halved(first) || last + 1 < l.len() && halved(last + 1);
            let mut place = around(&words);
            // the line sticks out at both ends, up to the words that stand
            let (left, right) = (place.x, place.x + place.w);
            let ends = l.iter().map(|b| b.x + b.w).filter(|&e| e <= left);
            let begins = l.iter().map(|b| b.x).filter(|&e| e >= right);
            let from = left.min(x + s.from as f32 * k - 0.1 * b.h);
            let to = right.max(x + s.to as f32 * k + 0.1 * b.h);
            place.x = from.max(ends.fold(f32::MIN, f32::max));
            place.w = to.min(begins.fold(f32::MAX, f32::min)) - place.x;
            out.push(Struck {
                text: words.iter().map(|b| b.text.as_str()).collect(),
                place,
                sure: !s.unsure && !cut,
            });
        }
    }
    out
}

/// A line of print `H` pixels high, from (x, y) on; `k`: pixels of the picture for one of it.
fn strip(p: &Picture, x: f32, y: f32, k: f32, w: usize) -> Vec<[u8; 3]> {
    let at = |x: usize, y: usize, c: usize| p.px[4 * (y * p.w + x) + 2 - c] as f32;
    let one = |i: usize| {
        let px = (x + ((i % w) as f32 + 0.5) * k - 0.5).clamp(0.0, (p.w - 1) as f32);
        let py = (y + ((i / w) as f32 + 0.5) * k - 0.5).clamp(0.0, (p.h - 1) as f32);
        let (x0, y0) = (px as usize, py as usize);
        let (x1, y1) = ((x0 + 1).min(p.w - 1), (y0 + 1).min(p.h - 1));
        let (u, v) = (px - x0 as f32, py - y0 as f32);
        std::array::from_fn(|c| {
            let top = at(x0, y0, c) * (1.0 - u) + at(x1, y0, c) * u;
            let low = at(x0, y1, c) * (1.0 - u) + at(x1, y1, c) * u;
            (top * (1.0 - v) + low * v).round() as u8
        })
    };
    if p.w == 0 || p.h == 0 {
        return Vec::new();
    }
    (0..w * H).map(one).collect()
}

/// The picture and its words without what was surely taken back: paper in its place, so that no
/// second reading finds it again.
pub fn without(picture: &Picture, read: &Read, struck: &[Struck]) -> (Picture, Read) {
    let (mut p, mut r) = (picture.clone(), read.clone());
    for s in struck.iter().filter(|s| s.sure) {
        let b = &s.place;
        let (from, to) = (b.x.max(0.0) as usize, (b.x + b.w).ceil().max(0.0) as usize);
        let (top, end) = (b.y.max(0.0) as usize, (b.y + b.h).ceil().max(0.0) as usize);
        let (xs, ys) = (from..to.min(p.w), top..end.min(p.h));
        let places: Vec<usize> = ys
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .map(|(x, y)| 4 * (y * p.w + x))
            .collect();
        // the paper: around the words, where it has not been written on
        let around = (from.saturating_sub(4)..(to + 4).min(p.w))
            .flat_map(|x| [top.saturating_sub(2), (end + 1).min(p.h - 1)].map(|y| (x, y)))
            .map(|(x, y)| 4 * (y * p.w + x));
        let around: Vec<usize> = around.collect();
        for c in 0..3 {
            let v: Vec<u8> = around.iter().map(|i| p.px[i + c]).collect();
            let paper = part_of(&v, 0.5);
            places.iter().for_each(|i| p.px[i + c] = paper);
        }
        let inside = |w: &Boxed| {
            let (x, y) = (w.x + w.w / 2.0, w.y + w.h / 2.0);
            (b.x..=b.x + b.w).contains(&x) && (b.y..=b.y + b.h).contains(&y)
        };
        r.lines.iter_mut().for_each(|l| l.retain(|w| !inside(w)));
    }
    r.lines.retain(|l| !l.is_empty());
    (p, r)
}

/// Tells the user at the frame they stood in, or in one of their own.
pub fn mark(page: &mut Page, struck: Vec<Struck>) {
    for s in struck {
        let (x, y) = (s.place.x + s.place.w / 2.0, s.place.y + s.place.h / 2.0);
        // the words before or after them on the line went on in the same frame
        let near = 1.5 * s.place.h;
        let holds = |f: &&mut Frame| {
            f.parts.iter().any(|b| {
                (b.y..b.y + b.h).contains(&y)
                    && s.place.x - near < b.x + b.w
                    && b.x < s.place.x + s.place.w + near
            }) || (f.place.x..f.place.x + f.place.w).contains(&x)
                && (f.place.y..f.place.y + f.place.h).contains(&y)
        };
        let what = if s.sure {
            format!("線で消した字「{}」は訳していません", s.text)
        } else {
            format!("「{}」は線で消した字かもしれません", s.text)
        };
        if let Some(f) = page
            .frames
            .iter_mut()
            .filter(|f| !f.text.is_empty())
            .find(holds)
        {
            f.doubt.push(what);
        } else if s.sure {
            page.add_unread(vec![s.place]);
            page.frames.last_mut().unwrap().doubt.push(what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of ten letters (a cross in a box), each 60 pixels wide.
    fn line() -> (Picture, Read) {
        let (w, h) = (640, 100);
        let mut px = vec![240u8; 4 * w * h];
        let mut l = Vec::new();
        for i in 0..10 {
            let x0 = 20 + 60 * i;
            for y in 28..72 {
                for x in 8..50 {
                    let across = (32..36).contains(&y) && x > 14 || (64..68).contains(&y) && x < 44;
                    if (27..31).contains(&x) || across {
                        px[4 * (y * w + x0 + x)..][..3].fill(48);
                    }
                }
            }
            l.push(Boxed {
                text: "日月火水木金土春夏秋".chars().nth(i).unwrap().into(),
                x: x0 as f32 + 5.0,
                y: 26.0,
                w: 48.0,
                h: 48.0,
            });
        }
        let read = Read {
            lines: vec![l],
            w: w as f32,
            h: h as f32,
            ..Default::default()
        };
        (Picture { w, h, px }, read)
    }

    fn stroke(p: &mut Picture, from: usize, to: usize, y: usize, bgr: [u8; 3]) {
        for y in y..y + 3 {
            for x in from..to {
                p.px[4 * (y * p.w + x)..][..3].copy_from_slice(&bgr);
            }
        }
    }

    const PEN: [u8; 3] = [48; 3];

    fn found(p: &Picture, r: &Read) -> Vec<(String, bool)> {
        let all = find(p, r).into_iter();
        all.map(|s| (s.text, s.sure)).collect()
    }

    #[test]
    fn what_was_crossed_out() {
        let (plain, read) = line();
        assert_eq!(found(&plain, &read), []);
        // two lines through three letters
        let mut p = plain.clone();
        stroke(&mut p, 140, 318, 43, PEN);
        stroke(&mut p, 140, 318, 54, PEN);
        assert_eq!(found(&p, &read), [("火水木".to_string(), true)]);
        // a red one; one dark line is only asked about
        let mut p = plain.clone();
        stroke(&mut p, 140, 318, 49, [40, 30, 210]);
        assert_eq!(found(&p, &read), [("火水木".to_string(), true)]);
        let mut p = plain.clone();
        stroke(&mut p, 140, 318, 49, PEN);
        assert_eq!(found(&p, &read), [("火水木".to_string(), false)]);
        // blacked out
        let mut p = plain.clone();
        for y in 26..74 {
            stroke(&mut p, 140, 318, y, PEN);
        }
        assert_eq!(found(&p, &read), [("火水木".to_string(), true)]);
        // underlined
        let mut p = plain.clone();
        stroke(&mut p, 140, 318, 75, [40, 30, 210]);
        assert_eq!(found(&p, &read), []);
    }

    /// The letters go, the rest stays; the user is told. Half a number is never taken away.
    #[test]
    fn taken_out_and_told() {
        let (mut p, mut read) = line();
        stroke(&mut p, 140, 318, 43, PEN);
        stroke(&mut p, 140, 318, 54, PEN);
        let struck = find(&p, &read);
        let (clean, rest) = without(&p, &read, &struck);
        let left: String = rest.lines[0].iter().map(|b| b.text.as_str()).collect();
        assert_eq!(left, "日月金土春夏秋");
        assert!(clean.px[4 * (44 * 640 + 145)] > 200 && clean.px[4 * (44 * 640 + 108)] < 100);
        let mut page = crate::page::compose(&rest, &crate::page::Rules::default());
        mark(&mut page, struck);
        assert_eq!(page.doubts(), ["線で消した字「火水木」は訳していません"]);
        (read.lines[0][4].text, read.lines[0][5].text) = ("6".into(), "0".into());
        assert_eq!(found(&p, &read), [("火水6".to_string(), false)]);
    }

    /// The words of a made-up picture with their places, as a reader gives them
    /// (tests/struck.py): what is found in it.
    #[test]
    #[ignore = "needs the pictures of tests/struck.py"]
    fn pictures() {
        let dir = std::env::var("MAGI_STRUCK").unwrap();
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
        all.sort_by_key(|f| f.path());
        for f in all.iter().map(|f| f.path()) {
            if f.extension().is_none_or(|e| e != "bgra") {
                continue;
            }
            let b = std::fs::read(&f).unwrap();
            let v = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
            let p = Picture {
                w: v(0),
                h: v(4),
                px: b[8..].to_vec(),
            };
            let words = std::fs::read_to_string(f.with_extension("tsv")).unwrap();
            let mut lines: Vec<Vec<Boxed>> = Vec::new();
            for l in words.lines() {
                let c: Vec<&str> = l.split('\t').collect();
                let n = |i: usize| c[i].parse::<f32>().unwrap();
                let at = n(0) as usize;
                lines.resize(lines.len().max(at + 1), Vec::new());
                lines[at].push(Boxed {
                    text: c[5].into(),
                    x: n(1),
                    y: n(2),
                    w: n(3),
                    h: n(4),
                });
            }
            let read = Read {
                lines,
                angle: 0.0,
                w: p.w as f32,
                h: p.h as f32,
                ..Default::default()
            };
            let t = std::time::Instant::now();
            let found = find(&p, &read);
            let ms = t.elapsed().as_millis();
            let show = |sure: bool| -> Vec<&str> {
                let of = found.iter().filter(|s| s.sure == sure);
                of.map(|s| s.text.as_str()).collect()
            };
            println!(
                "STRUCK {} {ms} ms sure {:?} perhaps {:?}",
                f.file_stem().unwrap().to_string_lossy(),
                show(true),
                show(false)
            );
        }
    }
}
