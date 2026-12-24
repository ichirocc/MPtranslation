//! The care terms of sound_repair.rs, chosen by the sentence as well (setting parakeetSentenceTerms). To its two
//! witnesses, what the model believed in and the distance in sound, come
//!  3. the sentence: how much more usual it is with the term in it than as it was written (char_model.rs);
//!  4. the other words in it: whether they are care talk or everyday talk, and whether they are often found beside this
//!     very term (foot, nail and ointment beside 白癬);
//!  5. the sounds that were said, heard by a small network that knows no words (sound_reader.rs). It also finds terms
//!     the model never thought of (顔面 written for 軟便): the characters written where it hears one are a candidate too.
//! Every witness has a weight, learnt from machine-read care sentences and everyday speech; a term is written when the
//! sum reaches the line. Weights, network, statistics and the words beside were made for one another: one file,
//! core/data/asr_sentence_terms.bin, made by ColabMagi asr/sentence_pack.py. The same calculation in Python, the
//! pattern for this one: ColabMagi asr/sentence_repair.py.

use std::collections::{HashMap, HashSet};

use super::char_model::{narrow, CharModel, Sentence};
use super::sound_reader::SoundReader;
use super::sound_repair::{is_small, Candidate, Fix, SoundTerms, Term};

const MAGIC: &[u8] = b"MJST1\0\0\0";
/// a term whose difference is below has not been noticed by the model at all
const LOWEST: f32 = -28.0;
/// how nearly the sounds of a term must have been said to look at a place the model does not name
const HEARD: f32 = -14.0;
/// the difference to count with when the model would rather have that term somewhere else, ASIDE frames away or more
const ELSEWHERE: f32 = -40.0;
const ASIDE: f32 = 5.0;
/// the lowest nearness told apart, the largest change of a sentence, the most the words beside can say
const FARTHEST: f32 = -20.0;
const LARGEST: f32 = 12.0;
const SUREST: f32 = 30.0;
/// at most this far in sound per phoneme: the very sound of the term
const VERY_SAME: f32 = 0.03;
const STOPS: &str = " 、。?!？！";
/// the same word spelled otherwise is no mishearing
const ALSO: [(&str, &[&str]); 5] = [
    ("車椅子", &["車いす", "車イス"]),
    ("褥瘡", &["じょく瘡", "褥そう"]),
    ("せん妄", &["譫妄"]),
    ("胃ろう", &["胃瘻"]),
    ("麻痺", &["マヒ"]),
];
/// the witnesses in the order of `witnesses`, named as in the table of weights
const NAMES: [&str; 31] = [
    "gap",
    "dist",
    "allow",
    "cue",
    "everyday",
    "letters",
    "sentence",
    "word",
    "read",
    "read_per_sound",
    "found_by_reader",
    "found_by_reader_and_no_gap",
    "same_sound",
    "exp(read/2)",
    "exp(read/6)",
    "exp(gap/6)",
    "everyday*exp(read/2)",
    "found*exp(read/2)",
    "found*exp(read/6)",
    "found*dist",
    "sentence>0",
    "sentence<-6",
    "word>0",
    "subject",
    "around",
    "same*gap",
    "same*sentence",
    "same*subject",
    "same*around",
    "same*everyday",
    "everyday*around",
];

/// what the other words of the sentence say, in twentieths. care: how much oftener two characters stand side by side in
/// care talk than in everyday talk (natural logarithm). terms: what tells the sentences with one term from all others.
/// There are too many pairs for a table: each has a number of 16 bits, and those that share it a value; for the terms
/// the first 12 bits count.
struct Beside {
    care: Vec<i8>,
    terms: HashMap<String, Vec<i8>>,
}

const PAIRS: usize = 1 << 16;
const SIGNS: usize = 1 << 12;

/// the numbers of what stands beside a place, each once: pairs for the table of care talk, signs for that of a term
struct Around {
    pairs: Vec<usize>,
    signs: HashSet<usize>,
}

