//! Other wordings of a translation, on request (the Android app's jane.Alternatives): the model
//! draws a few translations of the same sentence instead of its most likely one, those that say
//! something else than the shown one are dropped, and each of the rest is given with its
//! translation back into Japanese, because the user reads neither Nepali nor Vietnamese.
//! "Something else" is read from the Japanese of both: numbers, a denial, a ban, a request, a
//! question, and who does it. Before that the model is asked how well the source follows from the
//! wording (`Model::held`): one that lost a part of the sentence scores far below the shown
//! translation. Neither can prove that a wording is right: the back translation is for the user
//! to judge by.
use crate::check::jregex::p;
use fancy_regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// at most this many wordings are offered, drawn in at most `DRAWS` tries
pub const OFFERED: usize = 3;
pub const DRAWS: u64 = 6;
pub const TEMPERATURE: f32 = 0.8;
/// A wording may hold this much less of the source than the shown translation does (mean log
/// probability per token; measured on the Android app with 60 sentences).
const MAX_LOSS: f32 = 0.45;
/// longer texts would take minutes, and one wording for all of their sentences is not wanted
pub const MAX_TEXT: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub text: String,
    /// its Japanese ("" when the text is Japanese itself)
    pub back: String,
}

/// The search was cut off, or the model failed.
#[derive(Debug, PartialEq, Eq)]
pub struct Cut;

/// The translation model, for one sentence.
pub trait Model {
    /// A finished translation drawn with `seed`; "" for one that is no use.
    fn draw(&mut self, seed: u64) -> Result<String, Cut>;
    /// The most likely Japanese of a translation.
    fn back(&mut self, text: &str) -> Result<String, Cut>;
    /// The mean log probability of the source after a translation; NaN: not known.
    fn held(&mut self, text: &str) -> Result<f32, Cut>;
}

/// Whether other wordings can be looked for: Japanese on one side, one short text.
pub fn offered(src: &str, tgt: &str, text: &str) -> bool {
    let t = text.trim();
    let other = match (src, tgt) {
        ("ja", o) | (o, "ja") => o,
        _ => return false,
    };
    matches!(other, "ne" | "vi")
        && !t.is_empty()
        && t.encode_utf16().count() <= MAX_TEXT
        && !t.contains('\n')
}

/// `read`: what the model reads for the source. `shown`: the translation on the screen, never
/// offered again. `found` gets each wording as soon as it is found (the search takes seconds).
pub fn find(
    model: &mut dyn Model,
    src: &str,
    tgt: &str,
    read: &str,
    shown: &str,
    found: &mut dyn FnMut(Choice),
) -> Result<usize, Cut> {
    if read.trim().is_empty() || shown.trim().is_empty() {
        return Ok(0);
    }
    let to_ja = tgt == "ja";
    let mut seen = std::collections::HashSet::from([key(shown)]);
    // what a wording has to say, in Japanese
    let mut right = vec![if to_ja {
        shown.to_string()
    } else {
        model.back(shown)?
    }];
    if src == "ja" {
        right.push(read.to_string());
    }
    let mut held = None;
    let mut n = 0;
    for seed in 1..=DRAWS {
        if n == OFFERED {
            break;
        }
        let t = model.draw(seed)?;
        if t.is_empty()
            || !seen.insert(key(&t))
            || !numbers_kept(read, &t, src, tgt)
            || reordered(&t, shown)
            || newly_i(&t, shown, read)
        {
            continue;
        }
        let whole = match held {
            Some(h) => h,
            None => *held.insert(model.held(shown)?),
        };
        // false when either is not known
        if model.held(&t)? < whole - MAX_LOSS {
            continue;
        }
        let ja = if to_ja { t.clone() } else { model.back(&t)? };
        if ja.is_empty() || !agrees(&ja, &right) {
            continue;
        }
        n += 1;
        found(Choice {
            text: t,
            back: if to_ja { String::new() } else { ja },
        });
    }
    Ok(n)
}

/// Why a word of the sentence cannot be asked for as another translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordProblem {
    Empty,
    NotInSentence,
    WrongScript,
}

