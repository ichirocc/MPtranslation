//! PP-OCRv5 mobile (Apache 2.0), for those who downloaded it: better with handwriting than the
//! reader built into Windows. One network finds the lines, one reads them, both on this
//! computer. The picture must lie level (`ui::ocr` sees to that first).
use crate::overlay::Picture;
use crate::page::Read;
use crate::paste::Boxed;
use magi_core::terms::char_model::CharModel;
use rten::{Model, RunOptions, ThreadPool};
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

pub const FIND: &str = "PP-OCRv5_mobile_det.onnx";
pub const READ: &str = "PP-OCRv5_mobile_rec.onnx";
pub const SIGNS: &str = "PP-OCRv5_mobile_rec.yml";

/// The kanji of Japanese (JIS): the network knows the Chinese forms too and would give 血压.
const KANJI: &str = include_str!("kanji.txt");
/// Kanji of JIS that Chinese prints and today's Japanese does not, each before its Japanese
/// form: 麦畑 came out as 麦烟, 涼 as 凉. (冲, 游 and 杰 stand in names.)
const TWINS: &str =
    "乘乗价価儿児冰氷决決况況凉涼减減净浄凑湊册冊厂廠听聴并並广広弃棄收収效効无無烟畑\
                     泪涙渊淵犹猶脉脈荐薦韵韻挂掛拂払拔抜拜拝盖蓋粮糧罐缶缺欠樣様";
/// Signs no output stands for: put in by their shape.
const UNKNOWN: [&str; 2] = ["◎", "〓"];
/// The height a line is read at.
const HIGH: usize = 48;

/// A letter surer than this is left alone.
const CERTAIN: f32 = 0.95;

/// See `Reader::by_sentence`. `others`: how much less probable than `text[k]` the network
/// found each (natural logarithm).
fn best_kanji(usual: &CharModel, text: &[char], k: usize, others: &[(char, f32)]) -> Option<char> {
    /// measured with 1,000 lines in small, pale and blurred print: from 3 on 脈 became 服 and
    /// 速 遠, from 5 on no right kanji was lost
    const LEAST: f32 = 5.0;
    /// 座菜 is 座薬, 健廁 健側: as the hearing does it, a word of care needs less
    const TERM: f32 = 3.0;
    /// either makes good Japanese, and the other one says something else
    const TELLING: &str = "左右上下前後内外大小多少高低増減有無不未非否可入出開閉朝昼夕夜晩\
                           男女父母兄弟姉妹夫妻娘息子孫健患日月火水木金土年時分秒回度錠包滴粒枚本\
                           明昨今翌先来毎週一二三四五六七八九十百千万半";
    let kanji = |c: char| ('一'..='龥').contains(&c);
    let was = text[k];
    // nothing to go by
    let lost = |i: Option<usize>| i.and_then(|i| text.get(i)) == Some(&'〓');
    if lost(k.checked_sub(1)) || lost(Some(k + 1)) {
        return None;
    }
    if !kanji(was) {
        return None; // a number; ました and ません; the name of a medicine
    }
    let sentence = usual.sentence(text);
    others
        .iter()
        .filter(|o| kanji(o.0) && !(TELLING.contains(was) && TELLING.contains(o.0)))
        .map(|&(c, p)| {
            (
                c,
                sentence.with(k, k + 1, &[c]) + p + if makes_term(text, k, c) { TERM } else { 0.0 },
            )
        })
        .filter(|o| o.1 > LEAST)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|o| o.0)
}

/// The words of care the hearing puts right too, in kanji alone.
static TERMS: LazyLock<Vec<Vec<char>>> = LazyLock::new(|| {
    include_str!("../../core/data/asr_sound_terms.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split('\t').next())
        .map(|t| t.chars().collect::<Vec<_>>())
        .filter(|t| t.len() > 1 && t.iter().all(|c| ('一'..='龥').contains(c)))
        .collect()
});

/// With `c` in the place of `text[k]` a word of care stands there.
fn makes_term(text: &[char], k: usize, c: char) -> bool {
    TERMS.iter().any(|t| {
        (0..t.len()).any(|i| {
            t[i] == c
                && k >= i
                && text.get(k - i..k - i + t.len()).is_some_and(|there| {
                    there
                        .iter()
                        .zip(t)
                        .enumerate()
                        .all(|(j, (a, b))| j == i || a == b)
                })
        })
    })
}

/// 樋口 様, 鈴木 一郎さん; a line without any hiragana may be a name by itself, and so may one
/// kanji before a particle: 轟が, 塙に became 春が, 端に.
fn in_a_name(text: &[char], k: usize) -> bool {
    if !text.iter().any(|c| ('ぁ'..='ん').contains(c)) {
        return true;
    }
    let kanji = |i: Option<usize>| {
        let c = i.and_then(|i| text.get(i));
        c.is_some_and(|c| ('一'..='龥').contains(c))
    };
    let next = text.get(k + 1).copied().unwrap_or('。');
    if !kanji(k.checked_sub(1)) && "がにへをはのともより、。 ".contains(next) {
        return true;
    }
    let rest = &text[k + 1..];
    let end = |c: &char| !('一'..='龥').contains(c) && !c.is_whitespace();
    let n = rest.iter().position(end).unwrap_or(rest.len());
    let (run, after) = rest.split_at(n);
    let title = |t: &str| after.iter().copied().take(t.chars().count()).eq(t.chars());
    run.iter().any(|c| "様氏殿".contains(*c))
        || ["さん", "さま", "くん", "ちゃん"].into_iter().any(title)
}

pub struct Reader {
    find: Model,
    read: Model,
    /// what the outputs stand for; None: no sign of Japanese. Then `UNKNOWN`
    signs: Vec<Option<String>>,
}

fn signs(yml: &str) -> Vec<Option<String>> {
    let kanji: std::collections::HashSet<char> = KANJI.trim().chars().collect();
    let ours = |s: &str| {
        s.chars().all(|c| {
            !('\u{3400}'..='\u{9fff}').contains(&c) && !('\u{ac00}'..='\u{d7a3}').contains(&c)
                || kanji.contains(&c)
                || c == '々'
        })
    };
    let mut out = vec![None]; // the first output: nothing here
    let list = yml.split("character_dict:").nth(1).unwrap_or("");
    for l in list.lines().skip(1) {
        let Some(s) = l.trim_start().strip_prefix("- ") else {
            break;
        };
        let bare = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\''));
        let s = bare.map_or(s.to_string(), |s| s.replace("''", "'"));
        out.push(Some(s).filter(|s| ours(s)));
    }
    out.push(Some(" ".into()));
    // ３７ and 37 are the same number
    let narrow = |c: char| match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        _ => c,
    };
    let number = |s: &String| {
        s.chars()
            .all(|c| ('０'..='９').contains(&c) || c.is_alphabetic())
    };
    for s in out.iter_mut().flatten().filter(|s| number(s)) {
        *s = s.chars().map(narrow).collect();
    }
    let twins: Vec<char> = TWINS.chars().collect();
    for s in out.iter_mut().flatten() {
        if let Some(p) = twins.chunks(2).find(|p| s.chars().eq([p[0]])) {
            *s = p[1].to_string();
        }
    }
    out.extend(UNKNOWN.map(|s| Some(s.into())));
    out
}

impl Reader {
    pub fn load(dir: &Path) -> Result<Reader, String> {
        let model = |f: &str| Model::load_file(dir.join(f)).map_err(|e| format!("{f}: {e}"));
        let yml = std::fs::read_to_string(dir.join(SIGNS)).map_err(|e| e.to_string())?;
        Ok(Reader {
            find: model(FIND)?,
            read: model(READ)?,
            signs: signs(&yml),
        })
    }

