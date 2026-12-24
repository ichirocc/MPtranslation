//! What was said, sound by sound. The recognizer's own numbers show the characters it believes in: once it has taken
//! 軟便 for 顔面, the sounds that spoke against it are hardly seen there. This small network (two layers, 8 bits) reads
//! the kana, one sound (mora) at a time and two results per 80 ms frame, from the same encoder output and knows no words.
//! Trained on people reading aloud (FLEURS) and open machine voices (Kokoro-82M) by ColabMagi asr/sentence_learn.py; see
//! NOTICE.txt.

use std::collections::HashMap;

const MAGIC: &[u8] = b"MJSR1\0\0\0";
/// no sound begins here
const NONE: usize = 0;
/// frames to each side the second layer looks at
const AROUND: usize = 2;

/// weights in 8 bits, each result with its own scale
struct Layer {
    inputs: usize,
    w: Vec<i8>,
    scale: Vec<f32>,
    bias: Vec<f32>,
}

impl Layer {
    fn run(&self, x: &[f32], k: usize) -> f32 {
        let w = &self.w[k * self.inputs..(k + 1) * self.inputs];
        // sixteen sums side by side: the compiler may use the wide registers, which one running sum does not let it
        let mut sums = [0f32; 16];
        let (a, b) = (w.chunks_exact(16), x.chunks_exact(16));
        let rest: f32 = a
            .remainder()
            .iter()
            .zip(b.remainder())
            .map(|(&w, &x)| w as f32 * x)
            .sum();
        for (w, x) in a.zip(b) {
            for i in 0..16 {
                sums[i] += w[i] as f32 * x[i];
            }
        }
        self.bias[k] + self.scale[k] * (sums.iter().sum::<f32>() + rest)
    }
}

pub struct SoundReader {
    units: Vec<String>,
    ids: HashMap<String, usize>,
    first: Layer,
    second: Layer,
    last: Layer,
}

impl SoundReader {
    pub fn read(data: &[u8]) -> Option<SoundReader> {
        let mut rest = data.strip_prefix(MAGIC)?;
        let mut take = |n: usize| -> Option<&[u8]> {
            if n > rest.len() {
                return None;
            }
            let (a, b) = rest.split_at(n);
            rest = b;
            Some(a)
        };
        let words = |b: &[u8]| -> Vec<u32> {
            b.chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect()
        };
        let n: Vec<usize> = words(take(12)?).into_iter().map(|x| x as usize).collect();
        let (inputs, hidden, units) = (n[0], n[1], n[2]);
        let mut layer = |inputs: usize, results: usize| -> Option<Layer> {
            let w = take(inputs.checked_mul(results)?)?
                .iter()
                .map(|&x| x as i8)
                .collect();
            let mut floats = || {
                Some(
                    words(take(4 * results)?)
                        .into_iter()
                        .map(f32::from_bits)
                        .collect::<Vec<f32>>(),
                )
            };
            Some(Layer {
                inputs,
                w,
                scale: floats()?,
                bias: floats()?,
            })
        };
        let (first, second, last) = (
            layer(inputs, hidden)?,
            layer(hidden * (2 * AROUND + 1), hidden)?,
            layer(hidden, 2 * units)?,
        );
        let n = words(take(4)?)[0] as usize;
        let names: Vec<String> = std::str::from_utf8(take(n)?)
            .ok()?
            .split('\n')
            .map(String::from)
            .collect();
        let ids = names
            .iter()
            .enumerate()
            .skip(NONE + 1)
            .map(|(i, u)| (u.clone(), i))
            .collect();
        (names.len() == units).then_some(SoundReader {
            units: names,
            ids,
            first,
            second,
            last,
        })
    }

    /// [2 * len][sounds]: how much less likely each sound is than the likeliest one of that half frame (0)
    pub fn hear(&self, enc: &[f32], d: usize, len: usize) -> Vec<f32> {
        if d != self.first.inputs || enc.len() < d * len {
            return vec![];
        }
        let h = self.first.bias.len();
        let a: Vec<f32> = (0..len)
            .flat_map(|t| (0..h).map(move |k| self.first.run(&enc[t * d..(t + 1) * d], k).max(0.0)))
            .collect();
        let mut out = Vec::with_capacity(2 * len * self.units.len());
        let mut near = vec![0f32; h * (2 * AROUND + 1)];
        for t in 0..len {
            for (i, x) in near.chunks_mut(h).enumerate() {
                match (t + i).checked_sub(AROUND).filter(|&s| s < len) {
                    Some(s) => x.copy_from_slice(&a[s * h..(s + 1) * h]),
                    None => x.fill(0.0),
                }
            }
            let y: Vec<f32> = (0..h)
                .map(|k| a[t * h + k] + self.second.run(&near, k).max(0.0))
                .collect();
            for half in 0..2 {
                let from = out.len();
                out.extend(
                    (0..self.units.len()).map(|u| self.last.run(&y, half * self.units.len() + u)),
                );
                let m = out[from..].iter().copied().fold(f32::MIN, f32::max);
                out[from..].iter_mut().for_each(|x| *x -= m);
            }
        }
        out
    }

