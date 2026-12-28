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
    assert!(n >= 240);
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
        ("食事は3－10割", "食事は30-100%"),
        ("3割～8割", "30-80%"),
        ("3から8割", "30%から80%"),
        ("8割から9割", "80%から90%"),
        ("2、3割", "20、30%"),
        ("居室1、8割", "居室1、80%"),
        ("12/3-5割", "12/3-50%"),
        ("時間を2割かれた", "時間を2割かれた"),
        ("1.5万円", "15000円"),
        ("1億2000万人", "120000000人"),
        ("0.5千", "500"),
        // two units together
        ("2億5千万円", "250000000円"),
        ("5千万円", "50000000円"),
        ("5百万円", "5000000円"),
        ("5千5百万円", "55000000円"),
        ("2千億円", "200000000000円"),
        ("3億8000万円", "380000000円"),
        ("1.5億円", "150000000円"),
        ("1万2千3百円", "12300円"),
        // a bare 千 / 百 only before 万 / 億; a kanji part with a unit of its own (magi.485)
        ("5万千葉", "50000千葉"),
        ("50万百合さん", "500000百合さん"),
        ("3百5十円", "350円"),
        ("2億五千万円", "250000000円"),
        ("3万二千五百六十三円", "32563円"),
        ("2億千万円", "210000000円"),
        ("3万八千代さん", "30000八千代さん"),
        ("2千百円", "2100円"),
        ("5千代さん", "5000代さん"),
        ("10万円一人", "100000円1人"),
        // magi.486: a bare unit before what is counted
        ("1万千円です", "11000円です"),
        ("1万千五百円", "11500円"),
        ("3千百五十円", "3150円"),
        ("3千十五円", "3015円"),
        ("3百六十五日", "365日"),
        ("2千二十五年", "2025年"),
        ("5万千代さん", "50000千代さん"),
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

