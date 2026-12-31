//! Forms on a screen (a sheet of questions with boxes to tick, rows of buttons). The reader takes
//! an empty box for a letter (□, ロ, 0) and the choices of a row for one sentence, and "□ 普通"
//! came out as "not normal". So the boxes are found first and made paper before anything is
//! read, each choice is a frame of its own, and nothing is joined over a ruled line. Only in
//! shots of a screen: there a line is exact, and the lines of a notebook are none of this.
use crate::overlay::Picture;
use crate::page::{runs, Gray, Page};
use crate::paste::{self, Boxed};
use std::sync::Arc;

/// A box to tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub place: Boxed,
    pub on: bool,
}

impl Tick {
    fn sign(&self) -> char {
        match self.on {
            true => '☑',
            false => '□',
        }
    }
}

/// A line: its row (or column), from, to.
type Line = (usize, usize, usize);

#[derive(Debug, Default)]
pub struct Form {
    pub ticks: Vec<Tick>,
    across: Vec<Line>,
    down: Vec<Line>,
}

/// The smallest and the largest box, in pixels.
const SIZES: (usize, usize) = (11, 60);
/// How much one pixel of a line differs from the next.
const STEP: u8 = 10;

/// Outlines of small squares that stand in a row or a column with others of their size. A letter
/// of this shape (口, 回) has print close to its left, or no equal beside it.
fn ticks(g: &Gray) -> Vec<Tick> {
    let at = |x: usize, y: usize| g.px[y * g.w + x];
    let (w, h) = (g.w, g.h);
    if w < 100 || h < 40 {
        return Vec::new();
    }
    let mut found: Vec<Tick> = Vec::new();
    // `dark`: against the paper left of it and above it
    for y in 3..h - SIZES.0 {
        let mut x = 3;
        while x + SIZES.0 < w {
            let (p, left) = (at(x, y), at(x - 3, y));
            let dark = |v: u8, paper: u8| v as u16 + 50 < paper as u16;
            if !dark(p, left) || !dark(p, at(x, y - 3)) || !dark(p, at(x - 3, y - 3)) {
                x += 1;
                continue;
            }
            let ink = |x: usize, y: usize| dark(at(x, y), left);
            let along = (x..w.min(x + SIZES.1 + 1)).take_while(|x| ink(*x, y));
            let n = along.count();
            let from = x;
            x += n.max(1);
            if n < SIZES.0 || n > SIZES.1 {
                continue;
            }
            // the line can be two or three pixels thick, its corners soft
            let thick = 1 + n / 9;
            let side = |x: usize, y0: usize, y1: usize| (y0..y1).all(|y| ink(x, y));
            let high = |x: usize| {
                let end = h.min(y + SIZES.1 + 1);
                (y..end).take_while(|y| ink(x, *y)).count()
            };
            let (l, r) = (high(from), high(from + n - 1));
            let m = l.max(r);
            if l.abs_diff(r) > 1 || m.abs_diff(n) > 1 + n / 6 || y + m + 3 >= h || from + n + 3 >= w
            {
                continue;
            }
            let bottom = y + l.min(r) - 1;
            let low = |y: usize| (from..from + n).all(|x| ink(x, y));
            if !low(bottom) || !side(from, y, bottom) {
                continue;
            }
            // nothing sticks out of it, as the strokes of a letter do
            let out = (y..=bottom)
                .filter(|&y| dark(at(from + n + 2, y), left) || dark(at(from - 3, y), left))
                .count()
                + (from..from + n)
                    .filter(|&x| dark(at(x, bottom + 3), left) || dark(at(x, y - 3), left))
                    .count();
            if out > 0 {
                continue;
            }
            let (a, b) = (from + thick + 1, (from + n).saturating_sub(thick + 1));
            let (t, e) = (y + thick + 1, bottom.saturating_sub(thick));
            if b <= a || e <= t {
                continue;
            }
            let all = (b - a) * (e - t);
            let inside = (t..e).flat_map(|y| (a..b).map(move |x| (x, y)));
            let inked = inside.filter(|&(x, y)| ink(x, y)).count();
            // full: a bullet or a sign
            if 10 * inked > 7 * all {
                continue;
            }
            // no print beside it on the left
            let free = |x: usize| (y..=bottom).all(|y| !dark(at(x, y), left));
            let room = from.min(n / 2);
            if !(from - room..from.saturating_sub(2)).all(free) {
                continue;
            }
            // the 口 of 呼 has the rest of its letter close by
            let gap = n.div_ceil(5);
            if !(from + n + 1..from + n + gap).all(|x| x < w && free(x)) {
                continue;
            }
            let place = Boxed {
                text: String::new(),
                x: from as f32,
                y: y as f32,
                w: n as f32,
                h: m as f32,
            };
            let near = |t: &Tick| {
                let d = (t.place.x - place.x).abs().max((t.place.y - place.y).abs());
                d < place.w
            };
            if !found.iter().any(near) {
                let on = 12 * inked > all;
                found.push(Tick { place, on });
            }
        }
    }
    let alike = |a: &Tick, b: &Tick| {
        let (a, b) = (&a.place, &b.place);
        let level = (a.x - b.x).abs() <= 2.0 || (a.y - b.y).abs() <= 2.0;
        a != b && level && (a.w - b.w).abs() <= 1.5 && (a.h - b.h).abs() <= 1.5
    };
    let all = found.clone();
    found.retain(|t| all.iter().any(|o| alike(t, o)));
    found
}

