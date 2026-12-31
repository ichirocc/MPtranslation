//! The text of a picture with its layout: from the reader's words and their places, the
//! cells of a table, its rows, columns of text and vertical lines, in reading order
//! (docs/picture-translation.md, 3.1). Nothing here depends on the reader.
use crate::form::Form;
use crate::overlay::Picture;
use crate::paste::{self, Boxed};

/// Space between two things on one line that are separate (cells), in character heights.
/// (a full-width space gives about 1.2).
const WIDE: f32 = 1.3;

/// A picture in grey, row by row from the top.
#[derive(Debug, Clone, Default)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Gray {
    /// As a .bmp file.
    pub fn bmp(&self) -> Vec<u8> {
        let stride = self.w.div_ceil(4) * 4;
        let head = 14 + 40 + 1024;
        let mut f = Vec::with_capacity(head + stride * self.h);
        let mut put = |v: &[u32]| v.iter().for_each(|n| f.extend_from_slice(&n.to_le_bytes()));
        put(&[(head + stride * self.h) as u32, 0, head as u32]);
        put(&[
            40,
            self.w as u32,
            self.h as u32,
            1 | 8 << 16,
            0,
            0,
            0,
            0,
            256,
            0,
        ]);
        put(&(0..256).map(|i| i * 0x01_01_01).collect::<Vec<_>>());
        f.splice(0..0, *b"BM");
        for line in self.px.chunks_exact(self.w.max(1)).rev() {
            f.extend_from_slice(line);
            f.resize(f.len() + stride - self.w, 0);
        }
        f
    }
}

impl Gray {
    /// The paper under print and lines: what is narrower than `r` is painted over, the edge
    /// of a coloured band stays where it is.
    fn paper(&self, r: usize) -> Vec<f32> {
        let px: Vec<f32> = self.px.iter().map(|&p| p as f32).collect();
        let top = both_ways(&px, self.w, |l, out| largest(l, r, out));
        let low: Vec<f32> = top.iter().map(|p| -p).collect();
        let mut back = both_ways(&low, self.w, |l, out| largest(l, r, out));
        back.iter_mut().for_each(|p| *p = -*p);
        back
    }

    /// The paper everywhere white: each place compared with the lightest within `r`.
    pub fn flat(&self, r: usize) -> Gray {
        if self.px.is_empty() {
            return self.clone();
        }
        let px: Vec<f32> = self.px.iter().map(|&p| p as f32).collect();
        let paper = self.paper(r);
        let one = |(p, b): (&f32, &f32)| (255.0 * p / b.max(1.0)).min(255.0) as u8;
        Gray {
            px: px.iter().zip(&paper).map(one).collect(),
            ..*self
        }
    }

    /// White print on a dark ground turned into dark print on white, the rest as it is: where
    /// the ground around is nearer to the darkest place within `r` than to the lightest.
    pub fn dark_on_light(&self, r: usize) -> Gray {
        /// less difference than this is no print
        const PRINT: f32 = 60.0;
        if self.px.is_empty() {
            return self.clone();
        }
        let px: Vec<f32> = self.px.iter().map(|&p| p as f32).collect();
        let near = |px: &[f32]| both_ways(px, self.w, |l, out| largest(l, r, out));
        let light = near(&px);
        let dark = near(&px.iter().map(|p| 255.0 - p).collect::<Vec<_>>());
        let ground = both_ways(&px, self.w, |l, out| mean(l, r, out));
        let one = |i: usize| {
            let (most, least) = (light[i], 255.0 - dark[i]);
            let turn = most - least > PRINT && ground[i] < least + 0.4 * (most - least);
            if turn {
                255 - self.px[i]
            } else {
                self.px[i]
            }
        };
        Gray {
            px: (0..px.len()).map(one).collect(),
            ..*self
        }
    }
}

/// `px` (rows of `w`) with `line` applied along every row, then along every column.
fn both_ways(px: &[f32], w: usize, line: impl Fn(&[f32], &mut Vec<f32>)) -> Vec<f32> {
    let turned = |px: &[f32], w: usize| {
        let h = px.len() / w;
        let mut out = Vec::with_capacity(px.len());
        for x in 0..w {
            out.extend((0..h).map(|y| px[y * w + x]));
        }
        out
    };
    let rows = |px: &[f32], w: usize| {
        let mut out = Vec::with_capacity(px.len());
        px.chunks_exact(w).for_each(|l| line(l, &mut out));
        out
    };
    let h = px.len() / w;
    turned(&rows(&turned(&rows(px, w), w), h), h)
}

/// The largest value within `r` of each.
fn largest(l: &[f32], r: usize, out: &mut Vec<f32>) {
    let mut best = std::collections::VecDeque::new();
    for i in 0..l.len() + r {
        if let Some(&v) = l.get(i) {
            while best.back().is_some_and(|&k: &usize| l[k] <= v) {
                best.pop_back();
            }
            best.push_back(i);
        }
        if i >= r {
            while best.front().is_some_and(|&k| k + 2 * r < i) {
                best.pop_front();
            }
            out.push(best.front().map_or(0.0, |&k| l[k]));
        }
    }
}

/// The mean within `r` of each; the ends go on beyond the edge.
fn mean(l: &[f32], r: usize, out: &mut Vec<f32>) {
    let at = |i: isize| l[i.clamp(0, l.len() as isize - 1) as usize];
    let r = r as isize;
    let mut sum: f32 = (-r..=r).map(at).sum();
    for i in 0..l.len() as isize {
        out.push(sum / (2 * r + 1) as f32);
        sum += at(i + r + 1) - at(i - r);
    }
}

impl Gray {
    /// Every stroke as dark as the darkest near it, on white: grey print and print on a
    /// coloured band read like black on white. `r`: about the height of the print.
    /// (Labels of a screen in grey were left out by the reader: 73% -> 82%.)
    pub fn evened(&self, r: usize) -> Gray {
        /// what differs less from the paper stays faint: it is dust, not print
        const FAINT: f32 = 0.2;
        if self.px.is_empty() {
            return self.clone();
        }
        let px: Vec<f32> = self.px.iter().map(|&p| p as f32).collect();
        let near = |px: &[f32], blur: usize| {
            let top = both_ways(px, self.w, |l, out| largest(l, r, out));
            both_ways(&top, self.w, |l, out| mean(l, blur, out))
        };
        let paper = near(&px, r);
        let ink: Vec<f32> = px
            .iter()
            .zip(&paper)
            .map(|(p, b)| (1.0 - p / b.max(1.0)).clamp(0.0, 1.0))
            .collect();
        let dark = near(&ink, r / 2);
        let out = ink.iter().zip(&dark);
        Gray {
            px: out
                .map(|(i, d)| (255.0 * (1.0 - (i / d.max(FAINT)).min(1.0))) as u8)
                .collect(),
            ..*self
        }
    }
}

/// What a reader found: its lines as words, and the turn (degrees, clockwise) about the
/// middle that takes the words' places back to the picture.
#[derive(Debug, Clone, Default)]
pub struct Read {
    pub lines: Vec<Vec<Boxed>>,
    pub angle: f32,
    pub w: f32,
    pub h: f32,
    /// the lines of a shot, over which nothing is joined
    pub form: crate::form::Shared,
}

/// A part that is read, translated and copied by itself: a cell, a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub text: String,
    /// its place, and those of its printed lines
    pub place: Boxed,
    pub parts: Vec<Boxed>,
    /// row and column in a table
    pub cell: Option<(usize, usize)>,
    /// numbers whose form looks broken, as they were read
    pub doubt: Vec<String>,
    /// its last printed line is cut in half (a cell of a screen that shows only its top)
    pub clipped: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub frames: Vec<Frame>,
    /// the places are those of the picture turned back by this (degrees, clockwise)
    pub tilt: f32,
}

impl Page {
    /// All of it: the rows of a table with tabs between the cells, a line for every other frame.
    pub fn text(&self) -> String {
        self.text_with(&[])
    }

    /// The same with the frames' translations, where there are any.
    pub fn text_with(&self, translated: &[Option<String>]) -> String {
        let mut out = String::new();
        let mut before: Option<(usize, usize)> = None;
        for (i, f) in self.frames.iter().enumerate() {
            if f.text.is_empty() {
                continue;
            }
            let tabs = match (before, f.cell) {
                (Some((r, c)), Some((r2, c2))) if r == r2 && c2 > c => c2 - c,
                (_, c) => {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    c.map_or(0, |c| c.1)
                }
            };
            out.extend(std::iter::repeat_n('\t', tabs));
            let t = translated.get(i).and_then(Option::as_ref);
            // the paragraphs of a long cell stay in its column
            let column = format!("\n{}", "\t".repeat(f.cell.map_or(0, |c| c.1)));
            out.push_str(&t.unwrap_or(&f.text).replace('\n', &column));
            before = f.cell;
        }
        out
    }

    /// What became of each frame, from the cells of `text` one after the other
    /// (`paste::Job::cells`): None where nothing was translated. `kept`: the cells that stay as
    /// they are (`paste::Job::kept`): a line of numbers does not leave its whole frame untranslated.
    pub fn by_frame(&self, cells: &[Option<String>], kept: &[bool]) -> Vec<Option<String>> {
        (0..self.frames.len())
            .map(|i| {
                let own = self.cells_of(i);
                let kept = kept.get(own.clone()).unwrap_or(&[]);
                self.of_frame(i, cells.get(own).unwrap_or(&[]), kept)
            })
            .collect()
    }

    /// The same for the frame `i` alone, from its own cells.
    pub fn of_frame(&self, i: usize, cells: &[Option<String>], kept: &[bool]) -> Option<String> {
        if cells.iter().all(Option::is_none) {
            return None;
        }
        let lines = self.frames.get(i)?.text.split(['\n', '\t']);
        let lines = lines.map(str::trim).filter(|t| !t.is_empty());
        let one = |(k, line): (usize, &str)| {
            let stays = || kept.get(k) == Some(&true);
            let t = cells.get(k)?.clone();
            Some(t.unwrap_or_else(|| match stays() {
                true => line.to_string(),
                // the other lines are not held back by one that failed
                false => format!("〔訳せませんでした：{line}〕"),
            }))
        };
        let all: Vec<String> = lines.enumerate().map(one).collect::<Option<_>>()?;
        Some(all.join("\n")).filter(|t| !t.is_empty())
    }

    /// Letters of one shape (ロ and 口, O and 0) as their neighbours want them.
    pub fn by_neighbours(&mut self) {
        for f in &mut self.frames {
            let (text, look) = crate::lookalike::settle(&sure_times(&f.text));
            // the spaces in SpO 298% can have been the doubt; its 2 is no number
            let before = broken_numbers(&f.text);
            f.doubt.retain(|d| !before.contains(d));
            f.doubt.extend(broken_numbers(&text.replace("SpO2", "SpO")));
            f.doubt.extend(look);
            f.text = headings(&text);
        }
    }

    /// Another reading: a frame with other numbers there is to be looked at. `exact`: the
    /// marks in them count too (37.4 and 374; Windows takes 7:30 for 7.30 too often for that).
    pub fn compare(&mut self, other: &Read, exact: bool) {
        let numbers = |t: &str| -> String {
            let mark = |c: &char| exact && matches!(c, '.' | ',' | ':' | '/');
            let one = |c: &char| c.is_ascii_digit() || mark(c);
            t.chars().filter(one).collect()
        };
        // 桶か樋: one letter of a name (`ppocr`)
        let either = |b: &Boxed| {
            let t: Vec<char> = b.text.chars().collect();
            let kanji = |c: char| ('一'..='龥').contains(&c);
            exact && matches!(t[..], [a, 'か', b] if kanji(a) && kanji(b))
        };
        for f in &mut self.frames {
            f.text = sure_times(&f.text);
            let p = &f.place;
            let here = |b: &Boxed| {
                let (x, y) = (mid_x(b), mid_y(b));
                (p.x..p.x + p.w).contains(&x) && (p.y..p.y + p.h).contains(&y)
            };
            for b in other
                .lines
                .iter()
                .flatten()
                .filter(|b| either(b) && here(b))
            {
                if !f.doubt.contains(&b.text) {
                    f.doubt.push(b.text.clone());
                }
            }
            let mut there = Vec::new();
            for l in &other.lines {
                let inside = l.iter().filter(|b| !either(b) && here(b));
                let line: String = inside.map(|b| b.text.as_str()).collect();
                there.push(sure_times(&line));
            }
            there.retain(|n| n.contains(|c: char| c.is_ascii_digit()));
            if !exact {
                if let Some((text, shown)) = crate::amount::lost_zeros(&f.text, &there.join("、"))
                {
                    f.text = text;
                    f.doubt.extend(shown);
                }
            }
            let own = numbers(&f.text);
            // an exact one has some of the lines only: those it read twice
            // for the eye, with gaps between the numbers
            let part = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | ':' | '/');
            let each = |t: &str| -> Vec<String> {
                let parts = t.split(|c| !part(c)).filter(|p| !p.is_empty());
                parts.map(String::from).collect()
            };
            let close = |t: &str| t.split_whitespace().collect::<String>();
            let differ = if exact {
                // 6:45 is in 16:45, but not the same
                let all = each(&close(&f.text));
                let other = |n: &String| each(&close(n)).iter().any(|p| !all.contains(p));
                there.iter().any(|n| !own.contains(&numbers(n)) || other(n))
            } else {
                !there.is_empty() && !own.is_empty() && own != numbers(&there.concat())
            };
            let less = || {
                let other = there.join(" ");
                only_zeros_lost(&f.text, &other) || !exact && less_of_a_time(&f.text, &other)
            };
            if differ && f.doubt.is_empty() && !less() {
                let show = |t: &str| each(t).join(" ");
                let doubt = format!("{}か{}", show(&f.text), show(&there.join(" ")));
                f.doubt.push(doubt);
            }
        }
    }

    /// In a record the cell before the time is the person's name: its two halves stand apart in
    /// print and are written so (`paste` keeps such a name as it is). `lines`: the words.
    fn names_before_times(&mut self, lines: &[Vec<Boxed>]) {
        let time = |f: &Frame| f.text.trim().chars().count() <= 5 && has_time(&f.text);
        for i in 1..self.frames.len() {
            let (a, b) = (&self.frames[i - 1], &self.frames[i]);
            let beside = match (a.cell, b.cell) {
                (Some(a), Some(b)) => a.0 == b.0 && a.1 + 1 == b.1,
                _ => false,
            };
            if !beside || !time(b) || a.text.contains(char::is_whitespace) {
                continue;
            }
            let p = &a.place;
            let mut own: Vec<&Boxed> = lines.iter().flatten().collect();
            own.retain(|w| {
                let (x, y) = (mid_x(w), mid_y(w));
                x > p.x && x < p.x + p.w && y > p.y && y < p.y + p.h
            });
            own.sort_by(|a, b| a.x.total_cmp(&b.x));
            let gap = |w: &[&Boxed]| w[1].x - (w[0].x + w[0].w) > 0.6 * p.h;
            let cuts: Vec<usize> = (1..own.len()).filter(|&k| gap(&own[k - 1..=k])).collect();
            let [k] = cuts[..] else { continue };
            let half = |w: &[&Boxed]| w.iter().map(|w| w.text.trim()).collect::<String>();
            let (one, two) = (half(&own[..k]), half(&own[k..]));
            if format!("{one}{two}") == a.text.trim() {
                self.frames[i - 1].text = format!("{one} {two}");
            }
        }
    }

    /// Marks the frames whose print runs into the edge of the picture: the rest of the
    /// sentence is not there, and the translation can only be a part.
    pub fn cut_off(&mut self, g: &Gray) {
        if g.w < 8 || g.h < 8 {
            return;
        }
        for f in &mut self.frames {
            let high = f.parts.iter().map(|b| b.h).fold(0.0, f32::max);
            let near = 1.max((0.1 * high) as usize);
            let p = &f.place;
            let x = (p.x.max(0.0) as usize).min(g.w - 1)..((p.x + p.w) as usize).min(g.w);
            let y = (p.y.max(0.0) as usize).min(g.h - 1)..((p.y + p.h) as usize).min(g.h);
            if high < 4.0 || x.len() < 4 || y.len() < 4 || f.text.is_empty() {
                continue;
            }
            let mut v: Vec<u8> = y
                .clone()
                .flat_map(|y| g.px[y * g.w + x.start..y * g.w + x.end].iter().copied())
                .collect();
            v.sort_unstable();
            let paper = v[v.len() / 2];
            // ink at `n` places along the edge: a part of them is print, all of them a line
            let print = |n: usize, at: &dyn Fn(usize) -> u8| {
                let ink = (0..n).filter(|&i| at(i).abs_diff(paper) > 70).count();
                12 * ink >= n && 10 * ink < 8 * n
            };
            let at = |x: usize, y: usize| g.px[y * g.w + x];
            let side = |c: usize| print(y.len(), &|i| at(c, y.start + i));
            let level = |r: usize| print(x.len(), &|i| at(x.start + i, r));
            let reach = |from: f32, to: f32, size: usize| {
                (from < 0.3 * high, to > size as f32 - 0.3 * high)
            };
            let (left, right) = reach(p.x, p.x + p.w, g.w);
            let (top, bottom) = reach(p.y, p.y + p.h, g.h);
            f.clipped |= left && side(0)
                || right && (1..=near).any(|k| side(g.w - k))
                || top && level(0)
                || bottom && level(g.h - 1);
        }
    }

    /// The cells of `text` that are the frame `i`.
    pub fn cells_of(&self, i: usize) -> std::ops::Range<usize> {
        let count = |f: &Frame| {
            let t = f.text.split(['\n', '\t']);
            t.filter(|t| !t.trim().is_empty()).count()
        };
        let from = self.frames.iter().take(i).map(count).sum();
        from..from + self.frames.get(i).map_or(0, count)
    }

    /// The user put the text of a frame right.
    pub fn correct(&mut self, i: usize, text: &str) {
        if let Some(f) = self.frames.get_mut(i) {
            let lines = text
                .lines()
                .map(|l| l.replace('\t', " ").trim().to_string());
            let lines: Vec<String> = lines.filter(|l| !l.is_empty()).collect();
            // a cell is one line of the table, but for a long one
            let one_line = f.cell.is_some() && !f.text.contains('\n');
            f.text = lines.join(if one_line { " " } else { "\n" });
            f.doubt = broken_numbers(&f.text);
        }
    }

    /// A place with print that could not be read: an empty frame, for the user to fill in.
    pub fn add_unread(&mut self, places: Vec<Boxed>) {
        self.frames.extend(places.into_iter().map(|place| Frame {
            text: String::new(),
            parts: vec![place.clone()],
            place,
            cell: None,
            doubt: Vec::new(),
            clipped: false,
        }));
    }

    pub fn unread(&self) -> usize {
        self.frames.iter().filter(|f| f.text.is_empty()).count()
    }

    /// What came into the frames of `read`: words can get lost on the way (a sign alone, one
    /// taken for furigana), and their places are then unread.
    pub fn shown(&self, read: &Read) -> Read {
        Read {
            lines: self.frames.iter().map(|f| f.parts.clone()).collect(),
            ..read.clone()
        }
    }

    pub fn doubts(&self) -> Vec<&str> {
        let all = self.frames.iter().flat_map(|f| &f.doubt);
        all.map(String::as_str).collect()
    }

    /// A cell read by itself; one that nothing was read in stays a place to fill in.
    pub fn add_cell(&mut self, text: String, doubt: Option<String>, c: &crate::signs::Cell) {
        let place = c.place.clone();
        self.frames.push(Frame {
            parts: vec![Boxed {
                text: text.clone(),
                ..place.clone()
            }],
            text,
            place,
            cell: Some(c.at),
            doubt: doubt.into_iter().collect(),
            clipped: false,
        });
    }

    /// `rest`: what stands around a table that begins at the height `top`.
    pub fn around(&mut self, rest: Page, top: f32) {
        let last = self.frames.iter().filter_map(|f| f.cell).map(|c| c.0).max();
        let (above, mut below): (Vec<_>, Vec<_>) =
            rest.frames.into_iter().partition(|f| f.place.y < top);
        let rows = above.iter().filter_map(|f| f.cell).map(|c| c.0 + 1).max();
        let first = rows.unwrap_or(0);
        for f in &mut self.frames {
            f.cell = f.cell.map(|c| (c.0 + first, c.1));
        }
        for f in &mut below {
            f.cell = f
                .cell
                .map(|c| (c.0 + first + last.map_or(0, |l| l + 1), c.1));
        }
        self.frames.splice(0..0, above);
        self.frames.append(&mut below);
    }

    /// A frame of its own at this place in the order.
    pub fn insert(&mut self, at: usize, parts: &[Boxed], text: String) {
        self.push(parts, text, None);
        if let Some(f) = self.frames.pop() {
            self.frames.insert(at.min(self.frames.len()), f);
        }
    }

    fn push(&mut self, parts: &[Boxed], text: String, cell: Option<(usize, usize)>) {
        if text.trim().is_empty() {
            return;
        }
        self.frames.push(Frame {
            doubt: broken_numbers(&text),
            text,
            place: around(parts),
            parts: parts.to_vec(),
            clipped: is_clipped(parts),
            cell,
        });
    }
}