/// Rules synced from the Android app's checker after 2026-11-30 (numbers with a
/// sign, decimal lakh, ordinals and repeats; month names; "cannot" = difficult;
/// eye drops; a loop only beyond the source's own repeats; loose term match).
#[test]
fn android_sync_rules() {
    use super::numbers::of;
    let n = |s: &str| of(s).join(" ");
    assert_eq!(n("१.५ लाख येन"), "150000");
    assert_eq!(n("०.५ सय"), "50");
    assert_eq!(n("1.25 सय"), "125");
    assert_eq!(n("1.234 सय"), "123.4");
    assert_eq!(n("1234567890123 लाख"), "1234567890123");
    assert_eq!(n("12345678901.5 करोड"), "123456789015000000");
    assert_eq!(n("तापक्रम −५ डिग्री"), "-5");
    assert_eq!(n("५-१० जना"), "5 10");
    assert_eq!(n("COVID-19"), "19");
    assert_eq!(n("-००७ / 00.5"), "-7 0.5");
    assert_eq!(n("दुईवटा दुईवटा लिनुहोस्"), "2");
    assert_eq!(n("एक-एक"), "1");
    assert_eq!(n("दोस्रो तला, तेस्रो वर्ष, चौथो पटक"), "2 3 4");
    assert_eq!(n("साढे २ बजे"), "2 30");
    assert_eq!(n("तीनवटा, दसजना, चारै जना"), "3 10 4");
    assert_eq!(n("एकै जना"), "");
    // the digit of a name is not a count
    assert_eq!(n("SpO2は95%です。"), "95");
    assert_eq!(n("ＳｐＯ₂ ९५% छ।"), "95");
    assert_eq!(n("HbA1cは7.2、CO2は40"), "7.2 40");
    assert_eq!(n("O2を2リットル"), "2");
    assert_eq!(n("B12を20錠"), "12 20");
    assert_eq!(
        super::traps::ja_repeats("洗いづらい、洗いづらい、洗いづらい。"),
        3
    );
    assert_eq!(super::traps::ja_repeats("こんにちは"), 1);
    assert_eq!(super::traps::ja_repeats("𠮷野𠮷野"), 2);
    assert!(contains_term_loose("व्हीलचियरमा बस्नुहोस्।", "ह्वीलचियर"));
    assert!(contains_term_loose("पक्का गर्नेछु।", "पक्का गर्नु"));
    assert!(contains_term_loose("सारेर राख्नुहोस्", "सार्नु"));
    assert!(!contains_term_loose("अनुसार गर्नुहोस्", "सार्नु"));
    assert!(contains_term_loose("ठिक छ।सारेर राख्नुहोस्", "सार्नु"));
    assert!(!contains_term_loose("", "नु"));
    assert_eq!(
        issues(&jn("12月5日に来ます。", "डिसेम्बर ५ मा आउँछु।")),
        "soft NUMBER_ORDER_CHANGED;"
    );
    assert_eq!(
        issues(&jn("都合がつけられない。", "समय मिलाउन गाह्रो छ।")),
        ""
    );
    // a month name before the danda, or with a case ending, keeps the month (Android a91abde4)
    assert_eq!(issues(&jn("会議は12月です。", "बैठक डिसेम्बर।")), "");
    assert_eq!(issues(&jn("三月に帰ります。", "मार्चमा फर्कन्छु।")), "");
    assert!(has(
        &jn("12月に会議があります。", "नोभेम्बरमा बैठक छ।"),
        Kind::NUMBER_LOST,
        true
    ));
    assert!(has(
        &jn("目薬をさしてください。", "औषधि खानुहोस्।"),
        Kind::CARE_WORD_SWAPPED,
        true
    ));
    assert_eq!(
        issues(&jn(
            "洗いづらい、洗いづらい、洗いづらい。",
            "धुन गाह्रो, धुन गाह्रो, धुन गाह्रो।"
        )),
        ""
    );
    assert!(has(
        &jn(
            "洗いづらい、洗いづらい、洗いづらい。",
            "धुन गाह्रो, धुन गाह्रो, धुन गाह्रो, धुन गाह्रो।"
        ),
        Kind::REPETITION,
        true
    ));
    assert_eq!(
        issues(&validate_ja_to_ne(
            "確認します。",
            "हेर्छु।",
            &["पक्का गर्नु".to_string()]
        )),
        "HARD TERM_MISSING(पक्का गर्नु);"
    );
}

/// AnswerDirectionTest of the Android app, its Vietnamese half (the Nepali one is in
/// java_parity.tsv).
#[test]
fn a_short_answer_keeps_its_direction() {
    use crate::prep::Meant::{Consent, Decline};
    let vi = |m, s: &str| super::answer::flipped(m, s, "vi");
    for s in [
        "Không cần đâu ạ.",
        "Thôi, không cần.",
        "Dạ, khỏi ạ.",
        "Cảm ơn, tôi ổn.",
        "Vâng, không cần ạ.",
        "Xin cảm ơn.",
        "Được rồi, cảm ơn.",
        "Dạ, tôi tự làm được.",
        "Đủ rồi",
    ] {
        assert!(!vi(Decline, s), "{s}");
    }
    for s in [
        "Vâng.",
        "Dạ được.",
        "Vâng, cảm ơn em.",
        "Xin giúp tôi.",
        "Nhờ anh nhé.",
        "Vâng, giúp tôi được không?",
    ] {
        assert!(vi(Decline, s), "{s}");
    }
    for s in [
        "Vâng, không có vấn đề gì.",
        "Được ạ.",
        "Không sao đâu.",
        "Không, không sao đâu.",
    ] {
        assert!(!vi(Consent, s), "{s}");
    }
    for s in [
        "Không được.",
        "Không, cảm ơn.",
        "Đừng dùng.",
        "Xin lỗi, không được.",
        "Không, không được.",
    ] {
        assert!(vi(Consent, s), "{s}");
    }
    assert!(!vi(Decline, " ") && !vi(Consent, ""));
}

