//! The Android app's tests of the output finishing (JaNeLibraryTest, CareRegisterTest),
//! generated from its sources, and cases of this port.
use super::*;

#[test]
fn android_finishing() {
    assert_eq!(
        ne_edit("कृपया कृपया जाँच गरिदिनुहोला कि?"),
        "कृपया जाँच गरिदिनुहोला कि?",
        "कृपया कृपया -> कृपया"
    );
    assert_eq!(
        ne_edit("बिरामीलाईलाई पानी दिनुहोस्।"),
        "बिरामीलाई पानी दिनुहोस्।",
        "लाईलाई -> लाई"
    );
    assert_eq!(ne_edit("घरकोको ढोका"), "घरको ढोका", "कोको -> को");
    assert_eq!(ne_edit("मामा आमामा"), "मामा आमामा", "मामा kept");
    assert_eq!(
        ne_edit("बिस्तारै बिस्तारै हिँड्नुहोस्।"),
        "बिस्तारै बिस्तारै हिँड्नुहोस्।",
        "reduplication kept"
    );
    assert_eq!(
        finish_ja("New York に 住んでいます"),
        "New Yorkに住んでいます",
        "finishJa keeps the space inside Latin words"
    );
    assert_eq!(
        finish_ne("तपाईं आउनुहुन्छ", "来ますか？"),
        "तपाईं आउनुहुन्छ?",
        "finishNe keeps the question mark"
    );
    assert_eq!(
        ne_edit("म घर घर घर घर जान्छु ."),
        "म घर घर जान्छु।",
        "loop of one word -> keep reduplication + danda"
    );
    assert_eq!(
        ne_edit("धेरै धेरै धन्यवाद।"),
        "धेरै धेरै धन्यवाद।",
        "keep meaningful reduplication धेरै धेरै"
    );
    assert_eq!(
        ne_edit("बिस्तारै बिस्तारै बोल्नुहोस्।"),
        "बिस्तारै बिस्तारै बोल्नुहोस्।",
        "keep बिस्तारै बिस्तारै"
    );
    assert_eq!(
        collapse_repeats(&"a b c a b c a b c".split(' ').collect::<Vec<_>>()),
        "a b c",
        "phrase x3 -> 1"
    );
    assert_eq!(
        collapse_repeats(&"a b a b".split(' ').collect::<Vec<_>>()),
        "a b a b",
        "phrase x2 kept"
    );
    assert_eq!(
        collapse_ja("ありがとう。ありがとう。"),
        "ありがとう。",
        "collapse ja loop"
    );
    assert_eq!(ne_word_fix("हाँ।"), "हजुर।", "danda: a word fix before ।");
    assert_eq!(
        ne_edit("यसको मूल्य रु. १०० हो."),
        "यसको मूल्य रु. १०० हो।",
        "रु. kept"
    );
    assert_eq!(ne_edit("डा. शर्मा आउनुभयो."), "डा. शर्मा आउनुभयो।", "डा. kept");
    assert_eq!(ne_edit("वि.सं. २०८१ मा."), "वि.सं. २०८१ मा।", "वि.सं. kept");
    assert_eq!(
        ne_edit("म घर जान्छु. तिमी?"),
        "म घर जान्छु। तिमी?",
        "sentence period still becomes danda"
    );
    assert_eq!(ne_edit("१. पहिलो"), "१. पहिलो", "list number १. kept");
    assert_eq!(
        finish_ja("- こんにちは"),
        "こんにちは",
        "leading dash removed"
    );
    assert_eq!(
        finish_ne("कृपया पर्खनुहोस्", "少々お待ちください。"),
        "कृपया पर्खनुहोस्।",
        "danda added when source ended"
    );
    assert_eq!(finish_ne("के हो?", "何ですか。"), "के हो?", "existing ? kept");
    assert_eq!(
        finish_ja("-5度です。"),
        "-5度です。",
        "minus sign of a leading number is kept"
    );
    assert_eq!(
        finish_ja("・5度です。"),
        "5度です。",
        "a bullet before a number still goes"
    );
    assert_eq!(
        finish_ja("- こんにちは"),
        "こんにちは",
        "list dash still removed"
    );
    assert_eq!(finish_ja("・-3度"), "-3度", "bullet removed, sign kept");
    assert_eq!(
        finish_ja_from_ne("彼の右手が動きません。", "उहाँको दाहिने हात चल्दैन।"),
        "右手が動きません。",
        "guessed 彼の dropped"
    );
    assert_eq!(
        finish_ja_from_ne(
            "彼女をベッドから車椅子に移すのを手伝ってください。",
            "कृपया उहाँलाई ओछ्यानबाट ह्वीलचियरमा सार्न मद्दत गर्नुहोस्।"
        ),
        "ベッドから車椅子に移すのを手伝ってください。",
        "guessed 彼女を dropped"
    );
    assert_eq!(
        finish_ja_from_ne(
            "食事をさせていると彼は咳き込みました。",
            "खाना खुवाउँदा उहाँलाई खोकी लाग्यो।"
        ),
        "食事をさせていると咳き込みました。",
        "guessed 彼は mid-sentence dropped"
    );
    assert_eq!(
        finish_ja_from_ne("彼女は来ました。", "मेरी आमा आउनुभयो, उहाँ थाकेको छ।"),
        "彼女は来ました。",
        "kept when the source names a gendered person"
    );
    assert_eq!(
        finish_ja_from_ne("彼らは来ました。", "उहाँहरू आउनुभयो।"),
        "彼らは来ました。",
        "plural 彼ら kept"
    );
    assert_eq!(
        finish_ja_from_ne("彼は医者です。", "ऊ डाक्टर हो।"),
        "彼は医者です。",
        "no उहाँ in the source: kept"
    );
    assert_eq!(
        finish_ja_from_ne("彼です。", "उहाँ हो।"),
        "彼です。",
        "no particle: kept"
    );
    assert_eq!(
        crate::prep::deliberative("के हेर्ने?"),
        "के हेर्नुपर्छ?",
        "deliberative -ने? asks what to do"
    );
    assert_eq!(
        crate::prep::deliberative("पानी कति पिउनुभयो भनेर कहाँ लेख्ने?"),
        "पानी कति पिउनुभयो भनेर कहाँ लेख्नुपर्छ?",
        "deliberative in a longer question"
    );
    assert_eq!(
        crate::prep::deliberative("तपाईं कहिले जाने?"),
        "तपाईं कहिले जाने?",
        "second person: a question about you, unchanged"
    );
    assert_eq!(
        crate::prep::deliberative("भोलि जाने?"),
        "भोलि जाने?",
        "no question word: unchanged"
    );
    assert_eq!(
        crate::prep::deliberative("राम्रो काम गर्ने।"),
        "राम्रो काम गर्ने।",
        "not a question: unchanged"
    );
    assert_eq!(
        finish_ja_from_ne("お父さん、これどこに置くの？", "दाइ, यो कहाँ राख्ने?"),
        "すみません、これどこに置くの？",
        "vocative दाइ is not a father"
    );
    assert_eq!(
        finish_ja_from_ne("お姉さんは来ました。", "दिदी आउनुभयो।"),
        "お姉さんは来ました。",
        "दिदी as a subject is kept"
    );
    assert_eq!(
        finish_ne(
            "विशेष नर्सिङ होम (特養) को बारेमा सिकें",
            "特養について学びました。"
        ),
        "विशेष नर्सिङ होम को बारेमा सिकें।",
        "a bracketed Japanese abbreviation copied from the source goes"
    );
}

