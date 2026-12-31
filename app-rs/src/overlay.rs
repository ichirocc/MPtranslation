//! The translated picture (docs/picture-translation.md, 3.2): the print of every translated
//! frame is painted over with its paper, and the translation is fitted into the blank room
//! around it. Ruled lines, coloured bands, photos and what stays as it is are not touched.
//! Nothing here draws letters: `Measure` says how large a text comes out.
use crate::page::{Gray, Page};
use crate::paste::Boxed;

/// Text is not smaller than this share of the print it replaces, as long as blank rows
/// (`Seen::roomier`) can give it room.
const SMALLEST: f32 = 0.7;

/// Where they cannot, it is this small at the least and gets a frame (Placed::tiny): it can be
/// read large in the panel. Only below that the print stays (Placed::cut): the user wants no
/// Japanese left where there is a translation. Half a sentence can
/// say the opposite of the whole one, so it is never cut short.
const TINY: f32 = 0.1;

/// Width and height of a text of this letter size, wrapped at this width.
pub type Measure<'a> = dyn Fn(&str, f32, f32) -> (f32, f32) + 'a;

/// A picture in colour: blue, green, red and an unused byte, row by row from the top.
#[derive(Clone, Default, PartialEq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    /// its size only: millions of pixels say nothing in a message
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Picture {}x{}", self.w, self.h)
    }
}

/// A pasted picture that was read: kept to show its translation.
#[derive(Debug)]
pub struct Seen {
    pub page: Page,
    pub picture: Picture,
}

/// A translation and where it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// the frame of the page
    pub frame: usize,
    pub text: String,
    pub x: f32,
    pub y: f32,
    /// it is wrapped at this width
    pub w: f32,
    pub h: f32,
    pub size: f32,
    /// colour as 0xRRGGBB
    pub ink: u32,
    /// it had no room: the print stays, and this is its place, to be framed
    pub cut: bool,
    /// it is there, but in very small letters: to be framed too
    pub tiny: bool,
}

fn luma(p: &[u8]) -> i32 {
    (p[0] as i32 * 29 + p[1] as i32 * 150 + p[2] as i32 * 77) >> 8
}

/// Whole pixels: left, top, right, bottom (the last two not included).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    l: usize,
    t: usize,
    r: usize,
    b: usize,
}

impl Picture {
    pub fn gray(&self) -> Gray {
        Gray {
            w: self.w,
            h: self.h,
            px: self.px.chunks_exact(4).map(|p| luma(p) as u8).collect(),
        }
    }

    fn at(&self, x: usize, y: usize) -> &[u8] {
        let i = 4 * (y * self.w + x);
        &self.px[i..i + 4]
    }

    /// The picture turned so that lines lying at `angle` (degrees, clockwise) are level.
    pub fn levelled(&self, angle: f32) -> Picture {
        if angle.abs() < 0.05 || self.px.is_empty() {
            return self.clone();
        }
        let (sin, cos) = angle.to_radians().sin_cos();
        let (cx, cy) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..self.h {
            for x in 0..self.w {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let fx = (cx + dx * cos - dy * sin - 0.5).clamp(0.0, (self.w - 1) as f32);
                let fy = (cy + dx * sin + dy * cos - 0.5).clamp(0.0, (self.h - 1) as f32);
                let (x0, y0) = (fx as usize, fy as usize);
                let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
                let (u, v) = (fx - x0 as f32, fy - y0 as f32);
                for c in 0..4 {
                    let at = |x, y| self.at(x, y)[c] as f32;
                    let up = at(x0, y0) * (1.0 - u) + at(x1, y0) * u;
                    let low = at(x0, y1) * (1.0 - u) + at(x1, y1) * u;
                    px.push((up * (1.0 - v) + low * v + 0.5) as u8);
                }
            }
        }
        Picture { px, ..*self }
    }

    /// No larger than `w` x `h`, each new pixel the mean of those it stands for: small print
    /// stays as clear as it can.
    pub fn shrunk(&self, w: usize, h: usize) -> Picture {
        if self.w <= w && self.h <= h || self.px.is_empty() {
            return self.clone();
        }
        let k = (w as f32 / self.w as f32).min(h as f32 / self.h as f32);
        let size = |v: usize| ((v as f32 * k) as usize).max(1);
        let (w, h) = (size(self.w), size(self.h));
        // where the pixels of a side begin, in the old picture
        let from = |i: usize, new: usize, old: usize| i * old / new;
        let mut px = Vec::with_capacity(4 * w * h);
        for y in 0..h {
            let (t, b) = (from(y, h, self.h), from(y + 1, h, self.h));
            for x in 0..w {
                let (l, r) = (from(x, w, self.w), from(x + 1, w, self.w));
                let mut sum = [0u32; 4];
                for yy in t..b {
                    for p in self.px[4 * (yy * self.w + l)..4 * (yy * self.w + r)].chunks_exact(4) {
                        for (s, v) in sum.iter_mut().zip(p) {
                            *s += *v as u32;
                        }
                    }
                }
                let n = ((b - t) * (r - l)).max(1) as u32;
                px.extend(sum.map(|s| ((s + n / 2) / n) as u8));
            }
        }
        Picture { w, h, px }
    }

