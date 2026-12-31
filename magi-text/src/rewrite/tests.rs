use super::*;
use crate::glossary::Term;

#[test]
fn every_pattern_compiles() {
    assert!(hints::check_all() > 1500);
    for lang in [
        "ja",
        "ne",
        "vi",
        "vi-dialect",
        "ne-spelling",
        "ja-modern",
        "ne-person",
        "vi-person",
    ] {
        assert!(source_words::rows(lang).next().is_some(), "{lang}");
    }
    for l in tables::lines(include_str!("../rules/tables.tsv")) {
        if let [name, "p", _] = l.split('\t').collect::<Vec<_>>()[..] {
            tables::pattern(name);
        }
    }
    // a pattern that cannot be read is left out quietly, so it has to show here
    let refused: Vec<String> = j::refused()
        .into_iter()
        .filter(|r| !r.contains("unreadable")) // of the test of that rule
        .collect();
    assert_eq!(refused, Vec::<String>::new());
    assert_eq!(ja_input("そのまま。"), "そのまま。");
    assert_eq!(ne_input("दिन। दिए। हुन्छ। चाहियो।"), "दिन। दिए। हुन्छ। चाहिन्छ।");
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
fn nepali_numbers_as_they_are_said() {
    for (said, read) in [
        ("शून्य दशमलव एक दुई पाँच मिलिग्राम", "0.125 मिलिग्राम"),
        ("डेढ एमजी नदिनुहोस्", "1.5 एमजी नदिनुहोस्"),
        ("पिसाब तीन सय सिसी भयो", "पिसाब 300 एमएल भयो"),
        ("प्रेसर वान ट्वेन्टी ओभर एटी छ", "प्रेसर 120/80 छ"),
        ("फिभर वान ओ टु छ", "फिभर 102 छ"),
        ("दुई 10 एमजी दिनुहोस्", "10 एमजी दुई वटा दिनुहोस्"),
        ("दुई तीन मिनेट", "2-3 मिनेट"),
        ("अक्सिजन नब्बे दुई प्रतिशत छ", "अक्सिजन 92 प्रतिशत छ"),
        ("एक चक्की दुई पटक", "एक चक्की दुई पटक"),
    ] {
        assert_eq!(ne_said_numbers(said), read);
    }
}

#[test]
fn people_and_speakers() {
    // the person spoken to is no part of the sentence; the one who acts is
    let call = |t: &str| ne_call(t);
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(call("दिदी म घर जान्छु"), pair("すみません、", "म घर जान्छु"));
    assert_eq!(call("दिदी!"), pair("すみません、", ""));
    assert_eq!(call("दिदी आउनुभयो।"), pair("", "दिदी आउनुभयो।"));
    assert_eq!(
        ne_quotes("तानाका सान म घर जान्छु भन्नुहुन्छ।"),
        "तानाका सान \"म घर जान्छु\" भन्दै हुनुहुन्छ।"
    );
    assert_eq!(
        ne_punctuation("अक्सिजन सकियो छिटो ल्याउनुहोस्"),
        "अक्सिजन सकियो। छिटो ल्याउनुहोस्।"
    );
    let names = |src, tgt, t| -> Vec<String> {
        let found = names::add(src, tgt, t, vec![]);
        found.into_iter().map(|t| t.target).collect()
    };
    assert_eq!(names("ne", "ja", "प्रकाशले फोन गर्नुभयो।"), ["プラカシュさん"]);
    assert!(names("ne", "ja", "प्रकाश आयो भने बत्ती निभाउनुहोस्।").is_empty());
}

#[test]
fn who_the_japanese_speaks_of() {
    use subject::{add, without_back};
    let asked = "昨日は何を食べましたか？";
    let turn = [(asked, "तपाईंले हिजो के खानुभयो?")];
    assert_eq!(
        add("担々麺を食べました。", Some(asked), &turn),
        "私は担々麺を食べました。"
    );
    // nobody asked, or somebody else was asked about
    assert_eq!(
        add("担々麺を食べました。", None, &[]),
        "担々麺を食べました。"
    );
    let him = "田中さんは何を食べましたか？";
    assert_eq!(
        add(
            "担々麺を食べました。",
            Some(him),
            &[(him, "तानाका सानले के खानुभयो?")]
        ),
        "担々麺を食べました。"
    );
    assert_eq!(without_back("元気です。あなたは？"), "元気です。");
    assert_eq!(without_back("あなたは？"), "あなたは？");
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

#[test]
fn stool_is_named_for_the_public_model() {
    let own = |t: &str| hints::own("vi", "ja", &vi_input(t), vec![]);
    for t in [
        "Đi ngoài có máu không?",
        "Bà đi ngoài không có máu.",
        "Phân của cụ không lẫn máu.",
        "Phân không lẫn nhầy.",
    ] {
        let h = own(t);
        assert!(h.len() == 1 && h[0].target == "便", "{t}: {h:?}");
    }
    let h = own("Hôm nay bà đi ngoài ra máu.");
    assert!(h.len() == 1 && h[0].target == "血便が出る", "{h:?}");
    for t in [
        "Bà đi ngoài về có máu ở chân.",
        "Nước tiểu không có máu.",
        "Phân công không có tên em.",
        "Phân mềm.",
    ] {
        assert!(own(t).is_empty(), "{t}");
    }
}

/// The public model kept the Japanese negative with the hints "nói líu lưỡi" and बोली लरबरिने,
/// which said there was no slurring: this version's own hints, with the negative in them, take
/// their place.
#[test]
fn insulin_is_injected() {
    let own = |src: &str, to: &str, t: &str| -> String {
        let all = hints::all_fixed(src, to, t, vec![]);
        all.iter()
            .map(|h| format!("{}={};", h.source, h.target))
            .collect()
    };
    // FixedExpressionsTest.insulin
    for (t, want) in [
        ("インスリンを4単位打ってください。", "打って=सुई लगाउनुहोस्;"),
        (
            "食事の前にインスリンを6単位打ってください。",
            "打って=सुई लगाउनुहोस्;",
        ),
        (
            "インスリンは打たないでください。",
            "打たないで=सुई नलगाउनुहोस्;",
        ),
        (
            "インスリンを打たないで、看護師を呼んでください。",
            "打たないで=सुई नलगाईकन;",
        ),
        ("インスリンを打ち忘れました。", "打ち忘れ=सुई लगाउन बिर्सेँ;"),
        (
            "インスリンを打ち忘れないでください。",
            "打ち忘れ=सुई लगाउन बिर्सनु;",
        ),
        ("インスリンはもう打ちましたか？", "打=सुई लगाउनु;"),
        ("インスリンを4単位打ちました。", "打=सुई लगाएँ;"),
        ("インシュリンを打ってから食べます。", "打=सुई लगाएर;"),
        ("インスリンの後、転んで頭を打ちました。", "打ち=ठोक्कियो;"),
        ("インスリンの打ち合わせをします。", ""),
        ("インスリンは終わりました。釘を打ってください。", ""),
        ("注射を打ってください。", ""),
    ] {
        assert_eq!(own("ja", "ne", t), want, "{t}");
    }
    assert_eq!(own("ja", "ne", "血圧は130/80mmHgです。"), "mmHg=mmHg;");
    for text in [
        "水を200ml飲ませてください。",
        "田中さんにお茶を飲ませてください。",
    ] {
        assert_eq!(own("ja", "ne", text), "飲ませて=पिउन दिनुहोस्;", "{text}");
    }
    // the speaker is the one who drinks
    assert_eq!(own("ja", "ne", "私に水を飲ませてください。"), "");
    assert_eq!(own("ja", "ne", "水を飲んでください。"), "");
    assert_eq!(own("ja", "ne", "水を飲ませてください。"), "");
    assert_eq!(own("ja", "ne", "吸い飲みで水を飲ませてください。"), "");
}

#[test]
fn own_hints_take_the_place_of_the_table() {
    let all = |to: &str, t: &str| hints::everyday("ja", to, t, hints::own("ja", to, t, vec![]));
    for (t, vi, ne) in [
        ("ろれつが回らないようです。", "không nói rõ", "बोली स्पष्ट छैन"),
        ("ろれつが回りません。", "không nói rõ", "बोली स्पष्ट छैन"),
        ("ろれつが回っていません。", "không nói rõ", "बोली स्पष्ट छैन"),
        (
            "昨日、ろれつが回りませんでした。",
            "không nói rõ",
            "बोली स्पष्ट थिएन",
        ),
        (
            "今朝から、ろれつが回らなくなりました。",
            "không nói rõ",
            "बोली लरबरिने",
        ),
    ] {
        for (to, want) in [("vi", vi), ("ne", ne)] {
            let h = all(to, t);
            assert!(h.len() == 1 && h[0].target == want, "{t}: {h:?}");
        }
    }
    assert!(all("vi", "ろれつが回っています。").is_empty());
    // a back that is bent now, not one that will be
    for t in [
        "祖父は腰が曲がっています。",
        "腰が曲がっているので、ゆっくり歩きます。",
    ] {
        let h = all("ne", t);
        assert!(h.len() == 1 && h[0].target == "कम्मर कुप्रिएको", "{t}: {h:?}");
    }
    assert_eq!(all("vi", "腰が曲がっています。")[0].target, "lưng còng");
    // care homes, therapists and exercises (the Android app's magi.520); 禁食 never as "stop the food"
    for (to, t, want) in [
        ("ne", "この施設は特養です。", "विशेष वृद्ध हेरचाह केन्द्र"),
        (
            "vi",
            "言語聴覚士に相談しましたか？",
            "chuyên viên ngôn ngữ trị liệu",
        ),
        ("ne", "坐骨神経痛があります。", "साइटिका"),
        ("ne", "指が冷たくて測れません。", "औँला"),
        ("vi", "手拍子をしながら歌いましょう。", "vỗ tay"),
        ("ne", "口の中に残渣があります。", "बाँकी रहेको खाना"),
        ("ne", "夕食後は禁食にしてください。", "केही नखाने"),
        ("ne", "明日の朝から絶食です。", "केही नखाने"),
        ("ne", "今日は禁食にしないでください。", "खाना बन्द नगर्नुहोस्"),
        // symptoms (magi.526)
        ("ne", "傷が化膿しています。", "पिप भरिएको"),
        ("vi", "みぞおちが痛いです。", "vùng thượng vị"),
        ("vi", "点滴が漏れています。", "dịch truyền"),
        ("vi", "膝を立ててください。", "co đầu gối lên"),
        ("ne", "ご飯を喉に詰まらせました。", "घाँटीमा खाना अड्किने"),
        // came out as "careful, not saying it got stuck"
        (
            "ne",
            "ご飯を喉に詰まらせないように気をつけてください。",
            "घाँटीमा खाना नअड्किने",
        ),
        (
            "ne",
            "喉に詰まらせないように、ゆっくり食べてください。",
            "घाँटीमा नअड्किने",
        ),
    ] {
        let h = all(to, t);
        assert!(h.len() == 1 && h[0].target == want, "{t}: {h:?}");
    }
    // "do not pour urine into the bag"; the name of the bag is given as well
    let h = all("vi", "尿バッグを空にしないでください。");
    assert!(
        h.len() == 2 && h[0].target == "đừng xả túi nước tiểu",
        "{h:?}"
    );
    for (to, t) in [
        ("vi", "坐骨神経痛があります。"),
        ("ne", "便の残渣が残っています。"),
        ("vi", "腸に残渣があります。"),
        ("ne", "膝を立てないでください。"),
        ("vi", "点滴をしています。"),
    ] {
        assert!(all(to, t).is_empty(), "{t}");
    }
    // a joint that does not bend: not "a little", not a corner to turn at
    for (t, vi, ne) in [
        (
            "腰が曲がりません。",
            "không thể cúi người",
            "कम्मर झुकाउन नसकिने",
        ),
        (
            "右の膝が曲がらなくて、立てません。",
            "không thể gập đầu gối",
            "घुँडा खुम्च्याउन नसकिने",
        ),
        (
            "膝があまり曲がりません。",
            "không gập đầu gối được nhiều",
            "घुँडा धेरै खुम्चिँदैन",
        ),
    ] {
        for (to, want) in [("vi", vi), ("ne", ne)] {
            assert_eq!(all(to, t)[0].target, want, "{t}");
        }
    }
    let own = |to: &str, t: &str| hints::own("ja", to, t, vec![]).len();
    for (to, t, want) in [
        ("ne", "膝が曲がりませんでした。", "घुँडा खुम्च्याउन सकिएन"),
        ("ne", "首が回りません。", "घाँटी घुमाउन सकिँदैन"),
        ("ne", "おむつを替えましょう。", "डायपर फेरौँ"),
        ("vi", "浅く腰かけてください。", "ngồi ở mép"),
        ("vi", "ご飯を食べ残しました。", "ăn không hết"),
        ("ne", "薬を床に落としました。", "भुइँमा खसालेको"),
        ("vi", "左を下にして寝ています。", "nằm nghiêng bên trái"),
        ("vi", "右側を下にしないでください。", "nằm nghiêng bên phải"),
        ("ne", "右側を下にして寝かせてください。", "दाहिने कोल्टे पारेर"),
        ("ne", "左を下にして寝ています。", "देब्रे कोल्टे परेर"),
        ("ne", "洗濯物を脱水にかけてください。", "निचोर्नु"),
        ("vi", "タオルを固く絞ってください。", "vắt khô"),
        ("ne", "膝が曲がらないようです。", "घुँडा खुम्च्याउन सकिँदैन"),
        ("ne", "首が右に回らないです。", "घाँटी दायाँ घुमाउन सकिँदैन"),
        ("ne", "口が開きません。", "मुख खोल्न सकिँदैन"),
        ("ne", "薬が飲み込みにくいです。", "निल्न गाह्रो"),
        ("vi", "手に力が入りません。", "tay không có sức"),
        ("vi", "手に力が入りますか。", "tay có sức"),
    ] {
        assert_eq!(all(to, t)[0].target, want, "{t}");
    }
    for (from, t, want) in [
        ("ne", "औषधि निल्न गाह्रो छ।", "飲み込みにくい"),
        ("ne", "बिहानदेखि बोली स्पष्ट छैन।", "話し方がはっきりしない"),
        ("vi", "Tôi khó nuốt.", "飲み込みにくい"),
        ("ne", "तन्ना फेरिदिएँ।", "取り替えた"),
        ("ne", "उहाँ राति तीन पटक उठ्नुभयो।", "3回"),
        ("ne", "बोलाउँदा जवाफ दिनुभएन।", "呼んでも"),
        ("ne", "उहाँ दायाँ कोल्टे परेर सुत्नुभयो।", "右を下にして"),
        ("ne", "देब्रे कोल्टे पारेर सुताउनुहोस्।", "左を下にして"),
        (
            "vi",
            "Bà đang nằm nghiêng bên trái.",
            "左を下にして横になる",
        ),
        ("vi", "Ông không bị đập đầu.", "頭を打っていない"),
        ("vi", "Từ sáng bà nói không rõ.", "はっきり話せない"),
    ] {
        assert_eq!(hints::own(from, "ja", t, vec![])[0].target, want, "{t}");
    }
    for t in [
        "Bác sĩ nói không rõ nguyên nhân.",
        "Bà nói rõ rồi.",
        "Gọi điện thoại mà ông không trả lời.",
    ] {
        assert!(hints::own("vi", "ja", t, vec![]).is_empty(), "{t}");
    }
    // no neck and no mouth, or one that works
    for t in [
        "借金で首が回りません。",
        "口が開きました。",
        "首が回ります。",
        "店が開きません。",
        "脱水に気をつけてください。",
        "人数を絞ってください。",
        // so that it does not: a request, not a state
        "膝が曲がらないように支えてください。",
        "首が回らないように支えてください。",
        "手に力が入らないようにしてください。",
    ] {
        assert_eq!((own("ne", t), own("vi", t)), (0, 0), "{t}");
    }
    for t in ["膝が曲がりました。", "車が曲がりません。"] {
        assert_eq!((own("ne", t), own("vi", t)), (0, 0), "{t}");
    }
    assert_eq!(own("vi", "傘を電車に忘れてきました。"), 1);
    assert_eq!(own("vi", "財布を忘れてこないでください。"), 0);
    assert_eq!(own("vi", "薬を飲むのを忘れました。"), 0);
    assert_eq!(own("ne", "ろれつが少し回りにくいです。"), 1);
}

/// "not yet" in a request, for Vietnamese.
#[test]
fn not_yet_for_vietnamese() {
    for (said, read) in [
        (
            "包帯はまだ外さないでください。",
            "今は包帯は外さないでください。",
        ),
        (
            "まだ車椅子から降りないでください。",
            "今は車椅子から降りないでください。",
        ),
        (
            "危ないです。まだ立たないでください。",
            "危ないです。今は立たないでください。",
        ),
    ] {
        assert_eq!(ja_input_vi(said), read);
    }
    for t in [
        "まだ食べていません。",
        "痛いからまだ立たないでください。",
        "まだ痛いから立たないでください。",
        "今はまだ立たないでください。",
        "まだ熱があるので、入浴しないでください。",
        "まだですか。",
    ] {
        assert_eq!(ja_input_vi(t), ja_input_vi(t), "{t}");
    }
}

/// Whom a round found asleep.
#[test]
fn on_a_round() {
    for (said, read) in [
        (
            "巡視のときは眠っていました。",
            "巡視のときは、利用者さんは眠っていました。",
        ),
        (
            "2時の巡視では起きていました。",
            "2時の巡視では、利用者さんは起きていました。",
        ),
        (
            "見回りに行ったら、目を覚ましていました。",
            "見回りに行ったら、利用者さんは目を覚ましていました。",
        ),
    ] {
        assert_eq!(subject::on_a_round(said), read);
    }
    for t in [
        "巡視のとき、田中さんは眠っていました。",
        "巡視のとき、私は起きていました。",
        "巡視のあと、仮眠室で寝ました。",
        "巡視中に寝てしまいました。",
        "巡視のときは眠かったです。",
        "巡視に行ってきます。",
        "夜は眠っていました。",
    ] {
        assert_eq!(subject::on_a_round(t), t);
    }
}

/// Numbers told digit by digit, where the sentence says it is a number.
#[test]
fn vietnamese_numbers_told() {
    for (said, read) in [
        (
            "Số điện thoại của con tôi là năm một chín ba hai.",
            "Số điện thoại của con tôi là 51932.",
        ),
        (
            "Số điện thoại là không chín năm, một chín ba, hai bốn sáu tám.",
            "Số điện thoại là 095-193-2468.",
        ),
        ("Số phòng là hai một năm.", "Số phòng là 215."),
        // what comes after the number is counted apart from it
        (
            "Số phòng là ba không hai, hai viên thuốc.",
            "Số phòng là 302, hai viên thuốc.",
        ),
        (
            "Số phòng là một hai ba, chín giờ tối.",
            "Số phòng là 123, 9 giờ tối.",
        ),
        (
            "Số phòng là hai không ba, ba bà ở đó.",
            "Số phòng là 203, ba bà ở đó.",
        ),
        (
            "Số phòng là ba không hai, hai ba viên thuốc.",
            "Số phòng là 302, hai ba viên thuốc.",
        ),
        ("Số phòng là ba không hai không?", "Số phòng là 302 không?"),
        ("Mã số là bốn bảy tám chín.", "Mã số là 4789."),
    ] {
        assert_eq!(vi_input(said), read);
    }
    // counts, dates and years stay with the other rules
    for t in [
        "Số phòng là hai mươi lăm.",
        "Số phòng là ba trăm lẻ hai.",
        "Số người là hai ba bốn.",
        "Bà ở đây ba bốn năm rồi.",
        "Bà sinh năm một chín ba lăm.",
        "Số phòng là một hai ba trăm.",
    ] {
        assert_eq!(vi_input(t), vi_input(t), "{t}");
    }
}

/// Doses and readings said in words: the model read 25 units as "the 20th", 28 as "8, twice", 16 as 6. More
/// in java_parity.tsv (viam, visaid).
#[test]
fn vietnamese_amounts_said_in_words() {
    for (said, read) in [
        (
            "Tiêm hai mươi lăm đơn vị insulin",
            "Sẽ tiêm 25 đơn vị insulin",
        ),
        ("Tiêm hai tám đơn vị insulin", "Sẽ tiêm 28 đơn vị insulin"),
        ("Tiêm một sáu đơn vị insulin", "Sẽ tiêm 16 đơn vị insulin"),
        ("Uống hai không miligam", "Uống 20 mg"),
        (
            "Huyết áp một trăm ba mươi tám lăm",
            "Huyết áp là 130/85 mmHg",
        ),
        ("Bác sụt hai ba ký", "Bác sụt 2-3 kg"),
        ("Bà trăm lẻ hai tuổi rồi", "Bà 102 tuổi rồi"),
        ("Phòng hai không có ai.", "Phòng hai không có ai."),
        (
            "Lần một sáu đơn vị, lần hai tám đơn vị",
            "Lần một sáu đơn vị, lần hai tám đơn vị",
        ),
    ] {
        assert_eq!(vi_said(said), read);
    }
}

/// magi.526 and 527: a telephone number is no year, a second time no Monday.
#[test]
fn vietnamese_years_and_weekdays() {
    let own = |t: &str| hints::own("vi", "ja", &vi_input(t), vec![]);
    assert!(vi_input("Bà sinh năm một chín ba lăm.").contains("năm 1935"));
    assert!(vi_input("Bà sinh tháng ba năm một chín ba hai.").contains("năm 1932"));
    for phone in [
        "Số điện thoại là không chín năm một chín ba hai bốn sáu.",
        "Số điện thoại của con tôi là năm một chín ba hai.",
        "Gọi năm một chín ba hai giúp tôi.",
    ] {
        assert!(!vi_input(phone).contains("năm 19"), "{}", vi_input(phone));
    }
    let monday = own("Thứ hai tuần trước bà ngã.");
    assert_eq!(monday[0].target, "先週の月曜日");
    assert!(own("Bà ngã lần thứ hai tuần trước.").is_empty());
    let second = own("Mũi thứ hai tuần sau tiêm.");
    assert!(second.len() == 1 && second[0].target == "注射の2回目");
    assert!(own("Mũi bà bị chảy máu.").is_empty());
    assert_eq!(own("Số phòng của bà là 302.")[0].target, "部屋番号");
    assert!(own("Số phòng trống là năm.").is_empty());
}

/// "I can stand up alone" for a resident who may: who it is, unless somebody is named.
#[test]
fn who_may_act_alone() {
    let ne = |t: &str| subject::alone_may(&ja_input_ne(t));
    for (ja, want) in [
        (
            "一人で立ち上がらないとは限りません。",
            "利用者さんが一人で立ち上がる可能性があります。",
        ),
        (
            "夜中に一人で歩くかもしれないので、見ていてください。",
            "夜中に利用者さんが一人で歩く可能性があるので、見ていてください。",
        ),
    ] {
        assert_eq!(ne(ja), want);
        assert_eq!(subject::alone_may(&ja_input_vi(ja)), want);
    }
    for ja in [
        "私は一人で行くかもしれません。",
        "田中さんが一人で歩くかもしれません。",
        "また転ばないとは限りません。",
        "一人で夜勤に入る可能性があります。",
        "一人で帰国するかもしれません。",
    ] {
        assert!(!ne(ja).contains("利用者さん"), "{}", ne(ja));
    }
}

/// "I was lying in the corridor" for a resident who was found there.
#[test]
fn who_was_found_down() {
    for (ja, want) in [
        (
            "廊下で倒れていました。",
            "利用者さんが廊下で倒れていました。",
        ),
        (
            "今朝、トイレの前に座り込んでいました。",
            "今朝、利用者さんがトイレの前に座り込んでいました。",
        ),
        (
            "ベッドの横に倒れていた。",
            "利用者さんがベッドの横に倒れていた。",
        ),
        (
            "浴室でうずくまっていました。",
            "利用者さんが浴室でうずくまっていました。",
        ),
    ] {
        assert_eq!(subject::who(ja), want);
    }
    for ja in [
        "田中さんが廊下で倒れていました。",
        "私は廊下で倒れていました。",
        "台風で倒れていました。",
        "点滴台が廊下で倒れていました。",
        "廊下で転びました。",
        "廊下で田中さんが倒れていました。",
    ] {
        assert_eq!(subject::who(ja), ja);
    }
}

/// "Leave the room, please do not" for 部屋から出て行かないでください.
#[test]
fn not_to_leave_the_room() {
    for (ja, want) in [
        (
            "部屋から出て行かないでください。",
            "部屋から外へ行かないでください。",
        ),
        (
            "一人で部屋から出ないでください。",
            "一人で部屋から外へ行かないでください。",
        ),
        (
            "夜は廊下に出ないでください。",
            "夜は廊下に行かないでください。",
        ),
        ("電話に出ないでください。", "電話に出ないでください。"),
        (
            "ベッドから出ないでください。",
            "ベッドから出ないでください。",
        ),
        ("部屋から出てください。", "部屋から出てください。"),
        ("前に出ないでください。", "前に出ないでください。"),
        (
            "黙って出て行かないでください。",
            "何も言わずに出て行かないでください。",
        ),
        (
            "黙って部屋を出ないでください。",
            "何も言わずに部屋から外へ行かないでください。",
        ),
        (
            "黙って帰らないでください。",
            "何も言わずに帰らないでください。",
        ),
        ("黙っていないでください。", "黙っていないでください。"),
        ("黙って座っていてください。", "黙って座っていてください。"),
        ("黙って食べないでください。", "黙って食べないでください。"),
    ] {
        assert_eq!(requests::do_not_leave(ja), want);
    }
}

/// "Remove the rail and do not go", "do not let others take medicine"
#[test]
fn bans_the_model_misread() {
    for (ja, want) in [
        (
            "柵を外して行かないでください。",
            "柵を外したまま行かないでください。",
        ),
        (
            "点滴を抜いて行かないでください。",
            "点滴を抜いたまま行かないでください。",
        ),
        (
            "手を洗わないで触らないでください。",
            "手を洗う前に触らないでください。",
        ),
        ("手を洗わないでください。", "手を洗わないでください。"),
        (
            "窓を開けて行かないでください。",
            "窓を開けて行かないでください。",
        ),
        (
            "部屋から出ないでください。",
            "部屋から外へ行かないでください。",
        ),
    ] {
        assert_eq!(bans::ne(ja), want);
    }
    for (ja, want) in [
        (
            "ほかの人の薬を飲ませないでください。",
            "利用者さんにほかの人の薬を飲ませないでください。",
        ),
        (
            "意識がなかったら、水を飲ませないでください。",
            "意識がなかったら、利用者さんに水を飲ませないでください。",
        ),
        (
            "トイレに一人で行かせないでください。",
            "利用者さんをトイレに一人で行かせないでください。",
        ),
        ("私に飲ませないでください。", "私に飲ませないでください。"),
        (
            "田中さんに薬を飲ませないでください。",
            "田中さんに薬を飲ませないでください。",
        ),
        (
            "子どもに食べさせないでください。",
            "子どもに食べさせないでください。",
        ),
        ("薬を飲まないでください。", "薬を飲まないでください。"),
    ] {
        assert_eq!(bans::vi(ja), want);
    }
}

/// Outputs of the Android app's Java on the same lines (tools/android/Parity.java).
#[test]
fn java_parity() {
    let (mut n, mut bad) = (0, vec![]);
    for line in include_str!("java_parity.tsv").lines() {
        let c: Vec<&str> = line.split('\t').collect();
        // the fields between the kind and the Java's output
        let got = crate::parity::run(c[0], &c[1..c.len() - 1])
            .unwrap_or_else(|| panic!("unknown kind {}", c[0]));
        if got != c[c.len() - 1] {
            bad.push(format!("{line}\n  rust: {got}"));
        }
        n += 1;
    }
    assert!(
        bad.is_empty(),
        "{} of {n} differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(n > 500);
}

/// FixedExpressionsTest.givenTo
#[test]
fn who_is_given_the_medicine() {
    for (ja, want) in [
        (
            "薬を飲ませてください。",
            "利用者さんに薬を飲ませてください。",
        ),
        (
            "食後に薬を飲ませてください。",
            "食後に利用者さんに薬を飲ませてください。",
        ),
        (
            "寝る前に薬を2錠飲ませてください。",
            "寝る前に利用者さんに薬を2錠飲ませてください。",
        ),
        (
            "この薬は、食事の前に飲ませてください。",
            "この薬は、食事の前に利用者さんに飲ませてください。",
        ),
        (
            "薬は必ず水で飲ませてください。",
            "薬は必ず水で利用者さんに飲ませてください。",
        ),
        (
            "1時間後に昼の薬を飲ませてください。",
            "1時間後に利用者さんに昼の薬を飲ませてください。",
        ),
        (
            "わかりました。薬を飲ませましたか。",
            "わかりました。利用者さんに薬を飲ませましたか。",
        ),
        (
            "とろみをつけてから飲ませてください。",
            "とろみをつけてから利用者さんに飲ませてください。",
        ),
        (
            "体を起こしてから食べさせてください。",
            "利用者さんの体を起こしてから食べさせてください。",
        ),
        (
            "熱が38度を超えたら、解熱剤を飲ませてください。",
            "熱が38度を超えたら、利用者さんに解熱剤を飲ませてください。",
        ),
        (
            "目薬をさしてあげてください。",
            "利用者さんに目薬をさしてあげてください。",
        ),
        (
            "薬を飲んだか確認してください。",
            "利用者さんが薬を飲んだか確認してください。",
        ),
        (
            "昼の薬を飲んだかどうか聞いてください。",
            "利用者さんが昼の薬を飲んだかどうか聞いてください。",
        ),
    ] {
        assert_eq!(subject::given_to(ja), want);
    }
    for ja in [
        "田中さんに薬を飲ませてください。",
        "薬は田中さんに飲ませてください。",
        "患者に薬を飲ませてください。",
        "子どもに薬を飲ませてください。",
        "犬に薬を飲ませてください。",
        "私に薬を飲ませてください。",
        "水を飲ませてください。",
        "もっとゆっくり食べさせてください。",
        "おかゆを食べさせてください。",
        "痛み止めを飲ませてください。",
        "まだ薬を飲ませないでください。",
        "薬を飲んだかどうか分かりません。",
        "薬を飲んだか確認しますね。",
        "田中さんが薬を飲んだか確認してください。",
        "田中さんは、薬を飲んだか確認してください。",
        "電気をつけてあげてください。",
        "薬を塗ってください。",
        "自分で薬を飲んだか確認してください。",
    ] {
        assert_eq!(subject::given_to(ja), ja);
    }
}

#[test]
fn a_character_outside_the_bmp_is_no_letter_of_a_word() {
    // Java's Character.isLetterOrDigit(char) sees its two halves: mới𠮷 is mới (the fashion), not another word
    assert_eq!(vi_input("Chiều mốt mới𠮷."), "Chiều mốt mới𠮷.");
    assert_eq!(vi_input("Chiều mốt mời."), "Chiều ngày mốt mời.");
}

/// Where a pattern matches, the look for a few of them together finds something too.
#[test]
fn near_misses_no_match() {
    let texts: Vec<Vec<&str>> = tables::lines(include_str!("java_parity.tsv"))
        .map(|l| l.split('\t').skip(1).collect())
        .collect();
    let texts: Vec<&str> = texts.into_iter().flatten().collect();
    let mut found = 0;
    for lang in [
        "ja",
        "ne",
        "vi",
        "vi-dialect",
        "ja-dialect",
        "ja-modern",
        "ne-spelling",
    ] {
        for (pattern, _) in source_words::rows(lang) {
            let (r, near) = (j::p(pattern), j::Near::new([pattern]));
            for t in &texts {
                if j::is_match(&r, t) {
                    assert!(near.may(0, t), "{pattern}\n{t}");
                    found += 1;
                }
            }
        }
    }
    assert!(found > 100, "{found}");
}

/// FixedExpressionsTest.juppun: 十分ずつ in Vietnamese; 十分間に合う is not ten minutes
#[test]
fn juppun() {
    for (ja, want) in [
        (
            "足踏みを十分ずつ続けてください。",
            "足踏みを10分ずつ続けてください。",
        ),
        ("二十分ずつ歩きます。", "二十分ずつ歩きます。"),
        (
            "十分おきに様子を見に行きます。",
            "十分おきに様子を見に行きます。",
        ),
        ("もう十分です。", "もう十分です。"),
    ] {
        assert_eq!(super::requests::ja_for_vi(ja), want, "{ja}");
    }
    for (ja, want) in [
        ("まだ十分間に合います。", "まだ十分間に合います。"),
        (
            "今から出れば十分間にあいますよ。",
            "今から出れば十分間にあいますよ。",
        ),
        (
            "十分間、座って休んでください。",
            "10分間、座って休んでください。",
        ),
    ] {
        assert_eq!(crate::check::numbers::to_digits(ja), want, "{ja}");
    }
}

/// fixed_terms_own.tsv is copied by hand: the same rows as fixed_terms_more.tsv of the app (left out where the app is not beside this crate).
#[test]
fn fixed_terms_of_the_app() {
    let app = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../app/src/main/resources/jane/fixed_terms_more.tsv"
    );
    let Ok(app) = std::fs::read_to_string(app) else {
        return;
    };
    let rows = |t: &str| {
        let mut r: Vec<String> = t
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect();
        r.sort();
        r
    };
    assert_eq!(
        rows(&app),
        rows(include_str!("../rules/fixed_terms_own.tsv"))
    );
}

/// Two rules for the same word, one in each table: both hints are given, as the app's Java does. An entry of the glossary keeps both out.
#[test]
fn a_hint_of_one_table_does_not_keep_out_the_other_tables() {
    let text = "बिरामी किन कराइरहनुभएको छ?";
    let hints: Vec<String> = hints::all_fixed("ne", "ja", text, vec![])
        .iter()
        .map(|t| t.target.clone())
        .collect();
    assert_eq!(hints, ["大声を出す", "叫んでいる"]);
    let own = hints::fixed("ne", "ja", text, vec![]).remove(0);
    assert_eq!(hints::all_fixed("ne", "ja", text, vec![own]).len(), 1);
}

/// Yen (man, sen) only away from a measured value (same as ViAmountsTest).
#[test]
fn vi_yen_not_beside_a_measurement() {
    assert_eq!(
        vi_amounts("Đường huyết một trăm hai mươi man."),
        "Đường huyết một trăm hai mươi man."
    );
    assert_eq!(
        vi_amounts("Tiền nhà năm man một tháng."),
        "Tiền nhà 50000 yên một tháng."
    );
}