#[test]
fn android_care_register() {
    assert_eq!(
        care_fix(
            "最期の時まで、ひとりの人間として存在し続けられるようにすること",
            "अन्तिम समयसम्म 'एक मानिस' को रूपमा उपलब्ध राख्नु हो।"
        ),
        "अन्तिम समयसम्म 'एक व्यक्ति' को रूपमा सम्मान गर्नु हो।",
        "1 a person is respected, not kept available"
    );
    assert_eq!(
        care_fix("ケアを受ける人に", "पाउने मान्छेलाई"),
        "हेरचाह पाउने व्यक्तिलाई",
        "2 हेरचाह पाउने व्यक्ति"
    );
    assert_eq!(
        care_fix("優しい接し方のテクニック", "नरम व्यवहारको तकनीक"),
        "नरम व्यवहार गर्ने तरिका",
        "3 तकनीक -> व्यवहार गर्ने तरिका"
    );
    assert_eq!(
        care_fix("このテクニックの練習", "यो तकनीकको अभ्यास"),
        "यो तरिकाको अभ्यास",
        "3 तकनीकको -> तरिकाको (練習: अभ्यास kept)"
    );
    assert_eq!(
        care_fix("他者と目を合わせること", "अरूसँग आँखा मिलाउनु"),
        "अरूसँग आँखा जुधाउनु",
        "4 आँखा जुधाउनु"
    );
    assert_eq!(
        care_fix("目を合わせて話してください", "आँखा मिलाएर कुरा गर्नुहोस्"),
        "आँखा जुधाएर कुरा गर्नुहोस्",
        "4 any form (मिलाएर)"
    );
    assert_eq!(
        care_fix("目線を合わせて見てください", "आँखाको उचाइ मिलाएर हेर्नुहोस्"),
        "आँखाको उचाइ मिलाएर हेर्नुहोस्",
        "4 目線を合わせる (eye level) is not changed"
    );
    assert_eq!(
        care_fix("これらの機能が失われると", "यी कार्यहरू हराएपछि"),
        "यी क्षमताहरू कमजोर हुँदै गएपछि",
        "5 क्षमता कमजोर हुँदै जानु"
    );
    assert_eq!(
        care_fix(
            "「あなたも私も同じ人間です」というメッセージを送り続け",
            "\"तपाईं र म दुवै एउटै मानिस हौं\" भन्ने सन्देश निरन्तर पठाउँदै"
        ),
        "\"तपाईं र म दुवै समान मानिस हौं\" भन्ने सन्देश निरन्तर दिँदै",
        "6 समान मानिस, सन्देश दिनु"
    );
    assert_eq!(
        care_fix("メールでメッセージを送ってください", "इमेलबाट सन्देश पठाउनुहोस्"),
        "इमेलबाट सन्देश पठाउनुहोस्",
        "6 a mail is sent: पठाउनु kept"
    );
    assert_eq!(
        care_fix("同じ人が担当します", "एउटै मानिसले हेर्छ"),
        "एउटै मानिसले हेर्छ",
        "6 同じ人 (one person) is not changed"
    );
    assert_eq!(
        care_fix("ケアを嫌がること", "हेरचाह गराउन अनिच्छुक हुनु"),
        "हेरचाह गराउन नमान्नु",
        "7 नमान्नु"
    );
    assert_eq!(
        care_fix("手を払いのけること", "हात हटाएर टाढा गर्नु"),
        "हात पन्छाउनु",
        "8 हात पन्छाउनु"
    );
    assert_eq!(
        care_fix("病気による理不尽な攻撃", "रोगका कारण हुने अन्यायपूर्ण आक्रमण"),
        "रोगका कारण हुने अकारण आक्रमण",
        "9 अकारण"
    );
    assert_eq!(
        care_fix(
            "後ろから体をつかまれたり服を脱がされたりすれば",
            "पछाडिबाट शरीर समातेको वा लुगा उताराएको भएमा"
        ),
        "पछाडिबाट शरीर समातेको वा लुगा फुकालिदिएको भएमा",
        "10 लुगा फुकालिदिएको"
    );
    assert_eq!(
        care_fix(
            "ケアする側の関わり方に問題がある",
            "हेरचाह गर्ने पक्षले समाधान गर्ने तरिकामा समस्या छ"
        ),
        "हेरचाह गर्ने पक्षले व्यवहार गर्ने तरिकामा समस्या छ",
        "11 व्यवहार गर्ने तरिका"
    );
    assert_eq!(
        care_fix("問題の解決の仕方と関わり方", "समस्या समाधान गर्ने तरिका"),
        "समस्या समाधान गर्ने तरिका",
        "11 解決: kept"
    );
    assert_eq!(
        care_fix(
            "精神論だけでは、現場の忙しさ",
            "मानसिक सिद्धान्त मात्रैले पनि, अभ्यासको व्यस्तता"
        ),
        "मानसिक सोच मात्रैले पनि, कार्यस्थलको व्यस्तता",
        "12 मानसिक सोच, कार्यस्थल"
    );
    assert_eq!(
        care_fix("練習の時間", "अभ्यासको समय"),
        "अभ्यासको समय",
        "12 no 現場: अभ्यास kept"
    );
    assert_eq!(
        care_fix("現場実習に行ってください", "अभ्यासमा जानुहोस्"),
        "अभ्यासमा जानुहोस्",
        "12 現場実習 (practicum): kept"
    );
    assert_eq!(
        care_fix("技術的な問題があります", "तकनीकी समस्या छ"),
        "तकनीकी समस्या छ",
        "3 तकनीकी (technical) is not तरिकाी"
    );
    assert_eq!(
        care_fix("優しい接し方のテクニック", "नरम व्यवहारको तकनीकी पक्ष"),
        "नरम व्यवहारको तकनीकी पक्ष",
        "3 व्यवहारको तकनीकी is not cut"
    );
    assert_eq!(
        care_fix("メッセージを送ってください", "सन्देश पठाउनुहोस्"),
        "सन्देश दिनुहोस्",
        "6 पठाउनुहोस् -> दिनुहोस् (not दिउनुहोस्)"
    );
    assert_eq!(
        care_fix("毎日メッセージを送ります", "म हरेक दिन सन्देश पठाउँछु"),
        "म हरेक दिन सन्देश दिन्छु",
        "6 पठाउँछु -> दिन्छु (not दिँछु)"
    );
    assert_eq!(
        care_fix("メッセージを送る人", "सन्देश पठाउने व्यक्ति"),
        "सन्देश दिने व्यक्ति",
        "6 पठाउने -> दिने"
    );
    assert_eq!(
        care_fix("メッセージを送った", "सन्देश पठाएँ"),
        "सन्देश दिएँ",
        "6 पठाएँ -> दिएँ"
    );
    assert_eq!(
        care_fix("メッセージを送るつもりです", "सन्देश पठाउँला"),
        "सन्देश पठाउँला",
        "6 पठाउँला: no rule, kept"
    );
    assert_eq!(
        care_fix("お風呂を嫌がっています", "नुहाउन अनिच्छुक हुनुहुन्छ"),
        "नुहाउन अनिच्छुक हुनुहुन्छ",
        "7 हुनुहुन्छ is not नमान्नुहुन्छ"
    );
    assert_eq!(
        care_fix("介護を受ける人", "सेवा पाउने मान्छे"),
        "हेरचाह पाउने व्यक्ति",
        "2 सेवा पाउने मान्छे is not सेवा हेरचाह ..."
    );
}