/// ＜食事＞ on a line of its own: the reader takes the first mark for く, or leaves it out, and
/// the translation then has only the second.
fn headings(t: &str) -> String {
    let one = |l: &str| -> Option<String> {
        let shut = l.trim_end().chars().next_back()?;
        let open = match shut {
            '＞' => '＜',
            '>' => '<',
            '〉' => '〈',
            _ => return None,
        };
        let inside = l.trim().strip_suffix(shut)?;
        // く before kana is a letter of its own (くすり), before a Chinese character the mark
        let kana = |t: &&str| t.starts_with(|c| ('ぁ'..='ん').contains(&c));
        let bare = inside.strip_prefix(['く', '(', '（', 'ㄑ']);
        let inside = bare.filter(|t| !kana(t)).unwrap_or(inside);
        let name = |c: char| c.is_alphabetic() || "・ー々／/ 　".contains(c);
        let short = (2..=14).contains(&inside.chars().count());
        (short && inside.chars().all(name)).then(|| format!("{open}{}{shut}", inside.trim()))
    };
    let lines = t.split('\n').map(|l| one(l).unwrap_or_else(|| l.into()));
    lines.collect::<Vec<_>>().join("\n")
}

/// The last line is much lower than the others.
fn is_clipped(parts: &[Boxed]) -> bool {
    let Some((last, rest)) = parts.split_last() else {
        return false;
    };
    let same = rest.iter().filter(|b| mid_y(b) + 0.5 * b.h < mid_y(last));
    let high = median(same.map(|b| b.h).collect());
    // one or two signs can be low by themselves (ー、。)
    last.text.chars().count() >= 4 && last.h < 0.7 * high
}

/// The box around all of them.
pub fn around(parts: &[Boxed]) -> Boxed {
    let min = |f: fn(&Boxed) -> f32| parts.iter().map(f).fold(f32::MAX, f32::min);
    let max = |f: fn(&Boxed) -> f32| parts.iter().map(f).fold(f32::MIN, f32::max);
    let (x, y) = (min(|b| b.x), min(|b| b.y));
    Boxed {
        text: String::new(),
        x,
        y,
        w: max(|b| b.x + b.w) - x,
        h: max(|b| b.y + b.h) - y,
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

fn mid_x(b: &Boxed) -> f32 {
    b.x + b.w / 2.0
}

fn mid_y(b: &Boxed) -> f32 {
    b.y + b.h / 2.0
}

impl Gray {
    /// Upright strokes and edges of boxes between the columns `x` that go through all of the
    /// rows `y` (from, to; `y.1` inside the picture).
    pub fn edges(&self, x: (usize, usize), y: (usize, usize)) -> Vec<f32> {
        const STEP: usize = 2;
        let through = |x: usize| {
            let at = |x: usize, y: usize| self.px[y * self.w + x];
            let beside = |y: &usize| {
                let p = at(x, *y);
                p.abs_diff(at(x - STEP, *y)) > 12 || p.abs_diff(at(x + STEP, *y)) > 12
            };
            // of one colour: letters of close lines above each other are not
            let mut own: Vec<u8> = (y.0..y.1).map(|y| at(x, y)).collect();
            own.sort_unstable();
            let color = own.get(own.len() / 2).copied().unwrap_or(0);
            let like = |y: &usize| beside(y) && at(x, *y).abs_diff(color) <= 14;
            y.1 > y.0 && 10 * (y.0..y.1).filter(like).count() >= 9 * (y.1 - y.0)
        };
        let (from, to) = (x.0.max(STEP), x.1.min(self.w.saturating_sub(STEP)));
        let all = runs(to.saturating_sub(from), |i| through(from + i));
        let all = all.into_iter();
        all.map(|r| from as f32 + (r.0 + r.1) as f32 / 2.0)
            .collect()
    }

    /// The upright stroke at `x`, `y` is the side of a box: at its top and at its bottom a line of
    /// its colour runs on for `reach` to the left and to the right (two buttons that touch).
    pub fn is_side(&self, x: usize, y: usize, reach: usize) -> bool {
        if y >= self.h || x < reach || x + reach >= self.w {
            return false;
        }
        let at = |x: usize, y: usize| self.px[y * self.w + x];
        let color = at(x, y);
        let like = |y: usize| at(x, y).abs_diff(color) <= 14;
        let top = (0..=y).rev().take_while(|y| like(*y)).last();
        let end = (y..self.h).take_while(|y| like(*y)).last();
        // how far it stands out from the ground on both sides: a pale fringe of print does not
        let out = [x - 3, x + 3].map(|x| at(x, y).abs_diff(color));
        let out = out[0].min(out[1]);
        let open = out > 12;
        let line = |y: usize| {
            (y.saturating_sub(1)..=(y + 1).min(self.h - 1)).any(|y| {
                let mut all = (x - reach..x - 2).chain(x + 3..=x + reach);
                all.all(|x| at(x, y).abs_diff(color) <= (out / 2).min(25))
            })
        };
        // (the gap between two strokes runs on into the paper)
        let (Some(top), Some(end)) = (top, end) else {
            return false;
        };
        open && end - top < 3 * reach && line(top) && line(end)
    }
}

impl Gray {
    /// A shot of a screen, or a drawn page: edges that stay in one single row or column over a
    /// fifth of the picture, at three places both ways. What a camera took has none, and a shot
    /// is as straight as it can be: nothing in it is to be made straight.
    pub fn is_shot(&self) -> bool {
        const EDGE: i16 = 8;
        let places = |n: usize, len: usize, at: &dyn Fn(usize, usize) -> i16| {
            let (mut found, mut last) = (0, 0);
            // the window's own frame does not count
            for i in n / 20 + 2..n.saturating_sub(n / 20 + 2) {
                let edge = |i: usize, k: usize, sign: i16| {
                    k < len && sign * (at(i, k) - at(i - 1, k)) >= EDGE
                };
                let long = |sign: i16| {
                    let on = runs(len, |k| edge(i, k, sign));
                    // on over the lines that cross it
                    let mut own: Vec<(usize, usize)> = Vec::new();
                    for r in on {
                        match own.last_mut() {
                            Some(l) if r.0 <= l.1 + 5 => l.1 = r.1,
                            _ => own.push(r),
                        }
                    }
                    // an edge that bends or leans goes on in the next row
                    let on_beside = |from: usize| {
                        let goes = |i| (from..from + 16).all(|k| edge(i, k, sign));
                        goes(i - 1) || goes(i + 1)
                    };
                    own.iter().any(|r| {
                        r.1 - r.0 + 1 >= (len / 5).max(60)
                            && !on_beside(r.1 + 3)
                            && !(r.0 >= 19 && on_beside(r.0 - 18))
                    })
                };
                if (long(1) || long(-1)) && (found == 0 || i > last + 4) {
                    found += 1;
                    last = i;
                }
            }
            found
        };
        places(self.h, self.w, &|y, x| self.px[y * self.w + x] as i16) >= 3
            && places(self.w, self.h, &|x, y| self.px[y * self.w + x] as i16) >= 3
    }
}

impl Read {
    /// The height of the print: most lines are not lower.
    pub fn letter_height(&self) -> f32 {
        median(
            self.lines
                .iter()
                .filter(|l| !l.is_empty())
                .map(|l| around(l).h)
                .collect(),
        )
    }

    /// The same where the lines climb or fall: by the highest word of each.
    pub fn word_height(&self) -> f32 {
        let high = |l: &Vec<Boxed>| l.iter().map(|b| b.h).fold(0.0, f32::max);
        let lines = self.lines.iter().filter(|l| !l.is_empty());
        median(lines.map(high).collect())
    }

    /// How many of the lines with more than one word stand upright, and how many there are.
    fn upright(&self) -> (usize, usize) {
        let long = self.lines.iter().filter(|l| l.len() > 1).map(|l| around(l));
        let tall = long.clone().filter(|b| b.h > 2.0 * b.w).count();
        (tall, long.count())
    }

    /// Most lines stand upright: vertical writing.
    pub fn is_vertical(&self) -> bool {
        let (tall, n) = self.upright();
        2 * tall > n
    }

    /// The height of the print in a picture that stands level. Where a part of it was taken
    /// for vertical writing, the height of a line says nothing: by the room one letter takes.
    pub fn level_height(&self) -> f32 {
        let lines = self.letter_height();
        if self.upright().0 < 2 {
            return lines;
        }
        let room = |b: &Boxed| {
            let n = b.text.chars().filter(|c| !c.is_whitespace()).count();
            (n > 0).then(|| (b.w * b.h / n as f32).sqrt())
        };
        median(self.lines.iter().flatten().filter_map(room).collect()).min(lines)
    }

    /// The places divided by `k` (the picture was read enlarged).
    pub fn shrunk(mut self, k: f32) -> Read {
        for b in self.lines.iter_mut().flatten() {
            (b.x, b.y, b.w, b.h) = (b.x / k, b.y / k, b.w / k, b.h / k);
        }
        (self.w, self.h) = (self.w / k, self.h / k);
        self
    }

    /// The middle slope of the lines (as a share of their length).
    fn slope(lines: &[Vec<Boxed>]) -> f32 {
        let slopes = lines.iter().filter(|l| l.len() >= 3).filter_map(|l| {
            let (a, b) = (&l[0], &l[l.len() - 1]);
            let dx = mid_x(b) - mid_x(a);
            (dx > 2.0 * a.h).then(|| ((mid_y(b) - mid_y(a)) / dx).abs())
        });
        median(slopes.collect())
    }

    /// The words where the lines lie level: as the reader gives them (a tilted picture), or
    /// back in the picture (it sometimes sees a tilt that is not there). True: these are
    /// places in the picture.
    fn level(&self) -> (Vec<Vec<Boxed>>, bool) {
        if self.angle.abs() < 0.05 {
            return (self.lines.clone(), true);
        }
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let (cx, cy) = (self.w / 2.0, self.h / 2.0);
        let mut back = self.lines.clone();
        for b in back.iter_mut().flatten() {
            let (dx, dy) = (mid_x(b) - cx, mid_y(b) - cy);
            b.x = cx + dx * cos - dy * sin - b.w / 2.0;
            b.y = cy + dx * sin + dy * cos - b.h / 2.0;
        }
        if Self::slope(&back) <= Self::slope(&self.lines) {
            (back, true)
        } else {
            (self.lines.clone(), false)
        }
    }
}

// ---------------- print that was not read ----------------

impl Read {
    /// The words as places in a level picture, and the angle that picture is turned by.
    pub fn levelled(&self) -> (Read, f32) {
        let (lines, in_picture) = self.level();
        let level = Read {
            lines,
            angle: 0.0,
            ..self.clone()
        };
        (level, if in_picture { 0.0 } else { self.angle })
    }

    /// Buttons and tabs that touch each other are read as one line (取込印刷削除): cut where the
    /// edge of a box stands between two words. It is higher than the print beside it, which no
    /// stroke of a letter is. `g`: the picture in the same measure.
    pub fn cut_at_edges(&mut self, g: &Gray) {
        let edge = |a: &Boxed, b: &Boxed| {
            let h = a.h.max(b.h);
            let top = (a.y.min(b.y) - 0.3 * h).max(0.0) as usize;
            let end = ((a.y + a.h).max(b.y + b.h) + 0.3 * h) as usize;
            let (from, to) = ((a.x + a.w) as usize, b.x.max(0.0) as usize);
            end < g.h && !g.edges((from, to), (top, end)).is_empty()
        };
        let mut out = Vec::new();
        for l in std::mem::take(&mut self.lines) {
            let mut own: Vec<Boxed> = Vec::new();
            for b in l {
                if own.last().is_some_and(|a| edge(a, &b)) {
                    out.push(std::mem::take(&mut own));
                }
                own.push(b);
            }
            out.push(own);
        }
        self.lines = out;
    }

    /// Takes over the lines of a second reading that stand where nothing had been read.
    pub fn fill(&mut self, gaps: &[Boxed], again: Read) {
        let over = |a: &Boxed, b: &Boxed| {
            let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
            let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
            w.max(0.0) * h.max(0.0) / (a.w * a.h).max(1.0)
        };
        let known: Vec<Boxed> = self.lines.iter().flatten().cloned().collect();
        for l in again.lines {
            let new = |w: &Boxed| {
                gaps.iter().any(|g| over(w, g) > 0.5) && known.iter().all(|k| over(w, k) < 0.3)
            };
            let l: Vec<Boxed> = l.into_iter().filter(new).collect();
            if !l.is_empty() {
                self.lines.push(l);
            }
        }
    }
}

/// The places with print that `read` does not have: ink of the height of a line, longer than
/// one or two letters unless it ends the sentence of the line above, that is no ruled line and no photo. `g`: evened print, dark on white.
pub fn unread(g: &Gray, read: &Read) -> Vec<Boxed> {
    /// more than this is a photo or a pattern, not print
    const MANY: usize = 40;
    let h = read.letter_height();
    if h < 4.0 || g.px.is_empty() {
        return Vec::new();
    }
    let mut ink: Vec<bool> = g.px.iter().map(|&p| p < 128).collect();
    // strokes longer than a letter are lines, frames, photos; looked for before the
    // words are taken out, which cuts a ruled line into pieces as short as print
    let long = (1.6 * h) as usize;
    let mut stroke = vec![false; ink.len()];
    for y in 0..g.h {
        for (a, b) in runs(g.w, |x| ink[y * g.w + x]) {
            if b - a > long {
                stroke[y * g.w + a..=y * g.w + b].fill(true);
            }
        }
    }
    for x in 0..g.w {
        for (a, b) in runs(g.h, |y| ink[y * g.w + x]) {
            if b - a > long {
                (a..=b).for_each(|y| stroke[y * g.w + x] = true);
            }
        }
    }
    for b in read.lines.iter().flatten() {
        let more = 0.3 * h;
        let to = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
        for y in to(b.y - more, g.h)..to(b.y + b.h + more, g.h) {
            let row = y * g.w;
            ink[row + to(b.x - more, g.w)..row + to(b.x + b.w + more, g.w)].fill(false);
        }
    }
    // the rest in squares of a quarter of a letter
    let q = ((h / 4.0) as usize).max(2);
    let (cw, ch) = (g.w / q, g.h / q);
    let mut count = vec![0usize; cw * ch];
    for y in 0..ch * q {
        for x in 0..cw * q {
            let i = y * g.w + x;
            count[y / q * cw + x / q] += (ink[i] && !stroke[i]) as usize;
        }
    }
    let on = |i: usize| 10 * count[i] >= q * q;
    let mut seen = vec![false; cw * ch];
    let lines: Vec<Boxed> = read.lines.iter().map(|l| around(l)).collect();
    let mut out = Vec::new();
    for from in 0..cw * ch {
        if seen[from] || !on(from) {
            continue;
        }
        seen[from] = true;
        let mut open = vec![from];
        let (mut l, mut r, mut t, mut b, mut all) = (cw, 0, ch, 0, 0);
        while let Some(i) = open.pop() {
            let (x, y) = (i % cw, i / cw);
            (l, r, t, b) = (l.min(x), r.max(x), t.min(y), b.max(y));
            all += count[i];
            // letters of a line stand up to a letter apart, lines do not touch
            for y in y.saturating_sub(1)..(y + 2).min(ch) {
                for x in x.saturating_sub(4)..(x + 5).min(cw) {
                    let n = y * cw + x;
                    if !seen[n] && on(n) {
                        seen[n] = true;
                        open.push(n);
                    }
                }
            }
        }
        let place = Boxed {
            text: String::new(),
            x: (l * q) as f32,
            y: (t * q) as f32,
            w: ((r + 1 - l) * q) as f32,
            h: ((b + 1 - t) * q) as f32,
        };
        let full = all as f32 / (place.w * place.h);
        // the last letters of a wrapped sentence, under the beginning of its line
        let wrapped = || {
            place.w > 0.6 * h
                && lines.iter().any(|l| {
                    let down = mid_y(&place) - (l.y + l.h);
                    l.w > 8.0 * h
                        && (l.x - 2.5 * h..l.x + 0.6 * h).contains(&place.x)
                        && (0.0..1.3 * h).contains(&down)
                })
        };
        if (0.5 * h..2.3 * h).contains(&place.h)
            && (0.06..0.6).contains(&full)
            && (place.w > 1.6 * h || wrapped())
        {
            out.push(place);
        }
    }
    if out.len() > MANY {
        out.clear();
    }
    out
}

// ---------------- ruled lines ----------------

/// Runs of the numbers for which `on` holds: (first, last).
pub fn runs(n: usize, on: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in (0..n).filter(|&i| on(i)) {
        match out.last_mut() {
            Some(r) if r.1 + 1 == i => r.1 = i,
            _ => out.push((i, i)),
        }
    }
    out
}

/// The places of the ruled lines: thin rows and columns with a dark stroke along more than
/// half of the picture. Without a break: print and a dark table around the paper do not add up.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    pub across: Vec<f32>,
    pub down: Vec<f32>,
}

pub fn rules(g: &Gray) -> Rules {
    /// the paper beside a thin line
    const BESIDE: usize = 4;
    if g.w <= 2 * BESIDE || g.h <= 2 * BESIDE {
        return Rules::default();
    }
    // wider than this is a band, not a line
    let thick = 6.max(g.h.max(g.w) / 200);
    /// The longest stroke along one row or column; a speck of light does not end it.
    #[derive(Clone, Default)]
    struct Stroke {
        from: usize,
        last: usize,
        longest: usize,
        color: u8,
        /// where it was last seen as a line
        line: usize,
    }
    impl Stroke {
        fn at(&mut self, i: usize) {
            if i > self.last + 3 {
                self.from = i;
            }
            self.last = i;
            self.longest = self.longest.max(i + 1 - self.from);
        }
    }
    // `near`, `far`: the places on both sides of `p`
    let step = |s: &mut Stroke, i: usize, p: u8, near: [u8; 2], far: [u8; 2]| {
        let lighter = |by: [u8; 2], share: f32| (p as f32) < share * by[0].min(by[1]) as f32;
        if lighter(near, 0.94) || p < 128 && lighter(far, 0.7) {
            (s.color, s.line) = (p, i);
            s.at(i);
        } else if s.last > 0
            && (i <= s.line + thick + 2 && p.abs_diff(s.color) <= 12
                || i <= s.line + 12 * thick && p.abs_diff(s.color) <= 2)
        {
            // where another line crosses, or print touches it, there is no paper beside it
            s.at(i);
        }
    };
    let at = |x: usize, y: usize| g.px[y * g.w + x];
    let mut row = vec![Stroke::default(); g.h];
    let mut col = vec![Stroke::default(); g.w];
    // where a coloured band begins or ends: lighter above, lighter below
    let mut edge = [vec![Stroke::default(); g.h], vec![Stroke::default(); g.h]];
    let both = |v: usize, d: usize, most: usize| (v.saturating_sub(d), (v + d).min(most - 1));
    for y in 0..g.h {
        let (near, far) = (both(y, BESIDE, g.h), both(y, thick + 1, g.h));
        let close = both(y, 2, g.h);
        for x in 0..g.w {
            let p = at(x, y);
            step(
                &mut row[y],
                x,
                p,
                [at(x, near.0), at(x, near.1)],
                [at(x, far.0), at(x, far.1)],
            );
            let (a, b) = (at(x, close.0) as i32, at(x, close.1) as i32);
            if a - b > 25 {
                edge[0][y].at(x);
            } else if b - a > 25 {
                edge[1][y].at(x);
            }
        }
    }
    for (x, s) in col.iter_mut().enumerate() {
        let (near, far) = (both(x, BESIDE, g.w), both(x, thick + 1, g.w));
        for y in 0..g.h {
            let near = [at(near.0, y), at(near.1, y)];
            step(s, y, at(x, y), near, [at(far.0, y), at(far.1, y)]);
        }
    }
    let lines = |s: &[Stroke], whole: usize| -> Vec<f32> {
        runs(s.len(), |i| 2 * s[i].longest > whole)
            .into_iter()
            .filter(|r| r.1 - r.0 < thick && r.0 > 0 && r.1 + 1 < s.len())
            .map(|r| (r.0 + r.1) as f32 / 2.0)
            .collect()
    };
    let mut across = lines(&row, g.w);
    // only in a table that has lines: the edges of a sheet on a desk are none
    let table = across.len() >= 2;
    for e in edge.iter().filter(|_| table).flat_map(|e| lines(e, g.w)) {
        if across.iter().all(|a| (a - e).abs() > 1.5 * thick as f32) {
            across.push(e);
        }
    }
    across.sort_by(f32::total_cmp);
    Rules {
        across,
        down: lines(&col, g.h),
    }
}

impl Rules {
    /// A table cut out of a screen ends in the middle of its cells: where its lines run on to
    /// the edge of the picture, that edge closes the cells. `g`: evened print.
    pub fn closed(mut self, g: &Gray, letter: f32) -> Rules {
        // A strip cut out of the middle of a row: only lines from its top to its bottom.
        let strip = self.across.is_empty() && !self.down.is_empty();
        if strip && g.h as f32 > 1.5 * letter && (g.h as f32) < 12.0 * letter {
            let through = |l: &f32| {
                let l = *l as usize;
                let dark = |&y: &usize| {
                    (l.saturating_sub(2)..(l + 3).min(g.w)).any(|x| g.px[y * g.w + x] < 170)
                };
                100 * (0..g.h).filter(dark).count() >= 97 * g.h
            };
            if self.down.iter().all(through) {
                self.across = vec![0.0, g.h as f32];
                self.down.insert(0, 0.0);
                self.down.push(g.w as f32);
            }
            return self;
        }
        let ends = |v: &[f32]| Some((*v.first()? as usize, *v.last()? as usize));
        let (Some((top, bottom)), Some((left, right))) = (ends(&self.across), ends(&self.down))
        else {
            return self;
        };
        if self.is_notebook(letter) {
            return self;
        }
        // `at`: the place of (along the line, beside it) on the picture
        type At<'a> = &'a dyn Fn(usize, usize) -> u8;
        let run_on = |lines: &[f32], from: usize, to: usize, least: usize, at: At| {
            let along = |l: &&f32| {
                let l = **l as usize;
                let dark = |&i: &usize| (l.saturating_sub(2)..l + 3).any(|l| at(i, l) < 170);
                10 * (from..to).filter(dark).count() >= 9 * (to - from)
            };
            to > from
                && (to - from) as f32 > 0.8 * letter
                && lines.iter().filter(along).count() >= lines.len().min(least)
        };
        let get = |x: usize, y: usize| match x < g.w && y < g.h {
            true => g.px[y * g.w + x],
            false => 255,
        };
        let (up, side) = (|i, l| get(l, i), |i, l| get(i, l));
        let above = run_on(&self.down, 0, top, 2, &up);
        let below = run_on(&self.down, bottom + 1, g.h, 2, &up);
        // a name beside several rows: only the line under the last of them runs on
        let before = run_on(&self.across, 0, left, 1, &side);
        let after = run_on(&self.across, right + 1, g.w, 1, &side);
        // A line that is the only one its way makes a table only if all of them go through the
        // whole picture; beside two lines the other way it may end at the last of them (a part
        // of a screen with some paper beside the table).
        let whole = match (self.across.len(), self.down.len()) {
            (1, 2..) => above && below && (before || after),
            (1, _) | (_, 1) => above && below && before && after,
            _ => true,
        };
        if !whole {
            return self;
        }
        if above {
            self.across.insert(0, 0.0);
        }
        if below {
            self.across.push(g.h as f32);
        }
        if before {
            self.down.insert(0, 0.0);
        }
        if after {
            self.down.push(g.w as f32);
        }
        self
    }

    /// Lines both ways, enough for cells.
    pub fn is_grid(&self) -> bool {
        self.across.len() >= 2 && self.down.len() >= 2 && self.across.len() + self.down.len() >= 5
    }

    /// The first line of a table can be missing, where a photo from the side leaves it slanted:
    /// words left of the others in most of the rows are a column all the same.
    fn with_first_column(&self, lines: &[Vec<Boxed>]) -> Rules {
        let mut all = self.clone();
        let Some(&first) = self.down.first().filter(|_| self.down.len() >= 2) else {
            return all;
        };
        let (mut left, mut rows) = (Vec::new(), Vec::new());
        let mut edge = f32::MAX;
        for b in lines.iter().flatten() {
            let Some(row) = between(&self.across, mid_y(b)) else {
                continue;
            };
            rows.push(row);
            if mid_x(b) < first {
                left.push(row);
                edge = edge.min(b.x);
            }
        }
        for v in [&mut left, &mut rows] {
            v.sort_unstable();
            v.dedup();
        }
        if left.len() >= 2 && 2 * left.len() > rows.len() {
            all.down.insert(0, edge - 1.0);
        }
        all
    }

    /// Lines to write on, all as far apart, with a margin line at most: no table. What
    /// stands on them is running text.
    /// Squares for one letter each (a sheet for compositions, the boxes of a form) neither.
    fn is_notebook(&self, letter: f32) -> bool {
        let gaps: Vec<f32> = self.across.windows(2).map(|w| w[1] - w[0]).collect();
        let usual = median(gaps.clone());
        let wide = median(self.down.windows(2).map(|w| w[1] - w[0]).collect());
        if self.down.len() >= 5 && wide < 1.9 * letter {
            return true;
        }
        self.down.len() <= 2
            && gaps.len() >= 3
            && gaps.iter().all(|g| (g - usual).abs() < 0.12 * usual)
    }
}

/// Between which two lines `v` lies.
fn between(lines: &[f32], v: f32) -> Option<usize> {
    let i = lines.iter().filter(|&&l| l <= v).count();
    (i > 0 && i < lines.len()).then(|| i - 1)
}

// ---------------- the page ----------------

/// A cell with so many printed lines is a text with paragraphs.
const LONG_CELL: usize = 5;

/// Reading order and frames of horizontal writing.
pub fn compose(read: &Read, rules: &Rules) -> Page {
    let (lines, in_picture) = read.level();
    let none = Rules::default();
    let rules = if in_picture && !rules.is_notebook(read.letter_height()) {
        rules
    } else {
        &none
    };
    let whole = rules.with_first_column(&lines);
    let rules = &whole;
    let grid = rules.is_grid();
    let cell_of = |b: &Boxed| -> Option<(usize, usize)> {
        let c = grid.then(|| {
            (
                between(&rules.across, mid_y(b)),
                // the last line can lie outside a photo that cuts the table
                between(&rules.down, mid_x(b)).or_else(|| {
                    let last = rules.down.last();
                    last.filter(|&&l| mid_x(b) > l)
                        .map(|_| rules.down.len() - 1)
                }),
            )
        });
        c.and_then(|(r, c)| Some((r?, c?)))
    };

    // The reader's lines cut where a cell ends or a wide space stands.
    let mut parts: Vec<(Option<(usize, usize)>, Boxed)> = Vec::new();
    for l in &lines {
        let h = l.iter().map(|w| w.h).fold(0.0, f32::max);
        let mut from = 0;
        for i in 1..=l.len() {
            let cut = i == l.len() || {
                let (a, b) = (&l[i - 1], &l[i]);
                let other = cell_of(a) != cell_of(b) && !read.form.touch(a, b);
                other || cell_of(a).is_none() && b.x - (a.x + a.w) > WIDE * h
            };
            if cut {
                if let Some(b) = paste::line_of(&l[from..i]) {
                    parts.push((cell_of(&b), b));
                }
                from = i;
            }
        }
    }

    let mut own: Vec<Boxed> = parts.iter().map(|p| p.1.clone()).collect();
    paste::without_furigana(&mut own);
    parts.retain(|p| own.contains(&p.1));

    let mut page = Page {
        tilt: if in_picture { 0.0 } else { read.angle },
        ..Default::default()
    };
    let (cells, free): (Vec<_>, Vec<_>) = parts.into_iter().partition(|p| p.0.is_some());
    let free: Vec<Boxed> = free.into_iter().map(|p| p.1).collect();
    if cells.is_empty() {
        free_text(&mut page, free, &rules.across, &read.form);
        return page;
    }
    let top = rules.across[0];
    let (above, below): (Vec<_>, Vec<_>) = free.into_iter().partition(|b| mid_y(b) < top);
    free_text(&mut page, above, &[], &read.form);
    let mut at: Vec<(usize, usize)> = cells.iter().filter_map(|p| p.0).collect();
    at.sort_unstable();
    at.dedup();
    for c in at {
        let mut b: Vec<Boxed> = cells
            .iter()
            .filter(|p| p.0 == Some(c))
            .map(|p| p.1.clone())
            .collect();
        // a line that `rules` missed
        for (i, own) in read.form.groups(&b).into_iter().enumerate() {
            b = own;
            let lines = rows(b, &[]);
            let long = lines.len() >= LONG_CELL;
            b = match long {
                // a value in its own box beside its name (脈拍 62 回/分) is one line with it
                true => lines.iter().filter_map(|l| paste::line_of(l)).collect(),
                false => lines.iter().flat_map(|l| one_line(l)).collect(),
            };
            // one line in the copied table; a sentence that was only wrapped has no space. A
            // long cell keeps its paragraphs: in one line a heading ran into the sentence after it
            let mut t = paste::text_of(&b);
            if !long {
                t = t.replace('\n', " ");
            }
            page.push(&b, t, (i == 0).then_some(c));
        }
    }
    page.names_before_times(&lines);
    free_text(&mut page, below, &[], &read.form);
    page
}

/// The pieces of one printed line of a cell: those that touch each other are one, a sentence
/// that the reader found in pieces.
fn one_line(pieces: &[Boxed]) -> Vec<Boxed> {
    let mut out: Vec<Boxed> = Vec::new();
    for b in pieces {
        let touch = |a: &Boxed| b.x - (a.x + a.w) < 0.8 * a.h.max(b.h);
        match out.last_mut().filter(|a| touch(a)) {
            Some(a) => {
                if let Some(l) = paste::line_of(&[a.clone(), b.clone()]) {
                    *a = l;
                }
            }
            None => out.push(b.clone()),
        }
    }
    out
}

/// Where the colour of the ground changes all along a table (`x`: from, to) that was found from
/// `y.0` to `y.1`: the edges of its coloured rows and of its heading, above and below. A change
/// that goes on beside the table belongs to the window, not to it.
fn bands(p: &Picture, x: (usize, usize), y: (usize, usize), letter: f32) -> (Vec<f32>, Vec<f32>) {
    const NEAR: usize = 2;
    let far = (12.0 * letter) as usize;
    let changes = |x: usize, y: usize| {
        let at = |y: usize| &p.px[4 * (y * p.w + x)..4 * (y * p.w + x) + 3];
        let (a, b) = (at(y - NEAR), at(y + NEAR));
        a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 24)
    };
    let edge = |y: usize| {
        if y < NEAR || y + NEAR >= p.h || x.1 >= p.w || x.1 <= x.0 {
            return false;
        }
        let beside = [x.0.checked_sub(5), Some(x.1 + 5).filter(|x| *x < p.w)];
        let own = beside.iter().flatten().filter(|x| changes(**x, y)).count() < 2;
        own && 10 * (x.0..=x.1).filter(|x| changes(*x, y)).count() >= 8 * (x.1 - x.0)
    };
    let from = y.0.saturating_sub(4 * far);
    let to = (y.1 + 4 * far).min(p.h);
    let all: Vec<usize> = runs(to - from, |i| edge(from + i))
        .into_iter()
        .map(|r| from + (r.0 + r.1) / 2)
        .collect();
    // the ground between two edges is not that of the window beside the table
    let coloured = |a: usize, b: usize| {
        let y = (a + b) / 2;
        let at = |x: usize| &p.px[4 * (y * p.w + x)..4 * (y * p.w + x) + 3];
        let usual = |c: usize| {
            let mut v: Vec<u8> = (x.0..=x.1).map(|x| at(x)[c]).collect();
            v.sort_unstable();
            v[v.len() / 2]
        };
        let own = [usual(0), usual(1), usual(2)];
        let beside = [x.0.checked_sub(5), Some(x.1 + 5).filter(|x| *x < p.w)];
        let other = |x: &usize| at(*x).iter().zip(own).any(|(a, b)| a.abs_diff(b) > 12);
        beside.iter().flatten().any(other)
    };
    let (mut top, mut bottom) = (y.0, y.1);
    let (mut up, mut below) = (Vec::new(), Vec::new());
    for &v in all.iter().rev().filter(|v| **v < y.1) {
        if v + far < top || v + NEAR < top && !coloured(v, top) {
            break;
        }
        top = top.min(v);
        up.insert(0, v as f32);
    }
    for &v in all.iter().filter(|v| **v >= y.1) {
        if v > bottom + far || v > bottom + NEAR && !coloured(bottom, v) {
            break;
        }
        bottom = v;
        below.push(v as f32);
    }
    (up, below)
}