    /// the sounds of a reading in kana, long vowels written out (タイコウ: タ イ コ オ); None: a sound the reader does not know
    pub fn spell(&self, kana: &str) -> Option<Vec<usize>> {
        const ROWS: [(char, &str); 5] = [
            ('ア', "アカサタナハマヤラワガザダバパャァ"),
            ('イ', "イキシチニヒミリギジヂビピィ"),
            ('ウ', "ウクスツヌフムユルグズヅブプュゥヴ"),
            ('エ', "エケセテネヘメレゲゼデベペェ"),
            ('オ', "オコソトノホモヨロヲゴゾドボポョォ"),
        ];
        let mut all: Vec<char> = vec![];
        for c in kana.chars() {
            let c = if ('ぁ'..='ゖ').contains(&c) {
                char::from_u32(c as u32 + 0x60)?
            } else {
                c
            };
            let vowel = all
                .last()
                .and_then(|p| ROWS.iter().find(|r| r.1.contains(*p)))
                .map(|r| r.0);
            all.push(match (c, vowel) {
                ('ー', Some(v)) => v,
                ('イ', Some('エ')) => 'エ',
                ('ウ', Some('オ')) => 'オ',
                ('ヅ', _) => 'ズ',
                ('ヂ', _) => 'ジ',
                _ => c,
            });
        }
        let mut out: Vec<usize> = vec![];
        let mut i = 0;
        while i < all.len() {
            let n = if all
                .get(i + 1)
                .is_some_and(|c| "ャュョァィゥェォヮ".contains(*c))
            {
                2
            } else {
                1
            };
            let s: String = all[i..i + n].iter().collect();
            out.push(
                *self
                    .ids
                    .get(&s)
                    .or_else(|| self.ids.get(&all[i].to_string()))?,
            );
            i += n;
        }
        Some(out)
    }

    /// where these sounds fit best in the whole part: (how nearly, as `nearness`; the first half frame; the last one)
    pub fn place(&self, heard: &[f32], sounds: &[usize]) -> Option<(f32, usize, usize)> {
        if sounds.is_empty() {
            return None;
        }
        let (states, longest) = (2 * sounds.len() - 1, 8 * sounds.len() + 12);
        let state = |j: usize| {
            if j.is_multiple_of(2) {
                sounds[j / 2]
            } else {
                NONE
            }
        };
        let mut at = vec![(f32::MIN, 0usize); states];
        let mut best: Option<(f32, usize, usize)> = None;
        for (t, row) in heard.chunks_exact(self.units.len()).enumerate() {
            for j in (0..states).rev() {
                let mut p = at[j];
                if j > 0 && at[j - 1].0 > p.0 {
                    p = at[j - 1];
                }
                if j > 1 && j % 2 == 0 && state(j) != state(j - 2) && at[j - 2].0 > p.0 {
                    p = at[j - 2];
                }
                let mut s = if p.0 > f32::MIN && t - p.1 < longest {
                    (p.0 + row[state(j)], p.1)
                } else {
                    (f32::MIN, 0)
                };
                if j == 0 && row[state(0)] > s.0 {
                    s = (row[state(0)], t);
                }
                at[j] = s;
            }
            let e = at[states - 1];
            if e.0 > best.map_or(f32::MIN, |b| b.0) {
                best = Some((e.0, e.1, t));
            }
        }
        best
    }