impl Beside {
    /// how many terms, the table of care talk, theirs, their names line by line
    fn read(data: &[u8]) -> Option<Beside> {
        let n = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let (tables, names) = data[4..].split_at_checked(PAIRS + n.checked_mul(SIGNS)?)?;
        let (care, terms) = tables.split_at(PAIRS);
        let signed = |b: &[u8]| b.iter().map(|&b| b as i8).collect::<Vec<_>>();
        let names: Vec<&str> = std::str::from_utf8(names).ok()?.lines().collect();
        (names.len() == n).then(|| Beside {
            care: signed(care),
            terms: names
                .iter()
                .map(|w| w.to_string())
                .zip(terms.chunks_exact(SIGNS).map(signed))
                .collect(),
        })
    }

    fn number(a: char, b: char) -> usize {
        ((a as u32) << 16 | b as u32).wrapping_mul(2_654_435_761) as usize >> 16
    }

    /// what stands before the character `a` and from `z` on. Signs are kanji, katakana and digits, alone and in a pair:
    /// hiragana alone tell the manner of speaking, not what is spoken of. Number 0, where every term starts from, is
    /// always there.
    fn around(text: &[(char, usize)], a: usize, z: usize) -> Around {
        let (mut pairs, mut signs) = (HashSet::new(), HashSet::from([0]));
        let full = |c: char| c.is_alphanumeric() && !matches!(c, 'ぁ'..='ゖ' | 'ー');
        let sign = |a: char, b: char| Beside::number(a, b) / (PAIRS / SIGNS);
        for side in [&text[..a], &text[z..]] {
            let side: Vec<char> = side
                .iter()
                .filter(|c| !c.0.is_whitespace())
                .map(|c| narrow(c.0))
                .collect();
            signs.extend(side.iter().filter(|&&c| full(c)).map(|&c| sign('\0', c)));
            signs.extend(
                side.windows(2)
                    .filter(|p| full(p[0]) || full(p[1]))
                    .map(|p| sign(p[0], p[1])),
            );
            pairs.extend(side.windows(2).map(|p| (p[0], p[1])));
        }
        Around {
            pairs: pairs
                .into_iter()
                .map(|p| Beside::number(p.0, p.1))
                .collect(),
            signs,
        }
    }

    /// above 0: they speak for care talk, and for a sentence with that term
    fn say(&self, word: &str, around: &Around) -> (f32, f32) {
        let sum = |values: &mut dyn Iterator<Item = i8>| {
            (values.map(|v| v as i32).sum::<i32>() as f32 / 20.0).clamp(-SUREST, SUREST)
        };
        let term = self
            .terms
            .get(word)
            .map_or(0.0, |t| sum(&mut around.signs.iter().map(|&s| t[s])));
        (sum(&mut around.pairs.iter().map(|&p| self.care[p])), term)
    }
}

/// the line when the repair by sound writes the same term: a place where only one of the two hesitates keeps its term
const AGREED: f32 = 0.0;
/// how much surer a term must be than its opposite: writing the wrong side is worse than leaving the place as it was
const LEAD: f32 = 1.5;

/// the terms that sound nearly the same and mean the opposite: the healthy and the affected side; sitting, lying, standing
fn opposite(word: &str) -> &'static [&'static str] {
    match word {
        "健側" => &["患側"],
        "患側" => &["健側"],
        "座位" => &["臥位", "立位"],
        "臥位" => &["座位", "立位"],
        "立位" => &["座位", "臥位"],
        _ => &[],
    }
}

/// whether the characters just before tell that the word there is 行為 (an act) and not 更衣 (changing clothes): the latter
/// does not follow a verb, "that" or another word in kanji (叩く行為, その行為, 不潔行為), except for the words in SOON
fn is_action(before: &str, term: &str) -> bool {
    const SOON: [&str; 6] = ["また", "もう", "よく", "早く", "はやく", "しばらく"];
    let Some(last) = before.chars().last() else {
        return false;
    };
    term == "更衣"
        && (('一'..='龯').contains(&last)
            || "たるくうすなむぐぶ".contains(last)
            || ["この", "その", "あの", "どの"]
                .iter()
                .any(|w| before.ends_with(w)))
        && !"朝昼夕夜晩日前後中回度時分々".contains(last)
        && !SOON.iter().any(|w| before.ends_with(w))
        && !before.ends_with("なるべく")
}

pub struct SentenceTerms {
    usual: CharModel,
    reader: SoundReader,
    beside: Beside,
    line: f32,
    base: f32,
    weights: Vec<f32>,
}

