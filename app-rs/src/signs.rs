//! A table of short signs, a month of shifts (休, Dﾃ, A4). The reader of Windows takes such a
//! page for vertical writing or for one upside down, and leaves a sign that stands alone
//! unread; between words of a sentence it reads the same sign. So the cells are found by the
//! ruled lines and read one by one, each inside a sentence. Nothing here depends on the reader.
use crate::page::{self, Gray, Rules};
use crate::paste::Boxed;

/// The height of the print between the words of the sentence, and of their picture.
const PRINT: f32 = 40.0;
const HIGH: usize = 110;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// row and column
    pub at: (usize, usize),
    /// where its print stands
    pub place: Boxed,
}

pub struct Table {
    /// black on white, without the ruled lines
    bare: Gray,
    pub cells: Vec<Cell>,
    /// the usual height of the print
    pub letter: f32,
    pub place: Boxed,
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// The table of a level picture, if it is one of short signs.
pub fn find(g: &Gray) -> Option<Table> {
    let rules = page::rules(g);
    let gaps = |l: &[f32]| l.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
    if rules.across.len() < 4 || rules.down.len() < 6 {
        return None;
    }
    let row = median(gaps(&rules.across));
    let r = 8.max((0.6 * row) as usize);
    let clear = g.dark_on_light(r).flat(r);
    let bare = page::without_rules(&clear, &rules, 0.5 * row);
    let cells = cells(&bare, &rules);
    let letter = median(cells.iter().map(|c| c.place.h).collect());
    let short = |c: &&Cell| c.place.w < 3.2 * letter && c.place.h < 1.5 * letter;
    let n = cells.iter().filter(short).count();
    if letter < 6.0 || n < 20 || 10 * n < 7 * cells.len() {
        return None;
    }
    let (x, y) = (rules.down[0], rules.across[0]);
    Some(Table {
        bare,
        cells,
        letter,
        place: Boxed {
            text: String::new(),
            x,
            y,
            w: rules.down[rules.down.len() - 1] - x,
            h: rules.across[rules.across.len() - 1] - y,
        },
    })
}

/// The cells with print in them, row by row.
fn cells(bare: &Gray, rules: &Rules) -> Vec<Cell> {
    const INK: u8 = 170;
    let mut out = Vec::new();
    for (r, v) in rules.across.windows(2).enumerate() {
        for (c, h) in rules.down.windows(2).enumerate() {
            let inside = |a: f32, b: f32| (a as usize + 2, (b as usize).saturating_sub(1));
            let ((x0, x1), (y0, y1)) = (inside(h[0], h[1]), inside(v[0], v[1]));
            let (mut l, mut t, mut right, mut low) = (usize::MAX, usize::MAX, 0, 0);
            for y in y0..y1 {
                for x in x0..x1 {
                    if bare.px[y * bare.w + x] < INK {
                        (l, t) = (l.min(x), t.min(y));
                        (right, low) = (right.max(x + 1), low.max(y + 1));
                    }
                }
            }
            if l < right && (low - t) as f32 > 0.15 * (v[1] - v[0]) {
                out.push(Cell {
                    at: (r, c),
                    place: Boxed {
                        text: String::new(),
                        x: l as f32,
                        y: t as f32,
                        w: (right - l) as f32,
                        h: (low - t) as f32,
                    },
                });
            }
        }
    }
    out
}

impl Table {
    /// The cell between the words `before` and `after` (pictures as high as each other, black
    /// on white), and from where to where it stands.
    pub fn sentence(&self, c: &Cell, before: &Gray, after: &Gray) -> (Gray, (f32, f32)) {
        let k = (PRINT / self.letter).min((HIGH - 10) as f32 / c.place.h);
        let mut sign = self.bare.cut(&c.place, 2 + (0.1 * self.letter) as usize);
        // a coloured cell: its paper is a little darker
        for p in &mut sign.px {
            *p = if *p > 210 { 255 } else { *p };
        }
        let sign = sign.resized(k);
        let w = before.w + sign.w + after.w;
        let mut px = vec![255u8; w * HIGH];
        let mut put = |g: &Gray, left: usize, top: usize| {
            for (y, row) in g.px.chunks_exact(g.w.max(1)).enumerate() {
                if top + y < HIGH {
                    let to = (top + y) * w + left;
                    px[to..to + g.w].copy_from_slice(row);
                }
            }
        };
        put(before, 0, 0);
        put(&sign, before.w, (HIGH - sign.h.min(HIGH)) / 2);
        put(after, before.w + sign.w, 0);
        let at = (before.w as f32, (before.w + sign.w) as f32);
        (Gray { w, h: HIGH, px }, at)
    }
}

/// The height a picture of the words of the sentence has to have, its print in the middle.
pub const WORDS: usize = HIGH;

/// The slant of the ruled lines, in degrees clockwise: at the right turn they add up to few
/// rows with much ink.
pub fn slant(g: &Gray) -> f32 {
    let step = g.w.max(g.h).div_ceil(1000);
    let flat = g.flat(8.max(g.w / 80));
    let (w, h) = (g.w / step, g.h / step);
    let mut ink = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let mut all = (0..step * step)
                .map(|i| flat.px[(y * step + i / step) * flat.w + x * step + i % step]);
            if all.any(|p| p < 150) {
                ink.push((x as f32 - w as f32 / 2.0, y as f32));
            }
        }
    }
    let sum = |angle: f32| -> u64 {
        let t = angle.to_radians().tan();
        let mut rows = vec![0u64; h + w + 2];
        for (x, y) in &ink {
            rows[(y - x * t + w as f32 / 2.0).max(0.0) as usize] += 1;
        }
        rows.iter().map(|n| n * n).sum()
    };
    let best = |all: &mut dyn Iterator<Item = f32>| {
        all.map(|a| (sum(a), a))
            .max_by_key(|s| s.0)
            .map_or(0.0, |s| s.1)
    };
    let near = best(&mut (-32..=32).map(|i| i as f32 / 4.0));
    best(&mut (-5..=5).map(|i| near + i as f32 / 20.0))
}

