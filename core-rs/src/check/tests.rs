//! MagiCheck's tests and the Java parity fixture (each line: direction TAB
//! source TAB output TAB issues as Java printed them).
use super::*;

fn issues(v: &[Issue]) -> String {
    v.iter().map(|i| format!("{i};")).collect()
}
fn has(v: &[Issue], k: Kind, hard: bool) -> bool {
    v.iter().any(|i| i.kind == k && i.hard == hard)
}
fn jn(a: &str, b: &str) -> Vec<Issue> {
    validate_ja_to_ne(a, b, &[])
}

#[test]
fn cases() {
    assert!(has(
        &jn("薬を飲まないでください。", "औषधि खानुहोस्।"),
        Kind::NEGATION_LOST,
        true
    ));
    assert_eq!(
        hard_count(&jn("薬を飲まないでください。", "औषधि नखानुहोस्।")),
        0
    );
    assert!(has(
        &jn("3時に来てください。", "४ बजे आउनुहोस्।"),
        Kind::NUMBER_LOST,
        true
    ));
    assert!(has(
        &jn("500円です。", "५०० युआन हो।"),
        Kind::CURRENCY_MISMATCH,
        true
    ));
    assert!(has(
        &jn("昨日行きました。", "भोलि गएँ।"),
        Kind::ANTONYM_SWAPPED,
        true
    ));
    assert!(has(
        &jn("トイレはどこですか？", "शौचालय छ?"),
        Kind::WH_LOST,
        true
    ));
    assert!(has(
        &jn("かゆいですか？", "दुख्छ?"),
        Kind::CARE_WORD_SWAPPED,
        true
    ));
    assert!(has(
        &jn("行きます", "पहिलो पहिलो पहिलो पहिलो"),
        Kind::REPETITION,
        true
    ));
    assert!(has(&jn("行きます", "  "), Kind::EMPTY, true));
    assert!(has(
        &jn("行きます", "行きます"),
        Kind::UNTRANSLATED_SOURCE_SCRIPT,
        true
    ));
    assert!(has(
        &validate_ne_to_ja("औषधि नखानुहोस्।", "薬を飲んでください。"),
        Kind::NEGATION_LOST,
        true
    ));
    assert_eq!(
        hard_count(&validate_ne_to_ja(
            "औषधि नखानुहोस्।",
            "薬を飲まないでください。"
        )),
        0
    );
    assert!(has(
        &validate_ne_to_ja("यो कति हो?", "これは何ですか？"),
        Kind::QUESTION_WORD_LOST,
        true
    ));
    assert!(has(
        &validate_ne_to_ja("नेपालबाट आएँ।", "インドから来ました。"),
        Kind::PLACE_MISSING,
        true
    ));
    assert!(has(
        &validate_ne_to_ja("नेपालबाट आएँ।", "北ネパールから来ました。"),
        Kind::PLACE_ADDED,
        true
    ));
    assert!(has(
        &validate_ne_to_ja("१,००० रुपैयाँ छ।", "1000円です。"),
        Kind::CURRENCY_MISMATCH,
        true
    ));
    assert_eq!(
        hard_count(&validate_ne_to_ja("१,००० रुपैयाँ छ।", "1000ルピーです。")),
        0
    );
    assert!(has(
        &validate_ne_to_ja("तीन जना आए।", "2人来ました。"),
        Kind::NUMBER_LOST,
        true
    ));
    assert!(has(
        &jn("３人で行きます。", "३ पटक जान्छु।"),
        Kind::COUNTER_MISMATCH,
        false
    ));
    assert!(has(
        &validate_ne_to_ja("सुजुकीज्यूले चिया पिउनुभयो।", "私がお茶を飲みました。"),
        Kind::PERSON_REVERSED,
        true
    ));
}

