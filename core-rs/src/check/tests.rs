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