/// Strokes and edges of colour at least `least` long: `at(i, k)` is the pixel `k` of row `i`.
fn strokes(n: usize, len: usize, least: usize, at: &dyn Fn(usize, usize) -> u8) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for i in 1..n {
        let on = runs(len, |k| at(i, k).abs_diff(at(i - 1, k)) >= STEP);
        let mut own: Vec<(usize, usize)> = Vec::new();
        for r in on {
            match own.last_mut() {
                // where another line crosses
                Some(l) if r.0 <= l.1 + 4 => l.1 = r.1,
                _ => own.push(r),
            }
        }
        let long = own.into_iter().filter(|r| r.1 - r.0 + 1 >= least);
        out.extend(long.map(|r| (i, r.0, r.1)));
    }
    out
}

impl Form {
    /// Empty for a photo.
    pub fn new(p: &Picture) -> Form {
        let g = p.gray();
        if !g.is_shot() {
            return Form::default();
        }
        Form {
            ticks: ticks(&g),
            across: strokes(g.h, g.w, 40, &|y, x| g.px[y * g.w + x]),
            down: strokes(g.w, g.h, 20, &|x, y| g.px[y * g.w + x]),
        }
    }

    /// The picture with its boxes made paper, for the reader.
    pub fn without_ticks(&self, p: &Picture) -> Picture {
        let mut out = p.clone();
        for t in &self.ticks {
            let b = &t.place;
            let (x, y) = (b.x as usize, b.y as usize);
            let i = 4 * (y * p.w + x - 3);
            let paper: [u8; 4] = [p.px[i], p.px[i + 1], p.px[i + 2], p.px[i + 3]];
            let (r, e) = (x + b.w as usize + 2, y + b.h as usize + 2);
            for y in y.saturating_sub(2)..e.min(p.h) {
                for px in
                    out.px[4 * (y * p.w + x - 2)..4 * (y * p.w + r.min(p.w))].chunks_exact_mut(4)
                {
                    px.copy_from_slice(&paper);
                }
            }
        }
        out
    }

    /// A ruled line stands between these two pieces of print. It is longer than both: the line
    /// under a word is none. A box around a value (脈拍 [62] 回/分) does not part it from its name.
    pub fn apart(&self, a: &Boxed, b: &Boxed) -> bool {
        let mid = |b: &Boxed| (b.x + b.w / 2.0, b.y + b.h / 2.0);
        let h = a.h.min(b.h);
        let ((ax, ay), (bx, by)) = (mid(a), mid(b));
        let between = |lines: &[Line], (from, to): (f32, f32), (l, r): (f32, f32), least: f32| {
            lines.iter().any(|&(at, f, t)| {
                let (at, f, t) = (at as f32, f as f32, t as f32);
                at > from.min(to) && at < from.max(to) && f <= l && t >= r && t - f >= least
            })
        };
        let wide = (a.x.min(b.x) - 0.1 * h, (a.x + a.w).max(b.x + b.w) + 0.1 * h);
        let long = wide.1 - wide.0 + 0.5 * h;
        if (ay - by).abs() > 0.6 * h && between(&self.across, (ay, by), wide, long) {
            return true;
        }
        let high = (a.y.min(b.y) + 0.1 * h, (a.y + a.h).max(b.y + b.h) - 0.1 * h);
        let value = |b: &Boxed| b.text.starts_with(|c: char| c.is_numeric());
        let level = (ay - by).abs() < 0.6 * h;
        level
            && !value(a)
            && !value(b)
            && between(
                &self.down,
                (ax, bx),
                high,
                (1.7 * a.h.max(b.h)).max(high.1 - high.0),
            )
    }

