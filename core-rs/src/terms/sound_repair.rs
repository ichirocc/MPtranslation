//! Care terms written as another word of the same, or nearly the same, sound (体交 as 太鼓, 整容 as 静養, 誤嚥 as ご縁):
//! put right after the decoding. A bonus while decoding cannot do it: the transducer has already chosen the everyday
//! word at its first piece, and some terms have a character the model's vocabulary lacks (褥瘡, 誤嚥, 麻痺). A term takes
//! the place of what was written only when two witnesses agree:
//!  1. the model: the best CTC alignment of the term anywhere in the part, as the difference in log probability from
//!     the greedy CTC path over the same frames (0: the model's own choice; a term that was really said and lost to a
//!     homophone -5 .. -20, unrelated words below -25);
//!  2. the sound: the distance between the term's reading and the nearest reading of the characters written at those
//!     frames (readings: core/data/kanji_yomi.tsv, from KANJIDIC2, CC BY-SA 4.0), per phoneme of the term.
//!
//! difference + the term's allowance - LAMBDA * distance >= THETA; an everyday word of the guard list, or a piece of one,
//! gives way only above STRONG, without the allowance, and anything else of the very sound of the term gets SAME. What follows can tell the two apart (正式します is never said, 清拭します is): the
//! cue table lifts the guard and adds CUE. Terms and names already written are never touched. With the setting
//! parakeetSentenceTerms, sentence_repair.rs decides instead of this sum, from more witnesses.

use std::collections::{HashMap, HashSet};

pub(crate) const THETA: f32 = -16.0;
pub(crate) const LAMBDA: f32 = 20.0;
pub(crate) const STRONG: f32 = -6.0;
pub(crate) const CUE: f32 = 6.0;
/// added when something that is no everyday word (調布材) has the very sound of the term, at most VERY_NEAR off
pub(crate) const SAME: f32 = 3.0;
pub(crate) const VERY_NEAR: f32 = 0.08;
/// the farthest sound accepted, per phoneme
pub(crate) const FAR: f32 = 0.3;
/// and for a single character (整) or hiragana alone (がす), mostly a piece of another word
const ONE: f32 = 0.1;
/// frames (80 ms) a character may stand outside the alignment: the transducer writes a piece later than the CTC head
const SLACK: usize = 4;
/// characters of the longest word of the guard list
const LONGEST: usize = 6;
/// a term of fewer sounds (座位, 臥位) is too near to too many everyday words for its sound alone
const SHORT: usize = 4;

pub(crate) struct Term {
    pub word: String,
    /// its reading in kana
    pub kana: String,
    pub sound: Vec<u8>,
    pub allowance: f32,
    /// a further reading of a term above it, or one of fewer than SHORT sounds: only the repair by the sentence uses it
    pub later: bool,
    /// spellings to align (a term with a character outside the vocabulary: with kana in its place) and their pieces
    forms: Vec<(String, Vec<usize>)>,
}

#[derive(Debug, Clone)]
pub struct Fix {
    pub from: String,
    pub to: String,
    pub gap: f32,
    pub distance: f32,
    /// the place was found by the sounds read (sentence_repair.rs), not by the characters the model believed in
    pub read: bool,
}

/// a term that could stand for the written characters `from..to`
pub(crate) struct Candidate {
    pub term: usize,
    pub from: usize,
    pub to: usize,
    pub gap: f32,
    pub distance: f32,
}

/// a repair to be made: how sure, the term, the characters it takes the place of
pub(crate) struct Found {
    pub sure: f32,
    pub term: usize,
    pub from: usize,
    pub to: usize,
    pub fix: Fix,
}

pub struct SoundTerms {
    pub(crate) terms: Vec<Term>,
    readings: HashMap<char, Vec<Vec<u8>>>,
    guard: HashSet<String>,
    /// kanji with hiragana (日だまり荘) count as a spelling when they have the very sound of the term (my_words.rs)
    pub(crate) mixed: bool,
    /// words that are not kept as they stand when written (my_words.rs: the family names of the tables)
    pub(crate) unkept: std::collections::HashSet<String>,
    /// (written, term): what stands right after it when the term was said
    cues: HashMap<(String, String), Vec<String>>,
}

/// a character of a piece as it is shown: the word mark is a space
fn shown(c: char) -> char {
    if c == '\u{2581}' {
        ' '
    } else {
        c
    }
}
fn is_kana(c: char) -> bool {
    ('ぁ'..='ゖ').contains(&c) || ('ァ'..='ー').contains(&c)
}
pub(crate) fn is_small(c: char) -> bool {
    matches!(
        c,
        'ゃ' | 'ゅ'
            | 'ょ'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ー'
    )
}

