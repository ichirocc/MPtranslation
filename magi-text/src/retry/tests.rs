use super::*;

#[test]
fn whitespace_as_java() {
    for c in [
        '\t', '\n', '\u{0B}', '\u{0C}', '\r', '\u{1C}', '\u{1F}', ' ', '\u{3000}', '\u{2028}',
    ] {
        assert!(java_is_whitespace(c), "{c:?}");
    }
    for c in [
        '\u{A0}', '\u{2007}', '\u{202F}', '\u{85}', '\u{180E}', 'a', '।',
    ] {
        assert!(!java_is_whitespace(c), "{c:?}");
    }
}

// The cases below give the Android app's results (PlamoTranslator, JaPerson,
// PlamoEngine.loopCut); the parity run covers 861,619 lines.

#[test]
fn person_fixed_by_the_ending() {
    use Person::*;
    let cases: &[(&str, Option<Person>)] = &[
        ("お薬を飲んでいただけますか？", Some(You)),
        ("痛いです。", Some(Me)),
        ("明日伺います。", Some(Me)),
        ("先生がいらっしゃいました。", None),
        ("昨日送りました。", None),
        ("私は行きたいです。", None),
        ("寒くない？", Some(You)),
        ("痛そうです。", None),
        ("お願いします。", None),
        ("お持ちしますね。", Some(Me)),
    ];
    for (ja, want) in cases {
        assert_eq!(ja_person(ja), *want, "{ja}");
    }
    assert_eq!(
        with_subject("お薬を飲んでいただけますか？", Some(You)),
        "あなたがお薬を飲んでいただけますか？"
    );
    assert_eq!(
        with_subject("はい。明日伺います。", Some(Me)),
        "はい。私が明日伺います。"
    );
    assert_eq!(
        with_subject("先生がいらっしゃいました。", Some(NotMe)),
        "先生がいらっしゃいました。"
    );
    assert!(contradicts(Some(You), "के म औषधि सेवन गर्न सक्छु?"));
    assert!(!contradicts(Some(You), "तपाईं औषधि खान सक्नुहुन्छ?"));
    assert!(contradicts(Some(Me), "तपाईं भोलि आउनुहुन्छ।"));
    assert!(!contradicts(Some(Me), "म भोलि आउँछु।"));
    assert!(contradicts(Some(NotMe), "मैले पठाएँ।"));
    assert!(!contradicts(None, "मैले पठाएँ।"));
}

#[test]
fn first_person_past() {
    assert!(first_person_past_without_subject("ब्रेक लगाउन बिर्सें।"));
    assert!(!first_person_past_without_subject("मैले ब्रेक लगाउन बिर्सें।"));
    assert!(first_person_past_without_subject("बुझिनँ।"));
    assert!(!first_person_past_without_subject("खाना खानुभयो?"));
    assert!(tense_lost("ब्रेक लगाउन बिर्सें।", "忘れないでください。"));
    assert!(tense_lost("ब्रेक लगाउन बिर्सें।", "忘れます。"));
    assert!(!tense_lost("ब्रेक लगाउन बिर्सें।", "忘れました。"));
    assert!(!tense_lost("बुझिनँ।", "わかりません。"));
    assert_eq!(strip_leading_watashi("私は、忘れました。"), "忘れました。");
    assert_eq!(
        strip_leading_watashi("わたしが書きました。"),
        "書きました。"
    );
    assert_eq!(
        strip_leading_watashi("私たちは行きます。"),
        "私たちは行きます。"
    );
}

#[test]
fn earlier_turn_given_back() {
    assert_eq!(dice("今日は暑いですね。", "今日は暑いですね。"), 1.0);
    assert_eq!(dice("今日は暑いですね。", "今日は寒いですね。"), 0.75);
    assert_eq!(dice("a b", "ab"), 1.0);
    assert_eq!(dice("あ", "あ"), 0.0);
    let t = [("म थाकेँ।", "もう眠くなります。")];
    assert_eq!(copied_turn("खैला", "もう眠くなります。", &t), Some(0));
    let t = [("खाना खानुभयो?", "ご飯を食べましたか？")];
    assert_eq!(copied_turn("खाना खायौ?", "ご飯を食べましたか？", &t), None);
    let t = [("はい。", "हजुर।")];
    assert_eq!(copied_turn("はい。", "हजुर।", &t), None);
    assert!(!repeats_last_short("はい。", "हजुर।", &t));
    assert!(repeats_last_short(
        "ユーロビジョン。",
        "किन?",
        &[("なぜ。", "किन?")]
    ));
    // magi.638: the same place read again in kana gives its own sound
    let t = [("高原市。", "ताकाहारा।")];
    assert!(sound_of_input("たかはら。", "ताकाहारा।"));
    assert_eq!(copied_turn("たかはら。", "ताकाहारा।", &t), None);
    assert!(!repeats_last_short("たかはら。", "ताकाहारा।", &t));
    assert_eq!(copied_turn("たかはしさん。", "ताकाहारा।", &t), Some(0));
    let t = [("もう眠くなります。", "अब निद्रा लाग्छ।")];
    assert_eq!(copied_turn("ねむいの。", "अब निद्रा लाग्छ।", &t), Some(0));
    assert!(!sound_of_input("高原。", "ताकाहारा।"));
}

#[test]
fn dropped_sentences() {
    let ja = "ありがとうございました。今日は楽しかったです。";
    assert!(dropped_sentence(ja, "धन्यवाद।", true));
    assert!(!dropped_sentence(ja, "धन्यवाद। आज रमाइलो भयो।", true));
    assert!(dropped_sentence(
        "धन्यवाद। आज रमाइलो भयो।",
        "ありがとうございました。",
        false
    ));
    assert_eq!(
        sentences(
            "ありがとうございました。今日は楽しかったです！ また来てね",
            true
        ),
        [
            "ありがとうございました。",
            "今日は楽しかったです！",
            "また来てね"
        ]
    );
    assert_eq!(
        sentences("धन्यवाद। आज रमाइलो भयो? हो", false),
        ["धन्यवाद।", "आज रमाइलो भयो?", "हो"]
    );
}

#[test]
fn loop_guard() {
    let kept = |t: &str, r: usize| loop_cut(t, r).map(|i| t[..i].to_string());
    // three copies of a word stop it; the first copy is kept
    assert_eq!(
        kept("हजुर, दौडिन्छु, दौडिन्छु, दौडिन्छु, ", 0).as_deref(),
        Some("हजुर, दौडिन्छु,")
    );
    // the Japanese said it five times: six copies make the loop
    assert_eq!(kept("हजुर, दौडिन्छु, दौडिन्छु, दौडिन्छु, दौडिन्छु, ", 5), None);
    // a word still being written does not count
    assert_eq!(kept("किसिमको किसिमको किसिमको", 0), None);
    assert_eq!(
        kept("किसिमको किसिमको किसिमको ", 0).as_deref(),
        Some("किसिमको")
    );
    // words of one letter are not a loop
    assert_eq!(kept("a b a b a b ", 0), None);
    assert_eq!(kept("ab ab ab ", 0).as_deref(), Some("ab"));
    assert_eq!(max_tokens("はい。"), 57);
    assert_eq!(
        max_tokens("ありがとうございました。今日は楽しかったです。"),
        117
    );
    assert_eq!(
        crate::check::traps::ja_repeats("はい、走る、走る、走る、走る、走る。がんばって走ります。"),
        5
    );
}