#[test]
fn japanese_output() {
    // spaces: kept only between Latin letters or digits; U+3000 is no Java \s
    assert_eq!(finish_ja(" はい 、 そう です 。 "), "はい、そうです。");
    assert_eq!(finish_ja("iPhone  15 を\t使う"), "iPhone 15を使う");
    assert_eq!(finish_ja("はい\u{3000}そうです"), "はい\u{3000}そうです");
    // list marks and the sign of a number (full width and Devanagari digits are digits too)
    assert_eq!(strip_list_marker("−５度"), "−５度");
    assert_eq!(strip_list_marker("・-.5です"), "-.5です");
    assert_eq!(strip_list_marker("—５度"), "５度");
    assert_eq!(strip_list_marker("- -x"), " -x");
    assert_eq!(strip_list_marker("-"), "");
    // looped clauses
    assert_eq!(
        collapse_ja("はい、はい、わかりました。わかりました。"),
        "はい、わかりました。"
    );
    assert_eq!(collapse_ja("。。"), "。");
    assert_eq!(
        collapse_ja("ありがとう。ありがとう"),
        "ありがとう。ありがとう"
    );
    assert_eq!(collapse_ja(""), "");
    // a call to a colleague; a guessed pronoun
    assert_eq!(
        finish_ja_from_ne("弟さん、こちらへ。", "भाइ, यता आउ।"),
        "すみません、こちらへ。"
    );
    assert_eq!(finish_ja_from_ne("彼は。", "उहाँ।"), "彼は。");
}