#[test]
fn java_parity() {
    let mut n = 0;
    let mut bad = Vec::new();
    for line in include_str!("java_parity.tsv").lines() {
        let c: Vec<&str> = line.split('\t').collect();
        let v = if c[0] == "ja-ne" {
            jn(c[1], c[2])
        } else {
            validate_ne_to_ja(c[1], c[2])
        };
        let want = c.get(3).copied().unwrap_or("");
        if issues(&v) != want {
            bad.push(format!(
                "{} / {} -> {} (java {})",
                c[1],
                c[2],
                issues(&v),
                want
            ));
        }
        n += 1;
    }
    assert!(n >= 150);
    assert!(
        bad.is_empty(),
        "{} mismatches:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn score_order() {
    assert_eq!(
        score("薬を飲まないでください。", "ja", "औषधि नखानुहोस्।", "ne").0,
        0
    );
    let lost = score("薬を飲まないでください。", "ja", "औषधि खानुहोस्।", "ne").0;
    let empty = score("薬を飲まないでください。", "ja", "", "ne").0;
    assert!(lost > 0 && empty > lost);
    assert_eq!(score("こんにちは", "ja", "Xin chào", "vi").0, -1);
}

#[test]
fn numbers_and_kanji() {
    assert_eq!(numbers::of("१२ जना"), vec!["12"]);
    assert_eq!(numbers::of("１，０００円"), vec!["1000"]);
    assert_eq!(numbers::of("दुई सय"), vec!["200"]);
    assert_eq!(
        numbers::to_digits("三時半に十分休みます"),
        "3時30分に十分休みます"
    );
}

/// The cases of the Android app's JaNeLibraryTest for KanjiNumber.toDigits (through
/// JaNormalizer.normalize where the input has no fillers), so both apps convert alike.
#[test]
fn kanji_numbers_as_android() {
    let cases = [
        ("三時半に二千三百十五円です。", "3時30分に2315円です。"),
        ("一緒に行きます", "一緒に行きます"),
        ("一度行きました", "一度行きました"),
        ("一人前です", "一人前です"),
        ("三人です", "3人です"),
        ("一億円", "100000000円"),
        ("およそ4万5千円", "およそ45000円"),
        ("万年筆", "万年筆"),
        ("三分の一だけ", "三分の一だけ"),
        ("五分五分", "五分五分"),
        ("九分九厘", "九分九厘"),
        ("三十七度五分", "37.5度"),
        ("三十八度二分", "38.2度"),
        (
            "もう一度五分後に来てください",
            "もう一度5分後に来てください",
        ),
        ("もう1度5分後に", "もう1度5分後に"),
        ("熱は37度5分", "熱は37.5度"),
        ("五分の休憩", "5分の休憩"),
        ("半年", "半年"),
        ("一度だけ", "一度だけ"),
        (
            "一時は空いていますが、二時は予約済みです。",
            "1時は空いていますが、2時は予約済みです。",
        ),
        (
            "一時、危険な状態でしたが、今は安定しています。",
            "一時期、危険な状態でしたが、今は安定しています。",
        ),
        ("一時は混んでいました。", "一時期は混んでいました。"),
        ("一時の感情です。", "一時の感情です。"),
        ("十一時は空いています。", "11時は空いています。"),
        ("午後一時は空いています。", "午後1時は空いています。"),
        // values as Nepali writes them (KanjiNumber.sameValue)
        ("37度2分です。", "37.2度です。"),
        ("体温は四十度一分", "体温は40.1度"),
        ("137度2分", "137度2分"),
        ("8割の人", "80%の人"),
        ("2割引です", "2割引です"),
        ("1.5万円", "15000円"),
        ("1億2000万人", "120000000人"),
        ("0.5千", "500"),
    ];
    for (input, want) in cases {
        assert_eq!(numbers::to_digits(input), want, "{input}");
    }
    assert_eq!(numbers::parse("二〇二六"), 2026);
    assert_eq!(numbers::parse("一万五千"), 15000);
    // too large for the arithmetic: left as written
    let big = "9".repeat(40) + "万";
    assert_eq!(numbers::to_digits(&big), big);
    assert_eq!(
        numbers::to_digits(&("9".repeat(25) + "割")),
        "9".repeat(25) + "割"
    );
}

/// Many threads check at once with the shared, compiled patterns.
#[test]
fn parallel() {
    let hs: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                for _ in 0..50 {
                    assert!(has(
                        &jn("薬を飲まないでください。", "औषधि खानुहोस्।"),
                        Kind::NEGATION_LOST,
                        true
                    ));
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}