/// whether `a..z` begins or ends inside a word in katakana (マイ in サツマイモ, once written サツ麻痺モ): such a word is
/// not a term with something around it
fn cuts_katakana(text: &[char], a: usize, z: usize) -> bool {
    let katakana = |i: usize| matches!(text[i], 'ァ'..='ヺ' | 'ー');
    [a, z]
        .into_iter()
        .any(|b| b > 0 && b < text.len() && katakana(b - 1) && katakana(b))
}

/// the phonemes of a kana string: one byte each, the long vowels not yet joined
fn phonemes(kana: &str) -> Vec<u8> {
    const ROWS: [(&str, u8); 13] = [
        ("カキクケコ", b'k'),
        ("ガギグゲゴ", b'g'),
        ("サシスセソ", b's'),
        ("ザジズゼゾ", b'z'),
        ("タチツテト", b't'),
        ("ダヂヅデド", b'd'),
        ("ナニヌネノ", b'n'),
        ("ハヒフヘホ", b'h'),
        ("バビブベボ", b'b'),
        ("パピプペポ", b'p'),
        ("マミムメモ", b'm'),
        ("ラリルレロ", b'r'),
        ("アイウエオ", 0),
    ];
    let mut o: Vec<u8> = vec![];
    for c in kana.chars() {
        let c = if ('ぁ'..='ゖ').contains(&c) {
            char::from_u32(c as u32 + 0x60).unwrap_or(c)
        } else {
            c
        };
        let small = match c {
            'ャ' | 'ァ' => b'a',
            'ュ' | 'ゥ' => b'u',
            'ョ' | 'ォ' => b'o',
            'ィ' => b'i',
            'ェ' => b'e',
            _ => 0,
        };
        if small != 0 {
            if o.len() > 1 && matches!(o[o.len() - 1], b'i' | b'u' | b'e' | b'o') {
                o.pop();
                if matches!(c, 'ャ' | 'ュ' | 'ョ') && b"kgnhbpmr".contains(&o[o.len() - 1]) {
                    o.push(b'y');
                }
            }
            o.push(small);
            continue;
        }
        let one: &[u8] = match c {
            'シ' => b"Si",
            'ジ' | 'ヂ' => b"Ji",
            'チ' => b"Ci",
            'ツ' => b"cu",
            'ヅ' => b"zu",
            'フ' => b"fu",
            'ヤ' => b"ya",
            'ユ' => b"yu",
            'ヨ' => b"yo",
            'ワ' => b"wa",
            'ヲ' => b"o",
            'ン' => b"N",
            'ッ' => b"Q",
            'ー' => b"H",
            'ヴ' => b"bu",
            _ => b"",
        };
        if !one.is_empty() {
            o.extend_from_slice(one);
            continue;
        }
        for (row, cons) in ROWS {
            if let Some(k) = row.chars().position(|r| r == c) {
                if cons != 0 {
                    o.push(cons);
                }
                o.push(b"aiueo"[k]);
                break;
            }
        }
    }
    o
}

/// a vowel that only lengthens the one before (オウ, エイ, the same vowel twice) is the long mark
fn lengthened(before: u8, x: u8) -> u8 {
    if matches!(x, b'a' | b'i' | b'u' | b'e' | b'o')
        && (x == before || (before == b'o' && x == b'u') || (before == b'e' && x == b'i'))
    {
        b'H'
    } else {
        x
    }
}

fn joined(p: &[u8]) -> Vec<u8> {
    let mut last = 0;
    p.iter()
        .map(|&x| {
            last = lengthened(last, x);
            last
        })
        .collect()
}

/// sounds easily taken for one another cost half
fn swap(a: u8, b: u8) -> f32 {
    const NEAR: [&[u8; 2]; 35] = [
        b"kg", b"sz", b"td", b"hb", b"hp", b"bp", b"mn", b"nN", b"mN", b"rd", b"rn", b"SJ", b"CJ",
        b"sS", b"zJ", b"cz", b"tC", b"SC", b"cs", b"ct", b"kt", b"pk", b"gd", b"bd", b"fh", b"dz",
        b"iu", b"ei", b"ou", b"Sh", b"bm", b"gN", b"kh", b"gr", b"ny",
    ];
    if a == b {
        0.0
    } else if NEAR
        .iter()
        .any(|n| (n[0] == a && n[1] == b) || (n[0] == b && n[1] == a))
    {
        0.5
    } else {
        1.0
    }
}
fn skip(a: u8) -> f32 {
    match a {
        b'H' | b'Q' | b'y' => 0.4,
        b'N' => 0.8,
        _ => 1.0,
    }
}

