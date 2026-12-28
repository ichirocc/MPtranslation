//! The words the user added (word_table, with their readings), written the user's way whenever they are said: 斉藤 for
//! 斎藤, カロナール for 軽ナール. Found as the care terms are (sound_repair.rs): what the model believed in and the
//! distance in sound have to agree. The care terms were chosen and measured one by one, these are not, so a word that
//! is easily a piece of something else has to show more:
//!  - a short word in kanji, mostly a person's name: only in place of the very sound (佐藤さん is somebody else than
//!    斉藤さん), with a title after it (さん, 様), or where neither hiragana alone (河合 in かわいい) nor an everyday word
//!    was written; hiragana alone is taken when it is the very reading, of four characters or more, and stands as a
//!    word of its own (たかはしに言う, not 人にしかわからない for 西川);
//!  - any other word: as a care term.
//!
//! Besides (2026-12-28, measured on invented names): a long name of the very sound needs less belief of the model
//! (LONG), a sound of a name with a title may be voiced (VOICED), characters ending in hiragana are a word with what
//! follows it and never a name in kanji (方の is not 交野), a word in hiragana takes the place of the same reading in kanji
//! (木漏れ日 for こもれび, SPELLED) or in katakana after another word (ホームスズラン); in the sounds, は, へ and を also
//! count as said (ケイは寮 for 恵和寮) and a pause written inside a name is passed over (sound_repair.rs, `mixed`).
//! A title after a given name counts too for the very sound (尾野花子さん written 小野花子さん), unless the piece is in
//! hiragana or a given name in kana starts with a particle (はなこ is taken for は + なこ).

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
/// how far in sound a name with a title may be: a sound of the name voiced (東海林さん written 庄司さん)
const VOICED: f32 = 0.12;
/// a name of the very sound gets LONG for each sound past SHORT, at most LONGEST: the model hardly believes in the
/// characters of a name it does not know (慈照苑 written 自傷園), and a long name of the very sound is seldom an accident
const LONG: f32 = 2.0;
const SHORT: usize = 4;
const LONGEST: f32 = 8.0;
/// sounds of a word in hiragana, at least, to be put back in place of the same reading in kanji
const SPELLED: usize = 7;
/// a given name between a family name and its title (小野花子さん): kanji up to GIVEN, or kana up to GIVEN + 1, not
/// starting with a particle
const GIVEN: usize = 3;

/// readings in names that the dictionary of characters does not have (渡辺, 熊谷)
const IN_NAMES: [(char, &str); 4] = [('辺', "なべ"), ('邊', "なべ"), ('邉', "なべ"), ('谷', "や")];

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