/// Whether `word` of the sentence can be asked for as `chosen` (jane.Alternatives.wordProblem);
/// CT and BMI stay as they are in every language.
pub fn word_problem(source: &str, tgt: &str, word: &str, chosen: &str) -> Option<WordProblem> {
    let (w, c) = (key(word), key(chosen));
    if w.is_empty() || c.is_empty() {
        return Some(WordProblem::Empty);
    }
    if !key(source).contains(&w) {
        return Some(WordProblem::NotInSentence);
    }
    let nepali = chosen.chars().any(|c| matches!(c, '\u{0900}'..='\u{097F}'));
    let japanese = chosen
        .chars()
        .any(|c| matches!(c, '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}'));
    let wrong = match tgt {
        "ne" => japanese,
        "vi" => nepali || japanese,
        _ => nepali,
    };
    wrong.then_some(WordProblem::WrongScript)
}

/// The row of the user's word table for a word chosen in a sentence: Japanese, reading, Nepali,
/// Vietnamese.
pub fn table_row(src: &str, tgt: &str, word: &str, chosen: &str) -> [String; 4] {
    let (ja, other, lang) = if tgt == "ja" {
        (chosen, word, src)
    } else {
        (word, chosen, tgt)
    };
    let of = |l: &str| if lang == l { other } else { "" }.to_string();
    [ja.to_string(), String::new(), of("ne"), of("vi")]
}

/// `t`, written with the word `chosen`, has it, and the numbers of the source.
pub fn has_word(read: &str, t: &str, src: &str, tgt: &str, chosen: &str) -> bool {
    key(t).contains(&key(chosen)) && numbers_kept(read, t, src, tgt)
}

/// Whether the Japanese of a rewritten sentence is as negative, asking and numbered as the
/// source; true where there is no Japanese to compare.
pub fn sense_kept(src: &str, text: &str, read: &str, c: &Choice) -> bool {
    src != "ja" || c.back.is_empty() || agrees(&c.back, &[text.to_string(), read.to_string()])
}

/// Letters and digits only, in one case, digits in one script, and the Nepali letters that are
/// written either way as one: two wordings that differ only in spelling are one.
fn key(s: &str) -> String {
    static NO_WORD: LazyLock<Regex> = LazyLock::new(|| p("[^\\p{L}\\p{M}\\p{N}]"));
    let t = arabic(&s.nfkc().collect::<String>()).to_lowercase();
    NO_WORD
        .replace_all(&t, "")
        .chars()
        .map(|c| match c {
            '\u{0901}' => '\u{0902}',
            '\u{0940}' => '\u{093F}',
            '\u{0942}' => '\u{0941}',
            '\u{0908}' => '\u{0907}',
            '\u{090A}' => '\u{0909}',
            '\u{0936}' | '\u{0937}' => '\u{0938}',
            c => c,
        })
        .collect()
}

fn arabic(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{0966}'..='\u{096F}' => (b'0' + (c as u32 - 0x0966) as u8) as char,
            c => c,
        })
        .collect()
}

/// in the order they are said: 「130 の 80」 is not 「80 の 130」
fn numbers(s: &str) -> Vec<String> {
    static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| p("(?<=[0-9])[,.](?=[0-9]{3}(?![0-9]))"));
    static HOURS: LazyLock<Regex> =
        LazyLock::new(|| p("(?<=[0-9])時(?=[0-9])|(?<=[0-9])giờ (?=[0-9])"));
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| p("[0-9]+(?:[.:][0-9]+)?"));
    let t = arabic(&s.nfkc().collect::<String>());
    let t = THOUSANDS.replace_all(&t, "");
    let t = HOURS.replace_all(&t, ":");
    DIGITS
        .find_iter(&*t)
        .flatten()
        .map(|m| m.as_str().to_string())
        .collect()
}

/// between Japanese and Nepali by the checks of the ordinary translation; Vietnamese: every
/// number of the source is there
pub(crate) fn numbers_kept(read: &str, t: &str, src: &str, tgt: &str) -> bool {
    if src == "vi" || tgt == "vi" {
        let mut there = numbers(t);
        return numbers(read).iter().all(|n| {
            let at = there.iter().position(|x| x == n);
            at.map(|i| there.remove(i)).is_some()
        });
    }
    let issues = if tgt == "ne" {
        crate::check::validate_ja_to_ne(read, t, &[])
    } else {
        crate::check::validate_ne_to_ja(read, t)
    };
    !issues.iter().any(|i| i.hard)
}

/// the numbers of the shown translation in another order (130 trên 80, 80 trên 130): the
/// Japanese may hide it
pub(crate) fn reordered(t: &str, shown: &str) -> bool {
    let (mut a, mut b) = (numbers(t), numbers(shown));
    if a == b {
        return false;
    }
    a.sort();
    b.sort();
    a == b
}