impl Gray {
    /// `k` times as large, between the pixels in proportion.
    pub fn resized(&self, k: f32) -> Gray {
        let size = |v: usize| ((v as f32 * k).round() as usize).max(1);
        let (w, h) = (size(self.w), size(self.h));
        if self.px.is_empty() {
            return Gray {
                w,
                h,
                px: vec![255; w * h],
            };
        }
        // shrinking: each new pixel is the mean of a few points of its square
        let n = (1.0 / k).ceil().max(1.0) as usize;
        let at = |x: f32, y: f32| {
            let (x, y) = (
                x.clamp(0.0, (self.w - 1) as f32),
                y.clamp(0.0, (self.h - 1) as f32),
            );
            let (x0, y0) = (x as usize, y as usize);
            let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
            let (u, v) = (x - x0 as f32, y - y0 as f32);
            let p = |x: usize, y: usize| self.px[y * self.w + x] as f32;
            (p(x0, y0) * (1.0 - u) + p(x1, y0) * u) * (1.0 - v)
                + (p(x0, y1) * (1.0 - u) + p(x1, y1) * u) * v
        };
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let part = |v: usize, i: usize| (v as f32 + (i as f32 + 0.5) / n as f32) / k - 0.5;
                let all = (0..n * n).map(|i| at(part(x, i % n), part(y, i / n)));
                px.push((all.sum::<f32>() / (n * n) as f32 + 0.5) as u8);
            }
        }
        Gray { w, h, px }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trial: P5 files of MAGI_PGM.
    #[test]
    #[ignore = "trial"]
    fn pgm() {
        let mut fs: Vec<_> = std::fs::read_dir(std::env::var("MAGI_PGM").unwrap())
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "pgm"))
            .collect();
        fs.sort();
        for f in fs {
            let b = std::fs::read(&f).unwrap();
            let head: Vec<usize> = String::from_utf8_lossy(&b[3..30])
                .split_whitespace()
                .take(3)
                .map(|n| n.parse().unwrap())
                .collect();
            let (w, h) = (head[0], head[1]);
            let g = Gray {
                w,
                h,
                px: b[b.len() - w * h..].to_vec(),
            };
            let t0 = std::time::Instant::now();
            let a = slant(&g);
            let ms = t0.elapsed().as_millis();
            let px = g.px.iter().flat_map(|&p| [p, p, p, 255]).collect();
            let p = crate::overlay::Picture { w, h, px };
            let t = find(&p.levelled(a).gray());
            println!(
                "{:?} slant {a} {ms} ms, {:?}",
                f.file_name().unwrap(),
                t.as_ref().map(|t| (t.cells.len(), t.letter))
            );
            if let Some(t) = t {
                let word = Gray {
                    w: 60,
                    h: WORDS,
                    px: vec![200; 60 * WORDS],
                };
                for c in t.cells.iter().filter(|c| c.at.0 == 2) {
                    let (s, _) = t.sentence(c, &word, &word);
                    std::fs::write(f.with_extension(format!("c{:02}.bmp", c.at.1)), s.bmp())
                        .unwrap();
                }
            }
        }
    }
}
