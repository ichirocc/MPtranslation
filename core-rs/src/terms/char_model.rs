//! How usual a run of characters is: Japanese character n-grams of up to four, for choosing between words that sound
//! alike (清拭 and 正式) by the sentence around them. The file is made by ColabMagi asr/ja_context.py from open web text,
//! everyday conversation and staff-style sentences; only probabilities are kept, no sentence.
use std::collections::HashMap;

const MAGIC: &[u8] = b"MJCM1\0\0\0";
const UNKNOWN: u16 = 0;
const BEGIN: u16 = 1;
const END: u16 = 2;

/// increasing numbers, near one another: every sixteenth is kept whole, the others as the way from there (they are a
/// third of the memory otherwise)
#[derive(Default)]
struct Rising {
    whole: Vec<u32>,
    beyond: Vec<u16>,
    last: u32,
}

impl Rising {
    /// None: further from the last whole one than can be kept
    fn push(&mut self, x: u32) -> Option<()> {
        if self.beyond.len().is_multiple_of(16) {
            self.whole.push(x);
        }
        self.beyond
            .push((x - self.whole[self.whole.len() - 1]).try_into().ok()?);
        self.last = x;
        Some(())
    }
    fn at(&self, i: usize) -> usize {
        self.whole[i / 16] as usize + self.beyond[i] as usize
    }
}

/// the n-grams of one length, sorted: the children of entry `p` of the length before are `begin[p]..begin[p + 1]`
struct Level {
    begin: Rising,
    last: Vec<u16>,
    prob: Vec<u8>,
    back: Vec<u8>,
    prob_of: Vec<f32>,
    back_of: Vec<f32>,
}

impl Level {
    fn child(&self, parent: usize, c: u16) -> Option<usize> {
        let (a, z) = (self.begin.at(parent), self.begin.at(parent + 1));
        self.last[a..z].binary_search(&c).ok().map(|i| a + i)
    }
}

/// full-width signs and letters are the same as the narrow ones
pub(crate) fn narrow(c: char) -> char {
    if ('\u{ff01}'..='\u{ff5e}').contains(&c) {
        char::from_u32(c as u32 - 0xfee0).unwrap_or(c)
    } else {
        c
    }
}

pub struct CharModel {
    ids: HashMap<char, u16>,
    single: Vec<(f32, f32)>,
    levels: Vec<Level>,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u32s(&mut self, n: usize) -> Option<Vec<u32>> {
        Some(
            self.take(4 * n)?
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
        )
    }
    fn f32s(&mut self, n: usize) -> Option<Vec<f32>> {
        Some(self.u32s(n)?.into_iter().map(f32::from_bits).collect())
    }
}

impl CharModel {
    pub fn read(data: &[u8]) -> Option<CharModel> {
        let mut b = Bytes(data);
        if b.take(MAGIC.len())? != MAGIC {
            return None;
        }
        let count: Vec<usize> = b.u32s(4)?.into_iter().map(|x| x as usize).collect();
        if count[0] < 3 || count[0] > u16::MAX as usize {
            return None;
        }
        let ids = b
            .u32s(count[0])?
            .into_iter()
            .enumerate()
            .skip(3)
            .filter_map(|(i, c)| Some((char::from_u32(c)?, i as u16)))
            .collect();
        let single = b
            .f32s(2 * count[0])?
            .chunks_exact(2)
            .map(|x| (x[0], x[1]))
            .collect();
        let mut levels = Vec::new();
        for k in 1..4 {
            // how many children each entry of the length before has, seven bits a byte
            let n = b.u32s(1)?[0] as usize;
            let (mut begin, mut v, mut shift) = (Rising::default(), 0u32, 0);
            begin.push(0);
            for &x in b.take(n)? {
                v |= ((x & 127) as u32).checked_shl(shift)?;
                shift += 7;
                if x < 128 {
                    begin.push(begin.last.checked_add(v)?)?;
                    (v, shift) = (0, 0);
                }
            }
            if begin.beyond.len() != count[k - 1] + 1 || begin.last as usize != count[k] {
                return None;
            }
            let last = b
                .take(2 * count[k])?
                .chunks_exact(2)
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect();
            let (prob_of, prob) = (b.f32s(256)?, b.take(count[k])?.to_vec());
            let (back_of, back) = if k < 3 {
                (b.f32s(256)?, b.take(count[k])?.to_vec())
            } else {
                (vec![], vec![])
            };
            levels.push(Level {
                begin,
                last,
                prob,
                back,
                prob_of,
                back_of,
            });
        }
        Some(CharModel {
            ids,
            single,
            levels,
        })
    }