    /// Two words of a line that touch and have no line between them: one word, wherever a table
    /// was thought to end. False where nothing is known of the lines.
    pub fn touch(&self, a: &Boxed, b: &Boxed) -> bool {
        if self.down.is_empty() || b.x - (a.x + a.w) > 0.5 * a.h.max(b.h) {
            return false;
        }
        let (from, to) = (a.x + a.w / 2.0, b.x + b.w / 2.0);
        let (top, end) = (a.y.max(b.y), (a.y + a.h).min(b.y + b.h));
        !self.down.iter().any(|&(x, t, e)| {
            let (x, t, e) = (x as f32, t as f32, e as f32);
            x > from && x < to && t <= top + 0.2 * a.h && e >= end - 0.2 * a.h
        })
    }

    /// Pieces of print that no line parts.
    pub fn groups(&self, parts: &[Boxed]) -> Vec<Vec<Boxed>> {
        let mut out: Vec<Vec<Boxed>> = Vec::new();
        for p in parts {
            let own = |g: &&mut Vec<Boxed>| g.iter().all(|o| !self.apart(o, p));
            match out.iter_mut().find(own) {
                Some(g) => g.push(p.clone()),
                None => out.push(vec![p.clone()]),
            }
        }
        out
    }

    /// Takes the words of the choices out of `lines`: for each box what stands on its right, up
    /// to the next one, in one line or wrapped.
    pub fn take(&self, lines: &mut Vec<Vec<Boxed>>) -> Vec<(Tick, Vec<Boxed>)> {
        let mut out: Vec<(Tick, Vec<Boxed>)> = Vec::new();
        if self.ticks.is_empty() {
            return out;
        }
        let mut own: Vec<Vec<Boxed>> = vec![Vec::new(); self.ticks.len()];
        let mid = |b: &Boxed| (b.x + b.w / 2.0, b.y + b.h / 2.0);
        for l in lines.iter_mut() {
            l.retain(|b| {
                let (x, y) = mid(b);
                let near = |t: &&Tick| {
                    let p = &t.place;
                    let reach = 0.95 * p.h.max(b.h);
                    x > p.x + p.w && (mid(p).1 - y).abs() <= reach
                };
                let rank = |t: &Tick| {
                    let side = (t.place.x / t.place.w).round() as i32;
                    (side, -((mid(&t.place).1 - y).abs() * 8.0) as i32)
                };
                let all = self.ticks.iter().enumerate().filter(|t| near(&t.1));
                let Some((i, t)) = all.max_by_key(|t| rank(t.1)) else {
                    return true;
                };
                if self.apart(
                    &Boxed {
                        text: String::new(),
                        ..t.place.clone()
                    },
                    b,
                ) {
                    return true;
                }
                own[i].push(b.clone());
                false
            });
        }
        let mut back: Vec<Vec<Boxed>> = Vec::new();
        for (t, words) in self.ticks.iter().zip(own) {
            // printed lines from the top
            let mut rows: Vec<Vec<Boxed>> = Vec::new();
            let mut words = words;
            words.sort_by(|a, b| mid(a).1.total_cmp(&mid(b).1));
            for b in words {
                match rows
                    .iter_mut()
                    .find(|r| (mid(&r[0]).1 - mid(&b).1).abs() < 0.45 * b.h)
                {
                    Some(r) => r.push(b),
                    None => rows.push(vec![b]),
                }
            }
            let mut parts = Vec::new();
            for mut r in rows {
                r.sort_by(|a, b| a.x.total_cmp(&b.x));
                // what stands far to the right is something else
                let mut end = t.place.x + t.place.w;
                let mut n = 0;
                for b in &r {
                    if b.x - end > 1.8 * b.h.max(t.place.h) {
                        break;
                    }
                    end = b.x + b.w;
                    n += 1;
                }
                let rest = r.split_off(n);
                if !rest.is_empty() {
                    back.push(rest);
                }
                parts.extend(paste::line_of(&r));
            }
            if !parts.is_empty() {
                out.push((t.clone(), parts));
            }
        }
        lines.extend(back);
        lines.retain(|l| !l.is_empty());
        out
    }