/// The tables that take up only a part of the picture (the record in a whole screen): long
/// strokes both ways that meet are one table, and its lines are looked for in that part alone.
/// `g`: evened print; `raw`: the same as it was; `letter`: its height. None where they fill the
/// picture (`rules` finds those).
pub fn tables(g: &Gray, raw: &Picture, letter: f32) -> Vec<Rules> {
    const DARK: u8 = 170;
    /// how far apart two strokes may end that meet in a corner
    const MEET: usize = 4;
    const MARGIN: usize = 8;
    if letter < 4.0 || g.w <= 4 * MARGIN || g.h <= 4 * MARGIN {
        return Vec::new();
    }
    let thick = 6.max(g.h.max(g.w) / 200);
    // (place across the stroke: first, last; along it: from, to)
    type Line = [usize; 4];
    let strokes = |n: usize, len: usize, least: f32, at: &dyn Fn(usize, usize) -> u8| {
        let mut done: Vec<Line> = Vec::new();
        let mut open: Vec<Line> = Vec::new();
        for i in 0..n {
            let mut from = 0;
            let mut last = None;
            let mut own: Vec<(usize, usize)> = Vec::new();
            for k in 0..=len {
                let dark = k < len && at(i, k) < DARK;
                if dark && last.is_none() {
                    from = k;
                }
                if dark {
                    last = Some(k);
                } else if let Some(l) = last.filter(|l| k > l + 2 || k == len) {
                    if (l + 1 - from) as f32 >= least {
                        own.push((from, l));
                    }
                    last = None;
                }
            }
            for (a, b) in own {
                match open
                    .iter_mut()
                    .find(|o| o[1] + 1 >= i && a <= o[3] && b >= o[2])
                {
                    Some(o) => *o = [o[0], i, o[2].min(a), o[3].max(b)],
                    None => open.push([i, i, a, b]),
                }
            }
            let (go, end): (Vec<_>, Vec<_>) = open.drain(..).partition(|o| o[1] == i);
            open = go;
            done.extend(end);
        }
        done.extend(open);
        // a band or a dark field is no line; one through the whole picture is the window's own
        done.retain(|l| l[1] - l[0] < thick && 10 * (l[3] - l[2]) < 9 * len);
        done
    };
    let across = strokes(g.h, g.w, 6.0 * letter, &|y, x| g.px[y * g.w + x]);
    let down = strokes(g.w, g.h, 2.5 * letter, &|x, y| g.px[y * g.w + x]);
    // strokes that meet get the same number
    let mut of: Vec<usize> = (0..across.len() + down.len()).collect();
    for (i, a) in across.iter().enumerate() {
        for (k, d) in down.iter().enumerate() {
            let on = |p: [usize; 2], l: [usize; 2]| p[1] + MEET >= l[0] && p[0] <= l[1] + MEET;
            if on([d[0], d[1]], [a[2], a[3]]) && on([a[0], a[1]], [d[2], d[3]]) {
                let (new, old) = (of[i], of[across.len() + k]);
                of.iter_mut().filter(|n| **n == old).for_each(|n| *n = new);
            }
        }
    }
    let mut found: Vec<(Boxed, Rules)> = Vec::new();
    let mut names = of.clone();
    names.sort_unstable();
    names.dedup();
    for n in names {
        let a = across.iter().enumerate().filter(|(i, _)| of[*i] == n);
        let a: Vec<&Line> = a.map(|l| l.1).collect();
        let d = down.iter().enumerate();
        let d = d.filter(|(i, _)| of[across.len() + i] == n);
        let d: Vec<&Line> = d.map(|l| l.1).collect();
        if a.len() < 2 || d.len() < 2 {
            continue;
        }
        let ends = |v: &[&Line], w: &[&Line]| {
            let from = v.iter().map(|l| l[0]).chain(w.iter().map(|l| l[2])).min();
            let to = v.iter().map(|l| l[1]).chain(w.iter().map(|l| l[3])).max();
            (from.unwrap_or(0), to.unwrap_or(0))
        };
        let ((x0, x1), (y0, y1)) = (ends(&d, &a), ends(&a, &d));
        // coloured rows and bands above and below, as wide as the table: evening takes them away
        let (up, below) = bands(raw, (x0, x1), (y0, y1), letter);
        let edges = [up.clone(), below.clone()].concat();
        let y0 = up.first().map_or(y0, |v| y0.min(*v as usize));
        let y1 = below.last().map_or(y1, |v| y1.max(*v as usize));
        let place = Boxed {
            text: String::new(),
            x: x0.saturating_sub(MARGIN) as f32,
            y: y0.saturating_sub(MARGIN) as f32,
            w: (x1 + MARGIN + 1 - x0.saturating_sub(MARGIN)) as f32,
            h: (y1 + MARGIN + 1 - y0.saturating_sub(MARGIN)) as f32,
        };
        let mut r = rules(&g.cut(&place, 0));
        // evening fades a line beside a coloured row, and takes that row's edge away
        let plain = rules(&raw.gray().cut(&place, 0));
        let add = |to: &mut Vec<f32>, more: Vec<f32>| {
            for v in more {
                if to.iter().all(|t| (t - v).abs() > 0.8 * letter) {
                    to.push(v);
                }
            }
            to.sort_by(f32::total_cmp);
        };
        // and leaves the shadow of one a little beside it
        let shadow = |v: &f32| {
            let v = *v + place.y;
            let within = up.last().is_some_and(|l| v < l + 0.5 * letter)
                || below.first().is_some_and(|f| v > f - 0.5 * letter);
            let mut all = plain.across.iter().map(|p| p + place.y);
            let seen = all.any(|p| (p - v).abs() <= 3.0);
            within && !seen && edges.iter().all(|e| (e - v).abs() > 3.0)
        };
        r.across.retain(|v| !shadow(v));
        add(&mut r.down, plain.down);
        add(&mut r.across, plain.across);
        r.down.iter_mut().for_each(|v| *v += place.x);
        r.across.iter_mut().for_each(|v| *v += place.y);
        add(&mut r.across, edges);
        if r.is_grid() {
            found.push((place, r));
        }
    }
    let inside = |a: &Boxed, b: &Boxed| {
        a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
    };
    let all: Vec<Boxed> = found.iter().map(|f| f.0.clone()).collect();
    found.retain(|f| !all.iter().any(|b| *b != f.0 && inside(&f.0, b)));
    found.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    // tables side by side are read from the left, though one begins a little higher
    let mut from = 0;
    for i in 1..=found.len() {
        if i == found.len() || mid_y(&found[from].0) < found[i].0.y {
            found[from..i].sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
            from = i;
        }
    }
    found.into_iter().map(|f| f.1).collect()
}