/// the edit distances to every beginning of the term, for each last phoneme the characters so far can end in
type Row = Vec<(u8, Vec<f32>)>;

fn nothing(term: &[u8]) -> Row {
    let mut d = vec![0f32];
    for &y in term {
        d.push(d[d.len() - 1] + skip(y));
    }
    vec![(0, d)]
}

fn extend(rows: &Row, readings: &[Vec<u8>], term: &[u8]) -> Row {
    let mut out: Row = vec![];
    for (last, d) in rows {
        for r in readings {
            let (mut last, mut d) = (*last, d.clone());
            for &x in r {
                last = lengthened(last, x);
                let mut n = Vec::with_capacity(d.len());
                n.push(d[0] + skip(last));
                for (j, &y) in term.iter().enumerate() {
                    let v = (d[j] + swap(last, y))
                        .min(d[j + 1] + skip(last))
                        .min(n[j] + skip(y));
                    n.push(v);
                }
                d = n;
            }
            match out.iter_mut().find(|o| o.0 == last) {
                Some(o) => o.1.iter_mut().zip(&d).for_each(|(a, b)| *a = a.min(*b)),
                None => out.push((last, d)),
            }
        }
    }
    out
}

/// the best alignment of `seq` in the part: (difference from the greedy path, its first frame, its last one). Every
/// frame's difference is at most 0, so the first piece begins anew at each frame and one pass finds the best
fn align(lp: &[f32], nv: usize, best: &[usize], seq: &[usize]) -> Option<(f32, usize, usize)> {
    let (blank, ns, longest) = (nv - 1, 2 * seq.len() - 1, 6 * seq.len() + 10);
    let mut dp = vec![(f32::MIN, 0usize); ns];
    let mut top: Option<(f32, usize, usize)> = None;
    for (t, &b) in best.iter().enumerate() {
        let row = &lp[t * nv..(t + 1) * nv];
        for i in (1..ns).rev() {
            let mut p = dp[i];
            if dp[i - 1].0 > p.0 {
                p = dp[i - 1];
            }
            if i % 2 == 0 && seq[i / 2] != seq[i / 2 - 1] && dp[i - 2].0 > p.0 {
                p = dp[i - 2];
            }
            dp[i] = if p.0 > -1e30 && t - p.1 < longest {
                (
                    p.0 + row[if i % 2 == 0 { seq[i / 2] } else { blank }] - row[b],
                    p.1,
                )
            } else {
                (f32::MIN, 0)
            };
        }
        dp[0] = (row[seq[0]] - row[b], t);
        let e = dp[ns - 1];
        if e.0 > -1e30 && top.is_none_or(|x| e.0 > x.0) {
            top = Some((e.0, e.1, t));
        }
    }
    top
}

impl SoundTerms {
    /// `terms`: lines of word, reading, spellings to align (separated by |), allowance, separated by tabs. A term whose
    /// spellings the vocabulary cannot write, or whose reading is too short to tell apart, is left out. `guard`: one
    /// everyday word a line; `cues`: written words, term, what follows (lists separated by |), separated by tabs
    pub fn new(terms: &str, guard: &str, cues: &str, vocab: &[String]) -> SoundTerms {
        let lines = |s: &str| -> Vec<String> {
            s.lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(String::from)
                .collect()
        };
        let (ids, longest) = super::pieces(vocab);
        let mut out = SoundTerms {
            terms: vec![],
            readings: HashMap::new(),
            guard: lines(guard).into_iter().collect(),
            mixed: false,
            unkept: Default::default(),
            cues: HashMap::new(),
        };
        for l in lines(include_str!("../../../core/data/kanji_yomi.tsv")) {
            let Some((c, r)) = l.split_once('\t') else {
                continue;
            };
            if let Some(c) = c.chars().next() {
                out.readings.insert(c, r.split(' ').map(phonemes).collect());
            }
        }
        for l in lines(cues) {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 3 {
                continue;
            }
            for w in f[0].split('|') {
                out.cues.insert(
                    (w.to_string(), f[1].to_string()),
                    f[2].split('|').map(String::from).collect(),
                );
            }
        }
        for l in lines(terms) {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 2 {
                continue;
            }
            let sound = joined(&phonemes(f[1]));
            let forms: Vec<(String, Vec<usize>)> = f
                .get(2)
                .filter(|s| !s.is_empty())
                .unwrap_or(&f[0])
                .split('|')
                .filter(|s| !s.is_empty())
                .filter_map(|s| super::cut(s, &ids, longest).map(|q| (s.to_string(), q)))
                .collect();
            if sound.len() < 2 || forms.is_empty() {
                continue;
            }
            let later = sound.len() < SHORT || out.terms.iter().any(|t| t.word == f[0]);
            out.terms.push(Term {
                later,
                word: f[0].to_string(),
                kana: f[1].to_string(),
                sound,
                allowance: f.get(3).and_then(|x| x.parse().ok()).unwrap_or(0.0),
                forms,
            });
        }
        out
    }