/// whether a title follows `to`, right after it (Some(true)) or, after a piece not in hiragana, after a given name
/// (Some(false))
fn titled(text: &[(char, usize)], to: usize, given: bool) -> Option<bool> {
    let after: Vec<char> = text[to..].iter().take(GIVEN + 1 + 2).map(|x| x.0).collect();
    let title_at = |i: usize| {
        TITLES
            .iter()
            .any(|t| after[i..].iter().collect::<String>().starts_with(t))
    };
    let kanji = after
        .iter()
        .take_while(|&&c| is_kanji(c))
        .count()
        .min(GIVEN);
    let kana = after
        .iter()
        .take_while(|&&c| is_hiragana(c) || ('ァ'..='ヺ').contains(&c))
        .count()
        .min(GIVEN + 1);
    let particle = after.first().is_some_and(|&c| BEFORE.contains(c));
    if title_at(0) {
        Some(true)
    } else if given && ((1..=kanji).any(title_at) || !particle && (2..=kana).any(title_at)) {
        Some(false)
    } else {
        None
    }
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
            .candidates(lp, nv, len, text, |_| THETA - SAME - CUE.max(LONGEST), None)
        {
            let word = &self.0.terms[c.term];
            let piece: Vec<char> = text[c.from..c.to].iter().map(|x| x.0).collect();
            // after a given name only the very sound: 遠野景子さん is somebody else than 河野景子さん
            let titled = titled(text, c.to, !piece.iter().all(|&c| is_hiragana(c)))
                .is_some_and(|right| right || c.distance == 0.0);
            let name = word.word.chars().all(is_kanji)
                && word.word.chars().count() <= NAME
                && word.sound.len() <= NAME_SOUNDS;
            let kana = piece.iter().all(|&c| is_hiragana(c));
            // 木漏れ日 for こもれび: the same word in other characters, not a piece of a longer one (片栗粉)
            let spelled = word.word.chars().all(is_hiragana)
                && c.distance == 0.0
                && word.sound.len() >= SPELLED
                && piece.iter().any(|&c| is_kanji(c))
                && !self.0.fragment(text, c.from, c.to);
            let everyday = !spelled && self.0.everyday(text, c.from, c.to);
            // 方の for 交野, 見たらい for 御手洗: a word with what follows it
            let particle = !titled
                && !kana
                && piece.last().is_some_and(|c| ('ぁ'..='ゖ').contains(c))
                && !word.word.chars().all(is_hiragana);
            let near = c.distance <= VERY_NEAR;
            let score = c.gap - LAMBDA * c.distance;
            let long = if near && !everyday {
                (LONG * word.sound.len().saturating_sub(SHORT) as f32).min(LONGEST)
            } else {
                0.0
            };
            let (allowed, more) = if particle {
                (false, 0.0)
            } else if spelled {
                (true, 0.0)
            } else if name && titled {
                (c.distance <= VOICED, CUE)
            } else if name {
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
            let total = score + more + long + if near && !everyday { SAME } else { 0.0 };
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

    /// the particle は for the わ of a name, and a pause written inside it
    #[test]
    fn a_name_the_model_does_not_know() {
        let row = "恵和寮\tけいわりょう\n";
        assert_eq!(
            after(row, "", "ケイは寮から", 0, "恵和寮", 12.0),
            "恵和寮から"
        );
        assert_eq!(
            after(row, "", "ケイは、寮から", 0, "恵和寮", 12.0),
            "恵和寮から"
        );
        // the model hardly believes in the characters: a long name of the very sound still passes
        assert_eq!(
            after(
                "慈照苑\tじしょうえん\n",
                "",
                "自傷園から",
                0,
                "慈照苑",
                24.0
            ),
            "慈照苑から"
        );
    }

    /// a word with what follows it is no name: 方の is not 交野
    #[test]
    fn not_a_word_with_a_particle() {
        assert_eq!(
            after("交野\tかたの\n", "", "方の話", 0, "交野", 6.0),
            "方の話"
        );
        assert_eq!(
            after("御手洗\tみたらい\n", "", "見たらいい", 0, "御手洗", 6.0),
            "見たらいい"
        );
    }

    #[test]
    fn a_voiced_sound_in_a_name_with_a_title() {
        assert_eq!(
            after(
                "東海林\tしょうじ\n",
                "庄司\n",
                "庄司さんが",
                0,
                "東海林",
                12.0
            ),
            "東海林さんが"
        );
    }

    /// a family name with its given name before the title: the title still counts, not after a particle or hiragana
    #[test]
    fn a_title_after_the_given_name() {
        let row = "尾野\tおの\n";
        assert_eq!(
            after(row, "小野\n", "小野花子さんが", 0, "尾野", 6.0),
            "尾野花子さんが"
        );
        assert_eq!(
            after(row, "小野\n", "小野さちこさんが", 0, "尾野", 6.0),
            "尾野さちこさんが"
        );
        assert_eq!(
            after(row, "小野\n", "小野とさちこさんが", 0, "尾野", 6.0),
            "小野とさちこさんが"
        );
        assert_eq!(
            after(
                "東海林\tしょうじ\n",
                "庄司\n",
                "庄司花子さんが",
                0,
                "東海林",
                12.0
            ),
            "庄司花子さんが"
        );
    }

    /// a word in hiragana written in katakana after another, or in kanji of the same reading
    #[test]
    fn the_user_spelling() {
        let row = "すずらん\tすずらん\n";
        assert_eq!(
            after(row, "", "ホームスズランに", 3, "すずらん", 6.0),
            "ホームすずらんに"
        );
        assert_eq!(
            after(
                "こもれび\tこもれび\n",
                "木漏れ日\n",
                "木漏れ日から",
                0,
                "こもれび",
                16.0
            ),
            "こもれびから"
        );
        assert_eq!(
            after("すずき\tすずき\n", "鈴木\n", "鈴木から", 0, "すずき", 12.0),
            "鈴木から"
        );
        assert_eq!(
            after(
                "かたくり\tかたくり\n",
                "片栗粉\n",
                "片栗粉を",
                0,
                "かたくり",
                12.0
            ),
            "片栗粉を"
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