fn has(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

static I: LazyLock<Regex> = LazyLock::new(|| p("(?:私|僕|俺)"));
static YOU: LazyLock<Regex> = LazyLock::new(|| p("(?:あなた|君)"));

/// Japanese leaves out who does it: a wording that says "I" where neither the source nor the
/// shown translation does
pub(crate) fn newly_i(t: &str, shown: &str, read: &str) -> bool {
    static THERE: LazyLock<Regex> =
        LazyLock::new(|| p("(?:^|[ ,])(?:म|मैले|मलाई|मेरो|tôi)(?=[ ,.?!।]|$)"));
    let there = |s: &str| has(&THERE, &s.to_lowercase());
    there(t) && !there(shown) && !there(read) && !has(&I, read)
}

/// says the same as one of `right`, and names no other person as the doer than any of them
pub(crate) fn agrees(ja: &str, right: &[String]) -> bool {
    let me = who(ja);
    let other = |r: &String| {
        let o = who(r);
        me.is_some() && o.is_some() && me != o
    };
    !right.iter().any(other) && right.iter().any(|r| sense(ja) == sense(r))
}

/// Some(true): I; Some(false): you; None: neither or both
fn who(ja: &str) -> Option<bool> {
    let (i, you) = (has(&I, ja), has(&YOU, ja));
    (i != you).then_some(i)
}

/// What must not change between two Japanese wordings, as one string.
fn sense(ja: &str) -> String {
    static BAN: LazyLock<Regex> = LazyLock::new(|| {
        p("(?:ないで|ては(?:いけ|だめ|ダメ|なら)|ちゃ(?:いけ|だめ|ダメ)|じゃ(?:いけ|だめ|ダメ)|てはなり|禁止|ないように|べきでは|ないこと)")
    });
    static MUST: LazyLock<Regex> =
        LazyLock::new(|| p("な(?:ければ|くては|きゃ|くちゃ|いと)(?:いけ|なら|なり|だめ|ダメ)"));
    static NEED_NOT: LazyLock<Regex> = LazyLock::new(|| {
        p("(?:なくても?(?:いい|良い|大丈夫|よい|構)|必要は?(?:ありません|ない)|不要)")
    });
    static NOT_REALLY: LazyLock<Regex> = LazyLock::new(|| {
        p("(?:ません(?:でした)?か|ないですか|ないか|じゃない(?:です)?か|かもしれ(?:ません|ない)|すみません|に過ぎ|しか)")
    });
    static DENIAL: LazyLock<Regex> =
        LazyLock::new(|| p("(?:ない|なかった|ません|なく|ず(?:に|、)|無い|無し|なし)"));
    static ASKED: LazyLock<Regex> = LazyLock::new(|| p("(?:[?？]|か[。?？]?$|の[?？])"));
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
        p("(?:ください|下さい|てくれ|てもらえ|ていただけ|なさい|お願いします|てほしい)")
    });
    static LETS: LazyLock<Regex> =
        LazyLock::new(|| p("(?:ましょう|ませんか|よう(?:よ|ね|か)?[。?？]?$)"));
    let t: String = ja.nfkc().collect();
    let t = t.trim();
    let kind = if has(&NEED_NOT, t) {
        "need-not"
    } else if has(&MUST, t) {
        "must"
    } else if has(&BAN, t) {
        "ban"
    } else if has(&DENIAL, &NOT_REALLY.replace_all(t, "")) {
        "not"
    } else {
        "yes"
    };
    // 休みませんか / 休みましょう / 休みましょうか are one invitation, 〜てもらえますか and
    // 〜てください one request
    let form = if kind == "ban" {
        ""
    } else if has(&LETS, t) {
        "let's"
    } else if has(&REQUEST, t) {
        "please"
    } else if has(&ASKED, t) {
        "?"
    } else {
        "."
    };
    format!("{kind}|{form}|{:?}", numbers(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// draws one after another; translates back and scores by the table (AlternativesTest.java)
    #[derive(Default)]
    struct Fake {
        drawn: Vec<&'static str>,
        says: HashMap<&'static str, (&'static str, f32)>,
        backs: usize,
        cut_at: u64,
    }

    impl Model for Fake {
        fn draw(&mut self, seed: u64) -> Result<String, Cut> {
            if seed == self.cut_at {
                return Err(Cut);
            }
            let t = self.drawn.get(seed as usize - 1);
            Ok(t.copied().unwrap_or_default().to_string())
        }
        fn back(&mut self, t: &str) -> Result<String, Cut> {
            self.backs += 1;
            Ok(self.says.get(t).map_or("", |x| x.0).to_string())
        }
        fn held(&mut self, t: &str) -> Result<f32, Cut> {
            Ok(self.says.get(t).map_or(f32::NAN, |x| x.1))
        }
    }

    fn fake(drawn: &[&'static str], says: &[(&'static str, &'static str, f32)]) -> Fake {
        Fake {
            drawn: drawn.to_vec(),
            says: says.iter().map(|&(t, ja, s)| (t, (ja, s))).collect(),
            ..Default::default()
        }
    }

    fn texts(m: &mut Fake, src: &str, tgt: &str, read: &str, shown: &str) -> Vec<String> {
        let mut out = Vec::new();
        let _ = find(m, src, tgt, read, shown, &mut |c| out.push(c.text));
        out
    }

    #[test]
    fn when_it_is_offered() {
        for (s, d, t) in [
            ("ja", "ne", "水を飲みますか？"),
            ("ja", "vi", "水を飲みますか？"),
            ("ne", "ja", "पानी खानुहुन्छ?"),
            ("vi", "ja", "Bác uống nước không ạ?"),
        ] {
            assert!(offered(s, d, t), "{s} {d}");
        }
        for (s, d, t) in [
            ("ne", "vi", "पानी"),
            ("en", "ja", "water"),
            ("ja", "ja", "水"),
            ("ja", "ne", " "),
            ("ja", "ne", "水\nお茶"),
        ] {
            assert!(!offered(s, d, t), "{s} {d} {t}");
        }
        assert!(offered("ja", "ne", &("あ".repeat(MAX_TEXT) + "\n")));
        assert!(!offered("ja", "ne", &"あ".repeat(MAX_TEXT + 1)));
    }

    const REST: &str = "少し休みませんか。";
    const SHOWN: &str = "Chúng ta nghỉ một chút nhé.";

    #[test]
    fn only_a_wording_that_says_the_same() {
        let mut m = fake(
            &[
                "Chúng ta nghỉ một chút nhé",
                "Mình nghỉ một lát nhé.",
                "Đợi tôi một chút nhé.",
                "Đừng nghỉ.",
                "Bạn có mệt không?",
            ],
            &[
                (SHOWN, "少し休みましょう。", -8.0),
                ("Mình nghỉ một lát nhé.", "ちょっと休みましょう。", -7.9),
                ("Đợi tôi một chút nhé.", "少し待ちましょう。", -11.8),
                ("Đừng nghỉ.", "休まないでください。", -8.1),
                ("Bạn có mệt không?", "疲れましたか。", -8.2),
            ],
        );
        assert_eq!(
            texts(&mut m, "ja", "vi", REST, SHOWN),
            ["Mình nghỉ một lát nhé."]
        );
        // a wording that says "I" newly is not even asked about
        assert_eq!(m.backs, 4);
        let mut m = fake(
            &["Mình nghỉ một lát nhé."],
            &[
                (SHOWN, "少し休みましょう。", f32::NAN),
                ("Mình nghỉ một lát nhé.", "少し休みましょう。", f32::NAN),
            ],
        );
        assert_eq!(texts(&mut m, "ja", "vi", REST, SHOWN).len(), 1);
    }

    #[test]
    fn numbers_and_the_doer_stay() {
        let bp = "Huyết áp là 130 trên 80.";
        let mut m = fake(
            &[
                "Huyết áp là 80 trên 130.",
                "Huyết áp 130 trên 80 ạ.",
                "Huyết áp là 130.",
            ],
            &[
                (bp, "血圧は130の80です。", -4.0),
                ("Huyết áp là 80 trên 130.", "血圧は130のうち80です。", -4.0),
                ("Huyết áp 130 trên 80 ạ.", "血圧は130の80です。", -4.0),
                ("Huyết áp là 130.", "血圧は130です。", -4.0),
            ],
        );
        assert_eq!(
            texts(&mut m, "ja", "vi", "血圧は130の80です。", bp),
            ["Huyết áp 130 trên 80 ạ."]
        );
        let me = "Tôi sẽ cầm hành lý.";
        let mut m = fake(
            &["Bạn cầm hành lý nhé.", "Để tôi cầm hành lý."],
            &[
                (me, "私が荷物を持ちます。", -4.0),
                ("Bạn cầm hành lý nhé.", "あなたが荷物を持ちます。", -4.0),
                ("Để tôi cầm hành lý.", "私が荷物を持ちます。", -4.0),
            ],
        );
        assert_eq!(
            texts(&mut m, "ja", "vi", "私が荷物を持ちます。", me),
            ["Để tôi cầm hành lý."]
        );
        let fell = "Bị ngã và trầy đầu gối.";
        let ja = "転んで膝をすりむきました。";
        let mut m = fake(
            &["Tôi bị ngã và trầy đầu gối.", "Bị ngã nên trầy gối."],
            &[
                (fell, ja, -4.0),
                ("Tôi bị ngã và trầy đầu gối.", ja, -4.0),
                ("Bị ngã nên trầy gối.", ja, -4.0),
            ],
        );
        assert_eq!(
            texts(&mut m, "ja", "vi", ja, fell),
            ["Bị ngã nên trầy gối."]
        );
    }

    #[test]
    fn into_japanese_a_ban_is_no_request() {
        let mut m = fake(
            &[
                "ゆっくり食べてください。",
                "ゆっくり食べないでください。",
                "ゆっくり召し上がってください。",
            ],
            &[],
        );
        assert_eq!(
            texts(
                &mut m,
                "vi",
                "ja",
                "Bác ăn từ từ nhé.",
                "ゆっくり食べてください。"
            ),
            ["ゆっくり召し上がってください。"]
        );
        assert_eq!(m.backs, 0);
    }

    #[test]
    fn one_word_chosen() {
        use WordProblem::*;
        let med = "薬は食後に飲まないでください。";
        for (s, tgt, w, c, want) in [
            (med, "ne", "食後", "खानापछि", None),
            ("CTを撮ります。", "ne", "CT", "CT", None),
            (med, "ne", " ", "खानापछि", Some(Empty)),
            (med, "ne", "食後", "。", Some(Empty)),
            (med, "ne", "食前", "खानाअघि", Some(NotInSentence)),
            (med, "vi", "食後", "खानापछि", Some(WrongScript)),
            (med, "ne", "食後", "ごはんのあと", Some(WrongScript)),
            ("औषधि खानुहोस्।", "ja", "औषधि", "औषधि", Some(WrongScript)),
        ] {
            assert_eq!(word_problem(s, tgt, w, c), want, "{w} {c}");
        }
        assert_eq!(
            table_row("ja", "ne", "食後", "खानापछि"),
            ["食後", "", "खानापछि", ""]
        );
        assert_eq!(
            table_row("vi", "ja", "thuốc", "お薬"),
            ["お薬", "", "", "thuốc"]
        );
        let c = |back: &str| Choice {
            text: "x".into(),
            back: back.into(),
        };
        assert!(!sense_kept(
            "ja",
            med,
            med,
            &c("薬は食後に飲んでください。")
        ));
        assert!(sense_kept(
            "ja",
            med,
            med,
            &c("食後に薬を飲まないでください。")
        ));
        assert!(sense_kept("ne", "x", "x", &c("")));
        let gown = "Hãy thay đồ ngủ.";
        let read = "寝巻きを着替えてください。";
        assert!(has_word(read, gown, "ja", "vi", "đồ ngủ"));
        assert!(!has_word(read, gown, "ja", "vi", "pijama"));
    }

    #[test]
    fn spelling_and_sense() {
        assert_eq!(key("नुहाऔँ।"), key("नुहाऔं"));
        assert_eq!(key("३ बजे"), key("3 बजे"));
        assert_ne!(key("नुहाउने"), key("नुहाउनु"));
        assert_ne!(
            sense("食べてはいけません。"),
            sense("食べなくてもいいです。")
        );
        assert_ne!(
            sense("食べなければいけません。"),
            sense("食べてはいけません。")
        );
        assert_ne!(sense("食べてもいいです。"), sense("食べなくてもいいです。"));
        assert_eq!(sense("少し休みませんか。"), sense("少し休みましょう。"));
    }

    #[test]
    fn cut_off_what_was_found_stays() {
        let mut m = fake(
            &["Mình nghỉ một lát nhé.", "Ta nghỉ tí nhé."],
            &[
                (SHOWN, "少し休みましょう。", -8.0),
                ("Mình nghỉ một lát nhé.", "少し休みましょう。", -8.0),
                ("Ta nghỉ tí nhé.", "少し休みましょう。", -8.0),
            ],
        );
        m.cut_at = 2;
        let mut got = Vec::new();
        let r = find(&mut m, "ja", "vi", REST, SHOWN, &mut |c| got.push(c));
        assert_eq!((r, got.len()), (Err(Cut), 1));
        assert_eq!(got[0].back, "少し休みましょう。");
    }
}