/// Large numbers as the model reads them right.
#[test]
fn large_numbers_for_the_model() {
    for (want, said) in [
        ("2億5000万円", "2億5千万円"),
        ("1500万円", "１５００万円"),
        ("1億円", "一億円"),
        ("500万です", "5百万です"),
        ("120万円", "1200000円"),
        ("1,234,567円", "123万4567円"),
        ("3兆円", "3兆円"),
        ("45000円", "4万5千円"),
        ("50000千葉", "5万千葉"),
        ("5000万人", "5千万人"),
        ("500万人", "5百万人"),
        ("番号は0901234567です", "番号は0901234567です"),
        ("20261225に", "20261225に"),
    ] {
        let digits = crate::prep::normalize(said);
        assert_eq!(numbers::large(said, &digits), want, "{said}");
    }
}

#[test]
fn insulin_is_not_given_by_mouth() {
    for (ja, ne, swapped) in [
        (
            "インスリンを4単位打ってください。",
            "इन्सुलिन ४ एकाइ खुराउनुहोस्।",
            true,
        ),
        (
            "インスリンを4単位打ってください。",
            "इन्सुलिन ४ एकाइ सुई लगाउनुहोस्।",
            false,
        ),
        (
            "食事の前にインスリンを6単位打ってください。",
            "खाना खानुअघि ६ एकाइ इन्सुलिन खुराउनुहोस्।",
            true,
        ),
        (
            "食事の前にインスリンを6単位打ってください。",
            "खाना खानुअघि ६ एकाइ इन्सुलिन सुई लगाउनुहोस्।",
            false,
        ),
        (
            "インスリンはまだ打っていません。",
            "इन्सुलिन अझै खाएको छैन।",
            true,
        ),
        (
            "インスリンの量を確認してください。",
            "इन्सुलिनको खुराक जाँच गर्नुहोस्।",
            false,
        ),
        ("お粥を食べさせてください。", "जाउलो खुवाउनुहोस्।", false),
        // in a conversation about medicines (UNITTALK of eval-examples.yml)
        (
            "インスリンを4単位打ってください。",
            "४ एकाइ इन्सुलिन सेवन गर्नुहोस्।",
            true,
        ),
        (
            "食事の前にインスリンを6単位打ってください。",
            "खाना खानुअघि ६ एकाइ इन्सुलिन सेवन गर्नुहोस्।",
            true,
        ),
        (
            "食事の前にインスリンを6単位打ってください。",
            "खाना खानुअघि इन्सुलिन ६ एकाइ खानुहोस्।",
            true,
        ),
        (
            "インスリンを打った後、食べてください。",
            "इन्सुलिन लगाएपछि खाना खानुहोस्।",
            false,
        ),
        (
            "インスリンを打って、薬を飲んでください。",
            "इन्सुलिन लगाउनुहोस् र औषधि सेवन गर्नुहोस्।",
            false,
        ),
    ] {
        assert_eq!(traps::care_word_swapped(ja, ne), swapped, "{ne}");
    }
}

#[test]
fn spaces_as_android_reads_them() {
    use super::jregex as j;
    assert_eq!(j::split_spaces("a  b "), ["a", "b"]);
    assert_eq!(j::split_spaces("\u{a0}a\u{3000}b"), ["", "a", "b"]);
    assert_eq!(j::split_spaces(""), [""]);
    assert!(j::split_spaces(" ").is_empty());
    assert!(j::is_match(&j::p(r"^\d\s\S$"), "८\u{3000}x"));
}

/// JaNeLibraryTest, magi.581: thousands commas next to 万 / 億, kanji amounts before ドル / 店, U-23
#[test]
fn amounts_of_magi581() {
    for (ja, want) in [
        ("1億9,200万円", "192000000円"),
        ("3万2,000円", "32000円"),
        ("2,500万円", "25000000円"),
        ("12,000円", "12,000円"),
        ("三千八百六億ドル", "380600000000ドル"),
        ("三千八百店", "3800店"),
        ("一件落着", "一件落着"),
        ("ユー23割と話題", "ユー23割と話題"),
        ("U-23割", "U-23割"),
        ("3割と言われる", "30%と言われる"),
    ] {
        assert_eq!(numbers::to_digits(ja), want, "{ja}");
    }
}
