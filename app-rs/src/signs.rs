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

    /// Which cells show the same print: for each cell the number of its group.
    pub fn groups(&self) -> Vec<usize> {
        let mut means: Vec<(Vec<f32>, f32)> = Vec::new();
        let print: Vec<Vec<f32>> = self.cells.iter().map(|c| self.shape(c)).collect();
        let mut own = vec![0; print.len()];
        // the second time every group is known from the start
        for _ in 0..2 {
            for (p, own) in print.iter().zip(&mut own) {
                let best = means.iter().map(|(m, _)| alike(p, m)).enumerate();
                let best = best.max_by(|a, b| a.1.total_cmp(&b.1));
                match best.filter(|b| b.1 >= SAME) {
                    Some((i, _)) => {
                        let (m, n) = &mut means[i];
                        for (m, p) in m.iter_mut().zip(p) {
                            *m += (p - *m) / (*n + 1.0);
                        }
                        *n += 1.0;
                        *own = i;
                    }
                    None => {
                        *own = means.len();
                        means.push((p.clone(), 1.0));
                    }
                }
            }
        }
        own
    }

    /// The print of a cell on a field of FIELD, a letter LETTER high, its middle in the middle.
    fn shape(&self, c: &Cell) -> Vec<f32> {
        let sign = self.bare.cut(&c.place, 1).resized(LETTER / self.letter);
        let (w, h) = FIELD;
        let mut out = vec![0f32; w * h];
        let (dx, dy) = (
            w as i32 / 2 - sign.w as i32 / 2,
            h as i32 / 2 - sign.h as i32 / 2,
        );
        for y in 0..sign.h as i32 {
            for x in 0..sign.w as i32 {
                let (a, b) = (x + dx, y + dy);
                if (0..w as i32).contains(&a) && (0..h as i32).contains(&b) {
                    let p = sign.px[y as usize * sign.w + x as usize];
                    out[b as usize * w + a as usize] =
                        255.0 - if p > 210 { 255.0 } else { p as f32 };
                }
            }
        }
        out
    }

    /// The cells whose sign the writer struck out with a line, level or at a slant. The line is
    /// longer than a letter is high; a sign that is always so (its cells of one print show it)
    /// was printed that way.
    pub fn struck(&self, groups: &[usize]) -> Vec<bool> {
        const LONG: f32 = 1.3;
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let part = self.cells.len().div_ceil(cores).max(1);
        let long: Vec<f32> = std::thread::scope(|s| {
            let all: Vec<_> = self
                .cells
                .chunks(part)
                .map(|c| s.spawn(|| c.iter().map(|c| self.stroke(c)).collect::<Vec<_>>()))
                .collect();
            // a thread that stopped found nothing
            let end = |(t, c): (std::thread::ScopedJoinHandle<Vec<f32>>, &[Cell])| {
                t.join().unwrap_or_else(|_| vec![0.0; c.len()])
            };
            let all = all.into_iter().zip(self.cells.chunks(part));
            all.flat_map(end).collect()
        });
        let mut by: std::collections::BTreeMap<usize, Vec<f32>> = Default::default();
        for (g, l) in groups.iter().zip(&long) {
            by.entry(*g).or_default().push(*l);
        }
        let printed = |g: &usize| by[g].len() > 2 && median(by[g].clone()) >= LONG - 0.05;
        let body = |c: &Cell| c.at.0 > 0 && c.at.1 > 0;
        (self.cells.iter().zip(groups).zip(&long))
            .map(|((c, g), l)| body(c) && *l >= LONG && !printed(g))
            .collect()
    }

    /// How long the longest straight stroke through a cell is, in heights of a letter.
    fn stroke(&self, c: &Cell) -> f32 {
        let g = self.bare.cut(&c.place, 2).resized(LETTER / self.letter);
        let (w, h) = (g.w as f32, g.h as f32);
        let dark = |x: f32, y: f32| {
            let at =
                |x: usize, y: usize| 255.0 - g.px[y.min(g.h - 1) * g.w + x.min(g.w - 1)] as f32;
            let (x0, y0) = (x as usize, y as usize);
            let (u, v) = (x.fract(), y.fract());
            (at(x0, y0) * (1.0 - u) + at(x0 + 1, y0) * u) * (1.0 - v)
                + (at(x0, y0 + 1) * (1.0 - u) + at(x0 + 1, y0 + 1) * u) * v
        };
        let mut all: Vec<u8> = g.px.clone();
        all.sort_unstable();
        let ink = 255.0 - all[all.len() / 50] as f32;
        let least = 0.4 * ink;
        let mut best = 0f32;
        for a in -23..=23 {
            let a = (3.0 * a as f32).to_radians();
            let (dx, dy) = (a.cos(), a.sin());
            // lines apart by one pixel, across the middle
            let far = w.hypot(h) / 2.0;
            for off in -(far as i32)..=far as i32 {
                let (mx, my) = (w / 2.0 - dy * off as f32, h / 2.0 + dx * off as f32);
                let (mut run, mut gap) = (0f32, 0f32);
                let mut t = -far;
                while t <= far {
                    let (x, y) = (mx + dx * t, my + dy * t);
                    let on =
                        x >= 0.0 && y >= 0.0 && x < w - 1.0 && y < h - 1.0 && dark(x, y) > least;
                    if on {
                        run += 1.0 + gap;
                        gap = 0.0;
                        best = best.max(run);
                    } else if run > 0.0 && gap < 1.0 {
                        gap += 1.0;
                    } else {
                        (run, gap) = (0.0, 0.0);
                    }
                    t += 1.0;
                }
            }
        }
        best / LETTER
    }

    /// The first reading left most of the signs out (one takes two letters or a kanji).
    pub fn unread<'a>(&self, words: impl Iterator<Item = &'a Boxed>) -> bool {
        let p = &self.place;
        let inside = |b: &&Boxed| {
            let (x, y) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
            x > p.x && x < p.x + p.w && y > p.y && y < p.y + p.h
        };
        let n: usize = words.filter(inside).map(|b| b.text.chars().count()).sum();
        n < self.cells.len()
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

/// The field two prints are compared on, and how high a letter is there.
const FIELD: (usize, usize) = (56, 32);
const LETTER: f32 = 20.0;
/// Two prints this alike are one sign. Tried on 16 made-up tables of 18 signs (12 to 24 dots, plain and as a
/// blurred photo): at 0.94 only Aア and Aナ at 12 blurred dots fell together, at 0.9 seven of the eight photos had such pairs.
const SAME: f32 = 0.95;

/// How alike two prints are (their correlation), at the best of the places one dot apart.
fn alike(a: &[f32], b: &[f32]) -> f32 {
    let (w, h) = FIELD;
    let mut best = 0f32;
    for dy in 0..3 {
        for dx in 0..3 {
            let (mut n, mut sa, mut sb, mut aa, mut bb, mut ab) =
                (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
            for y in 1..h - 1 {
                let ra = &a[y * w + 1..(y + 1) * w - 1];
                let at = (y + dy - 1) * w + dx;
                for (p, q) in ra.iter().zip(&b[at..at + w - 2]) {
                    n += 1.0;
                    sa += p;
                    sb += q;
                    aa += p * p;
                    bb += q * q;
                    ab += p * q;
                }
            }
            let v = (n * aa - sa * sa) * (n * bb - sb * sb);
            if v > 0.0 {
                best = best.max((n * ab - sa * sb) / v.sqrt());
            }
        }
    }
    best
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
/// `groups` (`Table::groups`): cells of one print are one sign, so a cell not read for certain is
/// what most of its group was read as.
pub fn settle(
    cells: &[Cell],
    groups: &[usize],
    readings: &[Vec<String>],
) -> Vec<(String, Option<String>)> {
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
        if matches!(c[..], [c] if is_kanji(c) && !SHIFTS.contains(c)) {
            return true;
        }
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
    // what most cells of a group were read as, twice each, and if nearly all were
    type Votes<'a> = (usize, Vec<(&'a str, usize)>);
    let mut votes: std::collections::BTreeMap<usize, Votes> = Default::default();
    for ((c, g), (t, n)) in cells.iter().zip(groups).zip(&first) {
        if !body(c) {
            continue;
        }
        let (all, own) = votes.entry(*g).or_default();
        *all += 1;
        if *n > 1 {
            match own.iter_mut().find(|o| o.0 == t) {
                Some(o) => o.1 += 1,
                None => own.push((t, 1)),
            }
        }
    }
    let most = |g: &usize| {
        let (all, own) = votes.get(g)?;
        let (t, n) = own.iter().max_by_key(|o| o.1)?;
        (*all >= 4 && 10 * n >= 6 * all && known.contains(t)).then_some((*t, 10 * n >= 8 * all))
    };
    let one = |i: usize| {
        let (c, g, (t, n), all) = (&cells[i], &groups[i], &first[i], &readings[i]);
        let mark = |t: &str| Some(t.to_string()).filter(|t| !t.is_empty());
        // another sign of this table read twice stands: two signs can be blurred into one print
        if let Some((sign, sure)) = most(g).filter(|_| body(c)) {
            let other = sign != t && !t.is_empty();
            if !(other && *n > 1 && known.contains(&t.as_str())) {
                let doubt = (other && !sure).then(|| format!("{sign}か{t}"));
                return (sign.to_string(), doubt);
            }
            return (t.clone(), Some(format!("{t}か{sign}")));
        }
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
            _ => match own.iter().find_map(|o| by_shape(o)).filter(|_| kana) {
                Some(k) => (k.clone(), Some(format!("{k}か{t}"))),
                None => (t.clone(), mark(t)),
            },
        }
    };
    let mut out: Vec<_> = (0..cells.len()).map(one).collect();
    days(cells, &mut out);
    out
}

