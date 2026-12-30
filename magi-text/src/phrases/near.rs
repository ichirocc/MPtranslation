//! NearPhrase: the key of a sentence said almost as a line of the phrase book. Only what never changes
//! the meaning is taken away; every other letter must be the same.

use super::*;

/// a shorter key says too little to be answered by a sentence that is not the same
const MIN_CHARS: usize = 7;

static ROWS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        ("^(?:(?:えー?っと|ええっ?と|えーと)ー?、?|(?:あの[ーう]?|その[ーう]|まあ|じゃあ?|それじゃあ?|それでは|では|ねえ)、)+", ""),
        ("(?<![0-9])、", ""),
        ("必ず(?!し)|ちゃんと|きちんと", ""),
        (r"(?<=[てで])(?:くださいませんか|くださいますか|くださいませ|もらえますか|もらえませんか|くれますか|くれませんか|いただけますか|いただけませんか)\??$", "ください"),
        (r"(?<=[てで])(?:もらえる|くれる)\?$", "ください"),
        ("(?<=[てで])(?:ほしいです|くれ|ね|よ|よね)$", "ください"),
        ("車いす", "車椅子"),
        ("貰", "もら"),
        ("分か(?=[らりるっ])", "わか"),
        ("(?<=声)を?掛け", "をかけ"),
        ("(?<![0-9])1人", "一人"),
        ("ひとり", "一人"),
        ("もう(?:1度|1回|一回)", "もう一度"),
        ("すぐに", "すぐ"),
        ("(?<=[いるた])時(?![間計々刻代半点期])", "とき"),
        ("(?<=[いるたの])事(?![故務情件実業前態])", "こと"),
        ("とろみを付け", "とろみをつけ"),
        ("(?<!さん|さま|くん|ちゃん|たち|[様方人師員長私生者族達君誰])を", ""),
        ("(?<=[一-鿿ァ-ヺー])(?<![様方人師員長私生者族達君誰])は", ""),
    ]
    .into_iter()
    .map(|(r, with)| (p(r), with))
    .collect()
});

/// The key, or "" when the sentence is too short for one.
pub fn key(ja: &str) -> String {
    let t = ROWS
        .iter()
        .fold(phrase_key(ja), |t, (r, with)| j::replace(r, &t, with, 0));
    match len16(&t) < MIN_CHARS {
        true => String::new(),
        false => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_never_changes_the_meaning_is_taken_away() {
        let mut b = PhraseBook::default();
        b.add("床に落ちた薬は、飲ませないでください。", "N", true, false);
        b.add("手袋は、一人ずつ替えてください。", "M", true, false);
        let hit = |t: &str| b.lookup_ja_ne(t);
        assert_eq!(hit("床に落ちた薬は飲ませないでね").as_deref(), Some("N"));
        assert_eq!(
            hit("えっと、手袋1人ずつ替えてくれる？").as_deref(),
            Some("M")
        );
        for t in [
            "床に落ちた薬は、飲ませてください。",
            "手袋は、二人ずつ替えてください。",
            "手袋は、一人ずつ替えてくれる",
            "手袋は、一人ずつ替えないでください。",
        ] {
            assert_eq!(hit(t), None, "{t}");
        }
    }
}
