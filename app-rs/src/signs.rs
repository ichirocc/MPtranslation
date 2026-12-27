//! A table of short signs, a month of shifts (休, Dﾃ, A4). The reader of Windows takes such a
//! page for vertical writing or for one upside down, and leaves a sign that stands alone
//! unread; between words of a sentence it reads the same sign. So the cells are found by the
//! ruled lines and read one by one, each inside a sentence. Nothing here depends on the reader.
use crate::page::{self, Gray, Rules};
use crate::paste::Boxed;

/// A way to show a sign: how high its print is made, and the words around it. `alike`: the
/// words are drawn as small as the print of the table and made larger with it, so that they
/// are as blurred. 90 ways were tried (18 signs, 5 sizes of print, with and without blur):
/// these three read best together, 92% of the signs, the first alone 89%.
pub struct Way {
    pub print: f32,
    pub alike: bool,
    pub words: [&'static str; 2],
}

pub const WAYS: [Way; 3] = [
    Way {
        print: 52.0,
        alike: true,
        words: ["勤務は", "です"],
    },
    Way {
        print: 32.0,
        alike: false,
        words: ["勤務「", "」です"],
    },
    Way {
        print: 52.0,
        alike: false,
        words: ["勤務「", "」です"],
    },
];

/// How high kanji are in a font of 1.
const KANJI: f32 = 0.88;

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
    let rules = table_only(&clear, rules);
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

/// The edge of a sheet on a desk is a line too: the rows and columns at the ends that the lines
/// across them do not run through are taken off.
fn table_only(g: &Gray, mut rules: Rules) -> Rules {
    // how many of `lines` run from `a` to `b`; `at`: the place on the picture
    let through =
        |lines: &[f32], a: f32, b: f32, at: &dyn Fn(usize, usize) -> usize, most: usize| {
            let (a, b) = (a as usize + 3, (b as usize).saturating_sub(3));
            let runs = |l: f32| {
                let near = (l as usize).saturating_sub(2)..(l as usize + 3).min(most);
                let dark = |i: &usize| near.clone().any(|l| g.px[at(l, *i)] < 215);
                10 * (a..b).filter(dark).count() >= 7 * b.saturating_sub(a)
            };
            2 * lines.iter().filter(|l| runs(**l)).count() > lines.len()
        };
    let up = |x: usize, y: usize| y * g.w + x;
    let side = |y: usize, x: usize| y * g.w + x;
    let ends = |own: &mut Vec<f32>, other: &[f32], at: &dyn Fn(usize, usize) -> usize, most| {
        while own.len() > 2 && !through(other, own[0], own[1], at, most) {
            own.remove(0);
        }
        while own.len() > 2 && !through(other, own[own.len() - 2], own[own.len() - 1], at, most) {
            own.pop();
        }
    };
    let down = rules.down.clone();
    ends(&mut rules.across, &down, &up, g.w);
    let across = rules.across.clone();
    ends(&mut rules.down, &across, &side, g.h);
    rules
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
    /// The size of the font for the words of `way`.
    pub fn font(&self, way: &Way) -> f32 {
        if way.alike {
            self.letter / KANJI
        } else {
            way.print / KANJI
        }
    }

    /// The cell between the `words` of `way` (black on white, their print in the middle), and
    /// from where to where it stands.
    pub fn sentence(&self, c: &Cell, way: &Way, words: &[Gray; 2]) -> (Gray, (f32, f32)) {
        let k = way.print / self.letter;
        let mut sign = self.bare.cut(&c.place, 2 + (0.08 * self.letter) as usize);
        // a coloured cell: its paper is a little darker
        for p in &mut sign.px {
            *p = if *p > 210 { 255 } else { *p };
        }
        let sign = sign.resized(k).sharper(k);
        let larger = |g: &Gray| match way.alike {
            true => g.resized(way.print / self.letter),
            false => g.clone(),
        };
        let parts = [larger(&words[0]), sign, larger(&words[1])];
        const EDGE: usize = 12;
        let w = parts.iter().map(|p| p.w).sum::<usize>() + 2 * EDGE;
        let h = parts.iter().map(|p| p.h).max().unwrap_or(0) + 2 * EDGE;
        let mut px = vec![255u8; w * h];
        let mut left = EDGE;
        for g in &parts {
            for (y, row) in g.px.chunks_exact(g.w.max(1)).enumerate() {
                let to = ((h - g.h) / 2 + y) * w + left;
                px[to..to + g.w].copy_from_slice(row);
            }
            left += g.w;
        }
        let from = (EDGE + parts[0].w) as f32;
        (Gray { w, h, px }, (from, from + parts[1].w as f32))
    }

    /// `g` with the table made paper: the text around it.
    pub fn rest(&self, g: &Gray) -> Gray {
        let mut out = g.clone();
        let p = &self.place;
        let (x0, x1) = (
            (p.x as usize).saturating_sub(3),
            ((p.x + p.w) as usize + 4).min(g.w),
        );
        for y in (p.y as usize).saturating_sub(3)..((p.y + p.h) as usize + 4).min(g.h) {
            out.px[y * g.w + x0..y * g.w + x1].fill(255);
        }
        out
    }
}

// ---------------- which sign it is ----------------

/// The readings of one cell with the spaces and the slips of every table taken out.
pub fn plain(t: &str) -> String {
    let mut cs: Vec<char> = t
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            'Å' | 'å' => 'A',
            '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            c => c,
        })
        .collect();
    if let [a, b] = cs[..] {
        if "cp".contains(a) && !b.is_ascii_lowercase() || "cp".contains(a) && "tij".contains(b) {
            cs[0] = a.to_ascii_uppercase();
        }
        if a.is_ascii_uppercase() && "Il|".contains(b) {
            cs[1] = '1';
        }
    }
    cs.into_iter().collect()
}