    /// The part around a box, `more` pixels on every side.
    pub fn crop(&self, b: &Boxed, more: f32) -> Picture {
        let b = Boxed {
            text: String::new(),
            x: b.x - more,
            y: b.y - more,
            w: b.w + 2.0 * more,
            h: b.h + 2.0 * more,
        };
        let Some(a) = self.area(&b) else {
            return Picture::default();
        };
        let rows =
            (a.t..a.b).flat_map(|y| &self.px[4 * (y * self.w + a.l)..4 * (y * self.w + a.r)]);
        Picture {
            w: a.r - a.l,
            h: a.b - a.t,
            px: rows.copied().collect(),
        }
    }

    fn area(&self, b: &Boxed) -> Option<Area> {
        let a = Area {
            l: b.x.max(0.0) as usize,
            t: b.y.max(0.0) as usize,
            r: ((b.x + b.w).ceil().max(0.0) as usize).min(self.w),
            b: ((b.y + b.h).ceil().max(0.0) as usize).min(self.h),
        };
        (a.l < a.r && a.t < a.b).then_some(a)
    }

    /// The middle of the colours in an area: its paper, as print covers less than half of it.
    fn paper(&self, a: Area) -> [u8; 4] {
        std::array::from_fn(|c| {
            let mut n = [0usize; 256];
            for y in a.t..a.b {
                (a.l..a.r).for_each(|x| n[self.at(x, y)[c] as usize] += 1);
            }
            let half = (a.r - a.l) * (a.b - a.t) / 2;
            let mut sum = 0;
            let mid = n.iter().position(|k| {
                sum += k;
                sum > half
            });
            mid.unwrap_or(255) as u8
        })
    }

    /// The paper of a printed line of this height. Dense letters fill their box: then the paper
    /// is what lies around it.
    fn paper_of(&self, a: Area, high: usize) -> [u8; 4] {
        let inside = self.paper(self.grown(a, [1; 4], |_| true));
        let edge = high.div_ceil(6).max(2);
        let rim = self.rim(self.grown(a, [edge; 4], |_| true), a);
        match (luma(&inside) - luma(&rim)).abs() > 20 {
            true => rim,
            false => inside,
        }
    }

    /// The middle of the colours between an area and one inside it.
    fn rim(&self, a: Area, inside: Area) -> [u8; 4] {
        let mut all: Vec<&[u8]> = (a.t..a.b)
            .flat_map(|y| (a.l..a.r).map(move |x| (x, y)))
            .filter(|&(x, y)| x < inside.l || x >= inside.r || y < inside.t || y >= inside.b)
            .map(|(x, y)| self.at(x, y))
            .collect();
        all.sort_by_key(|c| luma(c));
        let mid = all.get(all.len() / 2);
        mid.map_or_else(|| self.paper(inside), |c| [c[0], c[1], c[2], c[3]])
    }

    /// The colour of the print in an area: the middle of what differs most from the paper.
    fn ink(&self, a: Area, paper: [u8; 4]) -> u32 {
        let p = luma(&paper);
        let all = || (a.t..a.b).flat_map(|y| (a.l..a.r).map(move |x| self.at(x, y)));
        let far = all().map(|c| (luma(c) - p).abs()).max().unwrap_or(0);
        let mut print: Vec<&[u8]> = all()
            .filter(|c| 10 * (luma(c) - p).abs() >= 7 * far)
            .collect();
        print.sort_by_key(|c| luma(c));
        let c = print.get(print.len() / 2).copied().unwrap_or(&[0, 0, 0, 0]);
        (c[2] as u32) << 16 | (c[1] as u32) << 8 | c[0] as u32
    }

    /// How many pixels of a strip are not paper.
    fn marks(&self, a: Area, paper: [u8; 4]) -> usize {
        let p = luma(&paper);
        let mark = |c: &[u8]| {
            (luma(c) - p).abs() > 36
                || c.iter()
                    .zip(&paper)
                    .take(3)
                    .any(|(a, b)| a.abs_diff(*b) > 60)
        };
        (a.t..a.b)
            .map(|y| (a.l..a.r).filter(|&x| mark(self.at(x, y))).count())
            .sum()
    }

    /// `a` made larger on one side after the other, while the next strip passes `ok`.
    fn grown(&self, mut a: Area, most: [usize; 4], ok: impl Fn(Area) -> bool) -> Area {
        for (side, most) in most.into_iter().enumerate() {
            for _ in 0..most {
                let s = match side {
                    0 if a.r < self.w => Area {
                        l: a.r,
                        r: a.r + 1,
                        ..a
                    },
                    1 if a.l > 0 => Area {
                        l: a.l - 1,
                        r: a.l,
                        ..a
                    },
                    2 if a.b < self.h => Area {
                        t: a.b,
                        b: a.b + 1,
                        ..a
                    },
                    3 if a.t > 0 => Area {
                        t: a.t - 1,
                        b: a.t,
                        ..a
                    },
                    _ => break,
                };
                if !ok(s) {
                    break;
                }
                match side {
                    0 => a.r += 1,
                    1 => a.l -= 1,
                    2 => a.b += 1,
                    _ => a.t -= 1,
                }
            }
        }
        a
    }