/// The lines of one table through the whole picture, or the tables in its parts. A thick bar and
/// a few lines that happen to be as high as half the screen are no table through all of it.
pub fn grids(g: &Gray, raw: &Picture, letter: f32) -> (Rules, Vec<Rules>) {
    if raw.gray().is_shot() {
        let exact = crate::shot::tables(raw, letter);
        if !exact.is_empty() {
            return (Rules::default(), exact);
        }
    }
    let whole = rules(g).closed(g, letter);
    if whole.is_grid() && whole.down.len() > 4 {
        return (whole, Vec::new());
    }
    let parts = tables(g, raw, letter);
    if whole.is_grid() {
        let most = parts.iter().map(|t| t.down.len()).max().unwrap_or(0);
        if parts.len() < 2 || most <= whole.down.len() {
            return (whole, Vec::new());
        }
        return (Rules::default(), parts);
    }
    (whole, parts)
}

/// `compose` for a picture with tables in parts of it: the words of each table by themselves,
/// what stands around them as before.
pub fn compose_parts(read: &Read, rules: &Rules, tables: &[Rules]) -> Page {
    let (level, angle) = read.levelled();
    if rules.is_grid() || tables.is_empty() || angle != 0.0 {
        return compose(read, rules);
    }
    let of = |b: &Boxed| {
        tables.iter().position(|t| {
            between(&t.across, mid_y(b)).is_some() && between(&t.down, mid_x(b)).is_some()
        })
    };
    let mut own = vec![Vec::new(); tables.len() + 2];
    let top = tables.iter().map(|t| t.across[0]).fold(f32::MAX, f32::min);
    for l in &level.lines {
        let mut parts = vec![Vec::new(); own.len()];
        let mut before: Option<(usize, &Boxed)> = None;
        for b in l {
            let above = mid_y(b) < top;
            let i = match before.filter(|(_, a)| read.form.touch(a, b)) {
                Some((i, _)) => i,
                None => of(b).map_or(if above { 0 } else { tables.len() + 1 }, |i| i + 1),
            };
            before = Some((i, b));
            parts[i].push(b.clone());
        }
        for (o, p) in own.iter_mut().zip(parts) {
            if !p.is_empty() {
                o.push(p);
            }
        }
    }
    let mut page = Page::default();
    for (i, lines) in own.into_iter().enumerate() {
        let part = Read {
            lines,
            ..level.clone()
        };
        let none = Rules::default();
        let table = i.checked_sub(1).and_then(|i| tables.get(i));
        let part = compose(&part, table.unwrap_or(&none));
        let row = |f: &Frame| f.cell.map(|c| c.0 + 1);
        let first = page.frames.iter().filter_map(row).max().unwrap_or(0);
        page.frames.extend(part.frames.into_iter().map(|mut f| {
            f.cell = f.cell.map(|c| (c.0 + first, c.1));
            f
        }));
    }
    page
}

/// `compose_parts`, with the choices of a form as frames of their own.
pub fn compose_form(read: &Read, rules: &Rules, tables: &[Rules]) -> Page {
    let mut read = read.clone();
    let form = read.form.clone();
    let taken = form.take(&mut read.lines);
    let mut page = compose_parts(&read, rules, tables);
    form.put(taken, &mut page);
    page
}

/// Parts at one height are a row, from the left. `across`: ruled lines between the rows.
fn rows(mut parts: Vec<Boxed>, across: &[f32]) -> Vec<Vec<Boxed>> {
    parts.sort_by(|a, b| mid_y(a).total_cmp(&mid_y(b)));
    let mut out: Vec<Vec<Boxed>> = Vec::new();
    for p in parts {
        let c = mid_y(&p);
        let row = out.iter_mut().find(|r| {
            // the same height, and beside each other
            c > r[0].y
                && c < r[0].y + r[0].h
                && between(across, c) == between(across, mid_y(&r[0]))
                && r.iter()
                    .all(|o| o.x.max(p.x) + 0.5 * p.h.min(o.h) > (o.x + o.w).min(p.x + p.w))
        });
        match row {
            Some(r) => r.push(p),
            None => out.push(vec![p]),
        }
    }
    for r in &mut out {
        r.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    out
}

/// Groups that no line crosses, from the left.
fn blocks(parts: &[Boxed]) -> Vec<Vec<Boxed>> {
    let mut p = parts.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut out: Vec<Vec<Boxed>> = Vec::new();
    let mut edge = f32::MIN;
    for b in p {
        if out.is_empty() || b.x > edge + 0.8 * b.h {
            out.push(Vec::new());
        }
        edge = edge.max(b.x + b.w);
        if let Some(l) = out.last_mut() {
            l.push(b);
        }
    }
    out
}

/// Running text: most lines are long and reach the right edge of their block.
fn is_prose(block: &[Boxed]) -> bool {
    let b = around(block);
    let full = block.iter().filter(|l| l.x + l.w > b.x + b.w - WIDE * l.h);
    let long = median(
        block
            .iter()
            .map(|l| l.text.chars().count() as f32)
            .collect(),
    );
    block.len() >= 3 && 10 * full.count() >= 6 * block.len() && long >= 8.0
}

/// Running text whose printed lines were found in pieces (a cell cut out of a table): the
/// lines whole again. Pieces taken for the cells of a table are not joined with the next line,
/// and a word cut at the edge is translated in two halves.
fn wrapped(all: &[Vec<Boxed>]) -> Option<Vec<Vec<Boxed>>> {
    let near = |r: &Vec<Boxed>| {
        r.windows(2)
            .all(|w| w[1].x - (w[0].x + w[0].w) < 1.2 * w[0].h.max(w[1].h))
    };
    let parts = all.concat();
    if all.iter().all(|r| r.len() < 2) || !all.iter().all(near) || blocks(&parts).len() > 1 {
        return None;
    }
    let lines: Vec<Boxed> = all.iter().filter_map(|r| paste::line_of(r)).collect();
    let left = around(&lines).x;
    let level = lines.iter().all(|l| l.x < left + 1.5 * l.h);
    // Before a word that is not parted (a measured value) a line ends earlier than in prose.
    let right = around(&lines).x + around(&lines).w;
    let full = |l: &&Boxed| l.x + l.w > right - 2.5 * l.h;
    let count = |l: &Boxed| l.text.chars().count() as f32;
    let long = median(lines.iter().map(count).collect()) >= 8.0;
    let prose = lines.len() >= 3 && 2 * lines.iter().filter(full).count() >= lines.len() && long;
    (level && prose).then(|| lines.into_iter().map(|l| vec![l]).collect())
}

/// Text outside a ruled grid: columns of text one after the other, or rows.
fn free_text(page: &mut Page, parts: Vec<Boxed>, across: &[f32], form: &Form) {
    if parts.is_empty() {
        return;
    }
    let all = rows(parts, across);
    let ruled = all.concat();
    let ruled = ruled.windows(2).any(|w| form.apart(&w[0], &w[1]));
    if let Some(lines) = wrapped(&all).filter(|_| !ruled) {
        return by_rows(page, &lines, &[], form);
    }
    // A heading may lie across the columns: look below the first rows too.
    for head in 0..all.len().min(4) {
        let bl = blocks(&all[head..].concat());
        if bl.len() < 2 || bl.iter().any(|b| b.len() < 2) {
            continue;
        }
        // Rows of a table share their height; two columns of text each go their own way.
        let beside = all[head..]
            .iter()
            .filter(|r| r.len() > 1)
            .map(Vec::len)
            .sum::<usize>();
        let whole = all[head..].concat().len();
        let level = all[head..].iter().filter(|r| r.len() > 1).flat_map(|r| {
            r[1..]
                .iter()
                .map(|b| (mid_y(b) - mid_y(&r[0])).abs() < 0.25 * b.h)
        });
        let (mut even, mut n) = (0, 0);
        for l in level {
            n += 1;
            even += l as usize;
        }
        let table = 10 * beside >= 6 * whole && 10 * even >= 7 * n;
        if !table || !ruled && bl.iter().all(|b| is_prose(b)) {
            by_rows(page, &all[..head], &[], form);
            for b in bl {
                by_rows(page, &rows(b, across), &[], form);
            }
            return;
        }
        if head == 0 {
            let edges: Vec<f32> = bl.iter().map(|b| around(b).x).collect();
            by_rows(page, &all, &edges, form);
            return;
        }
    }
    by_rows(page, &all, &[], form);
}

/// Rows of several parts are rows of a table (`edges`: where its columns begin); lines that
/// stand alone are text, joined where a sentence was only wrapped.
fn by_rows(page: &mut Page, all: &[Vec<Boxed>], edges: &[f32], form: &Form) {
    let first = page
        .frames
        .iter()
        .filter_map(|f| f.cell)
        .map(|c| c.0 + 1)
        .max()
        .unwrap_or(0);
    let mut alone: Vec<Boxed> = Vec::new();
    let flush = |page: &mut Page, alone: &mut Vec<Boxed>| {
        let t = paste::text_of(alone);
        // one frame for each line of the text: its printed lines are taken off one by one
        let mut left = alone.drain(..).peekable();
        for line in t.split('\n') {
            let mut own = Vec::new();
            let mut n = 0;
            let len = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
            while n < len(line) {
                let Some(b) = left.next() else { break };
                n += len(&b.text);
                own.push(b);
            }
            if !own.is_empty() {
                page.push(&own, line.to_string(), None);
            }
        }
    };
    for (i, r) in all.iter().enumerate() {
        // alone, but under the second column of a table: its first cell was not read
        let inside = |b: &Boxed| edges.get(1).is_some_and(|&e| e <= b.x + 1.0);
        if let Some(one) = r.first().filter(|b| r.len() == 1 && !inside(b)) {
            if alone.last().is_some_and(|a| form.apart(a, one)) {
                flush(page, &mut alone);
            }
            alone.push(one.clone());
            continue;
        }
        flush(page, &mut alone);
        let mut before = None;
        for (k, b) in r.iter().enumerate() {
            let mut col = if edges.is_empty() {
                k
            } else {
                edges
                    .iter()
                    .filter(|&&e| e <= b.x + 1.0)
                    .count()
                    .saturating_sub(1)
            };
            if before.is_some_and(|p| col <= p) {
                col = before.unwrap_or(0) + 1;
            }
            before = Some(col);
            page.push(
                std::slice::from_ref(b),
                b.text.trim().to_string(),
                Some((first + i, col)),
            );
        }
    }
    flush(page, &mut alone);
}

// ---------------- vertical writing ----------------

/// Vertical lines laid down for a reader of horizontal text.
pub struct Laid {
    pub page: Gray,
    /// each line: its place in the picture, its place (y) on `page`, and whether it runs to
    /// the bottom of its tier (the sentence goes on in the next line)
    lines: Vec<(Boxed, f32, bool)>,
    pitch: f32,
}

/// The vertical lines cut out character by character and laid side by side, from the right,
/// tier by tier (tiers are parted by a ruled line).
pub fn lay_down(g: &Gray) -> Option<Laid> {
    let mut count = [0usize; 256];
    g.px.iter().for_each(|&p| count[p as usize] += 1);
    // the paper: brighter than most
    let mut n = 0;
    let paper = (0..256).find(|&i| {
        n += count[i];
        10 * n >= 8 * g.px.len()
    })?;
    let ink = |x: usize, y: usize| (g.px[y * g.w + x] as usize) < paper * 45 / 100;
    let across: Vec<(usize, usize)> =
        runs(g.h, |y| 2 * (0..g.w).filter(|&x| ink(x, y)).count() > g.w);
    let mut tiers = Vec::new();
    let mut top = 0;
    for r in across.iter().chain([&(g.h, g.h)]) {
        if r.0 > top + 8 {
            tiers.push((top, r.0));
        }
        top = r.1 + 1;
    }
    // (left, right, characters as (top, bottom)), and the bottom of the tier's longest line
    type Column = (usize, usize, Vec<(usize, usize)>);
    let mut cols: Vec<(Column, usize)> = Vec::new();
    for (y0, y1) in tiers {
        let mut tier: Vec<Column> = Vec::new();
        for (x0, x1) in runs(g.w, |x| (y0..y1).any(|y| ink(x, y))).into_iter().rev() {
            let w = x1 - x0 + 1;
            if w < 8 {
                continue;
            }
            // ink stays one character while it is within one character's height
            let mut chars: Vec<(usize, usize)> = Vec::new();
            for (a, b) in runs(y1 - y0, |y| (x0..=x1).any(|x| ink(x, y0 + y))) {
                match chars.last_mut() {
                    Some(c) if 100 * (y0 + b - c.0) < 105 * w => c.1 = y0 + b,
                    _ => chars.push((y0 + a, y0 + b)),
                }
            }
            // a picture is one block
            if chars.len() > 1 && chars.iter().all(|c| c.1 - c.0 < 2 * w) {
                tier.push((x0, x1, chars));
            }
        }
        let bottom = tier
            .iter()
            .filter_map(|c| c.2.last())
            .map(|c| c.1)
            .max()
            .unwrap_or(0);
        cols.extend(tier.into_iter().map(|c| (c, bottom)));
    }
    let size = cols.iter().map(|c| c.0 .1 - c.0 .0 + 1).max()?;
    let longest = cols.iter().map(|c| c.0 .2.len()).max()?;
    if cols.len() * longest * size * size > 60_000_000 {
        return None;
    }
    let pitch = size * 9 / 5;
    let (w, h) = (longest * (size + 4) + 40, cols.len() * pitch + 40);
    let mut page = Gray {
        w,
        h,
        px: vec![paper as u8; w * h],
    };
    let mut lines = Vec::new();
    for (i, ((x0, x1, chars), bottom)) in cols.iter().enumerate() {
        let y = 20 + i * pitch;
        for (k, &(a, b)) in chars.iter().enumerate() {
            let left = 20 + k * (size + 4);
            // a small sign (。) stays where it stood in its square
            let down = size.saturating_sub(b - a + 1) / 2;
            for from in a..=b {
                let to = (y + down + from - a) * w + left;
                let src = from * g.w + x0;
                if y + down + from - a < h {
                    page.px[to..to + x1 - x0 + 1].copy_from_slice(&g.px[src..=src + x1 - x0]);
                }
            }
        }
        let (a, b) = (chars[0].0, chars[chars.len() - 1].1);
        let place = Boxed {
            text: String::new(),
            x: *x0 as f32,
            y: a as f32,
            w: (x1 - x0 + 1) as f32,
            h: (b - a + 1) as f32,
        };
        lines.push((place, y as f32, b + 3 * size / 2 > *bottom));
    }
    Some(Laid {
        page,
        lines,
        pitch: pitch as f32,
    })
}

impl Laid {
    /// The page from what was read of `self.page`: a frame for each paragraph.
    pub fn compose(&self, read: &Read) -> Page {
        let (lines, _) = read.level();
        let mut texts = vec![Vec::new(); self.lines.len()];
        for l in lines {
            let c = mid_y(&around(&l));
            let i = self
                .lines
                .iter()
                .position(|o| c >= o.1 - 0.4 * self.pitch && c < o.1 + 0.6 * self.pitch);
            if let (Some(i), Some(b)) = (i, paste::line_of(&l)) {
                texts[i].push(b);
            }
        }
        let mut page = Page::default();
        let (mut text, mut own) = (String::new(), Vec::new());
        for (i, (place, _, full)) in self.lines.iter().enumerate() {
            texts[i].sort_by(|a, b| a.x.total_cmp(&b.x));
            texts[i].iter().for_each(|b| text.push_str(b.text.trim()));
            own.push(place.clone());
            if !full || i + 1 == self.lines.len() {
                page.push(&own, std::mem::take(&mut text), None);
                own.clear();
            }
        }
        page
    }
}

// ---------------- doubtful numbers ----------------

/// 112みどり病院受診予定: three or four digits before a visit that name no unit can be a date
/// whose stroke was lost (1/12, 11/2). Only to be looked at: which one it was is not known.
fn lost_slash(t: &str) -> Vec<String> {
    const VISIT: [&str; 7] = ["受診", "通院", "入院", "退院", "外来", "往診", "予定"];
    const UNIT: &str = "年月日時分秒回人名個錠本枚歩件号番円度割点歳才床室階食杯滴単";
    let mut out = Vec::new();
    for s in t.split(['。', '\n', '\t']) {
        let cs: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < cs.len() {
            let n = cs[i..].iter().take_while(|c| c.is_ascii_digit()).count();
            let apart = |c: &char| !".:/,・．：-－".contains(*c) && !c.is_ascii_alphanumeric();
            let alone = i == 0 || apart(&cs[i - 1]);
            let next = cs.get(i + n);
            let word = next.is_some_and(|c| japanese(*c) && !UNIT.contains(*c));
            if (3..=4).contains(&n) && alone && word {
                let d: String = cs[i..i + n].iter().collect();
                let rest: String = cs[i + n..].iter().take(20).collect();
                let date = (1..n).any(|k| {
                    let part = |s: &str, most: u32| {
                        !s.starts_with('0') && s.parse::<u32>().is_ok_and(|v| v <= most)
                    };
                    part(&d[..k], 12) && part(&d[k..], 31)
                });
                if date && VISIT.iter().any(|v| rest.contains(v)) {
                    out.push(format!("{d}は日付？"));
                }
            }
            i += n.max(1);
        }
    }
    out
}

fn japanese(c: char) -> bool {
    ('ぁ'..='ヺ').contains(&c) || ('一'..='龥').contains(&c)
}

/// Numbers whose form looks broken, as read: a space inside (0. 25mg, 1 2 00), a point or a
/// colon that stands off (7 .30). They are shown, never put right.
pub fn broken_numbers(t: &str) -> Vec<String> {
    // (O157 is a name)
    let name = t
        .trim_start()
        .starts_with(|c: char| c.is_ascii_alphabetic());
    if crate::paste::misread_time(t) || misread_number(t) && !name {
        return vec![t.trim().to_string()];
    }
    let cs: Vec<char> = t.chars().collect();
    let part = |c: char| c.is_ascii_digit() || ".:/,・．：".contains(c);
    let mut out = Vec::new();
    // a cell that is only 12.00 or 7.30 is a time whose colon was misread
    let two = |s: &str, most: u32| s.len() <= 2 && s.parse::<u32>().is_ok_and(|n| n <= most);
    if let Some((a, b)) = t.trim().split_once('.') {
        if two(a, 23) && b.len() == 2 && two(b, 59) {
            return vec![t.trim().to_string()];
        }
    }
    // 14D/90, 8:3ロ, ロ.5mg: a letter where a 0 or a 1 stood
    let digit = |i: usize| cs.get(i).is_some_and(char::is_ascii_digit);
    let sign = |i: usize| cs.get(i).is_some_and(|c| ".:/".contains(*c));
    let like = |c: char| "DOoQIlロ口".contains(c);
    let run = |c: char| part(c) || like(c);
    let odd = |i: usize| {
        let before = i > 0 && (digit(i - 1) || sign(i - 1) && i > 1 && digit(i - 2));
        like(cs[i])
            && (before && (digit(i + 1) || sign(i + 1) && digit(i + 2))
                || (cs[i] == 'O' || cs[i] == 'ロ')
                    && (i > 1
                        && digit(i - 1)
                        && cs[..i - 1].iter().rev().take(3).any(|c| ".:/".contains(*c))
                        || i == 0 && cs.get(1) == Some(&'.') && digit(2)))
    };
    let mut at = 0;
    while at < cs.len() {
        let end = at + cs[at..].iter().take_while(|c| run(**c)).count();
        if (at..end).any(odd) {
            out.push(cs[at..end].iter().collect());
        }
        at = end + 1;
    }
    // 11:007: no minutes have three digits
    let long = |i: usize| (i + 1..=i + 3).all(digit) && !digit(i + 4);
    for i in (1..cs.len()).filter(|i| cs[*i] == ':' && digit(i - 1) && long(*i)) {
        let from = i - cs[..i]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        out.push(cs[from..i + 4].iter().collect());
    }
    // 7月0 (7/10: no day is 0) and 5圓 (500: money is written 円)
    for (i, c) in cs.iter().enumerate() {
        let zero_day = *c == '月' && cs.get(i + 1) == Some(&'0') && !digit(i + 2);
        let end = match c {
            '月' if zero_day => i + 2,
            '圓' | '囗' if i > 0 && digit(i - 1) => i + 1,
            _ => continue,
        };
        let word = |c: &&char| c.is_alphanumeric();
        let from = i - cs[..i].iter().rev().take(3).take_while(word).count();
        out.push(cs[from..end].iter().collect());
    }
    out.extend(lost_slash(t));
    let mut i = 0;
    while i < cs.len() {
        if !cs[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // tokens of digits and signs with single spaces between them
        let from = i;
        let mut words = vec![String::new()];
        while i < cs.len() {
            if part(cs[i]) {
                if let Some(w) = words.last_mut() {
                    w.push(cs[i]);
                }
            } else if cs[i] == ' ' && cs.get(i + 1).is_some_and(|&c| part(c)) {
                words.push(String::new());
            } else {
                break;
            }
            i += 1;
        }
        // 12/24 8:30 and 140/90 36.8 are numbers side by side
        let whole = |w: &String| {
            let mut d = w.split(['.', ':', '/']);
            let ok = |s: Option<&str>| {
                s.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            };
            ok(d.next()) && ok(d.next()) && d.all(|s| ok(Some(s)))
        };
        // 12・00: the dot between digits is a colon or a point
        let dot = cs[from..i]
            .windows(3)
            .any(|w| w[1] == '・' && w[2].is_ascii_digit());
        if dot || words.windows(2).any(|w| !(whole(&w[0]) && whole(&w[1]))) {
            // with its unit
            let end = i + cs[i..]
                .iter()
                .take(3)
                .take_while(|c| c.is_ascii_alphabetic())
                .count();
            out.push(cs[from..end].iter().collect());
        }
    }
    out
}

// ---------------- a table read once more ----------------

/// The ruled lines of `rules` and their blurred edges made paper. In a capture of an old
/// program the first and the last line of a cell touch the rules, and the reader mixes the
/// lines of a cell up or leaves the last one out. `g` is dark print on white paper
/// (`dark_on_light`, `flat`); `letter`: the height of the print. Only strokes along a rule
/// much longer than a letter go: print that touches it stays.
pub fn without_rules(g: &Gray, rules: &Rules, letter: f32) -> Gray {
    const DARK: u8 = 128;
    /// beside a rule, what is clearly darker than the paper is its blurred edge
    const EDGE: u8 = 215;
    let mut out = g.clone();
    if g.px.is_empty() {
        return out;
    }
    let (w, h) = (g.w, g.h);
    let near = 2 + (letter / 6.0) as usize;
    let long = 20.max((3.0 * letter) as usize);
    let mut gone = vec![false; w * h];
    // along one row (or column) near a rule: its dark runs longer than `long`
    let mut strike = |n: usize, at: &dyn Fn(usize) -> usize| {
        let mut run = 0;
        for i in 0..=n {
            if i < n && g.px[at(i)] < DARK {
                run += 1;
                continue;
            }
            if run > long {
                (i - run..i).for_each(|k| gone[at(k)] = true);
            }
            run = 0;
        }
    };
    let span = |c: f32, most: usize| {
        let c = c.round() as usize;
        c.saturating_sub(near)..(c + near + 1).min(most)
    };
    for &a in &rules.across {
        for y in span(a, h) {
            strike(w, &|x| y * w + x);
        }
    }
    for &d in &rules.down {
        for x in span(d, w) {
            strike(h, &|y| y * w + x);
        }
    }
    let mut edge = gone.clone();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let by = (x > 0 && gone[i - 1])
                || (x + 1 < w && gone[i + 1])
                || (y > 0 && gone[i - w])
                || (y + 1 < h && gone[i + w]);
            // grey, not print: a letter touching the rule keeps its stroke
            edge[i] = gone[i] || by && (DARK..EDGE).contains(&g.px[i]);
        }
    }
    for (p, e) in out.px.iter_mut().zip(edge) {
        if e {
            *p = 255;
        }
    }
    out
}