    /// the entry of a run of one to three characters: (length - 1, index)
    fn entry(&self, run: &[u16]) -> Option<usize> {
        run[1..]
            .iter()
            .zip(&self.levels)
            .try_fold(run[0] as usize, |at, (&c, l)| l.child(at, c))
    }

    /// log10 of the probability of `c` after the last characters `before` (at most three)
    fn next(&self, before: &[u16], c: u16) -> f32 {
        let mut lost = 0.0;
        for a in 0..before.len() {
            let (run, k) = (&before[a..], before.len() - a);
            let Some(at) = self.entry(run) else { continue };
            let l = &self.levels[k - 1];
            if let Some(i) = l.child(at, c) {
                return lost + l.prob_of[l.prob[i] as usize];
            }
            lost += if k == 1 {
                self.single[at].1
            } else {
                let l = &self.levels[k - 2];
                l.back_of[l.back[at] as usize]
            };
        }
        lost + self.single[c as usize].0
    }

    fn id(&self, c: char) -> u16 {
        self.ids.get(&narrow(c)).copied().unwrap_or(UNKNOWN)
    }

    /// log10 of the probability of the characters from `from` on, each after those before it
    fn sum(&self, run: &[u16], from: usize) -> f32 {
        (from..run.len())
            .map(|i| self.next(&run[i.saturating_sub(3)..i], run[i]))
            .sum()
    }

    /// natural logarithm of the probability of a whole sentence; spaces are not counted
    pub fn score(&self, text: impl Iterator<Item = char>) -> f32 {
        let mut run = vec![BEGIN];
        run.extend(text.filter(|c| !c.is_whitespace()).map(|c| self.id(c)));
        run.push(END);
        self.sum(&run, 1) * std::f32::consts::LN_10
    }

    /// a sentence, to ask what a change in it would do
    pub fn sentence(&self, text: &[char]) -> Sentence<'_> {
        let (mut run, mut at) = (vec![BEGIN], Vec::with_capacity(text.len() + 1));
        for &c in text {
            at.push(run.len());
            if !c.is_whitespace() {
                run.push(self.id(c));
            }
        }
        at.push(run.len());
        run.push(END);
        Sentence {
            model: self,
            run,
            at,
        }
    }
}

pub struct Sentence<'a> {
    model: &'a CharModel,
    run: Vec<u16>,
    at: Vec<usize>,
}