    /// The print of an area made paper. A ruled line that runs through it stays: a stroke
    /// along a row longer than `long`.
    fn wipe(&mut self, a: Area, paper: [u8; 4], long: usize) {
        let one = |x: usize, y: usize| Area {
            l: x,
            t: y,
            r: x + 1,
            b: y + 1,
        };
        for y in a.t..a.b {
            let dark = |x: usize| self.marks(one(a.l + x, y), paper) > 0;
            let rules = crate::page::runs(a.r - a.l, dark);
            let mut from = a.l;
            for (l, r) in rules.into_iter().filter(|r| r.1 - r.0 >= long) {
                let (l, r) = (a.l + l, a.l + r);
                self.fill(
                    Area {
                        l: from,
                        t: y,
                        r: l,
                        b: y + 1,
                    },
                    paper,
                );
                from = r + 1;
            }
            self.fill(
                Area {
                    l: from,
                    t: y,
                    r: a.r,
                    b: y + 1,
                },
                paper,
            );
        }
    }

    fn fill(&mut self, a: Area, c: [u8; 4]) {
        for y in a.t..a.b {
            for x in a.l..a.r {
                let i = 4 * (y * self.w + x);
                self.px[i..i + 4].copy_from_slice(&c);
            }
        }
    }
}

fn size_of(a: Area) -> usize {
    (a.r - a.l) * (a.b - a.t)
}

fn cross(a: Area, b: Area) -> bool {
    a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b
}

/// The largest size, from `size` down to the share `least` of it, at which the text has room.
fn fit(
    text: &str,
    size: f32,
    least: f32,
    (w, h): (f32, f32),
    measure: &Measure,
) -> Option<(f32, f32)> {
    // a word that is wider than the room would be torn (न / याँ)
    let word = widest_word(text, size, measure);
    let mut s = size;
    while s >= least * size {
        let (tw, th) = measure(text, s, w);
        if tw <= w && th <= h && word * s <= w * size {
            return Some((s, th));
        }
        s *= 0.94;
    }
    None
}

fn widest_word(text: &str, size: f32, measure: &Measure) -> f32 {
    let all = text.split_whitespace();
    all.map(|t| measure(t, size, 1e5).0).fold(0.0, f32::max)
}

/// A translation with no room gets it by blank rows put into the picture, for letters of this
/// share of the print.
const WANTED: f32 = 0.9;

/// Print lower than this (pixels) is made twice as large first: the letters of the translation
/// have more fine strokes than print of an old program has room for.
const FINE: f32 = 24.0;
/// No side longer than this after that.
const LONGEST: usize = 6000;

impl Seen {
    /// The same with blank rows where a translation has no room, the ruled lines at the sides
    /// going on through them: a long cell is read at once and not behind a click. None when
    /// nothing had to be made larger.
    pub fn roomier(&self, translated: &[Option<String>], measure: &Measure) -> Option<Seen> {
        let mut new: Option<Seen> = None;
        // a cell beside one that grew has grown with it: looked at again
        for _ in 0..3 {
            let now = new.as_ref().unwrap_or(self);
            // a strip of two lines may become many times as high
            let most = (5 * self.picture.h / 2).max(7 * self.picture.w / 10);
            let left = most.saturating_sub(now.picture.h);
            let more = now.blank_rows(translated, measure, left);
            if more.is_empty() {
                break;
            }
            new = Some(now.with_rows(&more));
        }
        new
    }

    /// Twice as large, where the print is so low that a translation would be hard to read.
    pub fn larger(&self) -> Option<Seen> {
        let p = &self.picture;
        let parts = self.page.frames.iter().flat_map(|f| &f.parts);
        let mut high: Vec<f32> = parts.map(|b| b.h.min(b.w)).collect();
        high.sort_by(f32::total_cmp);
        let usual = *high.get(high.len() / 2)?;
        if usual >= FINE || 2 * p.w.max(p.h) > LONGEST {
            return None;
        }
        let mut px = Vec::with_capacity(4 * p.px.len());
        for row in p.px.chunks_exact(4 * p.w) {
            let twice: Vec<u8> = row
                .chunks_exact(4)
                .flat_map(|c| c.iter().chain(c).copied())
                .collect();
            px.extend_from_slice(&twice);
            px.extend_from_slice(&twice);
        }
        let mut page = self.page.clone();
        let grow = |b: &mut Boxed| {
            for v in [&mut b.x, &mut b.y, &mut b.w, &mut b.h] {
                *v *= 2.0;
            }
        };
        for f in &mut page.frames {
            f.parts.iter_mut().for_each(grow);
            grow(&mut f.place);
        }
        Some(Seen {
            page,
            picture: Picture {
                w: 2 * p.w,
                h: 2 * p.h,
                px,
            },
        })
    }

