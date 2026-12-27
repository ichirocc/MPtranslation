//! The words the user added (word_table, with their readings), written the user's way whenever they are said: 斉藤 for
//! 斎藤, カロナール for 軽ナール. Found as the care terms are (sound_repair.rs): what the model believed in and the
//! distance in sound have to agree. The care terms were chosen and measured one by one, these are not, so a word that
//! is easily a piece of something else has to show more:
//!  - a short word in kanji, mostly a person's name: only in place of the very sound (佐藤さん is somebody else than
//!    斉藤さん), with a title after it (さん, 様), or where neither hiragana alone (河合 in かわいい) nor an everyday word
//!    was written; hiragana alone is taken when it is the very reading, of four characters or more, and stands as a
//!    word of its own (たかはしに言う, not 人にしかわからない for 西川);
//!  - any other word: as a care term.

use super::sound_repair::{Fix, SoundTerms, CUE, LAMBDA, SAME, STRONG, THETA, VERY_NEAR};

const TITLES: [&str; 8] = ["さん", "さま", "様", "氏", "先生", "ちゃん", "くん", "君"];
/// characters and sounds of a word in kanji, at most, to be taken for a name
const NAME: usize = 3;
const NAME_SOUNDS: usize = 8;
/// characters of a name written in hiragana alone, at least. With this and `alone`, 98 names of the kind put 7 of 422,203
/// lines of everyday chat in question (えんどう豆), without `alone` 40
const NAME_KANA: usize = 4;
/// what stands before and after a word of its own, besides marks
const BEFORE: &str = "はがのをにでともへや";
const AFTER: [&str; 15] = [
    "に", "は", "を", "が", "の", "で", "へ", "と", "から", "まで", "も", "や", "って", "です",
    "だ",
];
/// readings in names that the dictionary of characters does not have (渡辺)
const IN_NAMES: [(char, &str); 3] = [('辺', "なべ"), ('邊', "なべ"), ('邉', "なべ")];

pub struct MyWords(SoundTerms);

fn is_kanji(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || c == '々'
}
fn is_hiragana(c: char) -> bool {
    ('ぁ'..='ゖ').contains(&c) || c == 'ー'
}