/// A Latin letter and a kana (Dテ).
fn letter_kana(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    matches!(c[..], [a, b] if a.is_ascii_uppercase() && ('ァ'..='ン').contains(&b))
}

/// What the reader makes of a narrow kana.
fn like_kana(k: char) -> &'static str {
    match k {
        'ア' => "7JァフT",
        'シ' => "Y/>ノ丿iツ",
        'テ' => "iTj丁ァ",
        'ナ' => "itj+十",
        'オ' => "it木才",
        'ウ' => "9ワ0O)フ",
        _ => "",
    }
}

/// `t` can be the sign `right` misread.
fn can_be(t: &str, right: &str) -> bool {
    let whole = [
        ("田", "B1"),
        ("引", "B1"),
        ("円", "Pシ"),
        ("円", "Pナ"),
        ("門", "Pシ"),
        ("の", "Cウ"),
        ("け", "Cオ"),
        ("木", "休"),
        ("月", "明"),
    ];
    if whole.contains(&(t, right)) {
        return true;
    }
    let (t, r): (Vec<char>, Vec<char>) = (t.chars().collect(), right.chars().collect());
    let [a, b] = r[..] else { return false };
    let second = |c: char| c == b || like_kana(b).contains(c);
    match t[..] {
        // the letter was left out
        [c] => second(c),
        [l, c] => {
            let first = match a {
                'A' => "Aム為",
                'B' => "B日83",
                'C' => "C(",
                'D' => "D0O",
                'P' => "Pｐ",
                _ => "",
            };
            (l == a || first.contains(l)) && second(c)
        }
        _ => false,
    }
}