    /// The choices as frames, each row of them after the question on its left.
    pub fn put(&self, taken: Vec<(Tick, Vec<Boxed>)>, page: &mut Page) {
        let mut taken = taken;
        let row = |t: &Tick| (t.place.y / t.place.h).round() as i32;
        taken.sort_by(|a, b| {
            let x = a.0.place.x.total_cmp(&b.0.place.x);
            row(&a.0).cmp(&row(&b.0)).then(x)
        });
        let mut last: Option<(i32, usize)> = None;
        for (t, parts) in taken {
            let text: String = parts.iter().map(|b| b.text.trim()).collect();
            let y = t.place.y + t.place.h / 2.0;
            let at = match last {
                Some((r, i)) if r == row(&t) => i + 1,
                _ => {
                    // the frame beside it that stands nearest on its left: its question
                    let h = t.place.h;
                    let beside = page.frames.iter().enumerate().filter(|(_, f)| {
                        let p = &f.place;
                        let level = p.y < y + h && p.y + p.h.max(2.5 * h) > y - h;
                        level && p.x < t.place.x && !f.text.starts_with(['□', '☑'])
                    });
                    // in one column the one that begins last
                    let column = |f: &crate::page::Frame| (f.place.x / (3.0 * h)) as i32;
                    let near = beside.max_by(|a, b| {
                        let below = a.1.place.y.total_cmp(&b.1.place.y);
                        column(a.1).cmp(&column(b.1)).then(below)
                    });
                    near.map_or(page.frames.len(), |f| f.0 + 1)
                }
            };
            page.insert(at, &parts, format!("{}{text}", t.sign()));
            last = Some((row(&t), at));
        }
    }
}

/// As `Read` carries it: made once for a picture.
pub type Shared = Arc<Form>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{compose_form, Read, Rules};

    fn boxed(text: &str, x: f32, y: f32) -> Boxed {
        let w = 14.0 * text.chars().count() as f32;
        let (text, h) = (text.to_string(), 14.0);
        Boxed { text, x, y, w, h }
    }

    /// A screen with ruled rows and, in one of them, boxes to tick (the third one ticked).
    fn screen() -> Picture {
        let (w, h) = (800, 400);
        let px = [250, 250, 250, 0].repeat(w * h);
        let mut p = Picture { w, h, px };
        let mut dot = |x: usize, y: usize| p.px[4 * (y * w + x)..][..3].fill(60);
        for y in [60, 100, 140, 180, 220] {
            (50..750).for_each(|x| dot(x, y));
        }
        for x in [50, 300, 749] {
            (60..=220).for_each(|y| dot(x, y));
        }
        for x in [320, 440, 560] {
            for k in 0..14 {
                for (x, y) in [(x + k, 113), (x + k, 126), (x, 113 + k), (x + 13, 113 + k)] {
                    dot(x, y);
                }
            }
        }
        (3..11).for_each(|k| (0..2).for_each(|d| dot(560 + k + d, 113 + k)));
        p
    }

    #[test]
    fn boxes_are_found_and_taken_out() {
        let p = screen();
        let form = Form::new(&p);
        let at: Vec<(f32, bool)> = form.ticks.iter().map(|t| (t.place.x, t.on)).collect();
        assert_eq!(at, [(320.0, false), (440.0, false), (560.0, true)]);
        let bare = form.without_ticks(&p);
        assert!(Form::new(&bare).ticks.is_empty());
        // the ruled lines are all there
        assert_eq!(bare.gray().px[100 * 800 + 400], 60);
    }

    #[test]
    fn each_choice_by_itself_and_nothing_over_a_line() {
        let form = Arc::new(Form::new(&screen()));
        let row = |t: &[(&str, f32, f32)]| t.iter().map(|&(t, x, y)| boxed(t, x, y)).collect();
        let read = Read {
            lines: vec![
                row(&[("行き来の仕方や押し車の要る場面を書いて", 54.0, 70.0)]),
                row(&[
                    ("見え方は？", 54.0, 113.0),
                    ("普通", 340.0, 113.0),
                    ("悪い", 460.0, 113.0),
                ]),
                row(&[("動きが分か", 580.0, 106.0)]),
                row(&[("る程度", 580.0, 121.0)]),
                row(&[("身長はいくつですか？", 54.0, 150.0)]),
            ],
            w: 800.0,
            h: 400.0,
            form,
            ..Default::default()
        };
        // no table was found at all
        let page = compose_form(&read, &Rules::default(), &[]);
        let all: Vec<&str> = page.frames.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(
            all,
            [
                "行き来の仕方や押し車の要る場面を書いて",
                "見え方は？",
                "□普通",
                "□悪い",
                "☑動きが分かる程度",
                "身長はいくつですか？"
            ]
        );
    }

    #[test]
    fn a_photo_has_no_form() {
        let mut p = screen();
        for (i, v) in p.px.iter_mut().enumerate() {
            *v = v.saturating_sub((i / 4 / 800 + i / 4 % 800 / 7 * 3) as u8 % 9);
        }
        p = p.levelled(1.0);
        assert!(Form::new(&p).ticks.is_empty());
    }
}