/// the characters from hiragana to katakana, or back
fn kana(s: &str, katakana: bool) -> String {
    s.chars()
        .map(|c| match c {
            'ぁ'..='ゖ' if katakana => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            'ァ'..='ヶ' if !katakana => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// whether the hiragana at `from..to` stands as a word of its own; えんどう豆 is no 遠藤
fn alone(text: &[(char, usize)], from: usize, to: usize) -> bool {
    let after: String = text[to..].iter().take(3).map(|x| x.0).collect();
    from.checked_sub(1).is_none_or(|i| {
        BEFORE.contains(text[i].0) || !is_hiragana(text[i].0) && !is_kanji(text[i].0)
    }) && (after
        .chars()
        .next()
        .is_none_or(|c| !is_hiragana(c) && c != '豆')
        || TITLES.iter().chain(&AFTER).any(|a| after.starts_with(a)))
}

impl MyWords {
    /// `rows`: a word and its reading in kana a line, separated by a tab; others are left out. `guard`: SoundTerms::new
    pub fn new(rows: &str, guard: &str, vocab: &[String]) -> MyWords {
        // a name may have a character the model lacks: its reading is looked for as well
        let lines: String = rows
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .filter(|(w, r)| !w.is_empty() && !r.is_empty() && !w.contains('|'))
            .map(|(w, r)| {
                format!(
                    "{w}\t{}\t{w}|{}|{}\t0\n",
                    kana(r, true),
                    kana(r, false),
                    kana(r, true)
                )
            })
            .collect();
        let mut terms = SoundTerms::new(&lines, guard, "", vocab);
        terms.mixed = true;
        for (c, r) in IN_NAMES {
            terms.also_read(c, r);
        }
        MyWords(terms)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.0.terms.iter().map(|t| t.word.as_str())
    }

    /// puts the words right in the written characters (SoundTerms::characters); returns what was changed. `keep`: words
    /// left as they are when written
    pub fn repair<'a>(
        &'a self,
        lp: &[f32],
        nv: usize,
        len: usize,
        text: &mut Vec<(char, usize)>,
        keep: impl Iterator<Item = &'a str>,
    ) -> Vec<Fix> {
        let mut found = vec![];
        for c in self
            .0
            .candidates(lp, nv, len, text, |_| THETA - CUE - SAME, None)
        {
            let word = &self.0.terms[c.term];
            let (piece, after): (Vec<char>, String) = (
                text[c.from..c.to].iter().map(|x| x.0).collect(),
                text[c.to..].iter().take(3).map(|x| x.0).collect(),
            );
            let titled = TITLES.iter().any(|t| after.starts_with(t));
            let everyday = self.0.everyday(text, c.from, c.to);
            let name = word.word.chars().all(is_kanji)
                && word.word.chars().count() <= NAME
                && word.sound.len() <= NAME_SOUNDS;
            let near = c.distance <= VERY_NEAR;
            let score = c.gap - LAMBDA * c.distance;
            let (allowed, more) = if name && titled {
                (near, CUE)
            } else if name {
                let kana = piece.iter().all(|&c| is_hiragana(c));
                (
                    near && !everyday
                        && (!kana
                            || c.distance == 0.0
                                && piece.len() >= NAME_KANA
                                && alone(text, c.from, c.to)),
                    0.0,
                )
            } else {
                (score >= STRONG || !everyday, 0.0)
            };
            let total = score + more + if near && !everyday { SAME } else { 0.0 };
            if allowed && total >= THETA {
                found.push(self.0.found(text, total, &c, false));
            }
        }
        let done = self.0.chosen(text, found, keep);
        for (a, z, f) in done.iter().rev() {
            let (first, last, n) = (text[*a].1, text[*z - 1].1, f.to.chars().count());
            let word: Vec<(char, usize)> =
                f.to.chars()
                    .enumerate()
                    .map(|(i, c)| (c, first + (last - first) * i / n.max(2).saturating_sub(1)))
                    .collect();
            text.splice(*a..*z, word);
        }
        done.into_iter().map(|d| d.2).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// what stands in the text after the repair: `said` is written one character a frame, and the model believes in
    /// `also` at the same frames, `gap` less in all
    fn after(rows: &str, guard: &str, said: &str, at: usize, also: &str, gap: f32) -> String {
        let mut vocab: Vec<String> = vec![];
        for c in said.chars().chain(also.chars()) {
            if !vocab.contains(&c.to_string()) {
                vocab.push(c.to_string());
            }
        }
        let id = |c: char| vocab.iter().position(|v| *v == c.to_string()).unwrap();
        let (nv, n) = (vocab.len() + 1, also.chars().count());
        let mut lp = vec![-40f32; nv * said.chars().count()];
        for (t, c) in said.chars().enumerate() {
            lp[t * nv + id(c)] = 0.0;
        }
        for (i, c) in also.chars().enumerate() {
            let x = &mut lp[(at + i) * nv + id(c)];
            *x = x.max(-gap / n as f32);
        }
        let mut text: Vec<(char, usize)> = said.chars().enumerate().map(|(i, c)| (c, i)).collect();
        MyWords::new(rows, guard, &vocab).repair(
            &lp,
            nv,
            said.chars().count(),
            &mut text,
            std::iter::empty(),
        );
        assert!(text.windows(2).all(|w| w[0].1 <= w[1].1), "{text:?}");
        text.into_iter().map(|c| c.0).collect()
    }

    #[test]
    fn a_name_needs_a_title_or_the_very_sound() {
        let (kawai, ito) = ("河合\tかわい\n", "伊東\tイトウ\n");
        assert_eq!(
            after(kawai, "", "川井さんです", 0, "河合", 6.0),
            "河合さんです"
        );
        assert_eq!(after(kawai, "", "かわいい犬", 0, "河合", 3.0), "かわいい犬");
        assert_eq!(
            after(ito, "伊藤\n", "伊藤さんです", 0, "伊東", 6.0),
            "伊東さんです"
        );
        assert_eq!(after(ito, "", "したいとき", 2, "伊東", 6.0), "したいとき");
        assert_eq!(
            after("斉藤\tさいとう\n", "", "佐藤さんは", 0, "斉藤", 3.0),
            "佐藤さんは"
        );
        assert_eq!(after(ito, "", "愛という", 0, "伊東", 6.0), "愛という");
    }

    #[test]
    fn a_name_in_hiragana_alone_is_a_word_of_its_own() {
        let (nishikawa, takahashi) = ("西川\tにしかわ\n", "高橋\tたかはし\n");
        assert_eq!(
            after(takahashi, "", "昨日はたかはしに言う", 3, "高橋", 6.0),
            "昨日は高橋に言う"
        );
        assert_eq!(
            after(nishikawa, "", "にしかわへ行く", 0, "西川", 6.0),
            "西川へ行く"
        );
        assert_eq!(
            after(nishikawa, "", "人にしかわからない", 1, "西川", 6.0),
            "人にしかわからない"
        );
        assert_eq!(
            after(nishikawa, "", "君だけにしかわからない", 3, "西川", 6.0),
            "君だけにしかわからない"
        );
        assert_eq!(
            after(takahashi, "", "たかはらに言う", 0, "高橋", 6.0),
            "たかはらに言う"
        );
        assert_eq!(
            after("遠藤\tえんどう\n", "", "えんどう豆です", 0, "遠藤", 6.0),
            "えんどう豆です"
        );
        assert_eq!(
            after("遠藤\tえんどう\n", "", "えんどうに言う", 0, "遠藤", 6.0),
            "遠藤に言う"
        );
    }

    #[test]
    fn a_word_in_katakana_does_not_take_the_place_of_an_everyday_one() {
        let row = "メマリー\tメマリー\n";
        assert_eq!(
            after(row, "メモリー\n", "メモリーを", 0, "メマリー", 32.0),
            "メモリーを"
        );
        assert_eq!(
            after(row, "", "メモリーを", 0, "メマリー", 32.0),
            "メマリーを"
        );
    }

    /// kanji with hiragana of the very sound, and rows that cannot be used
    #[test]
    fn mixed_spelling() {
        assert_eq!(
            after(
                "ひだまり荘\tひだまりそう\n個浴\t\n\tあ\n#\n",
                "",
                "日だまり荘に",
                0,
                "ひだまり荘",
                8.0
            ),
            "ひだまり荘に"
        );
    }
}
