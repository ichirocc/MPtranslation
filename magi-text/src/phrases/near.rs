//! NearPhrase: the key of a sentence said almost as a line of the phrase book. Only what never changes
//! the meaning is taken away; every other letter must be the same.

use super::*;

/// a shorter key says too little to be answered by a sentence that is not the same
const MIN_CHARS: usize = 7;

static ROWS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        ("^(?:(?:えー?っと|ええっ?と|えーと)ー?、?|(?:あの[ーう]?|その[ーう]|まあ|じゃあ?|それじゃあ?|それでは|では|ねえ)、)+", ""),
        ("(?<![0-9])、", ""),
        (r"(?<=[てで])(?:くださいませんか|くださいますか|くださいませ|もらえますか|もらえませんか|くれますか|くれませんか|いただけますか|いただけませんか|もらっても?いい(?:です)?か|もらっても?(?:いい|よろしい)でしょうか)\??$", "ください"),
        (r"(?<=[てで])(?:もらえる|くれる)\?$", "ください"),
        ("(?<=[てで])(?:ほしいです|くれ|ね|よ|よね)$", "ください"),
        ("(?<=[一-鿿])するようにしてください$", "してください"),
        ("(?<=ない)ようにしてください$", "でください"),
        ("利用者(?:様|さま)", "利用者さん"),
        ("(?<=看護師|管理者|責任者|担当者|リーダー)へ(?!の)", "に"),
        ("確かめて(?=ください$|から)", "確認して"),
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
        // した場合は, したときは, したら are one; ある場合は and あるとき too. Not ときだけ, ときの, ときも, ときから
        ("(?<=た)(?:場合|とき)(?:は|に)?(?![のもだしかま以])", "ら"),
        ("(?<=[いる])(?:場合|とき)(?:は|に)?(?![のもだしかま以])", "とき"),
        ("(?<=[一-鿿])の前に", "前に"),
        ("(?<=[一-鿿])の?(?:後|あと)は?(?![ろかで])", "後"),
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

    #[test]
    fn how_strongly_it_is_said_stays() {
        let mut b = PhraseBook::default();
        b.add("介助の前に必ず声をかけてください", "M", true, false);
        b.add("車椅子のブレーキをかけてください", "B", true, false);
        assert_eq!(
            b.lookup_ja_ne("介助の前に、必ず声をかけてもらえますか")
                .as_deref(),
            Some("M")
        );
        for t in [
            "介助の前に声をかけてください",
            "車椅子のブレーキを必ずかけてください",
            "車椅子のブレーキをちゃんとかけてください",
        ] {
            assert_eq!(b.lookup_ja_ne(t), None, "{t}");
        }
    }

    #[test]
    fn when_if_before_after_and_requests_said_another_way() {
        let mut b = PhraseBook::default();
        for t in [
            "皮膚が赤いときは、すぐに看護師へ報告してください。",
            "転倒した場合は、動かさずに人を呼んでください。",
            "食事の前に、姿勢を整えてください。",
            "無理に立たせないでください。",
            "排泄介助の後は、手袋を外してから手指衛生をしてください。",
            "意識がない場合は、すぐに救急車を呼んでください。",
        ] {
            b.add(t, t, true, false);
        }
        for t in [
            "皮膚が赤い場合、すぐ看護師に報告してもらっていいですか？",
            "転倒したときは動かさずに人を呼んでください",
            "転倒したら、動かさずに人を呼んでくださいね",
            "食事前に姿勢を整えてもらってもいいですか",
            "無理に立たせないようにしてください",
            "排泄介助後は、手袋を外してから手指衛生をしてください",
            "意識がないときは、すぐに救急車を呼んでもらえますか",
        ] {
            assert!(b.lookup_ja_ne(t).is_some(), "{t}");
        }
        for t in [
            "皮膚が赤いときも、すぐに看護師へ報告してください。",
            "皮膚が赤いときだけ、看護師に報告してください。",
            "転倒していた場合は、動かさずに人を呼んでください。",
            "食後に、姿勢を整えてください。",
            "無理に立たせてください。",
            "排泄介助の後は、手指衛生をしてから手袋を外してください。",
            "排泄介助の前は、手袋を外してから手指衛生をしてください。",
            "意識がある場合は、すぐに救急車を呼んでください。",
        ] {
            assert_eq!(b.lookup_ja_ne(t), None, "{t}");
        }
    }
}