    /// the sounds of kana; for the user's words (`mixed`) the particles は, へ and を also as they are said (恵和寮
    /// written ケイは寮): the model writes a particle for the sound in a name it does not know
    fn kana_readings(&self, k: &str) -> Vec<Vec<u8>> {
        let said = match k {
            "は" => "わ",
            "へ" => "え",
            "を" => "お",
            _ => "",
        };
        if self.mixed && !said.is_empty() {
            vec![phonemes(k), phonemes(said)]
        } else {
            vec![phonemes(k)]
        }
    }

    /// one more reading of a character
    pub(crate) fn also_read(&mut self, c: char, kana: &str) {
        self.readings.entry(c).or_default().push(phonemes(kana));
    }

    pub fn len(&self) -> usize {
        self.terms.len()
    }
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// the written characters `a..z` nearest in sound to the term, among those standing at the frames s..=e
    fn nearest(
        &self,
        text: &[(char, usize)],
        term: &Term,
        s: usize,
        e: usize,
    ) -> Option<(f32, usize, usize)> {
        let at = |i: usize| text[i].1 + SLACK >= s && text[i].1 <= e + SLACK;
        // written as one of the spellings: 誤えん, or “ ?? ” for a character the model lacks
        for (form, _) in &term.forms {
            let w: Vec<char> = form.chars().map(shown).collect();
            let there = |a: usize| {
                at(a) && at(a + w.len() - 1) && w.iter().zip(&text[a..]).all(|(x, y)| *x == y.0)
            };
            if let Some(a) = (0..(text.len() + 1).saturating_sub(w.len())).find(|&a| there(a)) {
                return Some((0.0, a, a + w.len()));
            }
        }
        let longest = term.kana.chars().count();
        let mut top: Option<(f32, f32, usize, usize)> = None;
        for a in (0..text.len()).filter(|&a| at(a) && !is_small(text[a].0)) {
            let mut rows = nothing(&term.sound);
            let (mut z, mut hira, mut other) = (a, false, false);
            while z < text.len() && z <= a + longest && at(z) {
                // a character with the small kana after it is one sound
                let mut n = z + 1;
                while n < text.len() && is_kana(text[z].0) && is_small(text[n].0) {
                    n += 1;
                }
                let c = text[z].0;
                // a pause the model wrote inside a name it does not know (ケイは、寮 for 恵和寮)
                if self.mixed && z > a && matches!(c, '、' | ' ') {
                    z = n;
                    continue;
                }
                if is_kana(c) {
                    let k: String = text[z..n].iter().map(|x| x.0).collect();
                    rows = extend(&rows, &self.kana_readings(&k), &term.sound);
                } else if let Some(r) = self.readings.get(&c) {
                    rows = extend(&rows, r, &term.sound);
                } else {
                    break;
                }
                if ('ぁ'..='ゖ').contains(&c) {
                    hira = true;
                } else {
                    other = true;
                }
                z = n;
                let per = |x: f32| x / term.sound.len() as f32;
                if per(rows
                    .iter()
                    .flat_map(|r| r.1.iter().copied())
                    .fold(f32::MAX, f32::min))
                    > FAR
                {
                    break;
                }
                // kanji with hiragana (が上, 井を): mostly a piece of two words, only taken as a spelling of the term
                let d = per(rows
                    .iter()
                    .map(|r| r.1[term.sound.len()])
                    .fold(f32::MAX, f32::min));
                if hira && other && !(self.mixed && d <= VERY_NEAR) {
                    let w: String = text[a..z].iter().map(|x| x.0).collect();
                    if !term.forms.iter().any(|f| f.0 == w) {
                        continue;
                    }
                }
                let off = (text[a].1.abs_diff(s) + text[z - 1].1.abs_diff(e)) as f32;
                if d <= (if z == a + 1 || !other { ONE } else { FAR })
                    && top.is_none_or(|t| (d, off) < (t.0, t.1))
                {
                    top = Some((d, off, a, z));
                }
            }
        }
        top.map(|t| (t.0, t.2, t.3))
    }