    /// After which rows blank ones are wanted, how many, and for which frame.
    fn blank_rows(
        &self,
        translated: &[Option<String>],
        measure: &Measure,
        mut left: usize,
    ) -> Vec<(usize, usize, usize)> {
        let (_, _, tight) = placed_in(&self.page, &self.picture, translated, measure);
        let mut out: Vec<(usize, usize, usize)> = Vec::new();
        let mut done: Vec<Area> = Vec::new();
        for (i, room, high) in tight {
            let Some(Some(text)) = translated.get(i) else {
                continue;
            };
            if done.iter().any(|d| d.t < room.b && room.t < d.b) {
                continue;
            }
            let w = (room.r - room.l) as f32;
            // smaller letters when the picture would become too long
            let rows = [WANTED, 1.05 * SMALLEST].into_iter().find_map(|share| {
                let (tw, th) = measure(text, share * 1.05 * high, w);
                let n = (th + 0.5 * high).ceil() as usize;
                let n = n.saturating_sub(room.b - room.t);
                // a long text in a narrow button would pull the whole picture apart
                let fair = n as f32 <= w.max(6.0 * high);
                let whole = widest_word(text, share * 1.05 * high, measure) <= w;
                (tw <= w && whole && n > 0 && n <= left && fair).then_some(n)
            });
            let Some(n) = rows else {
                continue;
            };
            let Some(y) = self.calm_row(i, room) else {
                continue;
            };
            left -= n;
            done.push(room);
            out.push((y, n, i));
        }
        out.sort_unstable();
        out
    }

    /// A row in the room of a frame that can be there many times: nothing but paper and the
    /// strokes of ruled lines from top to bottom. The last one under the print, else the last
    /// one between its lines.
    fn calm_row(&self, frame: usize, room: Area) -> Option<usize> {
        let p = &self.picture;
        let parts: Vec<Area> = self
            .page
            .frames
            .iter()
            .flat_map(|f| &f.parts)
            .filter_map(|b| p.area(b))
            .collect();
        let own = self.page.frames[frame].parts.first();
        let own = own.and_then(|b| p.area(b))?;
        let paper = p.paper_of(own, own.b - own.t);
        let empty = |a: Area, y: usize, paper| {
            let s = Area {
                t: y,
                b: y + 1,
                ..a
            };
            p.marks(s, paper) <= size_of(s) / 40
        };
        let calm = |y: usize| {
            let beside = parts.iter().filter(|a| a.t <= y && y < a.b);
            let differ = (0..p.w).filter(|&x| {
                let (a, b) = (luma(p.at(x, y)), luma(p.at(x, y - 1)));
                (a - b).abs() > 36
            });
            empty(room, y, paper)
                && beside.clone().all(|a| empty(*a, y, p.paper(*a)))
                && differ.count() <= p.w / 50
        };
        (room.t.max(1)..room.b).rev().find(|&y| calm(y))
    }

    /// `more`: after which row, how many, for which frame; from the top.
    fn with_rows(&self, more: &[(usize, usize, usize)]) -> Seen {
        let p = &self.picture;
        let line = 4 * p.w;
        let mut px =
            Vec::with_capacity(p.px.len() + more.iter().map(|m| m.1 * line).sum::<usize>());
        for (y, row) in p.px.chunks_exact(line).enumerate() {
            px.extend_from_slice(row);
            for m in more.iter().filter(|m| m.0 == y) {
                (0..m.1).for_each(|_| px.extend_from_slice(row));
            }
        }
        let down = |y: f32| -> f32 {
            let above = more.iter().filter(|m| (m.0 as f32) < y.floor());
            y + above.map(|m| m.1).sum::<usize>() as f32
        };
        let moved = |b: &mut Boxed| {
            let low = down(b.y + b.h - 1.0) + 1.0;
            b.y = down(b.y);
            b.h = low - b.y;
        };
        let mut page = self.page.clone();
        for (i, f) in page.frames.iter_mut().enumerate() {
            let low = f.place.y + f.place.h;
            // print is as high as it was: rows can only have come into the blank rim of its box
            for b in &mut f.parts {
                let above = more.iter().filter(|m| (m.0 as f32) < b.y + b.h / 2.0);
                b.y += above.map(|m| m.1).sum::<usize>() as f32;
            }
            moved(&mut f.place);
            // rows under its print are its own too
            let under = more.iter().filter(|m| m.2 == i && m.0 as f32 >= low - 1.0);
            f.place.h += under.map(|m| m.1).sum::<usize>() as f32;
        }
        let h = px.len() / line;
        Seen {
            page,
            picture: Picture { px, h, ..*p },
        }
    }
}