impl Gray {
    /// The part of the picture inside `b`, with `margin` of paper around it.
    pub fn cut(&self, b: &Boxed, margin: usize) -> Gray {
        let clamp = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
        let (x0, y0) = (clamp(b.x, self.w), clamp(b.y, self.h));
        let (x1, y1) = (clamp(b.x + b.w, self.w), clamp(b.y + b.h, self.h));
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let paper = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| self.px[y * self.w + x])
            .max()
            .unwrap_or(255);
        let (cw, ch) = (w + 2 * margin, h + 2 * margin);
        let mut px = vec![paper; cw * ch];
        for y in 0..h {
            let from = (y0 + y) * self.w + x0;
            let to = (margin + y) * cw + margin;
            px[to..to + w].copy_from_slice(&self.px[from..from + w]);
        }
        Gray { w: cw, h: ch, px }
    }
}

/// The lines of print in the cells of a table, laid far apart on a sheet of their own. In an
/// old program the lines stand closer than the letters: the reader takes them for vertical
/// writing, mixes them up, or loses the letters beside a rule.
pub struct Apart {
    pub page: Gray,
    /// each line: its left and its top in the picture
    lines: Vec<(usize, usize)>,
    /// from the top of one to the top of the next
    pitch: usize,
}

impl Apart {
    const MARGIN: usize = 24;

    /// `bare`: evened print without the rules; `letter`: its height. None where the cells hold
    /// no line, or more than a page.
    pub fn new(bare: &Gray, rules: &Rules, letter: f32) -> Option<Apart> {
        const MANY: usize = 120;
        if !rules.is_grid() || letter < 4.0 {
            return None;
        }
        // (left, right, top, bottom), the last ones not included
        let mut strips: Vec<[usize; 4]> = Vec::new();
        for r in rules.across.windows(2) {
            for c in rules.down.windows(2) {
                let (l, r0) = (c[0].ceil() as usize, (c[1] as usize).min(bare.w));
                let (t, b) = (r[0].ceil() as usize, (r[1] as usize).min(bare.h));
                let dark = |y: usize| (l..r0).filter(|&x| bare.px[y * bare.w + x] < 128).count();
                let ink: Vec<usize> = (t..b).map(dark).collect();
                let own = lines_of(&ink, letter);
                strips.extend(own.into_iter().map(|(a, z)| [l, r0, t + a, t + z]));
            }
        }
        if strips.is_empty() || strips.len() > MANY {
            return None;
        }
        let pitch = (2.6 * letter).ceil() as usize;
        let wide = strips.iter().map(|s| s[1] - s[0]).max()?;
        let (w, h) = (
            wide + 2 * Self::MARGIN,
            strips.len() * pitch + 2 * Self::MARGIN,
        );
        let mut page = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        let mut lines = Vec::new();
        for (i, [l, r, t, b]) in strips.into_iter().enumerate() {
            for y in t..b.min(t + pitch) {
                let to = (Self::MARGIN + i * pitch + y - t) * w + Self::MARGIN;
                page.px[to..to + r - l].copy_from_slice(&bare.px[y * bare.w + l..y * bare.w + r]);
            }
            lines.push((l, t));
        }
        Some(Apart { page, lines, pitch })
    }

    /// What was read of `page`, at its places in the picture `g`.
    pub fn back(&self, read: Read, g: &Gray) -> Read {
        let mut lines = vec![Vec::new(); self.lines.len()];
        for mut b in read.lines.into_iter().flatten() {
            let y = mid_y(&b) - Self::MARGIN as f32 + 0.3 * self.pitch as f32;
            let i = (y.max(0.0) as usize / self.pitch).min(self.lines.len() - 1);
            let (l, t) = self.lines[i];
            b.x += l as f32 - Self::MARGIN as f32;
            b.y += t as f32 - (Self::MARGIN + i * self.pitch) as f32;
            lines[i].push(b);
        }
        for l in &mut lines {
            l.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        lines.retain(|l| !l.is_empty());
        Read {
            lines,
            angle: 0.0,
            w: g.w as f32,
            h: g.h as f32,
            ..Default::default()
        }
    }
}

/// The lines of print in a cell, from the ink in each of its rows: (first, last + 1).
fn lines_of(ink: &[usize], letter: f32) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in runs(ink.len(), |y| ink[y] > 0) {
        let b = b + 1;
        match out.last_mut() {
            // the dots over a letter, the stroke under it
            Some(l) if (b - l.0) as f32 <= 1.15 * letter => l.1 = b,
            _ => out.push((a, b)),
        }
    }
    // lines that touch are parted where the least ink is, a letter from the last cut
    let mut cut = Vec::new();
    for (mut a, b) in out {
        while (b - a) as f32 > 1.6 * letter {
            let from = a + (0.8 * letter) as usize;
            let to = (a + (1.35 * letter) as usize).min(b - 1);
            let Some(y) = (from..=to).min_by_key(|&y| ink[y]) else {
                break;
            };
            cut.push((a, y));
            a = y;
        }
        cut.push((a, b));
    }
    cut.retain(|l| (l.1 - l.0) as f32 > 0.25 * letter);
    cut
}

/// How usual the text is, per character (natural logarithm): two readings of one cell are
/// told apart by it. Without the statistics, by the plain score.
fn usual_per_char(t: &str) -> f32 {
    let n = t.chars().filter(|c| !c.is_whitespace()).count().max(1) as f32;
    match crate::lookalike::usual() {
        Some(m) => m.score(t.chars()) / n,
        None => paste::reading_score(t) as f32 / n,
    }
}

fn letters(t: &str) -> usize {
    t.chars().filter(|c| !c.is_whitespace()).count()
}

fn digits(t: &str) -> usize {
    t.chars().filter(char::is_ascii_digit).count()
}

/// How much more usual per character (natural logarithm) a better reading is: about one letter
/// in five taken for a likelier one.
const MORE: f32 = 0.3;

/// `level`: a page read line by line; `upright`: the same taken for vertical writing. The level
/// reading is right when it is plainly more usual Japanese and leaves no lines out. A digit or
/// two may be missing: read upright, a stroke passes for a 1, and what was not read is read
/// again afterwards.
pub fn stands_level(level: &str, upright: &str) -> bool {
    10 * letters(level) >= 8 * letters(upright)
        && digits(level) + 2 >= digits(upright)
        && usual_per_char(level) > usual_per_char(upright) + MORE
}

/// The reading `new` of a cell is better than `old`: plainly more usual Japanese, or as usual
/// and longer, with no
/// fewer numbers and not much shorter (a reading that leaves a line out is not better).
pub fn better_cell(new: &str, old: &str) -> bool {
    let (new, old) = (new.trim(), old.trim());
    // the ends of a rule, read as strokes beside the text
    let bare = |t: &str| t.trim_matches(|c| "ー一-－|｜ ".contains(c)).to_string();
    if new.is_empty() || bare(new) == bare(old) {
        return false;
    }
    if old.is_empty() {
        return paste::reading_score(new) > 0;
    }
    let (more, was) = (usual_per_char(new), usual_per_char(old));
    // letters the first reading lost beside a rule are there, and it is no less usual
    let signs = |t: &str| {
        let sign = |c: &char| !c.is_whitespace() && !"ー一-－|｜・.,、。".contains(*c);
        t.chars().filter(sign).count()
    };
    let whole = signs(old) >= 8 && signs(new) > signs(old) && more >= was;
    10 * letters(new) >= 8 * letters(old)
        && digits(new) >= digits(old)
        && (more > was + MORE || whole)
}

impl Page {
    /// `other`: the same picture read without its ruled lines. A frame that lies in one cell
    /// of the `rules` keeps the reading of that cell that is better. Text outside the table
    /// stays as it was, and so does the order. The cells are found by their places, not by
    /// the numbers `compose` gave them: those depend on what was read. Without the lines the
    /// reader can join the words of two cells side by side into one: what reaches over a
    /// line is not taken.
    pub fn better_cells(&mut self, other: &Page, rules: &Rules) -> usize {
        let cell = |f: &Frame| -> Option<(usize, usize)> {
            let p = &f.place;
            let h = f.parts.iter().map(|b| b.h).fold(0.0, f32::max);
            let cross = |lines: &[f32], from: f32, to: f32| {
                lines
                    .iter()
                    .any(|&l| l > from + 0.5 * h && l < to - 0.5 * h)
            };
            if cross(&rules.down, p.x, p.x + p.w) || cross(&rules.across, p.y, p.y + p.h) {
                return None;
            }
            Some((
                between(&rules.across, mid_y(p))?,
                between(&rules.down, mid_x(p))?,
            ))
        };
        let mut used = 0;
        for o in &other.frames {
            let Some(c) = cell(o) else { continue };
            let mine: Vec<usize> = (0..self.frames.len())
                .filter(|&i| cell(&self.frames[i]) == Some(c))
                .collect();
            // a cell the first reading cut in two is left as it is
            if let [i] = mine[..] {
                let f = &mut self.frames[i];
                if better_cell(&o.text, &f.text) {
                    let at = f.cell;
                    *f = o.clone();
                    f.cell = at;
                    used += 1;
                } else if let Some((t, shown)) = crate::amount::lost_zeros(&f.text, &o.text) {
                    f.text = t;
                    f.doubt.extend(shown);
                }
            }
        }
        used
    }
}

impl Page {
    /// Marks for the user where a reading is likely wrong, put right only where nothing can be
    /// lost (request 7): a time split into an hour box and a minute box (06 45) is written
    /// 06:45; a "ない" left without a character (使わな) is made whole; a measured value outside what a body can have (体温 3.65, SpO2 9, 血圧 128/7) and
    /// half-width kana (ｶﾞｰｾﾞ: ビ and ピ are told apart by a dot or two) are to be looked at.
    pub fn marks(&mut self) {
        let rooms = self.frames.iter().any(|f| of_rooms(&f.text));
        let timed = self.frames.iter().any(|f| has_time(&f.text));
        for i in 0..self.frames.len() {
            let before = i
                .checked_sub(1)
                .map(|k| self.frames[k].text.clone())
                .unwrap_or_default();
            let next = self.frames.get(i + 1).and_then(|f| f.text.chars().next());
            let goes_on = next.is_some_and(|c| ('ぁ'..='ん').contains(&c));
            let f = &mut self.frames[i];
            let mut add = |d: String| {
                if !f.doubt.contains(&d) {
                    f.doubt.push(d);
                }
            };
            if let Some(t) = split_time(&f.text) {
                add(format!("{t}か{}", f.text.trim()));
                f.text = t;
                continue;
            }
            match letter_time(&f.text) {
                Some(_) if rooms => {
                    if timed {
                        add(f.text.trim().to_string());
                    }
                    continue;
                }
                Some(Some(t)) => {
                    add(format!("{t}か{}", f.text.trim()));
                    f.text = t;
                    continue;
                }
                Some(None) => {
                    add(f.text.trim().to_string());
                    continue;
                }
                None => {}
            }
            for (was, price) in point_prices(&f.text) {
                add(format!("{price}か{was}"));
                f.text = f.text.replace(&was, &price);
            }
            let (text, lost) = crate::negation::restore(&f.text, goes_on);
            f.text = text;
            for (right, was) in lost {
                add(format!("{right}か{was}"));
            }
            for d in out_of_range(&f.text, &before) {
                add(d);
            }
            let half: String = f.text.chars().filter(|c| is_half_kana(*c)).collect();
            if !half.is_empty() {
                add(half);
            }
        }
    }
}

/// `other` is the same date, time or staff number as `own` with some of it left out: the zeros
/// in front of an hour or a number, the minutes 00, a whole line. Nothing speaks against `own`
/// then. A cell with anything else in it (an amount, a value) does not count, nor does 6:45
/// for 16:45.
fn only_zeros_lost(own: &str, other: &str) -> bool {
    let bare = |n: &str| n.trim_start_matches('0').to_string();
    let parts = |t: &str| -> Vec<(String, String)> {
        let sign = |c: char| c.is_ascii_digit() || matches!(c, ':' | '/');
        t.replace('：', ":")
            .split(|c| !sign(c))
            .filter(|p| p.contains(|c: char| c.is_ascii_digit()))
            .map(|p| {
                let (a, b) = p.split_once([':', '/']).unwrap_or((p, ""));
                (bare(a), bare(b))
            })
            .collect()
    };
    let two = |t: &str| {
        let is = |p: &str, s: char| {
            p.split_once(s).is_some_and(|(a, b)| {
                let short =
                    |n: &str| (1..=2).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit());
                short(a) && short(b) && (s == '/' || b.len() == 2)
            })
        };
        is(t, ':') || is(t, '/')
    };
    let plain = own.replace('：', ":");
    let plain = plain.trim_matches(|c: char| c.is_whitespace() || "□ロ口☐".contains(c));
    let stamp = plain.split_whitespace().all(two) || numbered_name(plain).is_some();
    let there = parts(plain);
    stamp && parts(other).iter().all(|p| there.contains(p))
}

/// An hour and its minutes, nothing else: its digits.
fn whole_time(t: &str) -> Option<String> {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let (h, m) = t.split_once([':', '：'])?;
    let two = |s: &str, most: u32| {
        (1..=2).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u32>().is_ok_and(|v| v <= most)
    };
    (two(h, 24) && m.len() == 2 && two(m, 59)).then(|| format!("{h}{m}"))
}

/// `own` is a whole time and `other` the same with digits left out or read as letters (19:5圓),
/// so that it is no time itself: 6:45 does speak against 16:45.
fn less_of_a_time(own: &str, other: &str) -> bool {
    let Some(own) = whole_time(own) else {
        return false;
    };
    let there: String = other.chars().filter(char::is_ascii_digit).collect();
    let mut rest = own.chars();
    whole_time(other).is_none()
        && there.len() < own.len()
        && there.chars().all(|c| rest.any(|o| o == c))
}

/// `new` is the time `was` with zeros where letters shaped like one or two of them stood.
pub fn zeros_put_back(new: &str, was: &str) -> bool {
    fn fits(new: &[char], was: &[char]) -> bool {
        let Some((w, rest)) = was.split_first() else {
            return new.is_empty();
        };
        if "圓園囗口ロ回〇○◯OoQDΟ".contains(*w) {
            let zeros = new.iter().take_while(|c| **c == '0').count().min(2);
            return (1..=zeros).any(|n| fits(&new[n..], rest));
        }
        new.first() == Some(w) && fits(&new[1..], rest)
    }
    let plain = |t: &str| -> Vec<char> {
        let t = t.replace('：', ":");
        t.chars().filter(|c| !c.is_whitespace()).collect()
    };
    whole_time(new).is_some() && fits(&plain(new), &plain(was))
}