/// a part of speech: what was written, with the frame of each character, and what the small network heard
struct Part<'a> {
    text: &'a [(char, usize)],
    frames: usize,
    heard: Vec<f32>,
    sentence: Sentence<'a>,
}

fn chars(text: &[(char, usize)]) -> Vec<char> {
    text.iter().map(|c| c.0).collect()
}

impl SentenceTerms {
    /// the file: the weights as text, the small network and the words beside, each after its length, then the character
    /// statistics
    pub fn read(data: &[u8]) -> Option<SentenceTerms> {
        let mut rest = data.strip_prefix(MAGIC)?;
        let mut part = || -> Option<&[u8]> {
            let n = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
            let (a, b) = (rest.get(4..)?.get(..n)?, &rest[4 + n..]);
            rest = b;
            Some(a)
        };
        let (rule, reader, beside) = (part()?, part()?, part()?);
        SentenceTerms::new(
            CharModel::read(rest)?,
            SoundReader::read(reader)?,
            beside,
            std::str::from_utf8(rule).ok()?,
        )
    }

    /// `rule`: lines of a name and its value, separated by a tab; None: a weight is missing, or a table of `beside`
    pub fn new(
        usual: CharModel,
        reader: SoundReader,
        beside: &[u8],
        rule: &str,
    ) -> Option<SentenceTerms> {
        let table: HashMap<&str, f32> = rule
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('\t'))
            .filter_map(|(k, v)| Some((k, v.trim().parse().ok()?)))
            .collect();
        let weights = NAMES
            .iter()
            .map(|n| table.get(n).copied())
            .collect::<Option<Vec<f32>>>()?;
        Some(SentenceTerms {
            usual,
            reader,
            beside: Beside::read(beside)?,
            line: *table.get("line")?,
            base: *table.get("const")?,
            weights,
        })
    }

    /// as SoundTerms::repair; `enc`: the encoder's output, `d` numbers for each of the `len` frames
    #[allow(clippy::too_many_arguments)]
    pub fn repair<'a>(
        &self,
        terms: &'a SoundTerms,
        lp: &[f32],
        nv: usize,
        enc: &[f32],
        d: usize,
        len: usize,
        written: &[(usize, usize)],
        vocab: &[String],
        keep: impl Iterator<Item = &'a str>,
    ) -> (String, Vec<Fix>) {
        let text = SoundTerms::characters(written, vocab);
        let part = Part {
            text: &text,
            frames: len,
            heard: self.reader.hear(enc, d, len),
            sentence: self.usual.sentence(&chars(&text)),
        };
        let judged: Vec<(Candidate, f32, bool)> = self
            .places(terms, lp, nv, &part)
            .into_iter()
            .map(|(c, near, by_ear)| {
                let sure = self.base
                    + self
                        .witnesses(terms, &part, &c, near, by_ear)
                        .iter()
                        .zip(&self.weights)
                        .map(|(x, w)| x * w)
                        .sum::<f32>();
                (c, sure, by_ear)
            })
            .collect();
        let word = |c: &Candidate| terms.terms[c.term].word.as_str();
        // the opposite is nearly as likely there
        let doubted = |c: &Candidate, sure: f32| {
            let others = opposite(word(c));
            judged.iter().any(|(d, rival, _)| {
                others.contains(&word(d)) && d.from < c.to && c.from < d.to && *rival > sure - LEAD
            })
        };
        let line = |c: &Candidate| {
            if terms.by_sound(&text, c, c.gap.max(LOWEST)).is_some() {
                AGREED.min(self.line)
            } else {
                self.line
            }
        };
        let action = |c: &Candidate| {
            is_action(
                &chars(&text[..c.from]).into_iter().collect::<String>(),
                word(c),
            )
        };
        let found = judged
            .iter()
            .filter(|(c, sure, _)| *sure >= line(c) && !doubted(c, *sure) && !action(c))
            .map(|(c, sure, by_ear)| terms.found(&text, *sure, c, *by_ear))
            .collect();
        terms.settle(&text, found, keep)
    }

    /// what could be a term: the characters, how nearly its sounds were said there, whether only the ear found the place
    fn places(
        &self,
        terms: &SoundTerms,
        lp: &[f32],
        nv: usize,
        part: &Part,
    ) -> Vec<(Candidate, f32, bool)> {
        let text = part.text;
        let mut believed = vec![];
        let near = terms.candidates(lp, nv, part.frames, text, |_| LOWEST, Some(&mut believed));
        let mut out: Vec<(Candidate, f32, bool)> = near
            .into_iter()
            .map(|c| {
                let (from, to) = (2 * text[c.from].1, 2 * text[c.to - 1].1);
                let sounds = self.sounds(&terms.terms[c.term]);
                let near = self.reader.nearness(
                    &part.heard,
                    &sounds,
                    from.saturating_sub(12),
                    from.saturating_sub(3),
                    to + 8,
                );
                (c, near, false)
            })
            .collect();
        let (known, plain) = (out.len(), chars(text).into_iter().collect::<String>());
        for (term, t) in terms
            .terms
            .iter()
            .enumerate()
            .filter(|(_, t)| !plain.contains(t.word.as_str()))
        {
            let sounds = self.sounds(t);
            let Some((near, start, end)) = self
                .reader
                .place(&part.heard, &sounds)
                .filter(|p| p.0 > HEARD)
            else {
                continue;
            };
            let (start, end) = (start as f32 / 2.0, end as f32 / 2.0);
            let Some((from, to)) = cut(terms, t, sounds.len(), part, start, end) else {
                continue;
            };
            if out[..known]
                .iter()
                .any(|(c, ..)| (c.term, c.from, c.to) == (term, from, to))
                || spelled(&t.word, &plain, from, to)
            {
                continue;
            }
            // the spelling the model finds likeliest, unless that is in another place
            let likeliest = believed.iter().filter(|b| b.0 == term).fold(
                None,
                |m: Option<&(usize, f32, usize, usize)>, b| {
                    if m.is_some_and(|m| m.1 >= b.1) {
                        m
                    } else {
                        Some(b)
                    }
                },
            );
            let gap = likeliest
                .filter(|b| (b.2 as f32 - start).abs() < ASIDE && (b.3 as f32 - end).abs() < ASIDE)
                .map_or(ELSEWHERE, |b| b.1);
            out.push((
                Candidate {
                    term,
                    from,
                    to,
                    gap,
                    distance: terms.distance(&chars(&text[from..to]), t),
                },
                near,
                true,
            ));
        }
        out
    }

    fn sounds(&self, term: &Term) -> Vec<usize> {
        self.reader.spell(&term.kana).unwrap_or_default()
    }

    /// what speaks for the term and against it, in the order of NAMES
    fn witnesses(
        &self,
        terms: &SoundTerms,
        part: &Part,
        c: &Candidate,
        near: f32,
        by_ear: bool,
    ) -> [f32; NAMES.len()] {
        let (t, dist) = (&terms.terms[c.term], c.distance);
        let word: Vec<char> = t.word.chars().collect();
        let yes = |x: bool| if x { 1.0 } else { 0.0 };
        let (gap, near, ear) = (c.gap.max(LOWEST), near.max(FARTHEST), yes(by_ear));
        let sentence = part
            .sentence
            .with(c.from, c.to, &word)
            .clamp(-LARGEST, LARGEST);
        let alone = (self.usual.score(t.word.chars())
            - self
                .usual
                .score(part.text[c.from..c.to].iter().map(|c| c.0)))
        .clamp(-LARGEST, LARGEST);
        let (cued, everyday) = (
            yes(terms.cued(part.text, c.from, c.to, t)),
            yes(terms.everyday(part.text, c.from, c.to)),
        );
        let (close, wide, same) = (
            (near / 2.0).exp(),
            (near / 6.0).exp(),
            yes(dist <= VERY_SAME),
        );
        let (subject, around) = self
            .beside
            .say(&t.word, &Beside::around(part.text, c.from, c.to));
        [
            gap,
            dist,
            t.allowance,
            cued,
            everyday,
            word.len() as f32,
            sentence,
            alone,
            near,
            near / t.sound.len() as f32,
            ear,
            yes(by_ear && c.gap < LOWEST),
            same,
            close,
            wide,
            (gap / 6.0).exp(),
            everyday * close,
            ear * close,
            ear * wide,
            ear * dist,
            sentence.max(0.0),
            (-sentence - 6.0).max(0.0),
            alone.max(0.0),
            subject,
            around,
            same * gap,
            same * sentence,
            same * subject,
            same * around,
            same * everyday,
            everyday * around,
        ]
    }
}