    /// how nearly these sounds were what was said, in one place: 0 when the reader itself reads them there. The
    /// alignment begins at half frame `from` or later and ends between `first` and `last`
    pub fn nearness(
        &self,
        heard: &[f32],
        sounds: &[usize],
        from: usize,
        first: usize,
        last: usize,
    ) -> f32 {
        let (n, mut best) = (self.units.len(), f32::MIN);
        if sounds.is_empty() {
            return best;
        }
        let state = |j: usize| {
            if j.is_multiple_of(2) {
                sounds[j / 2]
            } else {
                NONE
            }
        };
        let mut score = vec![f32::MIN; 2 * sounds.len() - 1];
        for (t, row) in heard
            .chunks_exact(n)
            .enumerate()
            .take(last.saturating_add(1))
            .skip(from)
        {
            for j in (0..score.len()).rev() {
                let mut s = if j == 0 {
                    score[0].max(0.0)
                } else {
                    score[j].max(score[j - 1])
                };
                // from sound to sound without a pause, unless it is the same sound twice
                if j > 1 && j % 2 == 0 && state(j) != state(j - 2) {
                    s = s.max(score[j - 2]);
                }
                score[j] = if s > f32::MIN { s + row[state(j)] } else { s };
            }
            if t >= first {
                best = best.max(score[score.len() - 1]);
            }
        }
        best
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// a network that passes its `inputs` numbers on, and hears by them: (half of the frame, sound, input) with weight 1
    fn file(units: &[&str], inputs: usize, hears: &[(usize, usize, usize)]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for n in [inputs, inputs, units.len()] {
            b.extend((n as u32).to_le_bytes());
        }
        let mut layer = |wide: usize, results: usize, ones: &[(usize, usize)]| {
            let mut w = vec![0u8; wide * results];
            for (k, i) in ones {
                w[k * wide + i] = 1;
            }
            b.extend(w);
            b.extend(1f32.to_le_bytes().repeat(results));
            b.extend(vec![0u8; 4 * results]);
        };
        layer(
            inputs,
            inputs,
            &(0..inputs).map(|i| (i, i)).collect::<Vec<_>>(),
        );
        layer(inputs * (2 * AROUND + 1), inputs, &[]);
        layer(
            inputs,
            2 * units.len(),
            &hears
                .iter()
                .map(|h| (h.0 * units.len() + h.1, h.2))
                .collect::<Vec<_>>(),
        );
        let names = units.join("\n");
        b.extend((names.len() as u32).to_le_bytes());
        b.extend(names.bytes());
        b
    }

    /// two inputs: the first is the first sound in the first half of the frame, the second the next one in the second half
    fn small(units: &[&str]) -> Vec<u8> {
        file(
            units,
            2,
            if units.len() > 2 {
                &[(0, 1, 0), (1, 2, 1)]
            } else {
                &[(0, 1, 0)]
            },
        )
    }

    /// an input for each sound, said in the first half of the frame, and one more for the silence in the second
    pub(crate) fn plain(units: &[&str]) -> SoundReader {
        SoundReader::read(&plain_file(units)).unwrap()
    }

    pub(crate) fn plain_file(units: &[&str]) -> Vec<u8> {
        file(
            units,
            units.len() + 1,
            &(0..units.len())
                .map(|u| (0, u, u))
                .chain([(1, NONE, units.len())])
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn hears_and_finds() {
        let r = SoundReader::read(&small(&["_", "タ", "イ"])).unwrap();
        // one frame, both inputs 3: タ in its first half, イ in its second, each 3 above the others
        let h = r.hear(&[3.0, 3.0], 2, 1);
        assert_eq!(h, [-3.0, 0.0, -3.0, -3.0, -3.0, 0.0]);
        let s = |k: &str| r.spell(k).unwrap();
        assert_eq!(r.nearness(&h, &s("タイ"), 0, 0, 9), 0.0);
        assert_eq!(r.nearness(&h, &s("イ"), 0, 0, 0), -3.0);
        assert_eq!(r.nearness(&h, &s("イタ"), 0, 0, 9), -6.0);
        // nothing left of it to look at
        assert_eq!(r.nearness(&h, &s("タイ"), 1, 0, 9), f32::MIN);
        assert!(r.hear(&[3.0, 3.0], 3, 1).is_empty());
    }

    #[test]
    fn spells() {
        let r = SoundReader::read(&small(&[
            "_", "タ", "イ", "コ", "オ", "セ", "エ", "ニョ", "ジ",
        ]))
        .unwrap();
        assert_eq!(r.spell("タイコウ"), Some(vec![1, 2, 3, 4]));
        assert_eq!(r.spell("せいたい"), Some(vec![5, 6, 1, 2]));
        assert_eq!(r.spell("ニョーイヂ"), Some(vec![7, 4, 2, 8]));
        // a sound it does not know, and one it knows without its small kana
        assert_eq!(r.spell("ヌ"), None);
        assert_eq!(r.spell("ジャ"), Some(vec![8]));
    }

    #[test]
    fn finds_the_place() {
        let r = SoundReader::read(&small(&["_", "タ", "イ"])).unwrap();
        let (n, t, i) = ([0.0, -5.0, -5.0], [-5.0, 0.0, -5.0], [-5.0, -5.0, 0.0]);
        // タイ after two silent half frames, a worse タイ later
        let h = [n, n, t, i, n, t, n, n].concat();
        assert_eq!(r.place(&h, &r.spell("タイ").unwrap()), Some((0.0, 2, 3)));
        assert_eq!(r.place(&h, &r.spell("イタ").unwrap()), Some((0.0, 3, 5)));
        assert_eq!(
            r.place(&h, &r.spell("タイタイ").unwrap()),
            Some((-5.0, 2, 6))
        );
        assert_eq!(r.place(&h, &[]), None);
        assert_eq!(r.place(&[], &r.spell("タイ").unwrap()), None);
    }

    /// the same sound twice needs a pause between
    #[test]
    fn twice() {
        let r = SoundReader::read(&small(&["_", "オ"])).unwrap();
        let (o, n) = ([-9.0, 0.0], [0.0, -9.0]);
        assert_eq!(r.nearness(&[o, o].concat(), &[1, 1], 0, 0, 9), f32::MIN);
        assert_eq!(r.nearness(&[o, o, o].concat(), &[1, 1], 0, 0, 9), -9.0);
        assert_eq!(r.nearness(&[o, n, o].concat(), &[1, 1], 0, 0, 9), 0.0);
    }

    #[test]
    fn a_broken_file_is_refused() {
        let b = small(&["_", "タ"]);
        assert!(SoundReader::read(&b).is_some());
        assert!(SoundReader::read(&b[..b.len() - 1]).is_none());
        assert!(SoundReader::read(&b[1..]).is_none());
    }
}