/// The number of a member of staff and the name in kana beneath it, as record programs show who
/// wrote: 004417 ﾐﾎﾝ ﾋﾟﾉｷｵ.
pub fn numbered_name(t: &str) -> Option<(String, String)> {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let end = t.find(|c: char| !c.is_ascii_digit())?;
    let (number, name) = t.split_at(end);
    let kana = |c: char| matches!(c, '\u{30A1}'..='\u{30FC}' | '\u{FF66}'..='\u{FF9F}');
    ((4..=8).contains(&end) && (2..=20).contains(&name.chars().count()) && name.chars().all(kana))
        .then(|| (number.to_string(), name.to_string()))
}

impl Page {
    /// One number has one name: read three ways (ヒ, ビ, ピ differ by a dot or two), each of its
    /// cells gets the reading most of them have. What was not the same everywhere is marked
    /// once, not in each row.
    pub fn same_names(&mut self) {
        let mut seen: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, f) in self.frames.iter().enumerate() {
            if let Some((number, _)) = numbered_name(&f.text) {
                match seen.iter_mut().find(|s| s.0 == number) {
                    Some(s) => s.1.push(i),
                    None => seen.push((number, vec![i])),
                }
            }
        }
        for (_, own) in seen.iter().filter(|s| s.1.len() > 1) {
            let name = |i: usize| numbered_name(&self.frames[i].text).map(|n| n.1);
            let votes = |i: usize| own.iter().filter(|&&k| name(k) == name(i)).count();
            // the first of those with the most
            let best = own.iter().copied().rev().max_by_key(|&i| votes(i));
            let Some(best) = best else { continue };
            let (text, sure) = (self.frames[best].text.clone(), 2 * votes(best) > own.len());
            for &i in own {
                self.frames[i].text.clone_from(&text);
                self.frames[i].doubt.clear();
            }
            if !sure {
                self.frames[own[0]].doubt.push(text.trim().to_string());
            }
        }
    }
}

/// The minutes 圓 of a time are 00 and nothing else: the reader takes the two zeros of a pixel
/// font for this one letter (08:圓). Written so without asking; not where a word follows.
pub fn sure_times(t: &str) -> String {
    let cs: Vec<char> = t.chars().collect();
    let mut out = String::new();
    for (i, c) in cs.iter().enumerate() {
        let colon = i > 1 && matches!(cs[i - 1], ':' | '：');
        let hour = |i: usize| -> String {
            let own = cs[..i].iter().rev().take_while(|c| c.is_ascii_digit());
            own.collect::<Vec<_>>().into_iter().rev().collect()
        };
        let whole = colon && hour(i - 1).parse::<u32>().is_ok_and(|h| h <= 24);
        let ends = cs.get(i + 1).is_none_or(|n| !n.is_alphanumeric());
        match "圓園囗".contains(*c) && whole && ends {
            true => out.push_str("00"),
            false => out.push(*c),
        }
    }
    out
}

/// The hour and the minute of a time read from two boxes side by side: "06 45", "13 | 15".
pub fn split_time(t: &str) -> Option<String> {
    let parts: Vec<&str> = t
        .split(|c: char| c.is_whitespace() || "|｜".contains(c))
        .filter(|p| !p.is_empty())
        .collect();
    let [h, m] = parts[..] else { return None };
    let two = |s: &str, most: u32| {
        s.len() == 2
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u32>().is_ok_and(|v| v <= most)
    };
    (two(h, 24) && two(m, 59)).then(|| format!("{h}:{m}"))
}

/// A time whose colon was read as a letter in a photo of a screen ("16F00"), with the clock icon before it read as
/// a figure ("217F45" = 17:45). Some(None): such a time whose minutes are misread too ("14F90"), only to be looked at.
/// One figure before the F is a floor with a room ("2F10"), not an hour.
pub fn letter_time(t: &str) -> Option<Option<String>> {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let (h, m) = t.split_once(['F', 'f', 'Ｆ', 'ｆ'])?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !(2..=3).contains(&h.len()) || m.len() != 2 || !digits(h) || !digits(m) {
        return None;
    }
    let h = &h[h.len() - 2..];
    if h.parse::<u32>().ok()? > 23 {
        return None;
    }
    Some((m.parse::<u32>().ok()? <= 59).then(|| format!("{h}:{m}")))
}

/// Words of a page of rooms, or a room of a lower floor ("2F10"): "12F10" beside them is the tenth room of the
/// twelfth floor rather than a time.
fn of_rooms(t: &str) -> bool {
    if ["部屋", "居室", "病室", "号室"]
        .iter()
        .any(|w| t.contains(w))
    {
        return true;
    }
    let c: Vec<char> = t.chars().collect();
    let floor = |w: &[char]| w[0].is_numeric() && w[1] == '階';
    let room = |i: usize| {
        let digit = |k: usize| c.get(k).is_some_and(char::is_ascii_digit);
        digit(i)
            && c[i] != '0'
            && !(i > 0 && c[i - 1].is_ascii_alphanumeric())
            && c.get(i + 1).is_some_and(|f| "FfＦｆ".contains(*f))
            && digit(i + 2)
            && digit(i + 3)
            && !digit(i + 4)
    };
    c.windows(2).any(floor) || (0..c.len()).any(room)
}

/// A time with its colon ("15:00") somewhere in the text.
fn has_time(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    let digit = |k: usize| c.get(k).is_some_and(char::is_ascii_digit);
    (1..c.len()).any(|i| {
        ":：".contains(c[i]) && digit(i - 1) && digit(i + 1) && digit(i + 2) && !digit(i + 3)
    })
}