    /// how far the characters are from the term in sound, per phoneme of the term; 1: a character without a reading
    pub(crate) fn distance(&self, piece: &[char], term: &Term) -> f32 {
        let (mut rows, mut z) = (nothing(&term.sound), 0);
        while z < piece.len() {
            let mut n = z + 1;
            while n < piece.len() && is_kana(piece[z]) && is_small(piece[n]) {
                n += 1;
            }
            if is_kana(piece[z]) {
                rows = extend(
                    &rows,
                    &self.kana_readings(&piece[z..n].iter().collect::<String>()),
                    &term.sound,
                );
            } else if let Some(r) = self.readings.get(&piece[z]) {
                rows = extend(&rows, r, &term.sound);
            } else {
                return 1.0;
            }
            z = n;
        }
        (rows
            .iter()
            .map(|r| r.1[term.sound.len()])
            .fold(f32::MAX, f32::min)
            / term.sound.len() as f32)
            .min(1.0)
    }

    /// whether what follows the characters `a..z` tells that the term was said (the cue table)
    pub(crate) fn cued(&self, text: &[(char, usize)], a: usize, z: usize, term: &Term) -> bool {
        let key = (
            text[a..z].iter().map(|c| c.0).collect::<String>(),
            term.word.clone(),
        );
        self.cues.get(&key).is_some_and(|f| {
            let after: String = text[z..].iter().take(8).map(|c| c.0).collect();
            f.iter().any(|x| after.starts_with(x.as_str()))
        })
    }

    /// whether the characters `a..z` are an everyday word, or cut through one
    pub(crate) fn everyday(&self, text: &[(char, usize)], a: usize, z: usize) -> bool {
        self.guard
            .contains(&text[a..z].iter().map(|c| c.0).collect::<String>())
            || self.fragment(text, a, z)
    }

    /// whether a word of the guard list reaches over the beginning or the end of `a..z` (賀状 in 年賀状, 日金 in 五日金曜日)
    pub(crate) fn fragment(&self, text: &[(char, usize)], a: usize, z: usize) -> bool {
        [a, z].into_iter().any(|b| {
            ((b + 1).saturating_sub(LONGEST)..b).any(|i| {
                (b + 1..=(i + LONGEST).min(text.len())).any(|j| {
                    self.guard
                        .contains(&text[i..j].iter().map(|c| c.0).collect::<String>())
                })
            })
        })
    }

    /// the written characters with their frames
    pub(crate) fn characters(written: &[(usize, usize)], vocab: &[String]) -> Vec<(char, usize)> {
        written
            .iter()
            .filter(|w| w.0 < vocab.len())
            .flat_map(|&(p, f)| vocab[p].chars().map(move |c| (shown(c), f)))
            .collect()
    }

    /// every term not yet written whose difference reaches `floor` (of its allowance), with the characters nearest to its
    /// sound; `places`: where each term fits best, (term, difference, its first frame, its last one)
    pub(crate) fn candidates(
        &self,
        lp: &[f32],
        nv: usize,
        len: usize,
        text: &[(char, usize)],
        floor: impl Fn(f32) -> f32,
        mut places: Option<&mut Vec<(usize, f32, usize, usize)>>,
    ) -> Vec<Candidate> {
        if nv == 0 || len == 0 || lp.len() < len * nv || text.is_empty() {
            return vec![];
        }
        let plain: String = text.iter().map(|c| c.0).collect();
        let best: Vec<usize> = (0..len)
            .map(|t| {
                let r = &lp[t * nv..(t + 1) * nv];
                (0..nv).fold(0, |b, i| if r[i] > r[b] { i } else { b })
            })
            .collect();
        let mut out = vec![];
        for (k, term) in self
            .terms
            .iter()
            .enumerate()
            .filter(|(_, t)| !plain.contains(t.word.as_str()))
        {
            for (_, seq) in &term.forms {
                let Some((gap, s, e)) = align(lp, nv, &best, seq) else {
                    continue;
                };
                if let Some(p) = places.as_deref_mut() {
                    p.push((k, gap, s, e));
                }
                if gap < floor(term.allowance) {
                    continue;
                }
                if let Some((distance, from, to)) = self.nearest(text, term, s, e) {
                    out.push(Candidate {
                        term: k,
                        from,
                        to,
                        gap,
                        distance,
                    });
                }
            }
        }
        out
    }

    /// how sure the sound alone is of a candidate that it repairs, with this difference of the probabilities
    pub(crate) fn by_sound(&self, text: &[(char, usize)], c: &Candidate, gap: f32) -> Option<f32> {
        let term = &self.terms[c.term];
        let score = gap - LAMBDA * c.distance;
        let (cued, everyday) = (
            self.cued(text, c.from, c.to, term),
            self.everyday(text, c.from, c.to),
        );
        let total = score
            + term.allowance
            + if cued { CUE } else { 0.0 }
            + if c.distance <= VERY_NEAR && !everyday {
                SAME
            } else {
                0.0
            };
        (!term.later && total >= THETA && (score >= STRONG || cued || !everyday)).then_some(total)
    }