    /// What stands there, and the other reading of the lines it read twice. `print`: how high
    /// the letters are in `p`, if another reader has told.
    pub fn read(&self, p: &Picture, print: Option<f32>) -> Result<(Read, Read), String> {
        let mut places = boxes_apart(self.lines(p, print)?, &p.gray());
        // the longest first, so that no thread is left with a long one at the end
        places.sort_by(|a, b| (b.long() / b.high()).total_cmp(&(a.long() / a.high())));
        let next = AtomicUsize::new(0);
        let work = || -> Result<Vec<Twice>, String> {
            // every line on one core, as many lines at a time as there are cores
            let one = RunOptions::default()
                .with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(1))));
            let mut own = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(b) = places.get(i) else {
                    return Ok(own);
                };
                own.push(self.line(p, b, &one)?);
            }
        };
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let parts: Vec<_> = std::thread::scope(|s| {
            let all: Vec<_> = (0..cores.min(places.len()).max(1))
                .map(|_| s.spawn(work))
                .collect();
            let end = |t: std::thread::ScopedJoinHandle<_>| {
                t.join().unwrap_or(Err("a reading thread stopped".into()))
            };
            all.into_iter().map(end).collect()
        });
        let mut both = (Vec::new(), Vec::new());
        for (a, b) in parts.into_iter().collect::<Result<Vec<_>, _>>()?.concat() {
            both.0.push(a);
            both.1.push(b);
        }
        let read = |mut lines: Vec<Vec<Boxed>>| {
            lines.retain(|l| !l.is_empty());
            // the order in which the threads end says nothing
            lines.sort_by(|a, b| a[0].y.total_cmp(&b[0].y).then(a[0].x.total_cmp(&b[0].x)));
            Read {
                lines,
                angle: 0.0,
                w: p.w as f32,
                h: p.h as f32,
                ..Default::default()
            }
        };
        Ok((read(both.0), read(both.1)))
    }

    /// Where the lines of print stand; `print`: how high its letters are, if that is known.
    fn lines(&self, p: &Picture, print: Option<f32>) -> Result<Vec<Strip>, String> {
        /// the longer side while looking for lines
        const LONG: f32 = 1280.0;
        /// letters lower than this there are not found, or two lines as one
        const LOW: f32 = 5.5;
        /// the height they are brought to
        const GOOD: f32 = 9.0;
        /// a large photo of small print is not made larger than this
        const MOST: f32 = 4096.0;
        // letters of a screen are small: lines that almost touch came out as one, or not at all
        let long = match p.gray().is_shot() {
            true => 1.5 * LONG,
            false => LONG,
        };
        if p.w < 8 || p.h < 8 {
            return Ok(Vec::new());
        }
        let side = p.w.max(p.h) as f32;
        let k = (long / side).min(2.0);
        let small = print.filter(|h| *h > 0.0 && h * k < LOW);
        let larger = small.map_or(k, |h| (GOOD / h).min(2.0).min(MOST / side).max(k));
        self.lines_at(p, larger)
    }

    /// The lines of the picture made `k` times as large. What is larger than one look takes
    /// is looked at in parts, which overlap: a part knows little about what lies at its edge.
    fn lines_at(&self, p: &Picture, k: f32) -> Result<Vec<Strip>, String> {
        const WHOLE: usize = 1920;
        let of_32 = |v: usize| (((v as f32 * k / 32.0).round() as usize).max(1)) * 32;
        let (w, h) = (of_32(p.w), of_32(p.h));
        let (kx, ky) = (p.w as f32 / w as f32, p.h as f32 / h as f32);
        let parts = |all: usize| match w.max(h) <= WHOLE {
            true => vec![(0, all)],
            false => parts(all),
        };
        let mean = [0.485, 0.456, 0.406];
        let std = [0.229, 0.224, 0.225];
        let mut on = vec![0.0f32; w * h];
        for (top, end) in parts(h) {
            for (left, right) in parts(w) {
                let (pw, ph) = (right - left, end - top);
                let part = Strip {
                    at: (left as f32 * kx, top as f32 * ky),
                    along: (pw as f32 * kx, 0.0),
                    down: (0.0, ph as f32 * ky),
                };
                let x = tensor(p, &part, pw, ph, mean, std);
                let out = self
                    .find
                    .run_one(x.view().into(), None)
                    .map_err(|e| e.to_string())?;
                let out: NdTensor<f32, 4> = out.try_into().map_err(|e| format!("{e:?}"))?;
                let seen: Vec<f32> = out.iter().copied().collect();
                if seen.len() != pw * ph {
                    return Err(format!("{} places for {pw} x {ph}", seen.len()));
                }
                // half of what two parts share comes from each
                let from = |a: usize| if a == 0 { 0 } else { a + SHARED / 2 };
                let to = |b: usize, all: usize| if b == all { all } else { b - SHARED / 2 };
                for y in from(top)..to(end, h) {
                    for x in from(left)..to(right, w) {
                        on[y * w + x] = seen[(y - top) * pw + x - left];
                    }
                }
            }
        }
        Ok(spots(&on, w, kx, ky))
    }

    /// The letters of one line, each with its place. Leaning letters are read as they are
    /// and set upright: what counts, then the other reading.
    fn line(&self, p: &Picture, b: &Strip, on: &RunOptions) -> Result<Twice, String> {
        /// less sure than this on the whole: no print
        const SURE: f32 = 0.5;
        /// less than this is the hand's or the font's own way
        const LEANS: f32 = 0.1;
        let w = ((HIGH as f32 * b.long() / b.high().max(1.0)).ceil() as usize).clamp(HIGH, 3200);
        let mut faint = Vec::new();
        let mut doubts = Vec::new();
        let mut read = |strip: Strip| -> Result<(Vec<Sign>, f32, Strip, NdTensor<f32, 4>), String> {
            let x = tensor(p, &strip, w, HIGH, [0.5; 3], [0.5; 3]);
            let (found, sure, more, unsure) = self.signs_in(&x, on)?;
            faint.extend(more);
            doubts.push(unsure);
            Ok((found, sure, strip, x))
        };
        let mut best = read(*b)?;
        let mut other = None;
        let k = lean(&best.3);
        if k.abs() >= LEANS {
            let up = read(b.leaning(k))?;
            // about as sure: upright letters are what it learned
            other = Some(if up.1 > best.1 - 0.01 {
                doubts.swap(0, 1);
                std::mem::replace(&mut best, up)
            } else {
                up
            });
        }
        let (mut found, mut sure, strip, x) = best;
        self.by_width(&mut found, &x);
        if self.old_kana(&mut found, &x) {
            sure = found.iter().map(|f| f.1).sum::<f32>() / found.len() as f32;
        }
        if found.is_empty() || sure < SURE && !self.shown_unsure(&mut found, &x) {
            return Ok(Default::default());
        }
        self.unknown(&mut found, &x);
        let look = self.by_sentence(&mut found, &doubts[0]);
        let placed = self.placed(&found, &strip);
        if let Some(cut) = self.slashes(&found, &x) {
            return Ok((self.placed(&cut, &strip), placed)); // to be looked at
        }
        if let Some(more) = self.zeros(&found, &x) {
            return Ok((self.placed(&more, &strip), placed)); // to be looked at
        }
        let other = other.filter(|o| o.1 >= SURE);
        if other.is_none() && !look.is_empty() {
            let (long, high) = (strip.long(), strip.high());
            let shown = look.into_iter().map(|(at, text)| {
                let (x, y) = strip.place(at, 0.5);
                let (w, h) = (long.min(high), high);
                let (x, y) = (x - w / 2.0, y - h / 2.0);
                Boxed { text, x, y, w, h }
            });
            return Ok((placed, shown.collect()));
        }
        let digit = |s: &Sign| self.signs[s.2].as_deref().is_some_and(is_digit);
        let shaky = |s: &Sign| digit(s) && faint.contains(&(s.0, s.2));
        if other.is_none() && found.iter().any(shaky) {
            let bare: Vec<Sign> = found.iter().filter(|s| !shaky(s)).copied().collect();
            return Ok((placed, self.placed(&bare, &strip))); // to be looked at
        }
        Ok((
            placed,
            other.map_or_else(Vec::new, |o| self.placed(&o.0, &o.2)),
        ))
    }

    /// A 1 between numbers that leans clearly more than the other numbers of its line is a
    /// slash: 12/24 is easily read as 12124, 3/5 as 315. None: there is no such one.
    fn slashes(&self, found: &[Sign], x: &NdTensor<f32, 4>) -> Option<Vec<Sign>> {
        /// by hand one number differs from the next by about 0.1, a slash by 0.3 and more
        const MORE: f32 = 0.2;
        /// how far the ink of 0 to 9 leans when they stand upright (mean of four fonts)
        const OWN: [f32; 10] = [
            0.01, -0.06, 0.09, 0.02, 0.02, -0.07, -0.02, 0.06, 0.01, -0.04,
        ];
        let digit = |s: &Sign| -> Option<usize> { self.signs[s.2].as_deref()?.parse().ok() };
        let slash = self.signs.iter().position(|s| s.as_deref() == Some("/"))?;
        if !found.iter().any(|s| digit(s) == Some(1)) {
            return None;
        }
        // the lean of the writing, from each number
        let leans: Vec<Option<f32>> = found
            .iter()
            .map(|s| {
                let d = digit(s).filter(|&d| d < 10)?;
                Some(slant(x, s.0, d == 1)? - OWN[d])
            })
            .collect();
        let mut out = found.to_vec();
        for i in 1..found.len().saturating_sub(1) {
            let (Some(1), Some(own)) = (digit(&found[i]), leans[i]) else {
                continue;
            };
            if digit(&found[i - 1]).is_none() || digit(&found[i + 1]).is_none() {
                continue;
            }
            let others = (0..found.len()).filter(|&k| k != i);
            let mut others: Vec<f32> = others.filter_map(|k| leans[k]).collect();
            others.sort_by(f32::total_cmp);
            // another slash among them leans more: the lower middle
            let usual = others.get(others.len().saturating_sub(1) / 2);
            if usual.is_some_and(|u| own > u + MORE) {
                out[i].2 = slash;
            }
        }
        (out != found).then_some(out)
    }

    /// The old kana ゑ of names (すゑ, きくゑ) is among the signs of the network, but it goes for
    /// nothing or for 系, 原, 夏, み, hardly ever for itself: known by its shape. What was read
    /// there stays when the network was sure. True: one was found.
    fn old_kana(&self, found: &mut Vec<Sign>, x: &NdTensor<f32, 4>) -> bool {
        const SURE: f32 = 0.9;
        const LIKE: f32 = 0.55;
        let sign = |t: &str| self.signs.iter().position(|s| s.as_deref() == Some(t));
        let Some(we) = sign("ゑ") else { return false };
        let (h, w) = (x.shape()[2] as f32, x.shape()[3] as f32);
        let mut any = false;
        for l in letters(x) {
            let (l0, r) = span(l.iter().flatten().map(|p| p.0));
            if r - l0 < 0.3 * h || like_we(&l) < LIKE {
                continue;
            }
            let here = |s: &Sign| (l0..=r).contains(&(s.0 * w));
            if found.iter().any(|s| here(s) && s.1 >= SURE && s.2 != we) {
                continue;
            }
            found.retain(|s| !here(s));
            found.push(((l0 + r) / 2.0 / w, 1.0, we));
            any = true;
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        // きく before it was read as き<
        for i in 1..found.len() {
            let text = |i: usize| self.signs[found[i].2].as_deref().unwrap_or("");
            let kana = text(i - 1).chars().all(|c| ('ぁ'..='ん').contains(&c));
            if any && kana && matches!(text(i), "<" | "＜" | "〈") {
                found[i].2 = sign("く").unwrap_or(found[i].2);
            }
        }
        any
    }

    /// Half of a name (渡辺 みつ) went missing without a word where the network was unsure of the
    /// line. Where the ink stands as Japanese print does, two letters or more, the line stays, with
    /// 〓 for each letter it knows too little of. False: more like a drawing.
    fn shown_unsure(&self, found: &mut Vec<Sign>, x: &NdTensor<f32, 4>) -> bool {
        const LETTER: f32 = 0.35;
        let (h, w) = (x.shape()[2] as f32, x.shape()[3] as f32);
        let Some(unknown) = self.signs.iter().position(|s| s.as_deref() == Some("〓")) else {
            return false;
        };
        let full = |s: &Sign| {
            let t = self.signs[s.2].as_deref().unwrap_or("");
            t.chars().all(|c| c >= '\u{3041}')
        };
        let mut out = Vec::new();
        for l in letters(x) {
            let (l0, r) = span(l.iter().flatten().map(|p| p.0));
            let (t, b) = span(l.iter().flatten().map(|p| p.1));
            // what is left of a frame
            if r - l0 < 0.22 * h {
                continue;
            }
            // つ and へ are low
            if !(0.2 * h..0.85 * h).contains(&(b - t)) || r - l0 > 0.85 * h {
                return false;
            }
            let here = found.iter().filter(|s| (l0..=r).contains(&(s.0 * w)));
            let best = here.max_by(|a, b| a.1.total_cmp(&b.1));
            let known = best.filter(|s| s.1 >= LETTER && full(s));
            let at = (l0 + r) / 2.0 / w;
            out.push(known.copied().unwrap_or((at, 0.0, unknown)));
        }
        let some = out.iter().any(|s| s.2 != unknown);
        if out.len() < 2 || !some {
            return false;
        }
        *found = out;
        true
    }

    /// Zeros side by side are easily read as one (180 as 18, 200 as 20): as many as the ink shows.
    /// None: nothing was lost.
    fn zeros(&self, found: &[Sign], x: &NdTensor<f32, 4>) -> Option<Vec<Sign>> {
        const LIKE: f32 = 0.8;
        let (h, w) = (x.shape()[2] as f32, x.shape()[3] as f32);
        let digit = |s: &Sign| self.signs[s.2].as_deref().is_some_and(is_digit);
        let zero = self.signs.iter().position(|s| s.as_deref() == Some("0"))?;
        if !found.iter().any(digit) {
            return None;
        }
        // where from, where to, how it is spread, is it a closed line
        let ink: Vec<(f32, f32, Vec<f32>, bool)> = letters(x)
            .iter()
            .filter_map(|l| {
                let (t, b) = span(l.iter().flatten().map(|p| p.1));
                let (l0, r) = span(l.iter().flatten().map(|p| p.0));
                let tall = b - t > 0.3 * h;
                tall.then(|| (l0, r, spread(l).unwrap_or_default(), is_zero(l)))
            })
            .collect();
        // some prints have a stroke through the 0: like the others of the line, then
        let zeros = found.iter().filter(|s| s.2 == zero);
        let at = |s: &Sign| {
            let far = |l: &&(f32, f32, _, _)| ((l.0 + l.1) / 2.0 - s.0 * w).abs();
            let near = ink.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
            near.filter(|l| far(l) < 0.2 * h)
        };
        let zeros: Vec<&Vec<f32>> = zeros.filter_map(at).map(|l| &l.2).collect();
        let is_zero = |own: &Vec<f32>| zeros.iter().any(|z| alike(z, own) >= LIKE);
        let mut out = found.to_vec();
        let mut i = 0;
        while i < found.len() {
            let to = (i..found.len()).find(|&k| !digit(&found[k]));
            let to = to.unwrap_or(found.len());
            if to > i {
                let edge = |k: usize| found.get(k).map(|s| s.0 * w);
                let from = i.checked_sub(1).and_then(edge).unwrap_or(-1.0);
                let end = edge(to).unwrap_or(w);
                // not the letters its neighbours were read from
                let own: Vec<_> = ink.iter().filter(|l| l.0 > from && l.1 < end).collect();
                let read: Vec<bool> = found[i..to].iter().map(|s| s.2 == zero).collect();
                let seen: Vec<bool> = own.iter().map(|l| l.3 || is_zero(&l.2)).collect();
                for k in more_zeros(&read, &seen).unwrap_or_default() {
                    out.push(((own[k].0 + own[k].1) / 2.0 / w, 1.0, zero));
                }
            }
            i = to.max(i + 1);
        }
        // a number broken at the end of the cell (飲み物：18 | 0、汁): the network passes over the 0
        // at the start of a line
        let start = found[0].0 * w;
        let own: Vec<_> = ink.iter().filter(|l| l.1 < start).collect();
        if !digit(&found[0]) && own.len() <= 2 && own.iter().all(|l| is_zero(&l.2)) {
            out.extend(own.iter().map(|l| ((l.0 + l.1) / 2.0 / w, 1.0, zero)));
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        (out.len() > found.len()).then_some(out)
    }

    /// A hyphen and ー, O and 0 look alike to the network, but not beside the other letters of the
    /// line: a hyphen is half as wide as a letter, an O often wider than the numbers. What
    /// the width does not tell is left to the neighbours (`lookalike`).
    fn by_width(&self, found: &mut [Sign], x: &NdTensor<f32, 4>) {
        let w = x.shape()[3] as f32 / x.shape()[2] as f32;
        let sign = |t: &str| self.signs.iter().position(|s| s.as_deref() == Some(t));
        let text = |s: &Sign| self.signs[s.2].as_deref().unwrap_or("");
        let middle = |mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            v.get(v.len() / 2).copied()
        };
        let full = |s: &Sign| text(s).chars().all(|c| c >= '\u{3041}');
        let steps = found.windows(2).filter(|p| full(&p[0]) && full(&p[1]));
        let step = middle(steps.map(|p| (p[1].0 - p[0].0) * w).collect());
        let number = |s: &&Sign| matches!(text(s), "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9");
        let numbers = found.iter().filter(number);
        let numbers: Vec<f32> = numbers.filter_map(|s| width(x, s.0, false)).collect();
        let number = (numbers.len() >= 2).then(|| middle(numbers)).flatten();
        for s in found.iter_mut() {
            let new = match (text(s), step, number) {
                (t @ ("-" | "—" | "ー" | "一"), Some(step), _) => {
                    let short = matches!(t, "-" | "—");
                    match width(x, s.0, true).map(|v| v / step) {
                        Some(k) if short && k > 0.7 => sign("ー"),
                        Some(k) if !short && k < 0.5 => sign("-"),
                        _ => None,
                    }
                }
                (t @ ("O" | "0"), _, Some(number)) => {
                    match width(x, s.0, false).map(|v| v / number) {
                        Some(k) if t == "0" && k > 1.25 => sign("O"),
                        Some(k) if t == "O" && k < 0.85 => sign("0"),
                        _ => None,
                    }
                }
                _ => None,
            };
            s.2 = new.unwrap_or(s.2);
        }
    }

    /// What the network reads (where from 0 to 1, how sure, which sign), how sure on the
    /// whole, and which of the signs (where, which) nearly went for nothing.
    fn signs_in(&self, x: &NdTensor<f32, 4>, on: &RunOptions) -> Result<Found, String> {
        /// 16:45 became 6:45 and 遅れる 遅れ without a word: the lost letter came second, right
        /// after "nothing here", with 0.2 to 0.48
        const FAINT: f32 = 0.15;
        let out = self
            .read
            .run_one(x.view().into(), Some(on.clone()))
            .map_err(|e| e.to_string())?;
        let out: NdTensor<f32, 3> = out.try_into().map_err(|e| format!("{e:?}"))?;
        let [_, steps, kinds] = out.shape();
        let known = self.signs.len() - UNKNOWN.len();
        if kinds != known {
            return Err(format!("{kinds} signs, {known} known"));
        }
        let all: Vec<f32> = out.iter().copied().collect();
        let mut found: Vec<Sign> = Vec::new();
        let mut faint = Vec::new();
        let mut doubts: Vec<Doubt> = Vec::new();
        let mut before = 0;
        let ours = |i: &usize| *i == 0 || self.signs[*i].is_some();
        let likeliest = |row: &[f32], from: usize| {
            (from..kinds)
                .filter(ours)
                .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                .unwrap_or(0)
        };
        for (t, row) in all.chunks_exact(kinds).enumerate() {
            let best = likeliest(row, 0);
            // ate or did not eat: such a mark by itself is easily taken for nothing
            let mark = |i: &usize| {
                let t = self.signs[*i].as_deref().unwrap_or("");
                matches!(t, "〇" | "○" | "◯" | "×" | "☓" | "✕" | "△" | "✓") && row[*i] > 0.15
            };
            let best = if best == 0 && before == 0 && row[0] < 0.85 {
                let marks = (1..kinds).filter(mark);
                marks
                    .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                    .unwrap_or(0)
            } else {
                best
            };
            let at = (t as f32 + 0.5) / steps as f32;
            // a letter at its full strength stands next to it otherwise, or the line's end
            let alone = best == 0 && before == 0 && t > 0;
            let next = all.chunks_exact(kinds).nth(t + 1);
            let best = if alone && next.is_some_and(|n| likeliest(n, 0) == 0) {
                let second = likeliest(row, 1);
                let letter = |t: &str| t.chars().any(|c| c.is_alphanumeric() || "、。".contains(c));
                let is_letter = self.signs[second].as_deref().is_some_and(letter);
                if row[second] > FAINT && is_letter {
                    faint.push((at, second));
                    second
                } else {
                    0
                }
            } else {
                best
            };
            if best != 0 && best != before {
                found.push((at, row[best], best));
                if row[best] < CERTAIN {
                    let mut else_: Vec<(usize, f32)> = (1..kinds)
                        .filter(|i| ours(i) && *i != best && row[*i] > 0.001)
                        .map(|i| (i, (row[i] / row[best]).ln()))
                        .collect();
                    else_.sort_by(|a, b| b.1.total_cmp(&a.1));
                    else_.truncate(5);
                    doubts.push((at, else_));
                }
            }
            before = best;
        }
        let sure = found.iter().map(|f| f.1).sum::<f32>() / found.len().max(1) as f32;
        Ok((found, sure, faint, doubts))
    }

    /// A kanji the network was not sure of (過 read as 遇): of the kanji it thought of, the one
    /// that makes by far more usual Japanese with those around it (`best_kanji`). In a name every
    /// kanji is as usual as the next: there it stays, and comes back with its place in the line
    /// and both kanji, to be looked at.
    fn by_sentence(&self, found: &mut [Sign], doubts: &[Doubt]) -> Vec<(f32, String)> {
        let mut look = Vec::new();
        let Some(usual) = crate::lookalike::usual() else {
            return look;
        };
        let one = |i: usize| {
            let mut c = self.signs[i].as_deref()?.chars();
            c.next().filter(|_| c.next().is_none())
        };
        for (at, others) in doubts {
            let Some(k) = found.iter().position(|f| f.0 == *at) else {
                continue;
            };
            let text: Vec<char> = found.iter().map(|f| one(f.2).unwrap_or(' ')).collect();
            let others: Vec<(char, f32)> = others
                .iter()
                .filter_map(|o| Some((one(o.0)?, o.1)))
                .collect();
            let Some(put) = best_kanji(usual, &text, k, &others) else {
                continue;
            };
            if in_a_name(&text, k) && !makes_term(&text, k, put) {
                look.push((*at, format!("{}か{put}", text[k])));
            } else if let Some(i) = (1..self.signs.len()).find(|&i| one(i) == Some(put)) {
                found[k].2 = i;
            }
        }
        look
    }

    /// Ink as large as a letter where nothing was read: a sign the network never learned (◎,
    /// ※) goes missing without a word. Circles are known by their shape, for the rest
    /// stands 〓, as in print.
    fn unknown(&self, found: &mut Vec<Sign>, x: &NdTensor<f32, 4>) {
        let (h, w) = (x.shape()[2] as f32, x.shape()[3] as f32);
        let letters = letters(x);
        let mut steps: Vec<f32> = found.windows(2).map(|p| (p[1].0 - p[0].0) * w).collect();
        steps.sort_by(f32::total_cmp);
        let step = steps
            .get(steps.len() / 2)
            .map_or(0.7 * h, |s| s.max(0.5 * h));
        let read: Vec<f32> = found.iter().map(|s| s.0 * w).collect();
        for l in letters {
            let all = || l.iter().flatten();
            let ((l0, r), (t, b)) = (span(all().map(|p| p.0)), span(all().map(|p| p.1)));
            let mid = (l0 + r) / 2.0;
            let size = 0.35 * h..1.1 * h;
            // not what the edge of the strip cut off from the next line or a frame
            let whole = t > 0.0 && b < h - 1.0 && l0 > 0.0 && r < w - 1.0;
            let near = read.iter().any(|u| (u - mid).abs() < 0.65 * step);
            if near || !whole || !size.contains(&(r - l0)) || !size.contains(&(b - t)) {
                continue;
            }
            let rings = l.iter().filter(|p| is_ring(p)).count();
            let text = match rings {
                1 if l.len() == 1 => "〇",
                2 if l.len() == 2 => "◎",
                _ => "〓",
            };
            if let Some(i) = self.signs.iter().position(|s| s.as_deref() == Some(text)) {
                found.push((mid / w, 1.0, i));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    fn placed(&self, found: &[Sign], strip: &Strip) -> Vec<Boxed> {
        let (long, high) = (strip.long(), strip.high());
        let mut letters = Vec::new();
        for (i, f) in found.iter().enumerate() {
            let mut text = self.signs[f.2].clone().unwrap_or_default();
            // 烟 is 煙 after these
            let before = i
                .checked_sub(1)
                .and_then(|b| self.signs[found[b].2].as_deref());
            if text == "畑" && before.is_some_and(|b| "禁喫排噴".contains(b)) {
                text = "煙".into();
            }
            if text.trim().is_empty() {
                continue;
            }
            let at = f.0 * long;
            // half of the way to its neighbours, not wider than a full letter
            let wide = if text.is_ascii() { 0.5 } else { 0.9 } * high;
            let near = |j: Option<usize>| {
                let n = j.and_then(|j| found.get(j));
                n.map_or(wide, |n| (n.0 * long - at).abs())
            };
            let wide = wide
                .min(near(i.checked_sub(1)))
                .min(near(Some(i + 1)))
                .max(1.0);
            // the upright box around the middle of the letter
            let (x, y) = strip.place(f.0, 0.5);
            let (w, h) = if strip.along.0.abs() < strip.along.1.abs() {
                (high, wide)
            } else {
                (wide, high)
            };
            letters.push(Boxed {
                text,
                x: x - w / 2.0,
                y: y - h / 2.0,
                w,
                h,
            });
        }
        letters
    }
}

/// the pieces of ink of one letter, as columns and rows
type Letter = Vec<Vec<(f32, f32)>>;
/// see `spread`
const SIDE: usize = 12;
/// ゑ in four prints: the ink in each part of its box, from 0 to 9
const WE: [&str; 4] = [
    "009999960000000000920000000009000000000799997000007999965500043943900900000909009900000269755200005595595500039755555530255009900052720009900027",
    "005999990000002502930000000039530000000599999500027992002920065655802920000557529700000099995000002920039500039992285780297259920087750007500027",
    "000999990000000000600000000005300000000555553000003530005200003055203500000555505200000555853000003555550220053060000060350035090009600005900009",
    "000555797000000333882000000005200000000028599600000596000850018525500350000055900820000029759300000770000000039620363630282076700297730009500027",
];

/// where in the line (0 to 1), how sure, which output of the network
type Sign = (f32, f32, usize);
/// for a letter it was not sure of: which one (by its place in the line), and what else it can
/// be with how much less probable that is (natural logarithm)
type Doubt = (f32, Vec<(usize, f32)>);
/// see `Reader::signs_in`
type Found = (Vec<Sign>, f32, Vec<(f32, usize)>, Vec<Doubt>);
/// the letters of a line, and those of its other reading
type Twice = (Vec<Boxed>, Vec<Boxed>);

/// A part of the picture, which may lie at a slant: from the corner `at` along `along`, then
/// along `down` (both at full length).
#[derive(Clone, Copy, Debug)]
struct Strip {
    at: (f32, f32),
    along: (f32, f32),
    down: (f32, f32),
}

impl Strip {
    fn long(&self) -> f32 {
        self.along.0.hypot(self.along.1)
    }

    fn high(&self) -> f32 {
        self.down.0.hypot(self.down.1)
    }

    /// The place `u` along and `v` down, each from 0 to 1.
    fn place(&self, u: f32, v: f32) -> (f32, f32) {
        (
            self.at.0 + u * self.along.0 + v * self.down.0,
            self.at.1 + u * self.along.1 + v * self.down.1,
        )
    }

    /// Letters that lean by `k` of their height to the right stand upright in this one.
    fn leaning(&self, k: f32) -> Strip {
        let by = k * self.high() / self.long().max(1.0);
        let (x, y) = (by * self.along.0, by * self.along.1);
        Strip {
            at: (self.at.0 + x / 2.0, self.at.1 + y / 2.0),
            down: (self.down.0 - x, self.down.1 - y),
            ..*self
        }
    }
}

/// Buttons and tabs that touch each other are found as one line (and read as one word): cut
/// where the edge of a box runs through the line. A place found is higher than its print (long
/// lines by a quarter only): an edge goes through all of it, a stroke of a letter does not.
fn boxes_apart(strips: Vec<Strip>, g: &crate::page::Gray) -> Vec<Strip> {
    let mut out = Vec::new();
    for s in strips {
        let (x, w, h) = (s.at.0, s.along.0, s.down.1);
        let level = s.along.1.abs() <= 0.02 * w && s.down.0.abs() <= 0.05 * h && w > 0.0;
        let top = (s.at.1 - 0.05 * h).max(0.0) as usize;
        let end = (s.at.1 + s.along.1.max(0.0) + 1.05 * h) as usize;
        if !level || end >= g.h || h < 8.0 {
            out.push(s);
            continue;
        }
        let across = (x.max(0.0) as usize, (x + w) as usize);
        let mut cut = g.edges(across, (top, end));
        // the side of a button is not higher than the place either: its top and bottom go on
        let (mid, part) = (s.at.1 + 0.5 * h, 0.38 * h);
        for c in g.edges(across, ((mid - part) as usize, (mid + part) as usize)) {
            if g.is_side(c as usize, mid as usize, (0.8 * h) as usize) {
                cut.push(c);
            }
        }
        cut.sort_by(f32::total_cmp);
        // what is left of a letter's height at an end is the margin around the print
        let mut from = x;
        let mut ends: Vec<f32> = cut.into_iter().filter(|c| *c > x + 0.4 * h).collect();
        ends.retain(|c| *c < x + w - 0.4 * h);
        ends.push(x + w);
        for to in ends {
            if to - from > 0.4 * h {
                out.push(Strip {
                    at: (from, s.at.1 + s.along.1 * (from - x) / w),
                    along: (to - from, s.along.1 * (to - from) / w),
                    down: s.down,
                });
            }
            from = to + 1.0;
        }
    }
    out
}

/// How far the letters of a line lean to the right, as a part of their height (Vinciarelli and
/// Luettin 2001: upright strokes fill their column without a gap). `x`: the line as `tensor`
/// gives it.
fn lean(x: &NdTensor<f32, 4>) -> f32 {
    let [_, _, h, w] = x.shape();
    let v: Vec<f32> = (0..h * w).map(|i| x[[0, 1, i / w, i % w]]).collect();
    let mut sorted = v.clone();
    sorted.sort_by(f32::total_cmp);
    let (ink, paper) = (sorted[v.len() / 50], sorted[v.len() / 2]);
    // white print on a dark ground does not say more ink than paper here: left as it is
    let dark = |i: usize| v[i] < (ink + paper) / 2.0;
    if paper - ink < 0.2 {
        return 0.0;
    }
    let score = |k: f32| {
        let mut col = vec![(0usize, usize::MAX, 0usize); w];
        for y in 0..h {
            let by = k * (h as f32 / 2.0 - y as f32);
            for (u, c) in col.iter_mut().enumerate() {
                let from = u as f32 + by;
                if from >= 0.0 && (from as usize) < w && dark(y * w + from as usize) {
                    *c = (c.0 + 1, c.1.min(y), y);
                }
            }
        }
        // whole strokes of some length only
        let whole = |c: &(usize, usize, usize)| c.0 > h / 6 && c.0 == c.2 + 1 - c.1;
        let all = col.iter().filter(|c| whole(c));
        all.map(|c| (c.0 * c.0) as f32).sum::<f32>()
    };
    let best = (-12..=12)
        .map(|i| i as f32 * 0.05)
        .map(|k| (score(k), k))
        .fold(
            (score(0.0) * 1.1, 0.0),
            |a, b| if b.0 > a.0 { b } else { a },
        );
    best.1
}

/// Takes the ruled lines of a table off the ink of a line, which else join its letters: above
/// and below them strokes much longer than a letter, between them those from edge to edge.
fn without_rules(dark: &mut [bool], w: usize) {
    let h = dark.len() / w;
    for y in (0..h / 4).chain(h - h / 4..h) {
        let mut u = 0;
        while u < w {
            let to = (u..w).find(|&k| !dark[y * w + k]).unwrap_or(w);
            if to - u > (3 * h / 2).min(9 * w / 10) {
                dark[y * w + u..y * w + to].fill(false);
            }
            u = to.max(u) + 1;
        }
    }
    for u in 0..w {
        let on = (h / 4..h - h / 4).all(|y| dark[y * w + u]);
        if on && (dark[u] || dark[(h - 1) * w + u]) {
            (0..h).for_each(|y| dark[y * w + u] = false);
        }
    }
}

/// The ink of a line letter by letter, from the left: pieces above each other or close
/// together are one letter. Without the ruled lines and what hangs in from the lines of print
/// above and below, which join its letters.
fn letters(x: &NdTensor<f32, 4>) -> Vec<Letter> {
    let (h, w) = (x.shape()[2], x.shape()[3]);
    let mut dark = darkness(x);
    without_rules(&mut dark, w);
    // from the middle up and down as far as there is ink, at least half the height
    let empty = |y: usize| dark[y * w..(y + 1) * w].iter().filter(|d| **d).count() <= w / 100;
    let least = h / 5;
    let top = (0..h / 2 - least).rev().find(|&y| empty(y));
    let bottom = (h / 2 + least..h).find(|&y| empty(y));
    dark[..top.unwrap_or(0) * w].fill(false);
    dark[bottom.unwrap_or(h) * w..].fill(false);
    in_order(pieces(&dark, w, 0, w))
}

fn in_order(mut parts: Letter) -> Vec<Letter> {
    let wide = |p: &[(f32, f32)]| span(p.iter().map(|p| p.0));
    parts.sort_by(|a, b| wide(a).0.total_cmp(&wide(b).0));
    let mut letters: Vec<Letter> = Vec::new();
    let mut to = f32::MIN;
    for p in parts {
        let (l, r) = wide(&p);
        match letters.last_mut() {
            Some(last) if l <= to => last.push(p),
            _ => letters.push(vec![p]),
        }
        to = to.max(r);
    }
    letters
}

/// How the ink of a letter is spread over its own box, SIDE by SIDE, less the mean and at
/// length one. None: too small.
fn spread(l: &Letter) -> Option<Vec<f32>> {
    let all = || l.iter().flatten();
    let ((l0, r), (t, b)) = (span(all().map(|p| p.0)), span(all().map(|p| p.1)));
    let (w, h) = (r - l0 + 1.0, b - t + 1.0);
    if w < 6.0 || h < 6.0 {
        return None;
    }
    let mut on = vec![0.0; SIDE * SIDE];
    // the cells a dot lies in, with its share in each
    let cells = |at: f32, k: f32| {
        let (a, b) = (at * k, (at + 1.0) * k);
        let last = (b.ceil() as usize).min(SIDE);
        (a as usize..last).map(move |c| (c, (b.min(c as f32 + 1.0) - a.max(c as f32)).max(0.0)))
    };
    for p in all() {
        for (v, a) in cells(p.1 - t, SIDE as f32 / h) {
            for (u, b) in cells(p.0 - l0, SIDE as f32 / w) {
                on[v * SIDE + u] += a * b;
            }
        }
    }
    Some(at_length_one(on))
}

fn at_length_one(mut v: Vec<f32>) -> Vec<f32> {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    v.iter_mut().for_each(|a| *a -= mean);
    let long = v.iter().map(|a| a * a).sum::<f32>().sqrt().max(1e-6);
    v.iter_mut().for_each(|a| *a /= long);
    v
}

/// How much two letters look alike (`spread`; 1: the same).
fn alike(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// How much a letter looks like the ゑ of the four prints in WE (1: the same). Of 6,670 letters
/// and signs in five sizes none but ゑ came over 0.6; ゑ in a print not among them 0.58 to 0.7.
fn like_we(l: &Letter) -> f32 {
    static PRINTS: LazyLock<Vec<Vec<f32>>> = LazyLock::new(|| {
        let of = |p: &&str| at_length_one(p.bytes().map(|b| f32::from(b - b'0')).collect());
        WE.iter().map(of).collect()
    });
    let Some(own) = spread(l) else { return 0.0 };
    PRINTS.iter().map(|p| alike(p, &own)).fold(0.0, f32::max)
}

/// Whether a letter is a 0 between numbers: one closed line around nothing, higher than wide.
fn is_zero(l: &Letter) -> bool {
    let [p] = l.as_slice() else { return false };
    let ((l, r), (t, b)) = (span(p.iter().map(|p| p.0)), span(p.iter().map(|p| p.1)));
    let (a, c) = ((r - l) / 2.0, (b - t) / 2.0);
    a >= 3.0 && (0.3..0.95).contains(&(a / c)) && is_closed(p, (0.25, 0.5))
}

/// Where the letters of a number that were read twice as one are to go: `read` (is it a 0?)
/// against the `ink` (does it look like one?), one or two more. Only a 0 can be more, and all
/// the others must fit.
fn more_zeros(read: &[bool], ink: &[bool]) -> Option<Vec<usize>> {
    let mut more = Vec::new();
    let mut i = 0;
    for (k, &zero) in ink.iter().enumerate() {
        if read.get(i) == Some(&zero) {
            i += 1;
        } else if zero {
            more.push(k);
        } else {
            return None;
        }
    }
    (i == read.len() && (1..=2).contains(&more.len())).then_some(more)
}

/// Where there is ink in the line `x`, row by row.
fn darkness(x: &NdTensor<f32, 4>) -> Vec<bool> {
    let [_, _, h, w] = x.shape();
    let v: Vec<f32> = (0..h * w).map(|i| x[[0, 1, i / w, i % w]]).collect();
    let mut sorted = v.clone();
    sorted.sort_by(f32::total_cmp);
    let limit = (sorted[v.len() / 50] + sorted[v.len() / 2]) / 2.0;
    v.iter().map(|v| *v < limit).collect()
}

/// The connected pieces of ink whose middle is within `reach` columns of the place `at` (0 to
/// 1) of the line `x`, as columns and rows; with the distance.
fn ink(x: &NdTensor<f32, 4>, at: f32, reach: usize) -> Vec<(f32, Vec<(f32, f32)>)> {
    let w = x.shape()[3];
    let mid = ((at * w as f32) as usize).min(w - 1);
    let found = pieces(
        &darkness(x),
        w,
        mid.saturating_sub(reach),
        (mid + reach + 1).min(w),
    );
    let far = |p: &Vec<(f32, f32)>| {
        let (l, r) = span(p.iter().map(|p| p.0));
        ((l + r) / 2.0 - mid as f32).abs()
    };
    let mut out: Vec<_> = found.into_iter().map(|p| (far(&p), p)).collect();
    out.retain(|p| p.0 <= reach as f32);
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The connected pieces of ink that reach into the columns `from..to`.
fn pieces(dark: &[bool], w: usize, from: usize, to: usize) -> Letter {
    let h = dark.len() / w;
    let mut seen = vec![false; dark.len()];
    let mut out = Vec::new();
    for start in from..to {
        for top in 0..h {
            if seen[top * w + start] || !dark[top * w + start] {
                continue;
            }
            seen[top * w + start] = true;
            let mut open = vec![(start, top)];
            let mut all = Vec::new();
            while let Some((u, y)) = open.pop() {
                all.push((u as f32, y as f32));
                for y in y.saturating_sub(1)..(y + 2).min(h) {
                    for u in u.saturating_sub(1)..(u + 2).min(w) {
                        if !seen[y * w + u] && dark[y * w + u] {
                            seen[y * w + u] = true;
                            open.push((u, y));
                        }
                    }
                }
            }
            out.push(all);
        }
    }
    out
}

fn is_digit(t: &str) -> bool {
    t.len() == 1 && t.as_bytes()[0].is_ascii_digit()
}

/// A closed line around nothing, about as wide as high.
fn is_ring(p: &[(f32, f32)]) -> bool {
    let ((l, r), (t, b)) = (span(p.iter().map(|p| p.0)), span(p.iter().map(|p| p.1)));
    let (a, c) = ((r - l) / 2.0, (b - t) / 2.0);
    a >= 3.0 && c >= 3.0 && (0.7..1.4).contains(&(a / c)) && is_closed(p, (0.5, 0.5))
}

/// A closed line around nothing: no ink in the part `free` of its middle (across, down).
fn is_closed(p: &[(f32, f32)], free: (f32, f32)) -> bool {
    let ((l, r), (t, b)) = (span(p.iter().map(|p| p.0)), span(p.iter().map(|p| p.1)));
    let (a, c) = ((r - l) / 2.0, (b - t) / 2.0);
    let mut around = [false; 12];
    let mut inside = 0;
    for q in p {
        let (u, v) = ((q.0 - l) / a - 1.0, (q.1 - t) / c - 1.0);
        inside += ((u / free.0).hypot(v / free.1) < 1.0) as usize;
        around[((v.atan2(u) / std::f32::consts::TAU + 0.5) * 11.99) as usize] = true;
    }
    inside == 0 && around.iter().all(|&a| a)
}

fn span(v: impl Iterator<Item = f32>) -> (f32, f32) {
    v.fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x)))
}

/// How far the letter near the place `at` of the line `x` leans to the right, as a part of
/// its height, by the spread of its ink. `thin`: it must be a single stroke. None: nothing of
/// the height of a letter there.
fn slant(x: &NdTensor<f32, 4>, at: f32, thin: bool) -> Option<f32> {
    let h = x.shape()[2];
    ink(x, at, h / 3).into_iter().find_map(|(_, all)| {
        let n = all.len() as f32;
        let (t, b) = span(all.iter().map(|p| p.1));
        let high = b - t + 1.0;
        if high < 0.4 * h as f32 || thin && n / high > 0.2 * h as f32 {
            return None;
        }
        let sum = |f: &dyn Fn(&(f32, f32)) -> f32| all.iter().map(f).sum::<f32>();
        let (mx, my) = (sum(&|p| p.0) / n, sum(&|p| p.1) / n);
        let across = sum(&|p| (p.0 - mx) * (p.1 - my));
        Some(-across / sum(&|p| (p.1 - my).powi(2)))
    })
}

/// How wide the letter near the place `at` is, as a part of the height of the line. `bar`: a
/// lying stroke; else something of the height of a letter.
fn width(x: &NdTensor<f32, 4>, at: f32, bar: bool) -> Option<f32> {
    let h = x.shape()[2] as f32;
    ink(x, at, h as usize / 2).into_iter().find_map(|(_, all)| {
        let ((l, r), (t, b)) = (span(all.iter().map(|p| p.0)), span(all.iter().map(|p| p.1)));
        let (wide, high) = (r - l + 1.0, b - t + 1.0);
        let fits = if bar {
            wide > 2.0 * high && wide > 0.1 * h
        } else {
            high > 0.4 * h
        };
        fits.then_some(wide / h)
    })
}

/// A part of the picture as the networks want it: `w` x `h`, blue, green, red one after the
/// other.
fn tensor(
    p: &Picture,
    b: &Strip,
    w: usize,
    h: usize,
    mean: [f32; 3],
    std: [f32; 3],
) -> NdTensor<f32, 4> {
    let mut x = NdTensor::zeros([1, 3, h, w]);
    let to = |v: f32, most: usize| v.clamp(0.0, most as f32 - 1.0);
    // a smaller copy takes the mean of what falls together, or thin strokes get lost
    let nx = ((b.long() / w as f32).ceil() as usize).clamp(1, 6);
    let ny = ((b.high() / h as f32).ceil() as usize).clamp(1, 6);
    for v in 0..h {
        for u in 0..w {
            let mut sum = [0.0f32; 3];
            for q in 0..ny {
                for r in 0..nx {
                    let (a, c) = b.place(
                        (u as f32 + (r as f32 + 0.5) / nx as f32) / w as f32,
                        (v as f32 + (q as f32 + 0.5) / ny as f32) / h as f32,
                    );
                    let (a, c) = (to(a - 0.5, p.w), to(c - 0.5, p.h));
                    let (a0, c0) = (a as usize, c as usize);
                    let (a1, c1) = ((a0 + 1).min(p.w - 1), (c0 + 1).min(p.h - 1));
                    let (fa, fc) = (a.fract(), c.fract());
                    for (k, s) in sum.iter_mut().enumerate() {
                        let at = |x: usize, y: usize| p.px[4 * (y * p.w + x) + k] as f32;
                        let up = at(a0, c0) * (1.0 - fa) + at(a1, c0) * fa;
                        let low = at(a0, c1) * (1.0 - fa) + at(a1, c1) * fa;
                        *s += up * (1.0 - fc) + low * fc;
                    }
                }
            }
            for k in 0..3 {
                let s = sum[k] / (nx * ny) as f32 / 255.0;
                x[[0, k, v, u]] = (s - mean[k]) / std[k];
            }
        }
    }
    x
}

/// What two parts of a large picture share at least.
const SHARED: usize = 96;

/// From where to where the parts of a side of `all` pixels go (a multiple of 32).
fn parts(all: usize) -> Vec<(usize, usize)> {
    const PART: usize = 1280;
    if all <= PART {
        return vec![(0, all)];
    }
    let n = (all - SHARED).div_ceil(PART - SHARED);
    let at = |i: usize| (all - PART) * i / (n - 1) / 32 * 32;
    (0..n).map(|i| (at(i), at(i) + PART)).collect()
}

/// The smallest rectangle around the points, as PP-OCR cuts its lines out: the middle, the
/// direction of one side, the lengths along it and across.
fn tightest(mut p: Vec<(f32, f32)>) -> ((f32, f32), (f32, f32), f32, f32) {
    // the hull (Andrew 1979); one side of the smallest rectangle lies on one of its sides
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut hull: Vec<(f32, f32)> = Vec::new();
    for back in [false, true] {
        let from = hull.len();
        let mut add = |c: (f32, f32)| {
            while hull.len() >= from + 2 {
                let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                if (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0) > 0.0 {
                    break;
                }
                hull.pop();
            }
            hull.push(c);
        };
        if back {
            p.iter().rev().for_each(|&c| add(c));
        } else {
            p.iter().for_each(|&c| add(c));
        }
        hull.pop();
    }
    let mut best = ((0.0, 0.0), (1.0, 0.0), 0.0, 0.0);
    let mut least = f32::MAX;
    for i in 0..hull.len() {
        let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
        let n = (b.0 - a.0).hypot(b.1 - a.1);
        if n < 1e-3 {
            continue;
        }
        let d = ((b.0 - a.0) / n, (b.1 - a.1) / n);
        let (mut l, mut r, mut t, mut u) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for q in &hull {
            let (x, y) = (q.0 * d.0 + q.1 * d.1, q.1 * d.0 - q.0 * d.1);
            (l, r, t, u) = (l.min(x), r.max(x), t.min(y), u.max(y));
        }
        if (r - l) * (u - t) < least {
            least = (r - l) * (u - t);
            let (x, y) = ((l + r) / 2.0, (t + u) / 2.0);
            best = ((x * d.0 - y * d.1, x * d.1 + y * d.0), d, r - l, u - t);
        }
    }
    best
}

/// The lines from the map of places (`w` wide) where the network sees print.
fn spots(on: &[f32], w: usize, kx: f32, ky: f32) -> Vec<Strip> {
    const PRINT: f32 = 0.3;
    const SURE: f32 = 0.6;
    /// the network marks the core of a line only
    const GROW: f32 = 1.5;
    let h = on.len() / w;
    let mut seen = vec![false; on.len()];
    let mut out = Vec::new();
    for from in 0..on.len() {
        if seen[from] || on[from] <= PRINT {
            continue;
        }
        seen[from] = true;
        let mut open = vec![from];
        let (mut sum, mut n) = (0.0, 0usize);
        // the ends of every row
        let mut ends = std::collections::BTreeMap::new();
        while let Some(i) = open.pop() {
            let (x, y) = (i % w, i / w);
            let e = ends.entry(y).or_insert((x, x));
            *e = (e.0.min(x), e.1.max(x));
            sum += on[i];
            n += 1;
            for y in y.saturating_sub(1)..(y + 2).min(h) {
                for x in x.saturating_sub(1)..(x + 2).min(w) {
                    let k = y * w + x;
                    if !seen[k] && on[k] > PRINT {
                        seen[k] = true;
                        open.push(k);
                    }
                }
            }
        }
        if sum / (n as f32) < SURE {
            continue;
        }
        let mut corners = Vec::new();
        for (y, (l, r)) in ends {
            for y in [y as f32, y as f32 + 1.0] {
                corners.push((l as f32 * kx, y * ky));
                corners.push(((r + 1) as f32 * kx, y * ky));
            }
        }
        let (mid, mut d, mut bw, mut bh) = tightest(corners);
        if bw.min(bh) < 3.0 * kx.min(ky) {
            continue;
        }
        // `d` along the rows
        if d.0.abs() < d.1.abs() {
            d = (d.1, -d.0);
            (bw, bh) = (bh, bw);
        }
        if d.0 < 0.0 {
            d = (-d.0, -d.1);
        }
        let more = bw * bh * GROW / (bw + bh);
        (bw, bh) = (bw + more, bh + more);
        let (x, y) = ((d.0 * bw, d.1 * bw), (-d.1 * bh, d.0 * bh));
        let at = |u: f32, v: f32| (mid.0 + u * x.0 + v * y.0, mid.1 + u * x.1 + v * y.1);
        out.push(if bh > 1.5 * bw {
            // a vertical line lies when turned a quarter to the left
            Strip {
                at: at(0.5, -0.5),
                along: y,
                down: (-x.0, -x.1),
            }
        } else {
            Strip {
                at: at(-0.5, -0.5),
                along: x,
                down: y,
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_picture_in_parts() {
        for all in (32..=8192).step_by(32) {
            let p = parts(all);
            assert_eq!((p[0].0, p[p.len() - 1].1), (0, all));
            assert!(p.iter().all(|p| p.0 % 32 == 0 && p.1 - p.0 <= 1280));
            assert!(
                p.windows(2).all(|w| w[0].1 >= w[1].0 + SHARED),
                "{all} {p:?}"
            );
        }
    }

    #[test]
    fn signs_of_japanese_only() {
        let s = signs("PostProcess:\n  character_dict:\n  - 圧\n  - 压\n  - 畑\n  - 烟\n  - ''''\n  - '0'\n  - あ\n  - 한\nx: 1\n");
        let s: Vec<&str> = s.iter().map(|s| s.as_deref().unwrap_or("-")).collect();
        assert_eq!(
            s,
            ["-", "圧", "-", "畑", "畑", "'", "0", "あ", "-", " ", "◎", "〓"]
        );
    }

    #[test]
    fn lines_from_the_map() {
        let mut on = vec![0.0; 100 * 40];
        for y in 10..16 {
            on[y * 100 + 20..y * 100 + 80].fill(0.9);
        }
        on[35 * 100 + 5] = 0.9; // a speck
        let b = spots(&on, 100, 2.0, 2.0);
        assert_eq!(b.len(), 1);
        assert!(b[0].at.0 > 28.0 && b[0].at.0 < 36.0, "{b:?}");
        assert!(b[0].high() > 24.0 && b[0].high() < 32.0, "{b:?}");
        // one that rises to the right, by a tenth
        let mut on = vec![0.0; 100 * 40];
        for x in 10..90 {
            for y in 0..6 {
                on[(25 - x / 10 + y) * 100 + x] = 0.9;
            }
        }
        let b = spots(&on, 100, 1.0, 1.0);
        let rise = b[0].along.1 / b[0].along.0;
        assert!(b.len() == 1 && rise < -0.07 && rise > -0.13, "{b:?}");
        // a vertical one lies: from its top right corner down
        let mut on = vec![0.0; 40 * 100];
        for y in 10..80 {
            on[y * 40 + 20..y * 40 + 26].fill(0.9);
        }
        let b = spots(&on, 40, 1.0, 1.0);
        assert!(b[0].along.1 > 60.0 && b[0].at.0 > 25.0, "{b:?}");
    }

    /// The stroke of a 1 and that of a slash.
    #[test]
    fn buttons_that_touch_are_cut_apart() {
        let mut g = crate::page::Gray {
            w: 300,
            h: 60,
            px: vec![230; 300 * 60],
        };
        for y in 8..44 {
            g.px[y * 300 + 120] = 110;
        }
        for y in 20..32 {
            g.px[y * 300 + 200] = 0; // a stroke of a letter
        }
        let line = |w: f32| Strip {
            at: (40.0, 16.0),
            along: (w, 0.0),
            down: (0.0, 20.0),
        };
        let cut = boxes_apart(vec![line(200.0)], &g);
        assert_eq!(cut.len(), 2);
        assert!((cut[0].along.0 - 80.0).abs() < 3.0 && cut[1].at.0 > 119.0);
        assert_eq!(boxes_apart(vec![line(70.0)], &g).len(), 1);
        // the stroke of a letter in a place found tightly
        for y in 17..35 {
            g.px[y * 300 + 80] = 0;
        }
        assert_eq!(boxes_apart(vec![line(70.0)], &g).len(), 1);
        // two buttons not higher than the place that was found
        let mut g = crate::page::Gray {
            w: 300,
            h: 60,
            px: vec![230; 300 * 60],
        };
        for x in 30..220 {
            (g.px[14 * 300 + x], g.px[38 * 300 + x]) = (110, 110);
        }
        for y in 14..39 {
            g.px[y * 300 + 120] = 110;
        }
        let place = |x: f32| Strip {
            at: (x, 12.0),
            along: (160.0, 0.0),
            down: (0.0, 28.0),
        };
        assert_eq!(boxes_apart(vec![place(40.0)], &g).len(), 2);
    }

    #[test]
    fn strokes_and_their_lean() {
        let mut x = NdTensor::full([1, 3, 48, 200], 1.0);
        for y in 8..40 {
            for u in 0..3 {
                x[[0, 1, y, 50 + u]] = -1.0;
                x[[0, 1, y, 158 + u - y / 3]] = -1.0;
            }
        }
        assert!(slant(&x, 0.25, true).unwrap().abs() < 0.05);
        assert!((slant(&x, 0.75, true).unwrap() - 0.33).abs() < 0.06);
        assert!(slant(&x, 0.5, true).is_none());
    }

    /// A line of print: the letters side by side, four dots for each of their own, 48 high.
    fn line_of(letters: &[Vec<&str>], top: usize) -> NdTensor<f32, 4> {
        let wide: usize = letters.iter().map(|l| l[0].len() + 3).sum();
        let (w, mut from) = (wide * 2, 2);
        let mut x = NdTensor::<f32, 4>::full([1, 3, HIGH, w], 1.0);
        for l in letters {
            for (y, row) in l.iter().enumerate() {
                for (u, _) in row.bytes().enumerate().filter(|b| b.1 == b'#') {
                    for d in 0..4 {
                        let (y, u) = (top + 2 * y + d / 2, 2 * (from + u) + d % 2);
                        (0..3).for_each(|c| x[[0, c, y, u]] = -1.0);
                    }
                }
            }
            from += l[0].len() + 3;
        }
        x
    }

    #[test]
    fn an_old_kana_by_its_shape() {
        let print = |p: &str| -> Vec<String> {
            let row = |r: &[u8]| {
                r.iter()
                    .map(|b| if *b > b'4' { '#' } else { '.' })
                    .collect()
            };
            p.as_bytes().chunks(SIDE).map(row).collect()
        };
        let we = print(WE[0]);
        let we: Vec<&str> = we.iter().map(String::as_str).collect();
        let mut turned = we.clone();
        turned.reverse();
        let mut x = line_of(&[we, turned], 12);
        // a ruled line above, which joins nothing
        (0..x.shape()[3]).for_each(|u| x[[0, 1, 2, u]] = -1.0);
        let found = letters(&x);
        assert_eq!(found.len(), 2);
        assert!(like_we(&found[0]) > 0.7, "{}", like_we(&found[0]));
        assert!(like_we(&found[1]) < 0.4, "{}", like_we(&found[1]));
    }

    #[test]
    fn zeros_side_by_side() {
        // 180 read as 18, 200 as 20, 1000 as 10
        assert_eq!(
            more_zeros(&[false, false], &[false, false, true]),
            Some(vec![2])
        );
        assert_eq!(
            more_zeros(&[false, true], &[false, true, true]),
            Some(vec![2])
        );
        assert_eq!(
            more_zeros(&[false, true], &[false, true, true, true]),
            Some(vec![2, 3])
        );
        // as many as were read; another number more; one that does not fit; too many
        assert_eq!(more_zeros(&[false, true], &[false, true]), None);
        assert_eq!(more_zeros(&[false], &[false, false]), None);
        assert_eq!(more_zeros(&[true, false], &[false, true, true]), None);
        assert_eq!(more_zeros(&[false], &[false, true, true, true]), None);
    }

    /// With the downloaded files (MAGI_PPOCR) and pictures (MAGI_BGRA: width, height, pixels).
    #[test]
    fn kanji_by_the_sentence() {
        let Some(usual) = crate::lookalike::usual() else {
            return;
        };
        let put = |t: &str, k: usize, c: char| {
            let t: Vec<char> = t.chars().collect();
            best_kanji(usual, &t, k, &[(c, -1.0)])
        };
        assert_eq!(put("車椅子で遇ごす。", 4, '過'), Some('過'));
        assert_eq!(put("車椅子で過ごす。", 4, '遇'), None);
        // the other side, another number, a kana, next to a lost letter
        assert_eq!(put("右の膝が痛い。", 0, '左'), None);
        assert_eq!(put("二回目です。", 0, '三'), None);
        assert_eq!(put("食べまレた。", 3, 'し'), None);
        assert_eq!(put("椅子で遇〓す。", 3, '過'), None);
        let name = |t: &str, k: usize| in_a_name(&t.chars().collect::<Vec<_>>(), k);
        assert!(name("桶口 様は起きた。", 0) && name("鈴木一郎さんを移す", 1));
        assert!(name("桶口　志津江", 0) && name("夜勤の塙に引き継いだ。", 3));
        let term = |t: &str, k: usize, c: char| makes_term(&t.chars().collect::<Vec<_>>(), k, c);
        assert!(term("片麻德", 2, '痺') && term("健廁の腕", 1, '側') && !term("桶口 様", 0, '樋'));
        assert_eq!(put("患側の腕", 0, '健'), None);
        assert!(!name("車椅子で遇ごす。", 4) && !name("事椅子に移る鈴木さん", 0));
    }

    #[test]
    #[ignore]
    fn reads() {
        let r = Reader::load(Path::new(&std::env::var("MAGI_PPOCR").unwrap())).unwrap();
        for f in std::fs::read_dir(std::env::var("MAGI_BGRA").unwrap()).unwrap() {
            let f = f.unwrap().path();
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
            let shown = p;
            let form = std::sync::Arc::new(crate::form::Form::new(&shown));
            let p = form.without_ticks(&shown);
            let print = std::fs::read_to_string(f.with_extension("print"));
            let print = print.ok().and_then(|t| t.trim().parse().ok());
            r.read(&p, print).unwrap();
            let t = std::time::Instant::now();
            r.lines(&p, print).unwrap();
            let find = t.elapsed().as_millis();
            let t = std::time::Instant::now();
            let (mut read, other) = r.read(&p, print).unwrap();
            read.form = form.clone();
            read.cut_at_edges(&p.gray());
            let ms = t.elapsed().as_millis();
            // as `ui::ocr` does it
            let h = read.level_height();
            let r = 8.max((1.1 * h) as usize);
            let flat = p.gray().dark_on_light(r).flat(r).evened(r);
            let (rules, tables) = crate::page::grids(&flat, &p, h);
            let mut page = crate::page::compose_form(&read, &rules, &tables);
            page.compare(&other, true);
            page.by_neighbours();
            page.marks();
            let high = read.letter_height();
            let clear = p.gray().flat(8.max(high as usize));
            let left = crate::page::unread(&clear, &page.shown(&read)).len();
            let text = page.text();
            let want = std::fs::read_to_string(f.with_extension("txt")).unwrap();
            let share = crate::page::share_right(&text, want.split_once('\n').unwrap().1);
            println!(
                "PP {} {share}% {ms} ms ({find} to find the lines) {:?} {text:?} unread {left} ticks {}",
                f.file_stem().unwrap().to_string_lossy(),
                page.doubts(),
                form.ticks.len()
            );
        }
    }
}