/// The kanji that stand alone for a shift or a day off.
const SHIFTS: &str =
    "休有明夜早遅日準深入出公年特代振欠研希半前後中宿直祝夏冬産育病忌慶当外会看介護救待勤\
                      朝昼夕泊他指委請土月火水木金長短主副責応援";

/// The kana sign that a letter with a digit beside it is, where only one kana looks so.
fn by_shape(t: &str) -> Option<String> {
    let c: Vec<char> = t.chars().collect();
    let [a, b] = c[..] else { return None };
    let kana = match b {
        'Y' => 'シ',
        '7' => 'ア',
        '9' => 'ウ',
        _ => return None,
    };
    a.is_ascii_uppercase().then(|| format!("{a}{kana}"))
}

/// The days in the first row follow each other: one that does not, between two that do, is
/// the day in between.
fn days(cells: &[Cell], out: &mut [(String, Option<String>)]) {
    let head: Vec<usize> = (0..cells.len()).filter(|i| cells[*i].at.0 == 0).collect();
    // what is to be added to the number of the column
    let from = |out: &[(String, Option<String>)], i: usize| {
        let day: i32 = out[i].0.parse().ok().filter(|d| (1..=31).contains(d))?;
        Some(day - cells[i].at.1 as i32)
    };
    let all: Vec<Option<i32>> = head.iter().map(|i| from(out, *i)).collect();
    let mut by_count: Vec<(usize, i32)> = Vec::new();
    for k in all.iter().flatten() {
        match by_count.iter_mut().find(|c| c.1 == *k) {
            Some(c) => c.0 += 1,
            None => by_count.push((1, *k)),
        }
    }
    let Some((n, k)) = by_count.into_iter().max() else {
        return;
    };
    let same: Vec<usize> = (0..head.len()).filter(|i| all[*i] == Some(k)).collect();
    if n < 4 || 2 * n < head.len() {
        return;
    }
    for i in same[0]..same[same.len() - 1] {
        let day = cells[head[i]].at.1 as i32 + k;
        out[head[i]] = (day.to_string(), None);
    }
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

    const MONTH: &str = "\
氏名 1 2 3 4 5 6 7
山田 休 Dテ A4 Pシ 有 Dテ 休
佐藤 A4 休 Dテ 休 Pシ A4 有
鈴木 Dテ A4 休 有 Dテ 休 A4";

    /// The table with some cells read otherwise: (row, column, its readings).
    fn read(wrong: &[(usize, usize, &[&str])]) -> Vec<Vec<(String, Option<String>)>> {
        let (mut cells, mut readings) = (Vec::new(), Vec::new());
        for (r, row) in MONTH.lines().enumerate() {
            for (c, t) in row.split(' ').enumerate() {
                cells.push(Cell {
                    at: (r, c),
                    place: Boxed {
                        text: String::new(),
                        x: 0.0,
                        y: 0.0,
                        w: 1.0,
                        h: 1.0,
                    },
                });
                let other = wrong.iter().find(|w| (w.0, w.1) == (r, c));
                let own = other.map_or(vec![t, t], |w| w.2.to_vec());
                readings.push(own.into_iter().map(String::from).collect());
            }
        }
        // without groups: every cell is alone
        let alone: Vec<usize> = (0..cells.len()).collect();
        let all = settle(&cells, &alone, &readings);
        all.chunks(8).map(<[_]>::to_vec).collect()
    }

    #[test]
    fn a_table_read_alike_twice_has_no_marks() {
        let all = read(&[]);
        assert!(all.iter().flatten().all(|c| c.1.is_none()), "{all:?}");
        assert_eq!(all[1][2].0, "Dテ");
    }

    #[test]
    fn a_misread_sign_is_the_one_it_looks_like_and_marked() {
        let all = read(&[
            (1, 2, &["Di", "D", "Di"]),
            (2, 5, &["PY", "PY"]),
            (3, 2, &["A4", "", "A4"]),
        ]);
        assert_eq!(all[1][2], ("Dテ".into(), Some("DテかDi".into())));
        assert_eq!(all[2][5], ("Pシ".into(), Some("PシかPY".into())));
        assert_eq!(all[3][2], ("A4".into(), None));
    }

    #[test]
    fn a_sign_never_read_right_is_guessed_from_its_shape_and_marked() {
        let all = read(&[(1, 4, &["PY", "PY"]), (2, 5, &["PY", "PY"])]);
        assert_eq!(all[1][4], ("Pシ".into(), Some("PシかPY".into())));
        // two kana look like this: left as read
        let all = read(&[(1, 4, &["Pi", "Pi"]), (2, 5, &["Pi", "Pi"])]);
        assert_eq!(all[1][4], ("Pi".into(), Some("Pi".into())));
    }

    #[test]
    fn a_kanji_no_shift_is_called_by_is_marked() {
        let three: &[&str] = &["釮", "釮"];
        let all = read(&[(1, 1, three), (1, 7, three), (2, 2, three)]);
        assert_eq!(all[1][1], ("釮".into(), Some("釮".into())));
        assert_eq!(all[2][4].1, None);
    }

    #[test]
    fn a_cell_is_what_its_like_were_read_as() {
        let cells: Vec<Cell> = (0..11)
            .map(|c| Cell {
                at: (1, c),
                place: Boxed {
                    text: String::new(),
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
                },
            })
            .collect();
        let read = |own: [&str; 11]| {
            let twice = |t: &str| match t.split_once(' ') {
                Some((a, b)) => vec![a.to_string(), b.to_string()],
                None => vec![t.to_string(), t.to_string()],
            };
            let groups = [0, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2];
            settle(&cells, &groups, &own.map(twice))
        };
        let all = read([
            "山田", "夜", "夜", "夜", "夜", "夜", "校 液", "遅", "遅", "遅", "夜",
        ]);
        assert_eq!(all[6], ("夜".into(), None));
        // read twice as another sign of the table: left, and marked
        assert_eq!(all[10], ("夜".into(), Some("夜か遅".into())));
    }

    #[test]
    fn days_follow_each_other() {
        let all = read(&[
            (0, 3, &["8", "8"]),
            (0, 5, &["", "ら"]),
            (0, 7, &["7", "7"]),
        ]);
        let days: Vec<&str> = all[0].iter().map(|c| c.0.as_str()).collect();
        assert_eq!(days, ["氏名", "1", "2", "3", "4", "5", "6", "7"]);
        // the last one has no day after it to go by: it can be a sum
        let all = read(&[(0, 7, &["計", "計"])]);
        assert_eq!(all[0][7], ("計".into(), None));
    }

    /// A page of 8 rows and 12 columns with a square of print in each cell.
    fn grid() -> Gray {
        let (w, h) = (12 * 40 + 41, 8 * 32 + 121);
        let mut px = vec![255u8; w * h];
        for y in 60..=60 + 8 * 32 {
            for x in 20..=20 + 12 * 40 {
                let (i, j) = ((x - 20) % 40, (y - 60) % 32);
                let print = (12..28).contains(&i) && (8..24).contains(&j) && (i + j) % 4 < 2;
                if i == 0 || j == 0 || print {
                    px[y * w + x] = 0;
                }
            }
        }
        Gray { w, h, px }
    }

    #[test]
    fn the_cells_of_a_table_are_found() {
        let t = find(&grid()).unwrap();
        assert_eq!(t.cells.len(), 96);
        assert_eq!(t.cells[13].at, (1, 1));
        assert_eq!(t.groups(), [0; 96]);
        assert!((t.letter - 16.0).abs() < 2.0, "{}", t.letter);
        assert!(t.unread([].iter()));
        let read: Vec<Boxed> = t
            .cells
            .iter()
            .map(|c| Boxed {
                text: "休み".into(),
                ..c.place.clone()
            })
            .collect();
        assert!(!t.unread(read.iter()));
    }

    /// Two letters of a box and a bar each; one of the cells is struck out at a slant.
    #[test]
    fn a_sign_struck_out() {
        let (w, h, n) = (60, 40, 5);
        let mut px = vec![255u8; w * n * h];
        let mut cells = Vec::new();
        for i in 0..n {
            for x0 in [i * w + 18, i * w + 30] {
                for y in 10..30 {
                    for x in 0..9 {
                        if x < 2 || y < 12 || (18..20).contains(&y) {
                            px[y * w * n + x0 + x] = 20;
                        }
                    }
                }
            }
            let (mut x, mut y, mut cw, mut ch) = (18, 10, 21, 20);
            if i == 3 {
                for t in 0..36 {
                    let at = (33 - t * 3 / 4) * w * n + i * w + 11 + t;
                    (px[at], px[at + w * n]) = (30, 30);
                }
                (x, y, cw, ch) = (11, 7, 36, 28);
            }
            cells.push(Cell {
                at: (1, i + 1),
                place: Boxed {
                    text: String::new(),
                    x: (i * w + x) as f32,
                    y: y as f32,
                    w: cw as f32,
                    h: ch as f32,
                },
            });
        }
        let table = Table {
            bare: Gray { w: w * n, h, px },
            place: cells[0].place.clone(),
            cells,
            letter: 20.0,
        };
        let struck = table.struck(&table.groups());
        assert_eq!(struck, [false, false, false, true, false]);
    }
}