/// The picture without the print of the translated frames, and the translations in their
/// places. `translated`: by frame; None where the original stays (numbers, names).
/// `picture` lies as the frames do (`Picture::levelled`).
pub fn compose(
    page: &Page,
    picture: &Picture,
    translated: &[Option<String>],
    measure: &Measure,
) -> (Picture, Vec<Placed>) {
    let (bare, placed, _) = placed_in(page, picture, translated, measure);
    (bare, placed)
}

/// `compose`, and the room there was for each of those that had too little (the frame, the
/// room, the height of its print; not for vertical writing).
fn placed_in(
    page: &Page,
    picture: &Picture,
    translated: &[Option<String>],
    measure: &Measure,
) -> (Picture, Vec<Placed>, Vec<(usize, Area, f32)>) {
    let mut tight = Vec::new();
    let mut bare = picture.clone();
    let mut out: Vec<Placed> = Vec::new();
    // no room there for others: every frame's print, then the translations
    let mut taken: Vec<(usize, Area)> = Vec::new();
    for (i, f) in page.frames.iter().enumerate() {
        taken.extend(f.parts.iter().filter_map(|b| Some((i, picture.area(b)?))));
    }
    for (i, f) in page.frames.iter().enumerate() {
        let Some(Some(text)) = translated.get(i) else {
            continue;
        };
        let parts: Vec<Area> = f.parts.iter().filter_map(|b| picture.area(b)).collect();
        if parts.is_empty() || text.trim().is_empty() {
            continue;
        }
        let vertical = parts.iter().all(|a| a.b - a.t > 2 * (a.r - a.l));
        let mut print: Vec<usize> = parts
            .iter()
            .map(|a| if vertical { a.r - a.l } else { a.b - a.t })
            .collect();
        print.sort_unstable();
        let high = print[print.len() / 2].max(4);

        let paper = picture.paper_of(parts[0], high);
        let ink = picture.ink(parts[0], paper);
        // Lines side by side (vertical writing): the largest group of one tier.
        let mut room = parts[0];
        let join = |a: Area, b: &Area| Area {
            l: a.l.min(b.l),
            t: a.t.min(b.t),
            r: a.r.max(b.r),
            b: a.b.max(b.b),
        };
        if vertical {
            let mut groups: Vec<Area> = Vec::new();
            for p in &parts {
                match groups.iter_mut().find(|g| g.t < p.b && p.t < g.b) {
                    Some(g) => *g = join(*g, p),
                    None => groups.push(*p),
                }
            }
            room = groups
                .into_iter()
                .max_by_key(|g| size_of(*g))
                .unwrap_or(room);
        } else {
            room = parts.iter().fold(room, join);
            // a later cell of the row, or of another row, begins its column
            let next = page.frames.iter().filter(|g| match (f.cell, g.cell) {
                (Some(a), Some(b)) => b.1 > a.1 && g.place.x > f.place.x,
                _ => false,
            });
            let edge = next.map(|g| g.place.x as usize).min().unwrap_or(picture.w);
            let free = |s: Area| {
                picture.marks(s, paper) <= size_of(s) / 40
                    && !taken.iter().any(|(k, t)| *k != i && cross(*t, s))
            };
            let gap = high / 3;
            let right = edge.saturating_sub(room.r);
            let was = room;
            room = picture.grown(room, [right, 0, 0, 0], free);
            room.r = room.r.saturating_sub(gap).max(was.r);
            let wide = room;
            // (the rows `Seen::roomier` put under the print belong to its place)
            let own = ((f.place.y + f.place.h) as usize).saturating_sub(room.b);
            room = picture.grown(room, [0, 0, 4 * high + own, high], free);
            room.b = room.b.saturating_sub(gap / 3).max(wide.b);
            room.t = (room.t + gap / 3).min(wide.t);
            // Print of an old program touches the line over it, and the reader's box holds the
            // line too: the translation goes between the lines, not over them.
            let line = |y: usize| {
                let s = Area {
                    l: room.l.saturating_sub(high / 2),
                    r: (room.r + high / 2).min(picture.w),
                    t: y,
                    b: y + 1,
                };
                10 * picture.marks(s, paper) >= 9 * size_of(s)
            };
            let near = high * 2 / 5;
            if let Some(y) = (room.t..(was.t + near).min(room.b))
                .rev()
                .find(|y| line(*y))
            {
                room.t = y + 1;
            }
            let low = was.b.saturating_sub(near).max(room.t + 1);
            if let Some(y) = (low..room.b).find(|y| line(*y)) {
                room.b = y;
            }
        }
        let (w, h) = ((room.r - room.l) as f32, (room.b - room.t) as f32);
        let size = 1.05 * high as f32;
        let well = fit(text, size, SMALLEST, (w, h), measure);
        if well.is_none() && !vertical {
            tight.push((i, room, high as f32));
        }
        let Some((size, th)) = well.or_else(|| fit(text, size, TINY, (w, h), measure)) else {
            let all = parts.iter().fold(parts[0], join);
            out.push(Placed {
                frame: i,
                text: String::new(),
                x: all.l as f32,
                y: all.t as f32,
                w: (all.r - all.l) as f32,
                h: (all.b - all.t) as f32,
                size: high as f32,
                ink,
                cut: true,
                tiny: false,
            });
            continue;
        };
        for &a in &parts {
            // the paper beside each line of its own: a shadow, a band of colour
            let edge = high.div_ceil(6).max(2);
            let paper = picture.paper_of(a, high);
            // over the edges of the letters, not over a ruled line
            let clear = |s: Area| 2 * picture.marks(s, paper) < size_of(s);
            let mut all = picture.grown(a, [edge; 4], clear);
            if !vertical {
                // The reader's box can leave out the first or last letter beside a ruled line.
                // A line runs on above and below, the stroke of a letter does not.
                let rule = |s: Area| {
                    let whole = Area {
                        t: s.t.saturating_sub(high / 2),
                        b: (s.b + high / 2).min(picture.h),
                        ..s
                    };
                    10 * picture.marks(whole, paper) >= 9 * size_of(whole)
                };
                let own = |s: Area| !rule(s) && !taken.iter().any(|(k, t)| *k != i && cross(*t, s));
                all = picture.grown(all, [high, high, 0, 0], own);
            }
            bare.wipe(all, paper, 3 * high);
        }
        // as high as the print was, unless that leaves the room
        let mid = if vertical {
            room.t as f32 + th / 2.0
        } else {
            f.place.y + f.place.h / 2.0
        };
        let low = (room.b as f32 - th).max(room.t as f32);
        let y = (mid - th / 2.0).clamp(room.t as f32, low);
        let p = Placed {
            frame: i,
            text: text.clone(),
            x: room.l as f32,
            y,
            w,
            h: th,
            size,
            ink,
            cut: false,
            tiny: well.is_none(),
        };
        let used = Boxed {
            text: String::new(),
            x: p.x,
            y,
            w,
            h: th,
        };
        taken.extend(picture.area(&used).map(|a| (i, a)));
        out.push(p);
    }
    // One size in a column: a larger cell would look like emphasis.
    let column = |p: &Placed| page.frames[p.frame].cell.map(|c| c.1);
    let drawn = out.iter().filter(|p| !p.cut && !p.tiny);
    let sizes: Vec<_> = drawn.map(|p| (column(p), p.size)).collect();
    for p in out.iter_mut().filter(|p| !p.cut && !p.tiny) {
        let Some(c) = column(p) else { continue };
        let same = sizes.iter().filter(|s| s.0 == Some(c)).map(|s| s.1);
        let least = same.fold(p.size, f32::min);
        if least < p.size {
            let th = measure(&p.text, least, p.w).1;
            p.y += (p.h - th) / 2.0;
            (p.size, p.h) = (least, th);
        }
    }
    (bare, out, tight)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Frame;

    /// letters half as wide as high, lines 1.3 high, wrapped at words
    fn measure(t: &str, size: f32, w: f32) -> (f32, f32) {
        let (mut lines, mut now, mut widest) = (1, 0.0f32, 0.0f32);
        for word in t.split(' ') {
            let n = word.chars().count() as f32 * size / 2.0;
            if now > 0.0 && now + size / 2.0 + n > w {
                lines += 1;
                now = 0.0;
            }
            now += n + if now > 0.0 { size / 2.0 } else { 0.0 };
            widest = widest.max(now);
        }
        (widest, 1.3 * size * lines as f32)
    }

    struct Scene(Picture, Page);
    impl Scene {
        fn new(w: usize, h: usize) -> Scene {
            let px = [250, 250, 250, 0].repeat(w * h);
            Scene(Picture { w, h, px }, Page::default())
        }
        fn paint(&mut self, x: usize, y: usize, w: usize, h: usize, c: [u8; 4]) {
            let (l, t, r, b) = (x, y, x + w, y + h);
            self.0.fill(Area { l, t, r, b }, c);
        }
        /// print: strokes that cover a third of the box
        fn print(
            &mut self,
            x: usize,
            y: usize,
            w: usize,
            h: usize,
            cell: Option<(usize, usize)>,
            c: [u8; 4],
        ) {
            for k in (0..w).step_by(6) {
                self.paint(x + k, y, 2, h, c);
            }
            let place = Boxed {
                text: String::new(),
                x: x as f32,
                y: y as f32,
                w: w as f32,
                h: h as f32,
            };
            self.1.frames.push(Frame {
                text: "字".into(),
                parts: vec![place.clone()],
                place,
                cell,
                doubt: Vec::new(),
                clipped: false,
            });
        }
        fn compose(&self, t: &[&str]) -> (Picture, Vec<Placed>) {
            let t: Vec<_> = t
                .iter()
                .map(|t| (!t.is_empty()).then(|| t.to_string()))
                .collect();
            compose(&self.1, &self.0, &t, &measure)
        }
    }
    const DARK: [u8; 4] = [20, 20, 20, 0];

    #[test]
    fn a_smaller_picture_keeps_its_shape_and_its_mean() {
        let px = (0..40 * 20).flat_map(|i| [(i % 2 * 200) as u8, 10, 20, 0]);
        let p = Picture {
            w: 40,
            h: 20,
            px: px.collect(),
        };
        let s = p.shrunk(20, 100);
        assert_eq!((s.w, s.h, s.px.len()), (20, 10, 800));
        assert!(s.px.chunks_exact(4).all(|p| p == [100, 10, 20, 0]));
        assert_eq!(p.shrunk(40, 20).px, p.px);
        let long = p.shrunk(7, 7);
        assert_eq!((long.w, long.h, long.px.len()), (7, 3, 84));
    }

    #[test]
    fn a_table_keeps_its_lines_and_sizes() {
        let mut s = Scene::new(400, 120);
        for y in [5, 60, 115] {
            s.paint(5, y, 390, 2, DARK);
        }
        for x in [5, 150, 393] {
            s.paint(x, 5, 2, 112, DARK);
        }
        s.print(12, 20, 60, 24, Some((0, 0)), DARK);
        s.print(160, 20, 60, 24, Some((0, 1)), DARK);
        s.print(12, 76, 60, 24, Some((1, 0)), DARK);
        s.print(160, 76, 60, 24, Some((1, 1)), DARK);
        let (bare, p) = s.compose(&["", "short", "a word", "a much longer translation here"]);
        assert_eq!(p.len(), 3);
        // the frame left alone and the ruled lines are as before
        for (x, y) in [(12, 30), (5, 30), (150, 80), (200, 60), (200, 5)] {
            assert_eq!(bare.at(x, y), s.0.at(x, y), "{x} {y}");
        }
        // the print of the others is gone
        for (x, y) in [(160, 30), (172, 43), (12, 80), (214, 99)] {
            assert_eq!(bare.at(x, y), [250, 250, 250, 0], "{x} {y}");
        }
        for q in &p {
            assert!(!q.cut && q.ink == 0x141414, "{q:?}");
            let right = if q.frame == 2 { 150.0 } else { 393.0 };
            let (top, low) = if q.frame == 1 {
                (7.0, 60.0)
            } else {
                (62.0, 115.0)
            };
            assert!(
                q.x + q.w <= right && q.y >= top && q.y + q.h <= low,
                "{q:?}"
            );
        }
        // one size for the second column, set by its longest cell
        assert_eq!(p[0].size, p[2].size);
        assert!(p[2].size < 25.0);
    }

    #[test]
    fn letters_beside_a_rule_go_and_the_rule_stays() {
        let mut s = Scene::new(300, 80);
        s.paint(40, 0, 2, 80, DARK);
        s.paint(0, 21, 300, 1, DARK);
        // the reader's box begins at the third stroke and reaches over the rule above
        s.print(46, 24, 120, 20, None, DARK);
        for b in s.1.frames.iter_mut().flat_map(|f| f.parts.iter_mut()) {
            (b.x, b.y, b.w, b.h) = (58.0, 20.0, 96.0, 24.0);
        }
        let (bare, p) = s.compose(&["a word"]);
        assert!(!p[0].cut);
        for x in 43..175 {
            assert_eq!(bare.at(x, 35), [250, 250, 250, 0], "{x}");
            assert_eq!(bare.at(x, 21), DARK, "{x}");
        }
        assert_eq!(bare.at(40, 35), DARK);
    }

    #[test]
    fn no_room_is_said_and_colours_stay() {
        let mut s = Scene::new(300, 80);
        s.paint(0, 0, 300, 40, [130, 70, 40, 0]);
        s.print(10, 10, 120, 20, None, [255, 255, 255, 0]);
        s.print(10, 50, 60, 20, None, DARK);
        s.paint(80, 42, 3, 36, DARK);
        let (bare, p) = s.compose(&[
            "white on blue",
            &"far too many words for this small place here ".repeat(60),
        ]);
        assert_eq!((p[0].ink, p[0].cut), (0xFFFFFF, false));
        assert_eq!(bare.at(10, 15), [130, 70, 40, 0]);
        assert!(p[0].y + p[0].h <= 40.0);
        // the print stays whole, and nothing is written there
        assert!(p[1].cut && p[1].text.is_empty(), "{:?}", p[1]);
        assert_eq!((p[1].x, p[1].y, p[1].w, p[1].h), (10.0, 50.0, 60.0, 20.0));
        for y in 48..72 {
            for x in 6..74 {
                assert_eq!(bare.at(x, y), s.0.at(x, y));
            }
        }
        assert_eq!(bare.at(81, 60), DARK);
    }

    #[test]
    fn a_long_translation_gets_blank_rows_and_the_table_stays_whole() {
        let mut s = Scene::new(400, 130);
        for y in [5, 60, 122] {
            s.paint(5, y, 390, 2, DARK);
        }
        for x in [5, 150, 393] {
            s.paint(x, 5, 2, 119, DARK);
        }
        s.print(12, 20, 60, 24, Some((0, 0)), DARK);
        s.print(160, 14, 200, 42, Some((0, 1)), DARK);
        s.print(12, 80, 60, 24, Some((1, 0)), DARK);
        s.print(160, 80, 60, 24, Some((1, 1)), DARK);
        for f in s.1.frames.iter_mut().filter(|f| f.place.h > 40.0) {
            // two printed lines
            let mut two = [f.place.clone(), f.place.clone()];
            two[0].h = 19.0;
            (two[1].y, two[1].h) = (37.0, 19.0);
            f.parts = two.to_vec();
        }
        let long = "many words that say what was done in the night ".repeat(3);
        let t = [
            None,
            Some(long.trim().to_string()),
            None,
            Some("a word".into()),
        ];
        assert!(compose(&s.1, &s.0, &t, &measure).1[0].size < 0.55 * 24.0);
        let seen = Seen {
            page: s.1.clone(),
            picture: s.0.clone(),
        };
        let r = seen.roomier(&t, &measure).unwrap();
        let more = r.picture.h - 130;
        assert!((30..260).contains(&more), "{more}");
        assert_eq!(r.picture.px.len(), 4 * 400 * r.picture.h);
        let (bare, p) = compose(&r.page, &r.picture, &t, &measure);
        assert!(p.iter().all(|p| !p.cut && !p.tiny), "{p:?}");
        assert!(p[0].size >= 0.7 * 19.0);
        // inside its cell, whose rules go on; the row below moved down whole
        assert!(
            p[0].y >= 7.0 && p[0].y + p[0].h <= (60 + more) as f32,
            "{p:?}"
        );
        for y in 5..122 + more {
            assert_eq!(bare.at(150, y), DARK, "{y}");
        }
        assert_eq!(bare.at(200, 60 + more), DARK);
        assert_eq!(r.page.frames[2].place.y, (80 + more) as f32);
        assert_eq!(r.page.frames[2].place.h, 24.0);
        assert_eq!(r.page.frames[1].place.h as usize, 42 + more);
        // the print itself is all there
        let dark = |p: &Picture| p.px.chunks_exact(4).filter(|c| **c == DARK).count();
        assert_eq!(dark(&r.picture), dark(&s.0) + more * 6);
        // with room for all nothing changes
        let short = [None, Some("a word".to_string()), None, None];
        assert!(seen.roomier(&short, &measure).is_none());
    }

    #[test]
    fn two_columns_do_not_run_into_each_other() {
        let mut s = Scene::new(400, 60);
        s.print(10, 20, 100, 20, None, DARK);
        s.print(200, 20, 100, 20, None, DARK);
        let (_, p) = s.compose(&["one two three four five six", "one two three four five six"]);
        assert!(p[0].x + p[0].w < 200.0 && p[1].x == 200.0);
        assert!(p.iter().all(|p| !p.cut));
    }

    #[test]
    fn a_tilted_picture_is_levelled() {
        let mut s = Scene::new(201, 101);
        s.paint(0, 50, 201, 1, DARK);
        let back = s.0.levelled(10.0).levelled(-10.0);
        assert!(luma(back.at(130, 50)) < 120 && luma(back.at(130, 60)) > 200);
        // clockwise by 10 degrees: right of the middle the line of the picture lies higher
        let t = s.0.levelled(10.0);
        let dark = (0..101).min_by_key(|&y| luma(t.at(150, y))).unwrap();
        assert!((40..=43).contains(&dark), "{dark}");
        assert_eq!(s.0.levelled(0.0), s.0);
        let c = Boxed {
            text: String::new(),
            x: 195.0,
            y: 48.0,
            w: 20.0,
            h: 4.0,
        };
        let c = s.0.crop(&c, 1.0);
        assert_eq!((c.w, c.h, c.at(3, 3)), (7, 6, &DARK[..]));
    }

    /// Print that touches the line over it: the translation goes under the line.
    #[test]
    fn not_over_a_ruled_line() {
        let mut s = Scene::new(400, 200);
        s.paint(10, 50, 380, 1, [60, 60, 60, 0]);
        s.paint(10, 100, 380, 1, [60, 60, 60, 0]);
        s.print(20, 49, 200, 20, Some((0, 0)), [30, 30, 30, 0]);
        let (_, placed) = s.compose(&["one two three four"]);
        assert!(placed[0].y >= 51.0, "{placed:?}");
        assert!(placed[0].y + placed[0].h <= 100.0, "{placed:?}");
    }

    /// A word wider than its button is made smaller, not torn.
    #[test]
    fn a_word_stays_whole() {
        let torn = |t: &str, size: f32, w: f32| {
            let n = t.chars().count() as f32 * size / 2.0;
            (n.min(w), 1.3 * size * (n / w).ceil())
        };
        let (size, _) = fit("abcdefgh", 20.0, 0.1, (40.0, 100.0), &torn).unwrap();
        assert!(size <= 10.0, "{size}");
    }
}