impl Sentence<'_> {
    /// how much more probable (natural logarithm) the sentence is with `put` in the place of its characters `a..z`
    pub fn with(&self, a: usize, z: usize, put: &[char]) -> f32 {
        // only the characters put in and the three after them stand in a new neighbourhood
        let (from, to) = (self.at[a], self.at[z]);
        let (before, after) = (
            &self.run[from.saturating_sub(3)..from],
            &self.run[to..(to + 3).min(self.run.len())],
        );
        let old = [before, &self.run[from..to], after].concat();
        let mut new = before.to_vec();
        new.extend(
            put.iter()
                .filter(|c| !c.is_whitespace())
                .map(|&c| self.model.id(c)),
        );
        new.extend(after);
        (self.model.sum(&new, before.len()) - self.model.sum(&old, before.len()))
            * std::f32::consts::LN_10
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// each character by itself with its log10 probability, no runs; any other character -3
    pub(crate) fn singles(chars: &[(char, f32)]) -> CharModel {
        CharModel::read(&singles_file(chars)).unwrap()
    }

    pub(crate) fn singles_file(chars: &[(char, f32)]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        let n = chars.len() as u32 + 3;
        for n in [n, 0, 0, 0] {
            b.extend(n.to_le_bytes());
        }
        for c in [0u32; 3]
            .into_iter()
            .chain(chars.iter().map(|c| c.0 as u32))
        {
            b.extend(c.to_le_bytes());
        }
        for p in [-3.0, 0.0, 0.0]
            .into_iter()
            .chain(chars.iter().map(|c| c.1))
        {
            b.extend(p.to_le_bytes());
            b.extend(0f32.to_le_bytes());
        }
        // no children for any of them, and two 256-number tables (one for the longest) that nothing refers to
        for (parents, tables) in [(n, 2), (0, 2), (0, 1)] {
            b.extend(parents.to_le_bytes());
            b.extend(vec![0u8; parents as usize + 1024 * tables]);
        }
        b
    }

    /// 清拭 is usual, 正拭 is not; the runs of three and four characters are empty
    fn small() -> Vec<u8> {
        let words = [0u32, 0, 0, '拭' as u32, '正' as u32, '清' as u32];
        let single: [(f32, f32); 6] = [
            (-3.0, 0.0),
            (0.0, -0.5),
            (-1.0, 0.0),
            (-2.0, -0.25),
            (-1.0, -0.125),
            (-2.0, -0.375),
        ];
        let mut b = MAGIC.to_vec();
        for n in [6u32, 3, 0, 0] {
            b.extend(n.to_le_bytes());
        }
        for w in words {
            b.extend(w.to_le_bytes());
        }
        for (p, k) in single {
            b.extend(p.to_le_bytes());
            b.extend(k.to_le_bytes());
        }
        let table = |v: &[f32]| -> Vec<u8> {
            (0..256)
                .flat_map(|i| v.get(i).copied().unwrap_or(0.0).to_le_bytes())
                .collect()
        };
        // <s> 清, 拭 </s>, 清 拭
        b.extend(6u32.to_le_bytes());
        b.extend([0u8, 1, 0, 1, 0, 1]);
        for c in [5u16, 2, 3] {
            b.extend(c.to_le_bytes());
        }
        b.extend(table(&[-0.5, -0.25]));
        b.extend([0u8, 1, 1]);
        b.extend(table(&[0.0]));
        b.extend([0u8, 0, 0]);
        // no run of three (three entries before it), none of four
        b.extend(3u32.to_le_bytes());
        b.extend([0u8; 3]);
        b.extend(table(&[]));
        b.extend(table(&[]));
        b.extend(0u32.to_le_bytes());
        b.extend(table(&[]));
        b
    }

    #[test]
    fn scores() {
        let m = CharModel::read(&small()).unwrap();
        let s = |t: &str| m.score(t.chars()) / std::f32::consts::LN_10;
        // <s>→清 -0.5, 清→拭 -0.25, 拭→</s> -0.25
        assert!((s("清拭") + 1.0).abs() < 1e-5, "{}", s("清拭"));
        // <s> does not know 正: its back-off -0.5 and -1; 正→拭 -0.125 and -2; 拭→</s> -0.25
        assert!((s("正拭") + 3.875).abs() < 1e-5, "{}", s("正拭"));
        // spaces are not counted, an unknown character costs -3
        assert_eq!(s("清 拭"), s("清拭"));
        assert!(s("清鼓拭") < s("清拭") - 3.0);
    }

    #[test]
    fn a_change_in_a_sentence() {
        let m = CharModel::read(&small()).unwrap();
        let t: Vec<char> = "正 拭清拭正清".chars().collect();
        for (a, z, put) in [
            (0, 1, "清"),
            (0, 3, "清拭"),
            (2, 3, ""),
            (4, 7, "拭"),
            (6, 7, "清 拭"),
            (0, 7, "拭"),
            (3, 3, "清"),
        ] {
            let whole: String = t[..a]
                .iter()
                .chain(put.chars().collect::<Vec<_>>().iter())
                .chain(&t[z..])
                .collect();
            let want = m.score(whole.chars()) - m.score(t.iter().copied());
            let got = m.sentence(&t).with(a, z, &put.chars().collect::<Vec<_>>());
            assert!((want - got).abs() < 1e-4, "{a}..{z} {put}: {want} {got}");
        }
    }

    #[test]
    fn rising_numbers() {
        let (mut r, all) = (
            Rising::default(),
            (0..100u32).map(|i| i * i * 7).collect::<Vec<_>>(),
        );
        for &x in &all {
            r.push(x).unwrap();
        }
        assert!((0..100).all(|i| r.at(i) == all[i] as usize) && r.last == all[99]);
        // the 101st goes by the 97th
        assert!(r.push(all[96] + 65_536).is_none());
    }

    #[test]
    fn a_broken_file_is_refused() {
        let b = small();
        assert!(CharModel::read(&b[..b.len() - 1]).is_none());
        assert!(CharModel::read(b"something else").is_none());
        assert!(CharModel::read(&[]).is_none());
    }
}