/// which of the characters written about the frames `start` to `end` stand for the term heard there: those that suit the
/// sentence, the sound and the time best
fn cut(
    terms: &SoundTerms,
    term: &Term,
    sounds: usize,
    part: &Part,
    start: f32,
    end: f32,
) -> Option<(usize, usize)> {
    let (text, word) = (part.text, term.word.chars().collect::<Vec<char>>());
    let stop = |i: usize| STOPS.contains(text[i].0);
    let small = |i: usize| i < text.len() && is_small(text[i].0);
    let at = |i: usize| text.get(i).map_or(part.frames, |c| c.1) as f32;
    let mut best: Option<(f32, usize, usize)> = None;
    for a in (0..text.len())
        .filter(|&a| (start - 3.0..=start + 3.5).contains(&at(a)) && !stop(a) && !small(a))
    {
        for z in a + 1..=(a + sounds + 1).min(text.len()) {
            if stop(z - 1) || at(z - 1) > end + 3.0 {
                break;
            }
            if at(z - 1) < end - 3.5 || small(z) {
                continue;
            }
            let fit = part.sentence.with(a, z, &word)
                - 30.0 * terms.distance(&chars(&text[a..z]), term)
                - 4.0 * (at(a) - start - 1.0).abs()
                - 2.0 * (at(z) - end).abs();
            if best.is_none_or(|b| fit >= b.0) {
                best = Some((fit, a, z));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// whether the term already stands at the characters `a..z`, or right beside them, in another spelling
fn spelled(word: &str, plain: &str, a: usize, z: usize) -> bool {
    ALSO.iter()
        .filter(|w| w.0 == word)
        .flat_map(|w| w.1)
        .any(|form| {
            plain.match_indices(form).any(|(byte, _)| {
                let from = plain[..byte].chars().count();
                from <= z && a <= from + form.chars().count()
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIECES: [&str; 7] = ["顔", "面", "軟", "便", "が", "太", "鼓"];
    const SOUNDS: [&str; 6] = ["_", "ナ", "ン", "ベ", "ガ", "メ"];

    /// the weights given, all others 0
    fn rule(line: f32, some: &[(&str, f32)]) -> String {
        NAMES
            .iter()
            .map(|n| {
                format!(
                    "{n}\t{}\n",
                    some.iter().find(|w| w.0 == *n).map_or(0.0, |w| w.1)
                )
            })
            .collect::<String>()
            + &format!("# the sum\nline\t{line}\nconst\t0\n")
    }

    /// 顔面が is written over four frames, one sound said in each; the model finds 軟便 `gap` less likely
    fn repair(
        said: [&str; 4],
        gap: f32,
        rule: &str,
        keep: &[&str],
    ) -> (String, Vec<(String, bool)>) {
        repair_among("顔面", said, gap, rule, keep)
    }

    /// `everyday`: the word the repair by sound leaves alone
    fn repair_among(
        everyday: &str,
        said: [&str; 4],
        gap: f32,
        rule: &str,
        keep: &[&str],
    ) -> (String, Vec<(String, bool)>) {
        let vocab: Vec<String> = PIECES.iter().map(|s| s.to_string()).collect();
        let nv = vocab.len() + 1;
        let row = |hot: usize, other: usize| {
            let mut r = vec![-60f32; nv];
            r[other] = -0.1 - gap / 2.0;
            r[hot] = -0.1;
            r
        };
        let lp = [row(0, 2), row(7, 7), row(1, 3), row(4, 4)].concat();
        let enc: Vec<f32> = said
            .iter()
            .flat_map(|s| {
                SOUNDS
                    .iter()
                    .map(move |u| if u == s { 9.0 } else { 0.0 })
                    .chain([9.0])
            })
            .collect();
        let terms = SoundTerms::new("軟便\tナンベン\t\t0\n", everyday, "", &vocab);
        let usual = crate::terms::char_model::tests::singles(&[
            ('軟', -1.0),
            ('便', -1.0),
            ('顔', -2.0),
            ('面', -2.0),
            ('が', -1.0),
        ]);
        let s = SentenceTerms::new(
            usual,
            crate::terms::sound_reader::tests::plain(&SOUNDS),
            &beside(&[], &[]),
            rule,
        )
        .unwrap();
        let (text, fixes) = s.repair(
            &terms,
            &lp,
            nv,
            &enc,
            SOUNDS.len() + 1,
            4,
            &[(0, 0), (1, 2), (4, 3)],
            &vocab,
            keep.iter().copied(),
        );
        (text, fixes.into_iter().map(|f| (f.from, f.read)).collect())
    }

    const NANBEN: [&str; 4] = ["ナ", "ン", "ベ", "ン"];

    /// the model has not thought of the term at all: the ear finds it, and the characters written there
    #[test]
    fn found_by_ear() {
        let r = rule(1.0, &[("found_by_reader", 1.0), ("read", 0.5)]);
        assert_eq!(
            repair(NANBEN, 60.0, &r, &[]),
            ("軟便が".into(), vec![("顔面".into(), true)])
        );
        // one sound of four is another one: 9 less near, still looked at but not sure enough; three: not looked at
        assert_eq!(repair(["ナ", "ン", "メ", "ン"], 60.0, &r, &[]).0, "顔面が");
        assert_eq!(
            repair(
                ["ナ", "ン", "メ", "ン"],
                60.0,
                &rule(-4.0, &[("found_by_reader", 1.0), ("read", 0.5)]),
                &[]
            )
            .0,
            "軟便が"
        );
        assert_eq!(
            repair(["ガ", "ン", "メ", "ン"], 60.0, &rule(-99.0, &[]), &[]).0,
            "顔面が"
        );
        // a name written there stays
        assert_eq!(repair(NANBEN, 60.0, &r, &["顔面"]).0, "顔面が");
    }

    /// the model finds it nearly as likely, at the same place: one candidate, not two
    #[test]
    fn found_by_the_model() {
        let r = rule(-7.0, &[("gap", 1.0)]);
        assert_eq!(
            repair(NANBEN, 6.0, &r, &[]),
            ("軟便が".into(), vec![("顔面".into(), false)])
        );
        assert_eq!(repair(NANBEN, 8.0, &r, &[]).0, "顔面が");
    }

    /// where the repair by sound writes the same term, even odds are enough
    #[test]
    fn both_ways_agree() {
        let unsure = |sure: f32| rule(9.0, &[("letters", sure / 2.0)]);
        assert_eq!(
            (
                repair_among("", NANBEN, 6.0, &unsure(0.5), &[]).0.as_str(),
                repair_among("", NANBEN, 6.0, &unsure(-0.5), &[]).0.as_str()
            ),
            ("軟便が", "顔面が")
        );
        assert_eq!(
            repair_among("顔面", NANBEN, 6.0, &unsure(0.5), &[]).0,
            "顔面が"
        );
    }

    /// 健側 or 患側 for 縁側: written only when it is clearly surer than the other. The same for the postures, which borrow the
    /// sounds here, because no everyday word is near enough to two of them
    #[test]
    fn the_opposite_needs_a_lead() {
        const SAID: [&str; 7] = ["_", "ケ", "カ", "ン", "ガ", "ワ", "ザ"];
        let written = |letters: [&str; 5], table: &str, first: f32, second: f32| {
            let vocab: Vec<String> = letters.iter().map(|s| s.to_string()).collect();
            let nv = vocab.len() + 1;
            let row = |some: &[(usize, f32)]| {
                let mut r = vec![-60f32; nv];
                for &(i, x) in some {
                    r[i] = -0.1 - x;
                }
                r
            };
            let lp = [
                row(&[(0, 0.0), (2, first), (3, second)]),
                row(&[(5, 0.0)]),
                row(&[(1, 0.0), (4, 0.0)]),
                row(&[(5, 0.0)]),
            ]
            .concat();
            let terms = SoundTerms::new(table, "", "", &vocab);
            let s = SentenceTerms::new(
                crate::terms::char_model::tests::singles(&[]),
                crate::terms::sound_reader::tests::plain(&SAID),
                &beside(&[], &[]),
                &rule(-8.0, &[("gap", 1.0)]),
            )
            .unwrap();
            s.repair(
                &terms,
                &lp,
                nv,
                &[0.0; 32],
                SAID.len() + 1,
                4,
                &[(0, 0), (1, 2)],
                &vocab,
                std::iter::empty(),
            )
            .0
        };
        for (letters, table, one, other) in [
            (
                ["縁", "側", "健", "患", "位"],
                "健側\tケンガワ\t\t0\n患側\tカンガワ\t\t0\n",
                "健側",
                "患側",
            ),
            (
                ["縁", "側", "座", "臥", "位"],
                "座位\tケンガワ\t\t0\n臥位\tカンガワ\t\t0\n",
                "座位",
                "臥位",
            ),
            (
                ["縁", "側", "座", "立", "位"],
                "座位\tケンガワ\t\t0\n立位\tカンガワ\t\t0\n",
                "座位",
                "立位",
            ),
            (
                ["縁", "側", "臥", "立", "位"],
                "臥位\tケンガワ\t\t0\n立位\tカンガワ\t\t0\n",
                "臥位",
                "立位",
            ),
        ] {
            let as_it_was = letters[..2].concat();
            assert_eq!(
                (
                    written(letters, table, 2.0, 4.0),
                    written(letters, table, 4.0, 2.0)
                ),
                (one.to_string(), other.to_string())
            );
            assert_eq!(
                (
                    written(letters, table, 2.0, 3.0),
                    written(letters, table, 3.0, 2.0)
                ),
                (as_it_was.clone(), as_it_was)
            );
        }
        for one in ["健側", "患側", "座位", "臥位", "立位"] {
            assert!(
                opposite(one)
                    .iter()
                    .all(|other| *other != one && opposite(other).contains(&one)),
                "{one}"
            );
        }
        assert_eq!((opposite("立位").len(), opposite("側臥位").len()), (2, 0));
    }

    /// two characters ten times as usual each: the sentence is ln 100 = 4.6 more usual, the word alone as well
    #[test]
    fn an_act_is_not_changing_clothes() {
        for before in ["着替えのときに、叩く", "その", "トイレで不潔", "服を破る"]
        {
            assert!(is_action(before, "更衣"), "{before}");
        }
        for before in [
            "",
            "今朝の",
            "汗をかいたので、",
            "もう一度",
            "もう",
            "まず",
            "お風呂の前に",
            "早く",
        ] {
            assert!(!is_action(before, "更衣"), "{before}");
        }
        assert!(!is_action("不潔", "清拭"));
    }

    #[test]
    fn the_sentence_decides() {
        for name in ["sentence", "word", "sentence>0", "word>0"] {
            assert_eq!(
                repair(NANBEN, 6.0, &rule(4.6, &[(name, 1.0)]), &[]).0,
                "軟便が",
                "{name}"
            );
            assert_eq!(
                repair(NANBEN, 6.0, &rule(4.7, &[(name, 1.0)]), &[]).0,
                "顔面が",
                "{name}"
            );
        }
    }

    #[test]
    fn a_rule_without_a_weight_is_refused() {
        let make = |r: &str| {
            SentenceTerms::new(
                crate::terms::char_model::tests::singles(&[]),
                crate::terms::sound_reader::tests::plain(&SOUNDS),
                &beside(&[], &[]),
                r,
            )
        };
        let whole = rule(0.0, &[]);
        assert!(make(&whole).is_some());
        assert!(make(&whole.replace("same_sound\t0\n", "")).is_none());
        assert!(make(&whole.replace("line\t0\n", "")).is_none());
        assert!(make("").is_none());
    }

    #[test]
    fn one_file() {
        let part = |b: &[u8]| [&(b.len() as u32).to_le_bytes()[..], b].concat();
        let (rule, ear, usual) = (
            rule(0.0, &[]),
            crate::terms::sound_reader::tests::plain_file(&SOUNDS),
            crate::terms::char_model::tests::singles_file(&[('軟', -1.0)]),
        );
        let words = part(&beside(&[], &[]));
        let whole = [MAGIC, &part(rule.as_bytes()), &part(&ear), &words, &usual].concat();
        assert!(SentenceTerms::read(&whole).is_some());
        for n in [0, 7, 9, 40, whole.len() - usual.len(), whole.len() - 1] {
            assert!(SentenceTerms::read(&whole[..n]).is_none(), "{n}");
        }
        assert!(SentenceTerms::read(
            &[MAGIC, &part(b"line\t0\n"), &part(&ear), &words, &usual].concat()
        )
        .is_none());
        assert!(SentenceTerms::read(
            &[
                MAGIC,
                &part(rule.as_bytes()),
                &part(&ear),
                &part(&[0; 99]),
                &usual
            ]
            .concat()
        )
        .is_none());
    }

    /// the file in the app can be read: weights, network and statistics
    #[test]
    fn the_file_in_the_app() {
        let file = std::fs::read("../core/data/asr_sentence_terms.bin").unwrap();
        let s = SentenceTerms::read(&file).unwrap();
        assert!(s.line > 0.0);
        // how much better the first word suits the rest of the sentence than the second one does
        let suits = |sentence: &str, words: [&str; 2]| {
            let fit = |w: &str| {
                s.usual.score(sentence.replace('X', w).chars()) - s.usual.score(w.chars())
            };
            fit(words[0]) - fit(words[1])
        };
        assert!(suits("Xのタオルを温めてください", ["清拭", "正式"]) > 0.0);
        assert!(suits("Xな書類を出してください", ["正式", "清拭"]) > 0.0);
        for t in include_str!("../../../core/data/asr_sound_terms.tsv")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let kana = t.split('\t').nth(1).unwrap();
            assert!(s.reader.spell(kana).is_some(), "{kana}");
        }
    }

    /// the tables with these values, all others 0; the term 軟便. A sign alone is a pair with '\0'
    fn beside(care: &[(char, char, i8)], term: &[(char, char, i8)]) -> Vec<u8> {
        let table = |n: usize, some: &[(char, char, i8)]| {
            let mut t = vec![0u8; n];
            for &(a, b, v) in some {
                t[Beside::number(a, b) / (PAIRS / n)] = v as u8;
            }
            t
        };
        [
            &1u32.to_le_bytes()[..],
            &table(PAIRS, care),
            &table(SIGNS, term),
            "軟便\n".as_bytes(),
        ]
        .concat()
    }

    #[test]
    fn words_beside() {
        assert_eq!(
            (
                Beside::number('清', '拭'),
                Beside::number('部', '屋'),
                Beside::number('\0', '部') / 16
            ),
            (9318, 8804, 2411)
        ); // as in ColabMagi tests/test_asr_ja_sentence.py
        let text = |s: &str| s.chars().map(|c| (c, 0)).collect::<Vec<_>>();
        let around = |s: &str| Beside::around(&text(s), 0, 0);
        let b = Beside::read(&beside(
            &[('部', '屋', 30), ('屋', 'で', -10), ('で', '清', 100)],
            &[
                ('\0', '\0', 10),
                ('\0', '部', 20),
                ('部', '屋', 60),
                ('で', 'す', 100),
            ],
        ))
        .unwrap();
        // each pair once, and none that has a part of what may change
        let there = Beside::around(&text("部屋で 清拭、部屋で"), 4, 6);
        assert_eq!(
            (
                there.pairs.len(),
                b.say("軟便", &there),
                b.say("清拭", &there)
            ),
            (3, (1.0, 4.5), (1.0, 0.0))
        );
        // hiragana alone say nothing about the term
        assert_eq!(
            (
                around("してください。").signs,
                b.say("軟便", &around("です")).1
            ),
            (HashSet::from([0]), 0.5)
        );
        assert_eq!(
            b.say(
                "軟便",
                &Around {
                    pairs: vec![Beside::number('部', '屋'); 40],
                    signs: HashSet::new()
                }
            )
            .0,
            SUREST
        );
        assert!(Beside::read(&beside(&[], &[])[..PAIRS]).is_none());
    }

    #[test]
    fn another_spelling() {
        assert!(spelled("車椅子", "今日は車いすに乗る", 3, 6));
        assert!(spelled("車椅子", "今日は車いすに乗る", 6, 7));
        assert!(!spelled("車椅子", "今日は車いすに乗る", 7, 8));
        assert!(!spelled("離床", "今日は車いすに乗る", 3, 6));
    }
}
