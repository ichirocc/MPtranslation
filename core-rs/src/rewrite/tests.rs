use super::*;
use crate::glossary::Term;

#[test]
fn every_pattern_compiles() {
    assert!(hints::check_all() > 1500);
    assert_eq!(ja_input("そのまま。"), "そのまま。");
    assert_eq!(ne_input("दिन। दिए। हुन्छ। चाहियो।"), "दिन। दिए। हुन्छ। चाहिन्छ।");
}

/// A pattern of the Android app that the regex engine here cannot read would stop the
/// translator when it is first used: every one of tables.tsv is compiled in its three uses
/// (those of the other rule files: `every_pattern_compiles`).
#[test]
fn every_copied_pattern_compiles() {
    let all = tables::all_patterns();
    assert!(all.len() > 250, "{}", all.len());
    for (name, java) in all {
        let p = std::panic::catch_unwind(|| tables::Pat::new(java));
        assert!(p.is_ok(), "{name} does not compile: {java}");
        // the engine also fails while matching when a pattern is too much for it
        let p = p.unwrap();
        for s in [
            "",
            "thứ hai, thứ tư",
            "दिदी, यो के हो?",
            "こんばんは、よろしくお願いします",
        ] {
            assert!(p.re().is_match(s).is_ok(), "{name} fails on {s:?}");
        }
    }
}

#[test]
fn japanese_said_the_way_the_model_reads() {
    for (said, read) in [
        ("8時10分前に来てください。", "7時50分に来てください。"),
        ("8時10分前後に来ます。", "8時10分前後に来ます。"),
        ("再来週の月曜日です。", "2週間後の月曜日です。"),
        ("4分の3食べました。", "3/4食べました。"),
        ("30分の3セット", "30分の3セット"),
        ("窓を開けてもらっていいですか？", "窓を開けてもらえますか？"),
        ("タオルを取ってください。", "タオルを渡してください。"),
        ("私に捕まってください。", "私につかまってください。"),
        (
            "先生に診てもらっていいですか？",
            "先生に診てもらっていいですか？",
        ),
    ] {
        assert_eq!(ja_input(said), read);
    }
}

#[test]
fn nepali_numbers_and_requests() {
    for (said, read) in [
        ("सत्तरी मिनेट", "70 मिनेट"),
        ("सवा दुई बजे", "2:15 बजे"),
        ("अठतीस करोड", "380000000"),
        ("सुगर दुई सय छ।", "सुगर 200 छ।"),
        ("साढे तीन घण्टा", "साढे तीन घण्टा"),
        ("आठ बज्न दस मिनेट बाँकी", "7:50 बजे"),
    ] {
        assert_eq!(ne_numbers(said), read);
    }
    assert_eq!(ne_input("झ्याल खोलिदिनु पर्‍यो।"), "झ्याल खोलिदिनुहोस्।");
    assert_eq!(ne_input("यहाँ बसे हुन्छ?"), "यहाँ बस्न मिल्छ?");
}

#[test]
fn vietnamese_input() {
    for (said, read) in [
        ("Tôi nghỉ vào thứ ba.", "Tôi nghỉ vào thứ Ba."),
        ("Đây là lần thứ ba.", "Đây là lần thứ ba."),
        ("2 giờ kém 10", "1 giờ 50"),
        ("hai cân rưỡi", "2,5 kg"),
        ("Lấy giúp em cái khăn với ạ", "Hãy lấy cái khăn ạ"),
        ("Để em lấy giúp bà cái khăn.", "Em sẽ lấy cái khăn cho bà."),
    ] {
        assert_eq!(vi_input(said), read);
    }
}

#[test]
fn counting_aloud() {
    for (said, ne) in [
        ("十五十六十七十八", "१५, १६, १७, १८।"),
        ("九十十一十二", "९, १०, ११, १२।"),
        ("一、二、三、三十五、八十、九十。", "१, २, ३, ३५, ८०, ९०।"),
        ("二十一", "२१।"),
    ] {
        assert_eq!(counting::to_ne(said).as_deref(), Some(ne));
    }
    assert_eq!(counting::to_ne("十五分です"), None);
    assert_eq!(counting::to_vi("九五").as_deref(), Some("9, 5."));
}

#[test]
fn hints_beside_the_text() {
    let term = |s: &str, t: &str| Term {
        source: s.to_string(),
        target: t.to_string(),
    };
    assert_eq!(
        hints::fixed("ja", "ne", "明後日来ます。", vec![]),
        vec![term("明後日", "पर्सि")]
    );
    assert_eq!(
        hints::fixed("ja", "ne", "3日おきに飲みます。", vec![]),
        vec![term("3日おき", "3 दिन बिराएर")]
    );
    // a word of its own only: 桃さん is a name, 車椅子 a glossary term
    assert!(hints::everyday("ja", "ne", "桃さんが来ました。", vec![]).is_empty());
    let chair = vec![term("車椅子", "ह्वीलचेयर")];
    assert_eq!(
        hints::everyday("ja", "ne", "車椅子です。", chair.clone()),
        chair
    );
    assert_eq!(hints::vi_tone("Hoà, khoẻ, thuỷ"), "Hòa, khỏe, thủy");
}

/// Outputs of the Android app's Java on the same lines (tools/android/Parity.java).
#[test]
fn java_parity() {
    let terms = |t: Vec<Term>| {
        let t: Vec<String> = t
            .iter()
            .map(|t| format!("{}={}", t.source, t.target))
            .collect();
        t.join("|")
    };
    let mut n = 0;
    for line in include_str!("java_parity.tsv").lines() {
        let c: Vec<&str> = line.split('\t').collect();
        let got = match c[0] {
            "phr" => ja_input(c[1]),
            "spell" => ne_spelling(c[1]),
            "punct" => ne_punctuation(c[1]),
            "nenum" => ne_numbers(c[1]),
            "nereq" => ne_input(c[1]),
            "viin" => vi_input(c[1]),
            "count" => counting::to_ne(c[1]).unwrap_or("-".to_string()),
            "javi" => ja_vi_input(c[1]),
            "jasubj" => ja_subject::add(&ja_subject::without_back(c[1]), None, &[]),
            "necall" => {
                let (call, rest) = ne_calls::split(c[1]);
                format!("{call}|{rest}")
            }
            "nelast" => ne_calls::without_last(c[1]),
            "nequote" => ne_quotes(c[1]),
            "names" => terms(person_names::add(c[1], c[2], c[3], vec![])),
            "neg" => crate::neg_request::repair(c[1], c[2]).unwrap_or("-".to_string()),
            "hint" => terms(hints::everyday(
                c[1],
                c[2],
                c[3],
                person_names::add(c[1], c[2], c[3], hints::fixed(c[1], c[2], c[3], vec![])),
            )),
            k => panic!("unknown kind {k}"),
        };
        assert_eq!(got, c[c.len() - 1], "{line}");
        n += 1;
    }
    assert!(n > 500);
}