/// Prices whose comma of thousands was read as a point (164.836円; yen have no thousandths): as read and put right.
/// 0.500円 and 12.50円 are left alone.
pub fn point_prices(t: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some(at) = rest.find('円') {
        let before = rest[..at].trim_end();
        let from = before
            .rfind(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .map_or(0, |i| {
                i + before[i..].chars().next().map_or(1, char::len_utf8)
            });
        let was = &before[from..];
        let parts: Vec<&str> = was.split(['.', ',']).collect();
        if was.contains('.')
            && (1..=3).contains(&parts[0].len())
            && !parts[0].starts_with('0')
            && parts[1..].iter().all(|p| p.len() == 3)
        {
            out.push((was.to_string(), was.replace('.', ",")));
        }
        rest = &rest[at + '円'.len_utf8()..];
    }
    out
}

fn is_half_kana(c: char) -> bool {
    ('\u{FF66}'..='\u{FF9F}').contains(&c)
}

/// Values of `t` that no body has, by the label in it or in `label` (the cell before):
/// temperature 30-43, SpO2 50-100, pulse 30-200, blood pressure upper 60-250 above lower 30-150.
pub fn out_of_range(t: &str, label: &str) -> Vec<String> {
    let both = format!("{label} {t}");
    let has = |words: &[&str]| words.iter().any(|w| both.contains(w));
    let mut out = Vec::new();
    let numbers: Vec<String> = t
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '/'))
        .filter(|n| n.chars().any(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect();
    for n in numbers {
        if let Some((a, b)) = n.split_once('/') {
            if has(&["血圧", "mmHg", "BP"]) {
                let (a, b) = (a.parse::<u32>(), b.parse::<u32>());
                let ok = matches!((a, b), (Ok(a), Ok(b)) if a > b && (60..=250).contains(&a) && (30..=150).contains(&b));
                if !ok {
                    out.push(n.clone());
                }
            }
            continue;
        }
        let Ok(v) = n.parse::<f32>() else { continue };
        let range = if has(&["体温", "℃", "KT"]) {
            Some(30.0..=43.0)
        } else if has(&["SpO2", "SPO2", "SpO₂", "酸素"]) {
            Some(50.0..=100.0)
        } else if has(&["脈拍", "脈"]) {
            Some(30.0..=200.0)
        } else {
            None
        };
        if range.is_some_and(|r| !r.contains(&v)) {
            out.push(n);
        }
    }
    out
}

/// Letters a 0 is taken for by the Japanese reader, in a pixel font above all.
const ZERO_SHAPES: &str = "圓園円囗口ロ回〇○◯OoQDΟ";

/// A short cell of digits with a letter or two of the wrong kind among them, worth reading
/// again as digits: a time (1 1 :圓, 1た00, Il :00) or a number with a 0 read as a letter of
/// its shape (圓4417). Not a value with its unit (36.5℃, 10分) nor a date (12/ 3).
pub fn misread_number(t: &str) -> bool {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let n = t.chars().count();
    let d = digits(&t);
    let colon = t.chars().filter(|c| matches!(c, ':' | '：')).count();
    let odd = n - d - colon;
    if !(2..=8).contains(&n) || d < 2 || odd == 0 || odd > 2 {
        return false;
    }
    let cs: Vec<char> = t.chars().collect();
    // each other letter stands between digits or looks like one (9:00 入浴 is a time and a word)
    let first = cs.iter().position(char::is_ascii_digit).unwrap_or(0);
    let last = cs.iter().rposition(char::is_ascii_digit).unwrap_or(0);
    let like = |i: usize| {
        (first..=last).contains(&i) || ZERO_SHAPES.contains(cs[i]) || "Il|!".contains(cs[i])
    };
    if !(0..n).all(|i| cs[i].is_ascii_digit() || matches!(cs[i], ':' | '：') || like(i)) {
        return false;
    }
    if colon == 0 {
        // a number whose zeros were misread, or a time whose colon was (1た00: one letter
        // between digits, four digits at most)
        let between = (1..n - 1).any(|i| {
            !cs[i].is_ascii_digit()
                && !"./-,%~〜".contains(cs[i])
                && cs[i - 1].is_ascii_digit()
                && cs[i + 1].is_ascii_digit()
        });
        // (ending in a digit: 100円 and 2回 are a sum and a count)
        return cs
            .iter()
            .all(|c| c.is_ascii_digit() || ZERO_SHAPES.contains(*c))
            && cs[n - 1].is_ascii_digit()
            || odd == 1 && (3..=4).contains(&d) && between;
    }
    // a time has four digits at most
    colon == 1 && d <= 4 && !t.contains(['.', '/', '%', '℃'])
}

/// What a reader of digits made of the cell `was`: kept only when it fits it. A time (hh:mm)
/// with all the digits that were read before; a number without a colon
/// with the same digits and zeros for each letter of its shape.
pub fn as_number(read: &str, was: &str) -> Option<String> {
    let t: String = read.chars().filter(|c| !c.is_whitespace()).collect();
    let t = t.replace('：', ":");
    let was: Vec<char> = was.chars().filter(|c| !c.is_whitespace()).collect();
    let all = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let time = t.split_once(':').is_some_and(|(h, m)| {
        all(h)
            && h.len() <= 2
            && h.parse::<u32>().is_ok_and(|v| v <= 24)
            && all(m)
            && m.len() == 2
            && m.parse::<u32>().is_ok_and(|v| v <= 59)
    });
    if time {
        // the digits that were read stand in the new reading in the same order
        let mut new = t.chars().filter(char::is_ascii_digit);
        let kept = was
            .iter()
            .filter(|c| c.is_ascii_digit())
            .all(|c| new.any(|n| n == *c));
        return kept.then_some(t);
    }
    // a letter of the shape of 0 stood for one zero or two (圓4417 for 004417)
    fn fits(new: &[char], was: &[char]) -> bool {
        match (was.first(), new.first()) {
            (None, _) => new.is_empty(),
            (Some(o), _) if ZERO_SHAPES.contains(*o) => {
                let zeros = new.iter().take(2).take_while(|&&c| c == '0').count();
                (1..=zeros).any(|k| fits(&new[k..], &was[1..]))
            }
            (Some(o), Some(n)) => o == n && fits(&new[1..], &was[1..]),
            _ => false,
        }
    }
    let new: Vec<char> = t.chars().collect();
    let same = fits(&new, &was);
    (all(&t) && same && !was.contains(&':')).then_some(t)
}

/// The share (%) of the characters of `want` that `got` has right and in order.
#[cfg(test)]
pub fn share_right(got: &str, want: &str) -> usize {
    let bare = |t: &str| {
        t.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<Vec<char>>()
    };
    let (a, b) = (bare(got), bare(want));
    let mut p: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut q = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            q.push((p[j + 1] + 1).min(q[j] + 1).min(p[j] + (x != y) as usize));
        }
        p = q;
    }
    100usize.saturating_sub(100 * p[b.len()] / b.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn a_date_that_lost_its_stroke() {
        let mark = |t: &str| broken_numbers(t);
        assert_eq!(mark("悪化なし。112みどり病院受診予定。"), ["112は日付？"]);
        assert!(mark("1/12みどり病院受診予定。").is_empty());
        assert!(mark("水分200ml、受診予定なし").is_empty());
        assert!(mark("112号室へ入院予定").is_empty());
        assert!(mark("食後に450歩いて外来へ").is_empty());
    }

    #[test]
    fn a_heading_keeps_both_marks() {
        for (was, right) in [
            ("く食事の様子＞", "＜食事の様子＞"),
            ("入浴介助＞", "＜入浴介助＞"),
            ("くすりの管理＞", "＜くすりの管理＞"),
            ("見守り>\nよく眠る", "<見守り>\nよく眠る"),
            ("＜食事＞", "＜食事＞"),
            // no headings
            ("体温 37>", "体温 37>"),
            ("昼食、夕食＞", "昼食、夕食＞"),
            ("くつ下をはく", "くつ下をはく"),
            ("左＜右＞", "左＜右＞"),
        ] {
            assert_eq!(headings(was), right);
        }
    }

    #[test]
    fn a_time_needs_no_look_where_only_digits_were_lost() {
        for (own, other, less) in [
            ("19:50", "19:5圓", true),
            ("10:00", "1圓:00", true),
            ("11:30", ":30", true),
            ("11:30", "1 :30", false),
            ("16:45", "6:45", false),
            ("19:50", "19:56", false),
            ("19:50", "18:5圓", false),
            ("140/90", "14圓/90", false),
        ] {
            assert_eq!(less_of_a_time(own, other), less, "{own} {other}");
        }
        assert!(zeros_put_back("10:00", "1圓:圓") && zeros_put_back("19:50", "1 9 :5口"));
        assert!(!zeros_put_back("19:58", "19:5圓") && !zeros_put_back("4400", "44圓"));
    }

    /// Between two words the ruled lines are left as pieces no longer than print.
    #[test]
    fn the_corner_of_a_cell_is_no_print() {
        let (w, h) = (300, 160);
        for (gap, side, up, down) in [(31, 3, 10, 4), (28, 6, 9, 5), (24, 2, 8, 4)] {
            let mut px = vec![255u8; w * h];
            px[70 * w..71 * w].fill(0);
            (0..h).for_each(|y| px[y * w + 100 + gap - side] = 0);
            let word = |x: usize, y: usize, w: usize| {
                vec![Boxed {
                    text: "字".into(),
                    x: x as f32,
                    y: y as f32,
                    w: w as f32,
                    h: 16.0,
                }]
            };
            let below = 71 + down;
            let text = word(100 + gap, 54 - up, 120);
            let read = Read {
                lines: vec![word(40, below, 60), text, word(100 + gap, below, 120)],
                w: w as f32,
                h: h as f32,
                ..Default::default()
            };
            assert_eq!(unread(&Gray { w, h, px }, &read), []);
        }
    }

    #[test]
    fn sure_times_and_names_under_one_number() {
        for (t, want) in [
            ("08:圓", "08:00"),
            ("12/29 6：圓 □", "12/29 6：00 □"),
            ("10:圓形", "10:圓形"),
            ("81:圓", "81:圓"),
            ("水分2圓ml", "水分2圓ml"),
            (":圓", ":圓"),
        ] {
            assert_eq!(sure_times(t), want);
        }
        for (own, other, lost) in [
            ("06:00", "6:00", true),
            ("06:00", "06:", true),
            ("12/5 06:00 □", "12/5", true),
            ("004417 ﾐﾎﾝ", "4417", true),
            ("16:45", "6:45", false),
            ("10:00", "1:00", false),
            ("12/5 06:00", "12/6 06:00", false),
            ("104417 ﾐﾎﾝ", "4417", false),
            ("水分200ml", "2", false),
            ("飲み物 100", "1", false),
            ("10/10", "1/10", false),
        ] {
            assert_eq!(only_zeros_lost(own, other), lost, "{own} {other}");
        }
        let name = |t: &str| numbered_name(t).map(|n| n.1);
        assert_eq!(name("004417\nﾐﾎﾝ ﾋﾟﾉｷｵ").as_deref(), Some("ﾐﾎﾝﾋﾟﾉｷｵ"));
        assert!(name("36 ﾐﾎﾝ").is_none() && name("004417 入浴").is_none());
        let frame = |t: &str| {
            let mut p = Page::default();
            p.push(&[], t.to_string(), None);
            p.frames.remove(0)
        };
        let mut p = Page::default();
        for t in [
            "004417 ﾐﾎﾝ ﾋﾉｷｵ",
            "004417 ﾐﾎﾝ ﾋﾟﾉｷｵ",
            "004417 ﾐﾎﾝ ﾋﾟﾉｷｵ",
            "004418 ﾀﾛｳ",
        ] {
            p.frames.push(frame(t));
        }
        p.marks();
        assert_eq!(p.doubts().len(), 4);
        p.same_names();
        assert!(p.frames[..3].iter().all(|f| f.text == "004417 ﾐﾎﾝ ﾋﾟﾉｷｵ"));
        assert_eq!(p.doubts(), ["ﾀﾛｳ"]);
    }

    #[test]
    fn a_shot_of_a_screen_is_straight() {
        let (w, h) = (640, 480);
        let mut px = vec![250u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let on = x > 60 && x < 580 && y > 60 && y < 420;
                if on && (y % 90 == 70 || x % 130 == 80) {
                    px[(y * w + x) * 4..][..4].fill(150);
                }
            }
        }
        let p = Picture { w, h, px };
        assert!(p.gray().is_shot());
        assert!(!p.levelled(0.7).gray().is_shot());
    }

    #[test]
    fn rules_and_their_edges_go_print_stays() {
        let (w, h) = (120, 40);
        let mut px = vec![255u8; w * h];
        for x in 0..w {
            px[20 * w + x] = 40; // the rule
            px[21 * w + x] = 200; // its blurred edge
        }
        for y in 12..20 {
            px[y * w + 50] = 30; // a stroke of a letter touching it
        }
        px[5 * w + 10] = 200; // grey far from any rule
        let g = Gray { w, h, px };
        let rules = Rules {
            across: vec![20.0],
            down: vec![],
        };
        let bare = without_rules(&g, &rules, 12.0);
        assert!((0..w).all(|x| bare.px[20 * w + x] == 255 && bare.px[21 * w + x] == 255));
        assert!((12..20).all(|y| bare.px[y * w + 50] == 30));
        assert_eq!(bare.px[5 * w + 10], 200);
    }

    #[test]
    fn a_cut_with_paper_around() {
        let g = Gray {
            w: 4,
            h: 3,
            px: (0..12).map(|v| 200 + v as u8).collect(),
        };
        let b = Boxed {
            text: String::new(),
            x: 1.0,
            y: 1.0,
            w: 2.0,
            h: 1.0,
        };
        let c = g.cut(&b, 1);
        assert_eq!((c.w, c.h), (4, 3));
        assert_eq!(c.px[4 + 1..4 + 3], [205, 206]);
        assert_eq!(c.px[0], 206);
    }

    #[test]
    fn the_better_reading_of_a_cell() {
        let good = "入院中の様子。熱は下がっており、食欲も戻ってきている。";
        let bad = "入院中の様子。熱口下かっており、食欲も戻ってさている。";
        assert!(better_cell(good, bad));
        assert!(!better_cell(bad, good));
        // a line left out is no better, nor fewer numbers
        assert!(!better_cell("入院中の様子。", bad));
        assert!(!better_cell("体温は高い", "体温は3ア.5"));
        assert!(better_cell("見本 花子", ""));
        assert!(!better_cell("", "見本 花子"));
        // letters lost beside a rule, and the end of the sentence
        let whole = "声がある。うっすら赤くなっており職員に見てもらう。";
        assert!(better_cell(whole, "声があっ赤くなおり職員に見ても"));
        assert!(!better_cell("声があっ赤くなおり職員に見ても", whole));
        // the ends of a rule are no letters
        assert!(!better_cell("一入浴", "入浴") && !better_cell("ー検温ー", "検温"));
    }

    #[test]
    fn a_table_cut_out_in_the_middle_of_a_row() {
        let (w, h) = (300, 200);
        let mut g = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        for y in [20, 100] {
            g.px[y * w..(y + 1) * w].fill(0);
        }
        for x in [60, 150] {
            (20..h).for_each(|y| g.px[y * w + x] = 0);
        }
        let found = rules(&g);
        assert_eq!(found.across, [20.0, 100.0]);
        let closed = found.clone().closed(&g, 16.0);
        // the lines do not run up to the top: what stands there is a heading
        assert_eq!(closed.across, [20.0, 100.0, 200.0]);
        let b = |t: &str, x: f32, y: f32| Boxed {
            text: t.into(),
            x,
            y,
            w: 100.0,
            h: 16.0,
        };
        let read = Read {
            lines: vec![
                vec![b("体操を行う", 155.0, 30.0)],
                vec![b("体操のあと靴の中が", 155.0, 105.0)],
                vec![b("狭いと連絡あり", 155.0, 125.0)],
            ],
            angle: 0.0,
            w: w as f32,
            h: h as f32,
            ..Default::default()
        };
        let whole = Rules {
            down: vec![60.0, 150.0, 290.0],
            ..closed
        };
        let page = compose(&read, &whole);
        assert_eq!(page.frames.len(), 2, "{page:?}");
        assert_eq!(page.frames[1].cell, Some((1, 1)));
        // the table ends at its last line
        (101..h).for_each(|y| g.px[y * w + 60] = 255);
        assert_eq!(rules(&g).closed(&g, 16.0).across, [20.0, 100.0]);
    }

    fn at(t: &str, x: f32, y: f32) -> Boxed {
        Boxed {
            text: t.into(),
            x,
            y,
            w: 20.0 * t.chars().count() as f32,
            h: 20.0,
        }
    }

    #[test]
    fn a_strip_cut_out_of_a_row() {
        let (w, h) = (640, 50);
        let mut g = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        for x in [160, 260] {
            (0..h).for_each(|y| g.px[y * w + x] = 0);
        }
        // print that ends at the right edge
        (4..20).for_each(|y| g.px[y * w + 625..(y + 1) * w].fill(if y % 4 < 2 { 0 } else { 255 }));
        let rules = rules(&g).closed(&g, 20.0);
        assert!(rules.is_grid(), "{rules:?}");
        let read = Read {
            lines: vec![
                vec![
                    at("青", 10.0, 4.0),
                    at("空", 30.0, 4.0),
                    at("花", 80.0, 4.0),
                    at("子", 100.0, 4.0),
                ],
                vec![at("15:30", 165.0, 4.0)],
                vec![at("娘様が来られ、居室にて", 270.0, 4.0)],
                vec![at("約20分間お話", 498.0, 4.0)],
                vec![at("さ", 270.0, 27.0)],
                vec![at("れた。", 291.0, 27.0)],
            ],
            angle: 0.0,
            w: w as f32,
            h: h as f32,
            ..Default::default()
        };
        let mut page = compose(&read, &rules);
        page.cut_off(&g);
        let t: Vec<&str> = page.frames.iter().map(|f| f.text.as_str()).collect();
        let note = "娘様が来られ、居室にて約20分間お話された。";
        assert_eq!(t, ["青空 花子", "15:30", note]);
        let cut: Vec<bool> = page.frames.iter().map(|f| f.clipped).collect();
        assert_eq!(cut, [false, false, true]);
    }

    #[test]
    fn a_cell_cut_out_without_its_rules() {
        let line = |v: &[Boxed]| v.to_vec();
        let read = Read {
            lines: vec![
                line(&[at("体温：36℃、", 10.0, 5.0)]),
                line(&[at(
                    "血圧（上/下）：120/70、酸素の飽和度：98%、脈",
                    152.0,
                    5.0,
                )]),
                line(&[at("拍：60回/分", 10.0, 30.0)]),
                line(&[at(
                    "夕食の後に少し咳が出たため、水分にとろみをつけてお出しし、様子を見て",
                    10.0,
                    55.0,
                )]),
                line(&[at("いる。また同じ事が", 10.0, 80.0)]),
                line(&[at("あれば病院へ行く", 200.0, 80.0)]),
                line(&[at("ことを希望すると昨日電話で次女", 365.0, 80.0)]),
                line(&[at("様が話される。", 10.0, 105.0)]),
            ],
            angle: 0.0,
            w: 740.0,
            h: 130.0,
            ..Default::default()
        };
        let page = compose(&read, &Rules::default());
        let t: Vec<&str> = page.frames.iter().map(|f| f.text.as_str()).collect();
        let vital = "体温：36℃、血圧（上/下）：120/70、酸素の飽和度：98%、脈拍：60回/分";
        assert_eq!(page.frames.len(), 2, "{t:?}");
        assert_eq!(t[0], vital);
        assert!(t[1]
            .contains("また同じ事があれば病院へ行くことを希望すると昨日電話で次女様が話される。"));
    }

    #[test]
    fn a_table_cut_out_with_paper_beside_it() {
        // two rows, the time and the note; the lines end at the right edge of the table
        let (w, h) = (300, 200);
        let mut g = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        g.px[60 * w..60 * w + 281].fill(0);
        for x in [70, 280] {
            (0..h).for_each(|y| g.px[y * w + x] = 0);
        }
        let closed = rules(&g).closed(&g, 12.0);
        assert_eq!(closed.across, [0.0, 60.0, 200.0]);
        assert_eq!(closed.down, [0.0, 70.0, 280.0]);
        // a long cell is one frame with its paragraphs, a line of numbers among them
        let b = |t: &str, x: f32, y: f32, w: f32| Boxed {
            text: t.into(),
            x,
            y,
            w,
            h: 12.0,
        };
        let lines = [
            ("現在の様子について", 100.0),
            (
                "以前よりゆっくり歩かれる場面が増えているのでつえを使用",
                200.0,
            ),
            ("していただくことが多くなっている。", 120.0),
            ("780cc", 40.0),
            ("飲み物について", 80.0),
        ];
        let mut all = vec![vec![b("11:45", 10.0, 70.0, 40.0)]];
        let note = lines.iter().enumerate();
        all.extend(note.map(|(i, (t, w))| vec![b(t, 75.0, 70.0 + 20.0 * i as f32, *w)]));
        let read = Read {
            lines: all,
            angle: 0.0,
            w: w as f32,
            h: h as f32,
            ..Default::default()
        };
        let page = compose(&read, &closed);
        assert_eq!(page.frames.len(), 2, "{page:?}");
        let note = "現在の様子について\n以前よりゆっくり歩かれる場面が増えているのでつえを使用していただくことが多くなっている。\n780cc\n飲み物について";
        assert_eq!(page.frames[1].text, note);
        assert_eq!(
            page.text(),
            format!("11:45\t{}", note.replace('\n', "\n\t"))
        );
        let mut job = paste::Job::new(&page.text(), "ja", "ne");
        while job.current().is_some() {
            job.done("क");
        }
        let shown = page.by_frame(&job.cells(), &job.kept());
        assert_eq!(shown, [None, Some("क\nक\n780cc\nक".to_string())]);
        // one that could not be translated is marked in its place
        let mut job = paste::Job::new(&page.text(), "ja", "ne");
        job.done("");
        while job.current().is_some() {
            job.done("क");
        }
        let lost = "〔訳せませんでした：現在の様子について〕\nक\n780cc\nक";
        let shown = page.by_frame(&job.cells(), &job.kept());
        assert_eq!(shown, [None, Some(lost.to_string())]);
    }

    #[test]
    fn the_lines_of_a_cell_are_laid_apart() {
        // one line each way, through the whole picture; three lines of print, a dot between
        let (w, h) = (200, 80);
        let mut g = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        let mut fill = |x: usize, y: usize, n: usize, high: usize| {
            (y..y + high).for_each(|y| g.px[y * w + x..y * w + x + n].fill(0));
        };
        fill(0, 30, 200, 1);
        fill(50, 0, 1, 80);
        for (x, y) in [(5, 5), (55, 5), (55, 35), (55, 51), (55, 67)] {
            (0..2).for_each(|k| fill(x + 14 * k, y, 10, 12));
        }
        fill(100, 51, 2, 16); // two lines touch
        let rules = rules(&g).closed(&g, 12.0);
        assert_eq!(rules.across, [0.0, 30.0, 80.0]);
        assert_eq!(rules.down, [0.0, 50.0, 200.0]);
        let bare = without_rules(&g, &rules, 12.0);
        let a = Apart::new(&bare, &rules, 12.0).unwrap();
        assert_eq!(a.lines.len(), 5, "{:?}", a.lines);
        let read = |i: usize| Boxed {
            text: i.to_string(),
            x: 24.0,
            y: (24 + i * a.pitch) as f32,
            w: 10.0,
            h: 12.0,
        };
        let one = Read {
            lines: vec![(0..5).rev().map(read).collect()],
            ..Default::default()
        };
        let back = a.back(one, &g);
        let at: Vec<(&str, f32, f32)> = back
            .lines
            .iter()
            .map(|l| (l[0].text.as_str(), l[0].x, l[0].y))
            .collect();
        assert_eq!(at[0], ("0", 0.0, 5.0));
        assert_eq!(at[2], ("2", 50.0, 35.0));
        assert_eq!(at[3], ("3", 50.0, 51.0));
        assert!((62.0..=67.0).contains(&at[4].2), "{at:?}");
    }

    #[test]
    fn the_last_letters_of_a_sentence_are_not_left_out() {
        let (w, h) = (400, 120);
        let mut g = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        let mut letter = |x: usize, y: usize| {
            for k in [0, 8, 16] {
                g.px[(y + k) * w + x..(y + k) * w + x + 18].fill(0);
                g.px[(y + k + 1) * w + x..(y + k + 1) * w + x + 18].fill(0);
            }
            (y..y + 18).for_each(|y| g.px[y * w + x + 8] = 0);
        };
        (0..12).for_each(|k| letter(20 + 22 * k, 20));
        letter(20, 50);
        letter(300, 90); // a sign by itself
        let one = |k: usize| Boxed {
            text: "字".into(),
            x: 20.0 + 22.0 * k as f32,
            y: 20.0,
            w: 18.0,
            h: 18.0,
        };
        let read = Read {
            lines: vec![(0..12).map(one).collect()],
            angle: 0.0,
            w: w as f32,
            h: h as f32,
            ..Default::default()
        };
        let gaps = unread(&g, &read);
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert!(gaps[0].x < 25.0 && (45.0..55.0).contains(&gaps[0].y));
    }

    #[test]
    fn cells_read_without_rules() {
        let b = |t: &str, x: f32, y: f32, w: f32| Boxed {
            text: t.into(),
            x,
            y,
            w,
            h: 16.0,
        };
        let frame = |t: &str, place: Boxed, cell| Frame {
            text: t.into(),
            parts: vec![place.clone()],
            place,
            cell: Some(cell),
            doubt: Vec::new(),
            clipped: false,
        };
        let rules = Rules {
            across: vec![0.0, 40.0, 80.0],
            down: vec![0.0, 100.0, 400.0],
        };
        let mut page = Page {
            frames: vec![
                frame("見本 花子", b("", 10.0, 10.0, 80.0), (0, 0)),
                frame("熱口下かっており", b("", 110.0, 10.0, 200.0), (0, 1)),
            ],
            tilt: 0.0,
        };
        let other = Page {
            frames: vec![
                // two cells joined into one word: over the line at 100
                frame("見本花子熱は下がっており", b("", 10.0, 10.0, 300.0), (0, 0)),
                frame("熱は下がっており", b("", 110.0, 10.0, 200.0), (0, 2)),
                frame("例田 一郎", b("", 10.0, 50.0, 80.0), (1, 0)),
            ],
            tilt: 0.0,
        };
        // the numbers of the cells differ: they are found by their places
        assert_eq!(page.better_cells(&other, &rules), 1);
        let t: Vec<&str> = page.frames.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(t, ["見本 花子", "熱は下がっており"]);
        assert_eq!(page.frames[1].cell, Some((0, 1)));
    }

    #[test]
    fn marks_for_the_user() {
        assert_eq!(split_time("06 45").as_deref(), Some("06:45"));
        assert_eq!(split_time("13 | 15").as_deref(), Some("13:15"));
        assert_eq!(letter_time("217F45"), Some(Some("17:45".into())));
        assert_eq!(letter_time("16F00"), Some(Some("16:00".into())));
        assert_eq!(letter_time("14F90"), Some(None));
        for t in ["F45", "2F10", "12F10棚", "36F00", "1F", "ABF12"] {
            assert_eq!(letter_time(t), None, "{t}");
        }
        for t in ["06 75", "6 45", "06 45 12", "体温 36", "128 76"] {
            assert_eq!(split_time(t), None, "{t}");
        }
        assert_eq!(
            point_prices("本体164.836円 税込 1.234.500 円"),
            [
                ("164.836".into(), "164,836".into()),
                ("1.234.500".into(), "1,234,500".into())
            ]
        );
        for t in ["168,200円", "0.500円", "12.50円", "1.250mg", "円"] {
            assert!(point_prices(t).is_empty(), "{t}");
        }
        assert_eq!(out_of_range("3.65", "体温"), ["3.65"]);
        assert!(out_of_range("36.5", "体温").is_empty());
        assert!(out_of_range("36.5℃", "").is_empty());
        assert_eq!(out_of_range("9", "SpO2"), ["9"]);
        assert!(out_of_range("97", "SpO2").is_empty());
        assert_eq!(out_of_range("128/7 mmHg", ""), ["128/7"]);
        assert_eq!(out_of_range("76/128", "血圧"), ["76/128"]);
        assert!(out_of_range("128/76", "血圧(高/低)").is_empty());
        assert!(out_of_range("12/3", "記録日").is_empty());
        assert!(out_of_range("300", "お茶").is_empty());
        let frame = |t: &str| Frame {
            text: t.into(),
            parts: Vec::new(),
            place: Boxed {
                text: String::new(),
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            cell: None,
            doubt: Vec::new(),
            clipped: false,
        };
        let mut page = Page {
            frames: vec![
                frame("06 45"),
                frame("体温"),
                frame("3.65"),
                frame("ｶﾞｰｾﾞで保護する"),
            ],
            tilt: 0.0,
        };
        page.marks();
        assert_eq!(page.frames[0].text, "06:45");
        assert_eq!(page.doubts(), ["06:45か06 45", "3.65", "ｶﾞｰｾﾞ"]);

        let read = |cells: &[&str]| {
            let mut page = Page {
                frames: cells.iter().map(|t| frame(t)).collect(),
                tilt: 0.0,
            };
            page.marks();
            let texts: Vec<String> = page.frames.iter().map(|f| f.text.clone()).collect();
            (texts.join(" "), page.doubts().join(" "))
        };
        let same = |t: &str, d: &str| (t.to_string(), d.to_string());
        assert_eq!(read(&["16F00", "会議"]), same("16:00 会議", "16:00か16F00"));
        // rooms above the ninth floor are no times
        assert_eq!(read(&["部屋", "12F10"]), same("部屋 12F10", ""));
        assert_eq!(read(&["2F10", "12F10"]), same("2F10 12F10", ""));
        assert_eq!(read(&["12階", "12F10"]), same("12階 12F10", ""));
        // rooms and times on one page: only to be looked at
        assert_eq!(
            read(&["部屋", "15:00", "16F00"]),
            same("部屋 15:00 16F00", "16F00")
        );
    }

    #[test]
    fn numbers_to_read_again() {
        for t in ["1 1 :圓", "17:0口", "圓4417", "1た00", "Il :00"] {
            assert!(misread_number(t), "{t}");
        }
        for t in [
            "11:00", "004417", "36.5℃", "10分", "100円", "30回", "12/ 3", "2回", "日報", "",
        ] {
            assert!(!misread_number(t), "{t}");
        }
        assert_eq!(as_number("11:00", "1 1 :圓").as_deref(), Some("11:00"));
        assert_eq!(as_number("1 7 : 00", "1た00").as_deref(), Some("17:00"));
        assert_eq!(as_number("004417", "圓4417").as_deref(), Some("004417"));
        // the digits that were read must stay
        assert_eq!(as_number("12:00", "1 1 :圓"), None);
        assert_eq!(as_number("104417", "圓4417"), None);
        assert_eq!(as_number("0004417", "圓4417"), None);
        assert_eq!(as_number("11:0", "1 1 :圓"), None);
        assert_eq!(as_number("1100", "1 1 :圓"), None);
    }

    fn boxed(v: &Value) -> Boxed {
        let n = |i: usize| v[i].as_f64().unwrap() as f32;
        Boxed {
            text: v[0].as_str().unwrap().into(),
            x: n(1),
            y: n(2),
            w: n(3),
            h: n(4),
        }
    }

    #[test]
    fn faint_print_is_made_as_dark_as_the_rest() {
        let mut g = Gray {
            w: 120,
            h: 40,
            px: vec![245; 120 * 40],
        };
        let mut fill = |x: usize, y: usize, w: usize, h: usize, c: u8| {
            for r in y..y + h {
                g.px[r * 120 + x..r * 120 + x + w].fill(c);
            }
        };
        fill(0, 0, 60, 40, 200); // a band of colour
        fill(10, 15, 2, 10, 110);
        fill(80, 15, 2, 10, 160);
        fill(100, 15, 2, 10, 20);
        let e = g.evened(8);
        let at = |x: usize, y: usize| e.px[y * 120 + x];
        assert!([at(10, 20), at(80, 20), at(100, 20)]
            .iter()
            .all(|&p| p < 40));
        assert!([at(30, 20), at(90, 5), at(118, 38)]
            .iter()
            .all(|&p| p > 220));
        let mut out = Vec::new();
        largest(&[1.0, 5.0, 2.0, 0.0, 3.0], 1, &mut out);
        assert_eq!(out, [5.0, 5.0, 5.0, 3.0, 3.0]);
        out.clear();
        mean(&[3.0, 0.0, 6.0], 1, &mut out);
        assert_eq!(out, [2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_notebook_is_no_table() {
        let line = |t: &str, y: f32| {
            let one = |(i, c): (usize, char)| Boxed {
                text: c.into(),
                x: 60.0 + 24.0 * i as f32,
                y: y + 1.5 * i as f32, // written down hill, over the line
                w: 22.0,
                h: 24.0,
            };
            t.chars().enumerate().map(one).collect::<Vec<_>>()
        };
        let read = Read {
            lines: vec![
                line("水分を多めにとって休ん", 70.0),
                line("でください。", 110.0),
            ],
            angle: 0.0,
            w: 400.0,
            h: 300.0,
            ..Default::default()
        };
        let mut rules = Rules {
            across: vec![60.0, 100.5, 140.0, 180.0, 220.0],
            down: vec![40.0, 380.0],
        };
        let p = compose(&read, &rules);
        assert_eq!(p.text(), "水分を多めにとって休んでください。");
        assert_eq!(p.frames[0].cell, None);
        rules.across[2] = 160.0;
        assert!(compose(&read, &rules).frames[0].cell.is_some());
        // a square for every letter
        rules.down = (0..14).map(|i| 58.0 + 24.0 * i as f32).collect();
        assert_eq!(compose(&read, &rules).frames[0].cell, None);
    }

    #[test]
    fn a_table_whose_first_line_was_not_found() {
        let word = |t: &str, x: f32, y: f32| {
            vec![Boxed {
                text: t.into(),
                x,
                y,
                w: 60.0,
                h: 20.0,
            }]
        };
        let mut lines = Vec::new();
        for (i, (a, b)) in [("時刻", "項目"), ("7:30", "検温"), ("9:00", "入浴")]
            .iter()
            .enumerate()
        {
            lines.push(word(b, 120.0, 30.0 + 40.0 * i as f32));
            lines.push(word(a, 20.0, 30.0 + 40.0 * i as f32));
        }
        let rules = Rules {
            across: vec![20.0, 60.0, 100.0, 140.0],
            down: vec![100.0, 200.0],
        };
        let mut read = Read {
            lines,
            angle: 0.0,
            w: 300.0,
            h: 200.0,
            ..Default::default()
        };
        let text = "時刻\t項目\n7:30\t検温\n9:00\t入浴";
        assert_eq!(compose(&read, &rules).text(), text);
        // a single note beside the table is no column
        read.lines.remove(1);
        read.lines.remove(2);
        assert_eq!(rules.with_first_column(&read.lines), rules);
    }

    #[test]
    fn print_that_was_not_read() {
        let mut g = Gray {
            w: 400,
            h: 200,
            px: vec![250; 400 * 200],
        };
        let mut fill = |x: usize, y: usize, w: usize, h: usize, c: u8| {
            for r in y..y + h {
                g.px[r * 400 + x..r * 400 + x + w].fill(c);
            }
        };
        fill(0, 60, 400, 40, 60); // a dark band
        fill(0, 120, 400, 2, 215); // a light line
        fill(0, 190, 400, 2, 215);
        fill(300, 130, 60, 50, 120); // a photo
        let word = |fill: &mut dyn FnMut(usize, usize, usize, usize, u8), y: usize, c: u8| {
            for k in 0..5 {
                fill(20 + 22 * k, y, 3, 20, c);
                fill(20 + 22 * k, y + 8, 16, 3, c);
            }
        };
        word(&mut fill, 20, 30);
        word(&mut fill, 70, 250);
        word(&mut fill, 140, 150);
        let b = |x: f32, y: f32| Boxed {
            text: "a".into(),
            x,
            y,
            w: 18.0,
            h: 20.0,
        };
        let line = |y: f32| (0..5).map(|k| b(20.0 + 22.0 * k as f32, y)).collect();
        let mut read = Read {
            lines: vec![line(20.0)],
            angle: 0.0,
            w: 400.0,
            h: 200.0,
            ..Default::default()
        };
        let clear = g.dark_on_light(22).flat(22).evened(22);
        let gaps = unread(&clear, &read);
        let at: Vec<(f32, f32)> = gaps.iter().map(|g| (g.y, g.h)).collect();
        assert_eq!(at, [(70.0, 20.0), (140.0, 20.0)]);
        // the second reading: one of the two, and what is known already
        let again = Read {
            lines: vec![line(21.0), line(71.0)],
            ..read.clone()
        };
        read.fill(&gaps, again);
        assert_eq!(read.lines.len(), 2);
        assert_eq!(unread(&clear, &read).len(), 1);
        // the band ends where its colour does
        assert_eq!(rules(&g).across, [59.5, 99.5, 120.5, 190.5]);

        let mut p = compose(&read, &Rules::default());
        let whole = p.text();
        p.add_unread(unread(&clear, &read));
        assert_eq!((p.text(), p.unread()), (whole.clone(), 1));
        p.correct(p.frames.len() - 1, "入浴 中止");
        assert_eq!((p.text(), p.unread()), (whole + "\n入浴 中止", 0));
    }

    #[test]
    fn frames_and_the_cells_of_the_text() {
        let b = |text: &str, y: f32, h: f32| Boxed {
            text: text.into(),
            x: 0.0,
            y,
            w: 200.0,
            h,
        };
        let mut p = Page::default();
        p.push(&[b("a", 0.0, 20.0)], "時刻".into(), Some((0, 0)));
        p.push(&[b("a", 0.0, 20.0)], "内容".into(), Some((0, 2)));
        p.push(&[b("a", 30.0, 20.0)], "一行目\n二行目".into(), None);
        let cut = [
            b("ベッドから起きる", 60.0, 20.0),
            b("職員が来たら", 90.0, 9.0),
        ];
        p.push(&cut, "14D/90".into(), None);
        assert_eq!(
            (p.cells_of(0), p.cells_of(2), p.cells_of(3)),
            (0..1, 2..4, 4..5)
        );
        let clipped: Vec<bool> = p.frames.iter().map(|f| f.clipped).collect();
        assert_eq!(clipped, [false, false, false, true]);
        let t = [None, Some("विवरण".to_string())];
        assert_eq!(p.text_with(&t), "時刻\t\tविवरण\n一行目\n二行目\n14D/90");
        let mut two = p.clone();
        let there = |t: &str| Read {
            lines: vec![vec![b(t, 60.0, 20.0)]],
            ..Default::default()
        };
        two.frames[3].doubt.clear();
        two.frames[3].text = "140/90".into();
        two.compare(&there("140/9O"), false);
        assert_eq!(two.doubts(), ["140/90か140/9"]);
        two.frames[3].doubt.clear();
        two.compare(&there("140.90"), false);
        assert!(two.doubts().is_empty());
        two.compare(&there("140190"), true);
        assert_eq!(two.doubts(), ["140/90か140190"]);
        two.frames[3].doubt.clear();
        two.frames[3].text = "開始は16:45".into();
        two.compare(&there("開始は16:45"), true);
        assert!(two.doubts().is_empty());
        two.compare(&there("開始は6:45"), true);
        assert_eq!(two.doubts(), ["16:45か6:45"]);
        p.correct(3, " 140/90\r\n");
        p.correct(1, "内\n容");
        assert_eq!(p.text(), "時刻\t\t内 容\n一行目\n二行目\n140/90");
        assert!(p.doubts().is_empty());
    }

    #[test]
    fn numbers_that_look_broken() {
        let d = |t: &str| broken_numbers(t).join("|");
        assert_eq!(d("0 25mg を1錠"), "0 25mg");
        assert_eq!(d("7 .30"), "7 .30");
        assert_eq!(d("12・00"), "12・00");
        assert_eq!(d("18 00 夕食後"), "18 00");
        assert_eq!(d("12.00"), "12.00");
        assert_eq!(d("血圧14D/90"), "14D/90");
        assert_eq!(d("8:3ロ"), "8:3ロ");
        assert_eq!(d("ロ.5mg"), "ロ.5");
        assert_eq!(d("1O5/60"), "1O5/60");
        for t in [
            "O型 5mL",
            "2D",
            "O157",
            "3口",
            "口腔ケア1回",
            "10/24 ロビー",
            "IL6",
            "5Lの水",
        ] {
            assert_eq!(d(t), "", "{t}");
        }
        for t in [
            "12/24 8:30",
            "140/90 36.8 8:30 0.25",
            "36.8",
            "36.8℃",
            "5mg 1錠",
            "・2枚",
            "1日3回",
            "",
        ] {
            assert_eq!(d(t), "", "{t}");
        }
        // amounts of a meal and of a drink
        assert_eq!(d("ごはん 7月0、お茶 5圓 ml"), "7月0|5圓");
        assert_eq!(d("18ヨ0"), "18ヨ0");
        assert_eq!(d("10:00~11:007"), "11:007");
        for right in [
            "ごはん 7/10、お茶 500 ml",
            "10月01日",
            "12月10日",
            "500円",
            "1830",
            "10:00~11:00",
        ] {
            assert_eq!(d(right), "", "{right}");
        }
    }

    #[test]
    fn ruled_lines() {
        let mut g = Gray {
            w: 300,
            h: 200,
            px: vec![230; 300 * 200],
        };
        let mut fill = |x: usize, y: usize, w: usize, h: usize| {
            for r in y..y + h {
                g.px[r * 300 + x..r * 300 + x + w].fill(60);
            }
        };
        for y in [20, 100, 180] {
            fill(20, y, 260, 2);
        }
        for x in [20, 150, 278] {
            fill(x, 20, 2, 162);
        }
        let r = rules(&g);
        assert_eq!(
            (&r.across[..], &r.down[..]),
            (&[20.5, 100.5, 180.5][..], &[20.5, 150.5, 278.5][..])
        );
        // paper on a dark table, a column of print between: 45% + print is no line
        g.px = vec![230; 300 * 200];
        let mut fill = |x: usize, y: usize, w: usize, h: usize| {
            for r in y..y + h {
                g.px[r * 300 + x..r * 300 + x + w].fill(60);
            }
        };
        fill(0, 0, 300, 45);
        fill(0, 155, 300, 45);
        for y in [60, 85, 110, 135] {
            fill(100, y, 3, 14);
        }
        assert_eq!(rules(&g), Rules::default());
    }

    /// Two tiers of vertical lines drawn as blocks: 3 and 2 characters, then 2.
    #[test]
    fn vertical_lines_are_laid_down() {
        let mut g = Gray {
            w: 200,
            h: 200,
            px: vec![240; 200 * 200],
        };
        let mut fill = |x: usize, y: usize, w: usize, h: usize| {
            for r in y..y + h {
                g.px[r * 200 + x..r * 200 + x + w].fill(20);
            }
        };
        for y in [10, 32, 54] {
            fill(150, y, 20, 9); // a character of two strokes, one above the other
            fill(150, y + 11, 20, 9);
        }
        fill(110, 10, 20, 20);
        fill(110, 32, 20, 20);
        fill(5, 100, 190, 2);
        fill(150, 110, 20, 20);
        fill(150, 132, 20, 20);
        let l = lay_down(&g).unwrap();
        let places: Vec<_> = l.lines.iter().map(|l| (l.0.x, l.0.y, l.0.h, l.2)).collect();
        assert_eq!(
            places,
            [
                (150., 10., 64., true),
                (110., 10., 42., true),
                (150., 110., 42., true)
            ]
        );
        assert_eq!((l.page.w, l.page.h), (3 * 24 + 40, 3 * 36 + 40));
        assert_eq!(
            (l.page.px[20 * l.page.w + 20], l.page.px[20 * l.page.w + 41]),
            (20, 240)
        );
        // what the reader makes of the page goes back to the three lines
        let line = |t: &str, y: f32| {
            let one = |(i, c): (usize, char)| Boxed {
                text: c.into(),
                x: 20. + 24. * i as f32,
                y,
                w: 20.,
                h: 20.,
            };
            t.chars().enumerate().map(one).collect::<Vec<_>>()
        };
        let read = Read {
            lines: vec![line("施設長", 20.), line("は話", 56.), line("次回", 92.)],
            ..Default::default()
        };
        let p = l.compose(&read);
        assert_eq!(p.text(), "施設長は話次回");
        assert_eq!(p.frames[0].place.x, 110.);

        let b = Gray {
            w: 3,
            h: 2,
            px: vec![1, 2, 3, 4, 5, 6],
        }
        .bmp();
        assert_eq!(
            (&b[..2], b.len(), &b[1078..]),
            (&b"BM"[..], 1086, &[4, 5, 6, 0, 1, 2, 3, 0][..])
        );
    }

    /// Made-up pictures read by Windows on GitHub (the trial of docs/picture-translation.md):
    /// the share of the characters right and in the right order.
    #[test]
    fn samples() {
        let all: Value = serde_json::from_str(include_str!("../tests/pages.json")).unwrap();
        let mut bad = Vec::new();
        for s in all.as_array().unwrap() {
            let lines = s["lines"].as_array().unwrap().iter();
            let list = |k: &str| -> Vec<f32> {
                s[k].as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap() as f32)
                    .collect()
            };
            let read = Read {
                lines: lines
                    .map(|l| l.as_array().unwrap().iter().map(boxed).collect())
                    .collect(),
                angle: s["angle"].as_f64().unwrap() as f32,
                w: s["size"][0].as_f64().unwrap() as f32,
                h: s["size"][1].as_f64().unwrap() as f32,
                ..Default::default()
            };
            let page = compose(
                &read,
                &Rules {
                    across: list("across"),
                    down: list("down"),
                },
            );
            let share = share_right(&page.text(), s["want"].as_str().unwrap());
            let least = s["least"].as_u64().unwrap() as usize;
            println!(
                "{:18} {share}% (at least {least}%) {:?}",
                s["name"].as_str().unwrap(),
                page.text()
            );
            if share < least {
                bad.push(s["name"].to_string());
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn buttons_that_touch_are_read_apart() {
        let mut g = Gray {
            w: 300,
            h: 60,
            px: vec![230; 300 * 60],
        };
        for y in 10..40 {
            g.px[y * 300 + 60] = 120; // the edge of a button
        }
        for y in 20..32 {
            g.px[y * 300 + 100] = 0; // a stroke of a letter
        }
        let word = |t: &str, x: f32| Boxed {
            text: t.into(),
            x,
            y: 18.0,
            w: 28.0,
            h: 14.0,
        };
        let mut r = Read {
            lines: vec![vec![
                word("印刷", 28.0),
                word("削除", 65.0),
                word("取込", 104.0),
            ]],
            ..Default::default()
        };
        r.cut_at_edges(&g);
        let n: Vec<usize> = r.lines.iter().map(Vec::len).collect();
        assert_eq!(n, [1, 2]);
    }

    #[test]
    fn a_value_in_its_own_box_is_one_line_with_its_name() {
        let one = |t: &str, x: f32, y: f32| {
            let w = 14.0 * t.chars().count() as f32;
            let (text, h) = (t.into(), 14.0);
            vec![Boxed { text, x, y, w, h }]
        };
        let mut lines = vec![one("検温", 20.0, 20.0)];
        for (i, (n, v)) in [
            ("体温", "36"),
            ("脈拍", "62"),
            ("呼吸", "18"),
            ("体重", "50"),
            ("身長", "150"),
        ]
        .iter()
        .enumerate()
        {
            let y = 20.0 + 20.0 * i as f32;
            lines.push(one(n, 210.0, y));
            lines.push(one(v, 260.0, y));
        }
        let read = Read {
            lines,
            ..Default::default()
        };
        let rules = Rules {
            across: vec![10.0, 130.0, 250.0],
            down: vec![10.0, 200.0, 400.0],
        };
        let t = compose(&read, &rules).text();
        for l in ["体温36", "脈拍62", "身長150"] {
            assert!(t.contains(l), "{t}");
        }
    }

    #[test]
    fn a_coloured_heading_and_row_belong_to_the_table() {
        let (w, h) = (700, 500);
        let mut p = Picture {
            w,
            h,
            px: vec![255; 4 * w * h],
        };
        let mut fill = |x: (usize, usize), y: (usize, usize), c: [u8; 3]| {
            for y in y.0..y.1 {
                for x in x.0..x.1 {
                    p.px[4 * (y * w + x)..4 * (y * w + x) + 3].copy_from_slice(&c);
                }
            }
        };
        fill((0, 700), (60, 80), [220, 100, 40]); // the window's own band
        fill((100, 400), (100, 120), [200, 230, 190]); // buttons above the table
        fill((100, 400), (150, 180), [50, 120, 235]);
        fill((100, 400), (180, 240), [240, 175, 110]);
        let (up, below) = bands(&p, (100, 399), (240, 400), 14.0);
        assert_eq!(up.len(), 3, "{up:?}");
        for (v, want) in up.iter().zip([150.0f32, 180.0, 240.0]) {
            assert!((v - want).abs() <= 1.0, "{up:?}");
        }
        assert!(below.is_empty(), "{below:?}");
    }

    fn colour(g: &Gray) -> Picture {
        let px = g.px.iter().flat_map(|&v| [v, v, v, 255]).collect();
        Picture { w: g.w, h: g.h, px }
    }

    #[test]
    fn a_table_in_a_part_of_a_screen() {
        // a whole screen: a line of the window through all of it, a table of the left half
        // without print, one on the right with the name, the time and the note of three rows
        let (w, h) = (900, 500);
        let mut g = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        let across = |g: &mut Gray, y: usize, x0: usize, x1: usize| {
            g.px[y * w + x0..=y * w + x1].fill(0);
        };
        across(&mut g, 60, 0, w - 1);
        for (xs, ys) in [
            ([20, 120, 380], [150, 200, 300]),
            ([500, 570, 860], [150, 200, 300]),
        ] {
            for y in ys {
                across(&mut g, y, xs[0], xs[2]);
            }
            for x in xs {
                (150..=300).for_each(|y| g.px[y * w + x] = 0);
            }
        }
        // the third row: its name stands in the row above
        across(&mut g, 250, 570, 860);
        assert!(!rules(&g).is_grid());
        let found = tables(&g, &colour(&g), 12.0);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[1].across, [150.0, 200.0, 250.0, 300.0]);
        assert_eq!(found[1].down, [500.0, 570.0, 860.0]);
        let b = |t: &str, x: f32, y: f32| Boxed {
            text: t.into(),
            x,
            y,
            w: 12.0 * t.chars().count() as f32,
            h: 12.0,
        };
        // the reader takes print at one height for one line, over the table's lines
        let read = Read {
            lines: vec![
                vec![b("記録の画面", 20.0, 20.0)],
                vec![
                    b("07:15", 505.0, 160.0),
                    b("お茶を飲まれる。", 580.0, 160.0),
                ],
                vec![
                    b("09:50", 505.0, 210.0),
                    b(
                        "午後の体操に出られ、ご家族と歩いて部屋へもどら",
                        580.0,
                        210.0,
                    ),
                ],
                vec![b("れる。", 580.0, 226.0)],
                vec![
                    b("11:45", 505.0, 260.0),
                    b("昼食を全部食べる", 580.0, 260.0),
                ],
                vec![b("以上", 20.0, 400.0)],
            ],
            angle: 0.0,
            w: w as f32,
            h: h as f32,
            ..Default::default()
        };
        let page = compose_parts(&read, &rules(&g), &found);
        assert_eq!(
            page.text(),
            "記録の画面\n07:15\tお茶を飲まれる。\n09:50\t午後の体操に出られ、ご家族と歩いて部屋へもどられる。\n11:45\t昼食を全部食べる\n以上"
        );
    }

    #[test]
    fn a_table_taken_for_vertical_writing() {
        let level = "昨日ご家族より眼鏡を置いた場所を忘れてしまうと話があったとのこと";
        let upright = "よは1し話い置がて所とくしる前をに昨をお名現う棚使午す日書渡札土と";
        assert!(stands_level(level, upright));
        assert!(!stands_level(upright, level));
        assert!(!stands_level("昨日ご家族より", upright)); // lines left out
        let b = |t: &str, x: f32, y: f32, w: f32, h: f32| Boxed {
            text: t.into(),
            x,
            y,
            w,
            h,
        };
        let row = |y: f32| vec![b("昨日", 0.0, y, 26.0, 12.0), b("は", 30.0, y, 12.0, 12.0)];
        let column = |x: f32| vec![b("在眼", x, 40.0, 12.0, 26.0), b("と", x, 70.0, 12.0, 12.0)];
        let mut r = Read {
            lines: vec![row(0.0), row(14.0)],
            angle: 0.0,
            w: 200.0,
            h: 100.0,
            ..Default::default()
        };
        assert_eq!(r.level_height(), r.letter_height());
        r.lines.extend([column(60.0), column(80.0), column(100.0)]);
        assert!(r.letter_height() > 40.0);
        assert!((11.0..14.0).contains(&r.level_height()));
    }
}