#[test]
fn nepali_output() {
    assert_eq!(finish_ne("म ठीक छु", "大丈夫です。"), "म ठीक छु।");
    assert_eq!(finish_ne("म ठीक छु", "大丈夫です！"), "म ठीक छु!");
    assert_eq!(finish_ne("म ठीक छु", "大丈夫"), "म ठीक छु");
    assert_eq!(finish_ne("", "大丈夫です。"), "");
    assert_eq!(
        finish_ne("JCS・GCS जाँच", "JCS・GCSを確認。"),
        "JCS/GCS जाँच।"
    );
    assert_eq!(finish_ne("घर・परिवार", ""), "घर परिवार");
    // the half hour the model dropped
    assert_eq!(
        half_hour("१० बजे आउनुहोस्।", "10時半に来てください。"),
        "१०:३० बजे आउनुहोस्।"
    );
    assert_eq!(
        half_hour("10 बजे आउनुहोस्।", "１０時半に来てください。"),
        "10:30 बजे आउनुहोस्।"
    );
    assert_eq!(half_hour("११० बजे", "10時半"), "११० बजे");
    assert_eq!(half_hour("१०:३० बजे", "10時半"), "१०:३० बजे");
    assert_eq!(half_hour("साढे १० बजे", "10時半"), "साढे १० बजे");
    assert_eq!(
        half_hour("११ बजे र १ बजे", "11時半と1時半"),
        "११:३० बजे र १:३० बजे"
    );
    // the editor: a looped phrase, the danda, abbreviations
    assert_eq!(ne_edit("म घर जान्छु म घर जान्छु म घर जान्छु"), "म घर जान्छु");
    assert_eq!(ne_edit("ठीक छ || हो ।।"), "ठीक छ। हो।");
    assert_eq!(period_to_danda("रु. १०० हो."), "रु. १०० हो।");
    assert_eq!(ne_word_fix("अब से म आउँछु"), "अब म आउँछु");
    // the whole chain for a Japanese source: है for ね, then the care wording
    assert_eq!(
        finish_ne_output("目を合わせて話してくださいね。", "आँखा मिलाएर कुरा गर्नुहोस्"),
        "आँखा जुधाएर कुरा गर्नुहोस् है।"
    );
}

#[test]
fn nepali_call() {
    use crate::rewrite::ne_calls::split;
    let call = |ne: &str| {
        let (c, q) = split(ne);
        format!("{c}|{q}")
    };
    assert_eq!(call("दिदी, यो के हो?"), "すみません、|यो के हो?");
    assert_eq!(call("ए बाबु, खाना खाऊ।"), "ねえ、|खाना खाऊ।");
    assert_eq!(call("दाइ ! आउनुहोस्"), "すみません、|आउनुहोस्");
    assert_eq!(call("दिदी,"), "すみません、|", "a call alone");
    assert_eq!(call("आमा, खाना खानुभयो?"), "お母さん、|खाना खानुभयो?");
    assert_eq!(
        call("ए, के भयो?"),
        "|ए, के भयो?",
        "a bare ए is an exclamation"
    );
    assert_eq!(call("दिदी आउनुभयो।"), "|दिदी आउनुभयो।", "दिदी as a subject");
}