/// The signs of the cells from their readings (one for each of `WAYS` that was tried), each
/// with the mark for the user, if it needs one. A table uses few signs, each many times: a
/// reading that is none of them but looks like exactly one is that one, and stays marked.
pub fn settle(cells: &[Cell], readings: &[Vec<String>]) -> Vec<(String, Option<String>)> {
    let first: Vec<(String, usize)> = readings
        .iter()
        .map(|r| {
            let r: Vec<String> = r
                .iter()
                .map(|t| plain(t))
                .filter(|t| !t.is_empty())
                .collect();
            let count = |t: &String| r.iter().filter(|o| *o == t).count();
            // of two as frequent the one tried first
            let best = r.iter().rev().max_by_key(|t| count(t));
            best.map_or((String::new(), 0), |t| (t.clone(), count(t)))
        })
        .collect();
    let body = |c: &Cell| c.at.0 > 0 && c.at.1 > 0;
    let mut signs: std::collections::BTreeMap<&str, usize> = Default::default();
    for (_, (t, n)) in cells.iter().zip(&first).filter(|(c, f)| body(c) && f.1 > 1) {
        *signs.entry(t).or_default() += *n;
    }
    let kana = signs.keys().any(|t| letter_kana(t));
    // beside Aア and Dテ a sign like A7 or Di is one of them misread
    let odd = |t: &str| {
        let c: Vec<char> = t.chars().collect();
        kana && match c[..] {
            [a, b] if a.is_ascii_uppercase() => !letter_kana(t) && !"123456".contains(b),
            [a, b] => !is_kanji(a) && (b.is_ascii_digit() || ('ァ'..='ン').contains(&b)),
            [c] => !is_kanji(c) || "田引円門の木月け".contains(c),
            _ => false,
        }
    };
    let known: Vec<&str> = signs
        .iter()
        .filter(|(t, n)| **n >= 3 && !odd(t))
        .map(|(t, _)| *t)
        .collect();
    let one = |((c, (t, n)), all): ((&Cell, &(String, usize)), &Vec<String>)| {
        let mark = |t: &str| Some(t.to_string()).filter(|t| !t.is_empty());
        if !body(c) {
            return (t.clone(), if *n > 1 { None } else { mark(t) });
        }
        if known.contains(&t.as_str()) {
            let other = all
                .iter()
                .map(|o| plain(o))
                .find(|o| o != t && known.contains(&o.as_str()));
            let doubt = other.filter(|_| *n < 2).map(|o| format!("{t}か{o}"));
            return (t.clone(), doubt);
        }
        if *n > 1 && !odd(t) {
            return (t.clone(), None);
        }
        let own: Vec<String> = all.iter().map(|o| plain(o)).collect();
        let read: Vec<&&str> = known
            .iter()
            .filter(|k| own.iter().any(|o| o == *k))
            .collect();
        let like: Vec<&&str> = known
            .iter()
            .filter(|k| own.iter().any(|o| can_be(o, k)))
            .collect();
        match (&read[..], &like[..]) {
            ([k], _) | ([], [k]) => (k.to_string(), Some(format!("{k}か{t}"))),
            _ => (t.clone(), mark(t)),
        }
    };
    cells.iter().zip(&first).zip(readings).map(one).collect()
}

/// A sign that means something alone: a kanji (休, 有, 夜).
fn is_kanji(c: char) -> bool {
    ('一'..='龥').contains(&c)
}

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
    let a = best(&mut (-5..=5).map(|i| near + i as f32 / 20.0));
    // turning blurs the print
    if a.abs() < 0.15 {
        0.0
    } else {
        a
    }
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

impl Gray {
    /// The edges drawn stronger: twice the difference from the picture blurred by `r` added.
    fn sharper(self, r: f32) -> Gray {
        let r = r.max(1.0);
        let n = (2.5 * r).ceil() as isize;
        let one: Vec<f32> = (-n..=n)
            .map(|i| (-0.5 * (i as f32 / r).powi(2)).exp())
            .collect();
        let all: f32 = one.iter().sum();
        let (w, h) = (self.w as isize, self.h as isize);
        let blur = |px: &[f32], dx: isize, dy: isize| -> Vec<f32> {
            let at = |x: isize, y: isize| px[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
            let mut out = Vec::with_capacity(px.len());
            for y in 0..h {
                for x in 0..w {
                    let part = |(i, k): (usize, &f32)| {
                        let i = i as isize - n;
                        k * at(x + i * dx, y + i * dy)
                    };
                    out.push(one.iter().enumerate().map(part).sum::<f32>() / all);
                }
            }
            out
        };
        let px: Vec<f32> = self.px.iter().map(|&p| p as f32).collect();
        let soft = blur(&blur(&px, 1, 0), 0, 1);
        let one = |(p, s): (&f32, &f32)| (p + 2.0 * (p - s)).clamp(0.0, 255.0) as u8;
        Gray {
            px: px.iter().zip(&soft).map(one).collect(),
            ..self
        }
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
            let t = t.unwrap();
            let word = || Gray {
                w: 30,
                h: 40,
                px: vec![200; 1200],
            };
            for c in t.cells.iter().filter(|c| c.at.0 == 2) {
                let t0 = std::time::Instant::now();
                let (s, _) = t.sentence(c, &WAYS[0], &[word(), word()]);
                if c.at.1 == 1 {
                    println!("{:?}", t0.elapsed());
                }
                std::fs::write(f.with_extension(format!("c{:02}.bmp", c.at.1)), s.bmp()).unwrap();
            }
        }
    }
}