    /// the text of the written characters (`characters`) with the terms put right, and what was changed. `keep`: words left
    /// as they are when written (the favoured names and terms)
    pub fn repair<'a>(
        &'a self,
        lp: &[f32],
        nv: usize,
        len: usize,
        text: &[(char, usize)],
        keep: impl Iterator<Item = &'a str>,
    ) -> (String, Vec<Fix>) {
        let mut found = vec![];
        for c in self.candidates(
            lp,
            nv,
            len,
            text,
            |allowance| THETA - CUE - SAME - allowance,
            None,
        ) {
            if let Some(total) = self.by_sound(text, &c, c.gap) {
                found.push(self.found(text, total, &c, false));
            }
        }
        self.settle(text, found, keep)
    }

    pub(crate) fn found(
        &self,
        text: &[(char, usize)],
        sure: f32,
        c: &Candidate,
        read: bool,
    ) -> Found {
        let from = text[c.from..c.to].iter().map(|c| c.0).collect();
        Found {
            sure,
            term: c.term,
            from: c.from,
            to: c.to,
            fix: Fix {
                from,
                to: self.terms[c.term].word.clone(),
                gap: c.gap,
                distance: c.distance,
                read,
            },
        }
    }

    /// makes the repairs, the surest first: one place is changed once, names and terms already written stay
    pub(crate) fn settle<'a>(
        &'a self,
        text: &[(char, usize)],
        found: Vec<Found>,
        keep: impl Iterator<Item = &'a str>,
    ) -> (String, Vec<Fix>) {
        let done = self.chosen(text, found, keep);
        let (mut out, mut at) = (String::new(), 0);
        for (a, z, f) in &done {
            out.extend(text[at..*a].iter().map(|c| c.0));
            out.push_str(&f.to);
            at = *z;
        }
        out.extend(text[at..].iter().map(|c| c.0));
        (
            out.trim().to_string(),
            done.into_iter().map(|d| d.2).collect(),
        )
    }

    /// the repairs to be made, in the order of the text: the characters each takes the place of
    pub(crate) fn chosen<'a>(
        &'a self,
        text: &[(char, usize)],
        mut found: Vec<Found>,
        keep: impl Iterator<Item = &'a str>,
    ) -> Vec<(usize, usize, Fix)> {
        if found.is_empty() {
            return vec![];
        }
        let chars: Vec<char> = text.iter().map(|c| c.0).collect();
        let mut kept: Vec<(usize, usize, &str)> = vec![];
        for w in keep.chain(
            self.terms
                .iter()
                .map(|t| t.word.as_str())
                .filter(|w| !self.unkept.contains(*w)),
        ) {
            let c: Vec<char> = w.chars().collect();
            if c.len() < 2 {
                continue;
            }
            for a in 0..(chars.len() + 1).saturating_sub(c.len()) {
                if chars[a..a + c.len()] == c[..] {
                    kept.push((a, a + c.len(), w));
                }
            }
        }
        found.sort_by(|x, y| y.sure.total_cmp(&x.sure).then(x.term.cmp(&y.term)));
        let mut done: Vec<(usize, usize, Fix)> = vec![];
        for Found {
            from: a,
            to: z,
            fix: f,
            term,
            ..
        } in found
        {
            // the user's word in katakana, the very spelling of its reading, may follow another (グループホームスズラン)
            let spelled = self.mixed
                && z - a >= 4
                && chars[a..z].iter().collect::<String>() == self.terms[term].kana;
            if cuts_katakana(&chars, a, z) && !spelled
                || kept
                    .iter()
                    .any(|&(p, q, w)| a < q && p < z && !f.to.contains(w))
                || done.iter().any(|d| (a < d.1 && d.0 < z) || d.2.to == f.to)
            {
                continue;
            }
            done.push((a, z, f));
        }
        done.sort_by_key(|d| d.0);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn characters(written: &[(usize, usize)], vocab: &[String]) -> Vec<(char, usize)> {
        SoundTerms::characters(written, vocab)
    }

    #[test]
    fn sounds() {
        assert_eq!(joined(&phonemes("タイコウ")), b"taikoH");
        assert_eq!(joined(&phonemes("がしょう")), b"gaSoH");
        assert_eq!(joined(&phonemes("リョウシイ")), b"ryoHSiH");
        assert_eq!(joined(&phonemes("ショクサツ")), b"Sokusacu");
        assert_eq!(joined(&phonemes("セイヨウ")), b"seHyoH");
    }

    /// a character the model lacks: it writes " ?? " in its place
    #[test]
    fn unknown_character() {
        let vocab: Vec<String> = ["\u{2581}", "?", "託", "医", "が"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let nv = vocab.len() + 1;
        let row = |hot: usize| {
            let mut r = vec![-30f32; nv];
            r[hot] = -0.1;
            r
        };
        let lp: Vec<f32> = [0, 1, 5, 1, 0, 2, 3, 4]
            .iter()
            .flat_map(|&h| row(h))
            .collect();
        let written = [(0, 0), (1, 1), (1, 3), (0, 4), (2, 5), (3, 6), (4, 7)];
        let t = SoundTerms::new(
            "嘱託医\tショクタクイ\t\u{2581}??\u{2581}託医\t0\n",
            "",
            "",
            &vocab,
        );
        assert_eq!(
            t.repair(
                &lp,
                nv,
                8,
                &characters(&written, &vocab),
                std::iter::empty()
            )
            .0,
            "嘱託医が"
        );
    }

    /// 臥位 and 座位 are parts of longer terms: a longer term already written is not changed inside, however sure the short one is
    #[test]
    fn a_short_term_does_not_change_part_of_a_longer_one() {
        let t = SoundTerms::new("側臥位\tソクガイ\t\t0\n仰臥位\tギョウガイ\t\t0\n端座位\tタンザイ\t\t0\n座位\tザイ\t\t0\n臥位\tガイ\t\t0\n", "", "", &["位".to_string()]);
        for long in ["側臥位", "仰臥位", "端座位"] {
            let text: Vec<(char, usize)> = format!("{long}にします")
                .chars()
                .enumerate()
                .map(|(i, c)| (c, i))
                .collect();
            for (term, short) in t
                .terms
                .iter()
                .enumerate()
                .filter(|(_, t)| t.word.chars().count() == 2)
            {
                for (from, to) in [(0, 2), (1, 3), (0, 3)] {
                    let place = text[from..to].iter().map(|c| c.0).collect();
                    let fix = Fix {
                        from: place,
                        to: short.word.clone(),
                        gap: 0.0,
                        distance: 0.0,
                        read: false,
                    };
                    let (after, fixes) = t.settle(
                        &text,
                        vec![Found {
                            sure: 99.0,
                            term,
                            from,
                            to,
                            fix,
                        }],
                        std::iter::empty(),
                    );
                    assert_eq!(
                        (after, fixes.len()),
                        (format!("{long}にします"), 0),
                        "{} at {from}..{to}",
                        short.word
                    );
                }
            }
        }
    }

    /// a term is not written into the middle of a word in katakana, but a whole word in katakana can be one
    #[test]
    fn a_word_in_katakana_is_not_cut() {
        let t = SoundTerms::new("麻痺\tマヒ\t\t0\n", "", "", &["あ".to_string()]);
        for (said, from, to, after) in [
            ("赤いサツマイモです", 4, 6, "赤いサツマイモです"),
            ("マイクです", 0, 2, "マイクです"),
            ("右のマヒです", 2, 4, "右の麻痺です"),
            ("足マヒ", 1, 3, "足麻痺"),
        ] {
            let text: Vec<(char, usize)> = said.chars().enumerate().map(|(i, c)| (c, i)).collect();
            let fix = Fix {
                from: text[from..to].iter().map(|c| c.0).collect(),
                to: "麻痺".into(),
                gap: 0.0,
                distance: 0.0,
                read: false,
            };
            assert_eq!(
                t.settle(
                    &text,
                    vec![Found {
                        sure: 99.0,
                        term: 0,
                        from,
                        to,
                        fix
                    }],
                    std::iter::empty()
                )
                .0,
                after
            );
        }
    }

    /// 6 pieces, 1 frame each: the everyday word is what the model wrote, the term a little less likely
    #[test]
    fn homophone() {
        let vocab: Vec<String> = ["太", "鼓", "体", "交", "を", "正"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let nv = vocab.len() + 1;
        let row = |hot: usize, second: usize, gap: f32| {
            let mut r = vec![-30f32; nv];
            r[hot] = -0.1;
            r[second] = -0.1 - gap;
            r
        };
        let lp: Vec<f32> = [
            row(0, 2, 3.0),
            row(6, 4, 30.0),
            row(1, 3, 2.0),
            row(4, 6, 9.0),
        ]
        .concat();
        let written = [(0, 0), (1, 2), (4, 3)];
        let t = SoundTerms::new("体交\tタイコウ\t\t0\n", "", "", &vocab);
        assert_eq!(t.len(), 1);
        let (text, fixes) = t.repair(
            &lp,
            nv,
            4,
            &characters(&written, &vocab),
            std::iter::empty(),
        );
        assert_eq!((text.as_str(), fixes.len()), ("体交を", 1));
        assert!((fixes[0].gap + 5.0).abs() < 1e-4, "{:?}", fixes);
        // an everyday word of the guard list needs stronger evidence, and a kept word is left alone
        let g = SoundTerms::new("体交\tタイコウ\t\t0\n", "太鼓\n", "", &vocab);
        assert_eq!(
            g.repair(
                &lp,
                nv,
                4,
                &characters(&written, &vocab),
                std::iter::empty()
            )
            .0,
            "太鼓を"
        );
        assert_eq!(
            t.repair(
                &lp,
                nv,
                4,
                &characters(&written, &vocab),
                ["太鼓"].into_iter()
            )
            .0,
            "太鼓を"
        );
        // a row ending in | has no empty spelling, a row that cannot be used is left out
        let r = SoundTerms::new(
            "体交\tタイコウ\t体交|\t0\n褥瘡\tジョクソウ\n体交\n\tタイコウ\n",
            "",
            "",
            &vocab,
        );
        assert_eq!((r.len(), r.terms[0].forms.len()), (1, 1));
        assert_eq!(
            r.repair(
                &lp,
                nv,
                4,
                &characters(&written, &vocab),
                std::iter::empty()
            )
            .0,
            "体交を"
        );
        // nor is a piece of an everyday word: 鼓を reaches over the end of 太鼓
        assert_eq!(
            SoundTerms::new("体交\tタイコウ\t\t0\n", "鼓を\n", "", &vocab)
                .repair(
                    &lp,
                    nv,
                    4,
                    &characters(&written, &vocab),
                    std::iter::empty()
                )
                .0,
            "太鼓を"
        );
        // a further reading of a term is not for this repair: only the first line of 体交 sounds like 太鼓 in turn
        let two = |first: &str, again: &str| {
            SoundTerms::new(
                &format!("体交\t{first}\t\t0\n体交\t{again}\t\t0\n"),
                "",
                "",
                &vocab,
            )
            .repair(
                &lp,
                nv,
                4,
                &characters(&written, &vocab),
                std::iter::empty(),
            )
            .0
        };
        assert_eq!(
            (
                two("タイコウ", "カラダマゼ").as_str(),
                two("カラダマゼ", "タイコウ").as_str()
            ),
            ("体交を", "太鼓を")
        );
        // what follows lifts the guard
        let c = |after: &str| {
            SoundTerms::new(
                "体交\tタイコウ\t\t0\n",
                "太鼓\n",
                &format!("太鼓\t体交\t{after}\n"),
                &vocab,
            )
            .repair(
                &lp,
                nv,
                4,
                &characters(&written, &vocab),
                std::iter::empty(),
            )
            .0
        };
        assert_eq!(
            (c("し|を").as_str(), c("し|を叩").as_str()),
            ("体交を", "太鼓を")
        );
    }

    /// falling asleep (入眠) and going to hospital (入院), with the tables of the app: the dictionary, whose words are favoured
    /// while decoding, has both, so neither is written for the other; what is no term there (休眠) is put right
    #[test]
    fn asleep_or_in_hospital() {
        let dictionary: Vec<&str> = include_str!("../../../magi-text/data/glossary_ja_ne.tsv")
            .lines()
            .filter_map(|l| l.split('\t').next())
            .collect();
        for word in ["入眠", "入院"] {
            assert!(dictionary.contains(&word), "{word}");
        }
        let (terms, guard, cues) = (
            include_str!("../../../core/data/asr_sound_terms.tsv"),
            include_str!("../../../core/data/asr_sound_guard.txt"),
            include_str!("../../../core/data/asr_sound_context.tsv"),
        );
        let vocab: Vec<String> = ["入", "院", "眠", "休", "中", "で", "す"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let nv = vocab.len() + 1;
        let t = SoundTerms::new(terms, guard, cues, &vocab);
        // two characters written, and the two of the other word nearly as sure
        let heard = |said: [usize; 2], other: [usize; 2]| {
            let row = |hot: usize, second: usize| {
                let mut r = vec![-30f32; nv];
                r[second] = -0.4;
                r[hot] = -0.1;
                r
            };
            let lp = [
                row(said[0], other[0]),
                row(said[1], other[1]),
                row(4, 4),
                row(5, 5),
                row(6, 6),
            ]
            .concat();
            let written = [(said[0], 0), (said[1], 1), (4, 2), (5, 3), (6, 4)];
            t.repair(
                &lp,
                nv,
                5,
                &characters(&written, &vocab),
                dictionary.iter().copied(),
            )
            .0
        };
        assert_eq!(heard([0, 1], [0, 2]), "入院中です");
        assert_eq!(heard([0, 2], [0, 1]), "入眠中です");
        assert_eq!(heard([3, 2], [0, 2]), "入眠中です");
    }
}
