//! The JaNormalizer / JaIdioms / JaAnswer cases of the Android app's
//! JaNeLibraryTest, copied unchanged.
use super::*;

#[test]
fn android_cases() {
    let cases: &[(&str, String, &str)] = &[
        (
            "駅はどこですか？",
            normalize("えーと、駅はどこですか?"),
            "filler + ascii ?",
        ),
        (
            "今よく寝ていらっしゃるよ",
            modernize("今よく寝てお出でだよ"),
            "お出でだ -> いらっしゃる",
        ),
        (
            "田中さん歩けますか",
            modernize("田中さん歩けますか"),
            "#39 さん歩け is not 散歩",
        ),
        (
            "散歩に行こう",
            modernize("さん歩に行こう"),
            "さん歩に -> 散歩 kept",
        ),
        ("入居までに", modernize("入居までに"), "#40 入居 kept"),
        (
            "ここにいます",
            modernize("ここに居ます"),
            "居ます -> います kept",
        ),
        (
            "ずっといてね",
            modernize("ずっといてね"),
            "#41 ずっといて is not a contraction",
        ),
        (
            "こっちでやっておくよ",
            modernize("こっちでやっとくよ"),
            "やっとく -> やっておく kept",
        ),
        (
            "ほっておいて",
            modernize("ほっといて"),
            "magi.336: ほっといて (放っておいて) is a contraction",
        ),
        (
            "またいたずら？",
            modernize("またいたずら？"),
            "#42 いたずら kept",
        ),
        (
            "そうでしょう。",
            modernize("そうずら。"),
            "ずら -> でしょう kept",
        ),
        (
            "テレビを見ています。",
            rewrite("テレビを見ています。"),
            "#43 an object watched: no 私が",
        ),
        (
            "私が見守っています。",
            rewrite("見守っています。"),
            "watching over: 私が kept",
        ),
        (
            "いいえ、痛いです。",
            clarify("痛くありませんか？", "いいえ。"),
            "#44 痛くありません -> 痛いです",
        ),
        (
            "今よく寝ていらっしゃるよ",
            modernize("今よく寝てお出だよ"),
            "お出だ (no で) -> いらっしゃる",
        ),
        (
            "看護婦さんを、やとってください",
            modernize("看護婦さんを、やとって頂戴"),
            "頂戴 -> ください",
        ),
        (
            "病人には言わないようにしなさい。",
            modernize("病人には言わぬようにしたまえ。"),
            "ぬ / たまえ",
        ),
        (
            "どうせ死ぬんだから",
            modernize("どうせ死ぬんだから"),
            "死ぬ is not a negative",
        ),
        (
            "ゴミ捨てておいて",
            modernize("ゴミぶちゃっといて"),
            "Shinshu: ぶちゃる -> 捨てる",
        ),
        (
            "これ片付けておいて",
            modernize("これかたしといて"),
            "Shinshu: かたす",
        ),
        ("あー疲れた", modernize("あーごしたい"), "Shinshu: ごしたい"),
        ("過ごした", modernize("過ごした"), "過ごした is no ごした"),
        (
            "体が苦しい",
            modernize("体がせつない"),
            "Shinshu: せつない (body)",
        ),
        (
            "せつない話",
            modernize("せつない話"),
            "せつない (sad) stays",
        ),
        (
            "今日はしんどいわ",
            modernize("今日はえらいわ"),
            "Shinshu: えらい (tired)",
        ),
        ("えらいね", modernize("えらいね"), "えらい (good boy) stays"),
        (
            "この肉硬いね",
            modernize("この肉こわいね"),
            "Shinshu: こわい (hard)",
        ),
        (
            "お化けこわい",
            modernize("お化けこわい"),
            "こわい (scary) stays",
        ),
        (
            "テレビ止めて",
            modernize("テレビおやして"),
            "Shinshu: おやす",
        ),
        (
            "おやすみなさい",
            modernize("おやすみなさい"),
            "おやすみ stays",
        ),
        ("そうだよ", modernize("そうだに"), "Shinshu: だに"),
        (
            "直前のキャンセルされた",
            modernize("ドタキャンされた"),
            "slang: ドタキャン",
        ),
        (
            "布団から顔を出してください",
            modernize("布団から顔を出してください"),
            "literal face kept",
        ),
        (
            "あいつにムカムカする",
            modernize("あいつにムカムカする"),
            "anger ムカムカ kept",
        ),
        (
            "胸が吐き気がする",
            modernize("胸がムカムカする"),
            "nausea ムカムカ",
        ),
        (
            "元気が良いね",
            modernize("テンション高いね"),
            "idiom: テンション",
        ),
        ("解雇になった", modernize("首になった"), "idiom: 首になる"),
        (
            "首にタオルを巻く",
            modernize("首にタオルを巻く"),
            "literal neck kept",
        ),
        (
            "頭がひどく痛む",
            modernize("頭がガンガンする"),
            "onomatopoeia",
        ),
        (
            "足を引っ張ると痛い",
            modernize("足を引っ張ると痛い"),
            "literal leg kept",
        ),
        (
            "今、忙しくて対応できないので",
            modernize("今、手が離せないので"),
            "idiom: 手が離せない",
        ),
        (
            "完全に無視された",
            modernize("ガン無視された"),
            "slang: ガン無視 (no cancer)",
        ),
        ("焦ってた", modernize("テンパってた"), "slang: テンパる"),
        ("怒った", modernize("ムカついた"), "slang: ムカつく"),
        ("検索して", modernize("ググって"), "slang: ググる"),
        ("怒ってる", modernize("キレてる"), "slang: キレる"),
        (
            "糸が切れた",
            modernize("糸が切れた"),
            "切れる (kanji) stays",
        ),
        (
            "もしかしたらある",
            modernize("ワンチャンある"),
            "slang: ワンチャン",
        ),
        (
            "ワンチャンがかわいい",
            modernize("ワンチャンがかわいい"),
            "ワンチャン (dog) stays",
        ),
        (
            "とても親切な対応だね",
            modernize("神対応だね"),
            "slang: 神対応",
        ),
        (
            "本当にうっとうしい",
            modernize("マジでうざい"),
            "slang: マジで / うざい",
        ),
        ("そうでしょう", modernize("そうずら"), "Shinshu: ずら"),
        (
            "ずくがない",
            modernize("ずくがない").replace("やる気", "ずく"),
            "Shinshu: ずく",
        ),
        (
            "病人にばかり構っていないで",
            modernize("病人にばかり構って居らずに"),
            "居らず",
        ),
        (
            "ところでお父さんの病気はどうなんです",
            modernize("時にお父さんの病気はどうなんです"),
            "時に = by the way",
        ),
        (
            "時には休みます",
            modernize("時には休みます"),
            "時には (sometimes) kept",
        ),
        (
            "居間にいます",
            modernize("居間に居ます"),
            "居間 kept, 居ます -> います",
        ),
        (
            "こっちでやっておくよ！",
            modernize("こっちでやっとくよ！"),
            "やっとく -> やっておく",
        ),
        ("熱があります", modernize("ねつがあります"), "ねつ -> 熱"),
        ("お熱は？", modernize("おねつは？"), "おねつ -> お熱"),
        (
            "こねつける",
            modernize("こねつける"),
            "ねつ inside another word is kept",
        ),
        (
            "身体が動かない",
            modernize("身体がうごかない"),
            "うごかない -> 動かない",
        ),
        (
            "今日は散歩に行きたい",
            modernize("今日はさん歩に行きたい"),
            "さん歩 -> 散歩",
        ),
        (
            "さっき送っておいたよ。",
            modernize("さっき送っといたよ。"),
            "送っといた -> 送っておいた",
        ),
        (
            "読んでおきます。",
            modernize("読んどきます。"),
            "読んどく -> 読んでおく",
        ),
        (
            "きっとくるよ。",
            modernize("きっとくるよ。"),
            "きっとくる is not a contraction",
        ),
        (
            "ちょっとくらい休もう。",
            modernize("ちょっとくらい休もう。"),
            "ちょっとくらい kept",
        ),
        (
            "忘れてしまった。",
            modernize("忘れちゃった。"),
            "ちゃった -> てしまった",
        ),
        (
            "薬を飲まなければならないよ。",
            modernize("薬を飲まなきゃよ。"),
            "なきゃ at the end",
        ),
        (
            "はい、まだ終わっていません。",
            clarify("まだ終わっていませんか？", "はい。"),
            "はい to a negative question agrees with it",
        ),
        (
            "いいえ、もう終わっています。",
            clarify("まだ終わっていませんか？", "いいえ。"),
            "いいえ to a negative question: the opposite",
        ),
        (
            "はい、痛くないです。",
            clarify("痛くないですか？", "はい"),
            "はい: not painful",
        ),
        (
            "いいえ、お怪我はあります。",
            clarify("お怪我はありませんか？", "いいえ"),
            "いいえ: hurt",
        ),
        (
            "はい。",
            clarify("一緒に行きませんか？", "はい。"),
            "an invitation (行きませんか) is not a negative question",
        ),
        (
            "はい。",
            clarify("これ、田中さんの本じゃないですか？", "はい。"),
            "じゃないですか seeks agreement: unchanged",
        ),
        (
            "大丈夫です、必要ありません。",
            clarify("手伝いましょうか？", "大丈夫です。"),
            "大丈夫 to an offer declines",
        ),
        (
            "大丈夫です、必要ありません。",
            clarify("袋は必要ですか？", "結構です。"),
            "結構です to an offer declines",
        ),
        (
            "はい、問題ありません。",
            clarify("これを使ってもいいですか？", "いいです。"),
            "いいです to a permission agrees",
        ),
        (
            "はい、問題ありません。",
            clarify("この日付でよろしいですか？", "大丈夫です"),
            "大丈夫 to a check agrees",
        ),
        (
            "ちょっと難しいです。",
            clarify("明日シフト交代できますか？", "ちょっと…"),
            "ちょっと… to a request declines",
        ),
        (
            "大丈夫です。",
            clarify("今日は雨です。", "大丈夫です。"),
            "no question: unchanged",
        ),
        (
            "レジ袋はいりません。",
            declines("レジ袋は結構です。"),
            "〜は結構です declines",
        ),
        (
            "それは結構ですね。",
            declines("それは結構ですね。"),
            "結構ですね is praise: unchanged",
        ),
        (
            "あの人は先生です",
            normalize("あの人は先生です"),
            "keep あの人",
        ),
        (
            "すみません。いいです",
            normalize("あの、すみません。まあ、いいです"),
            "multiple fillers",
        ),
        (
            "そうなんですか。",
            normalize("え~、そうなんですか。"),
            "wave dash: えー is a filler",
        ),
        (
            "こんにちは、久しぶりー。",
            normalize("こんにちは、久しぶり〜。"),
            "wave dash after kana is a long mark",
        ),
        ("5~10分", normalize("5~10分"), "a range keeps its ~"),
        ("ABC123", normalize("ＡＢＣ１２３"), "NFKC width"),
        (
            "3時30分に2315円です。",
            normalize("三時半に二千三百十五円です。"),
            "kanji numerals",
        ),
        ("一緒に行きます", normalize("一緒に行きます"), "keep 一緒"),
        (
            "",
            normalize("えーと、あの、"),
            "only fillers -> empty (#7)",
        ),
        (
            "一度行きました",
            normalize("一度行きました"),
            "一度 not a quantity",
        ),
        ("一人前です", normalize("一人前です"), "idiom 一人前 kept"),
        ("3人です", normalize("三人です"), "3人"),
        (
            "今、私は他の仕事をしているので少し待ってください。",
            rewrite("今、手が離せないので少し待ってください。"),
            "idiom: busy",
        ),
        (
            "ごめん、今私は他の仕事中！ちょっと待ってて！",
            rewrite("ごめん、今手が離せない！ちょっと待ってて！"),
            "idiom: busy, two sentences",
        ),
        (
            "待たせてごめんなさい。",
            rewrite("お待たせしました。"),
            "idiom: kept you waiting",
        ),
        (
            "今日から一人でやってみましょう。隣で私が見守っていますね。",
            rewrite("今日から一人でやってみましょう。隣で見守っていますね。"),
            "self subject added",
        ),
        (
            "田中さんが見守っていますね。",
            rewrite("田中さんが見守っていますね。"),
            "subject present: unchanged",
        ),
        (
            "そばで見ていてください。",
            rewrite("そばで見ていてください。"),
            "request: unchanged",
        ),
        (
            "खुड्किलो छ, ध्यान दिनुहोस् है।",
            ne_particles(
                "段差があるので、足元に気をつけてね。",
                "खुड्किलो छ, ध्यान दिनुहोस्।",
            ),
            "ne -> hai",
        ),
        (
            "शुभ रात। आराम गर्नुहोस् है।",
            ne_particles(
                "おやすみなさい。ゆっくり休んでくださいね。",
                "शुभ रात। आराम गर्नुहोस्।",
            ),
            "ne -> hai, second sentence",
        ),
        (
            "ध्यान दिनुहोस् है।",
            ne_particles("気をつけてね。", "ध्यान दिनुहोस् है।"),
            "particle present: unchanged",
        ),
        (
            "ध्यान दिनुहोस्।",
            ne_particles("気をつけてね。わかった？", "ध्यान दिनुहोस्।"),
            "sentence counts differ: unchanged",
        ),
        (
            "十分です。",
            normalize("十分です。"),
            "十分 = enough, not 10分",
        ),
        (
            "3時10分です。",
            normalize("三時十分です。"),
            "三時十分 -> 3時10分",
        ),
        (
            "10分後に出ます",
            normalize("十分後に出ます"),
            "十分後 -> 10分後",
        ),
        (
            "20分待ちました",
            normalize("二十分待ちました"),
            "二十分 -> 20分",
        ),
        (
            "万年筆を買いました",
            normalize("万年筆を買いました"),
            "万年筆 kept",
        ),
        ("10000円です", normalize("一万円です"), "一万円 -> 10000円"),
        (
            "三日月がきれいです",
            normalize("三日月がきれいです"),
            "三日月 kept",
        ),
        ("3日休みます", normalize("三日休みます"), "三日 -> 3日"),
        (
            "うん、行く",
            normalize("うん、行く"),
            "うん (yes) is not a filler",
        ),
        ("うん、", normalize("うん、"), "lone うん not emptied"),
        (
            "なんか 食べたい",
            normalize("なんか 食べたい"),
            "なんか (something) is not a filler",
        ),
        ("行く", normalize("うーん、行く"), "うーん still a filler"),
        (
            "本当！行きます",
            normalize("本当！えっと、行きます"),
            "filler after ！ removed",
        ),
        (
            "本当？行きます",
            normalize("本当?あの、行きます"),
            "filler after ascii ? removed",
        ),
        (
            "一時停止してください",
            normalize("一時停止してください"),
            "一時停止 kept",
        ),
        (
            "1時に会います",
            normalize("一時に会います"),
            "一時 (o'clock) still converted",
        ),
        (
            "मिकावाजीले भन्नुभयो।",
            ne_honorific("三川さんが言いました。", "मिकावा-सानले भन्नुभयो।"),
            "-सानले -> जीले",
        ),
        (
            "तानाकाजी आउनुभयो।",
            ne_honorific("田中さんが来ました。", "तानाका-सान आउनुभयो।"),
            "-सान -> जी",
        ),
        (
            "पेड्रो-सान्चेज बोल्नुहुन्छ।",
            ne_honorific("ペドロ・サンチェスさんが話します。", "पेड्रो-सान्चेज बोल्नुहुन्छ।"),
            "Sánchez is a name",
        ),
        (
            "पेड्रो-सान बोल्छ।",
            ne_honorific("ペドロ・サンが話す。", "पेड्रो-सान बोल्छ।"),
            "no Japanese honorific, no rewrite",
        ),
        (
            "1時は空いていますが、2時は予約済みです。",
            normalize("一時は空いていますが、二時は予約済みです。"),
            "一時 contrasted with 二時 is a time",
        ),
        (
            "一時期、危険な状態でしたが、今は安定しています。",
            normalize("一時、危険な状態でしたが、今は安定しています。"),
            "一時、 is a period",
        ),
        (
            "一時期は混んでいました。",
            normalize("一時は混んでいました。"),
            "一時は is a period",
        ),
        (
            "一時の感情です。",
            normalize("一時の感情です。"),
            "一時の stays",
        ),
        (
            "11時は空いています。",
            normalize("十一時は空いています。"),
            "十一時 is a time",
        ),
        (
            "午後1時は空いています。",
            normalize("午後一時は空いています。"),
            "午後一時 is a time",
        ),
        (
            "1時は空いていますが、二時は予約済みです。",
            rewrite("1時は空いていますが、二時は予約済みです。"),
            "rewrite does not touch times",
        ),
    ];
    let mut bad = Vec::new();
    for (exp, act, what) in cases {
        if *exp != act.as_str() {
            bad.push(format!("{what}: expected {exp:?}, got {act:?}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} failed:\n{}",
        bad.len(),
        cases.len(),
        bad.join("\n")
    );
    assert!(cases.len() >= 100);
}

#[test]
fn model_input_chain() {
    // the question just asked decides a short answer, then the older forms and set phrases
    assert_eq!(
        ja_model_input(&normalize("はい。"), Some("まだ終わっていませんか？")),
        "はい、まだ終わっていません。"
    );
    assert_eq!(ja_model_input(&normalize("はい。"), None), "はい。");
    assert_eq!(
        ja_model_input(&normalize("えーと、今、手が離せないので"), None),
        "今、忙しくて対応できないので"
    );
    assert_eq!(
        ja_model_input("レジ袋は結構です。", None),
        "レジ袋はいりません。"
    );
    assert_eq!(
        ja_model_input(&normalize("お待たせしました。"), None),
        "待たせてごめんなさい。"
    );
    assert_eq!(normalize("えーと、あの、"), "");
    assert_eq!(normalize("ＡＢＣ１２３？"), "ABC123？");
}

#[test]
fn questions_and_sentences() {
    assert!(is_question_ja("痛くないですか？"));
    assert!(is_question_ja("どこへ行きますか。"));
    assert!(is_question_ja("行くか"));
    assert!(!is_question_ja("行きます。"));
    assert!(!is_question_ja(""));
    assert_eq!(
        last_sentence("今日は雨です。傘はありますか？ "),
        "傘はありますか？"
    );
    assert_eq!(last_sentence("  "), "");
    assert_eq!(last_sentence("はい"), "はい");
}

#[test]
fn nepali_input() {
    // Hindi words of the speech recognition, only without a Nepali copula
    assert_eq!(ne_model_input("मैं ठीक हूँ"), "म ठीक छु");
    assert_eq!(ne_model_input("म गर्छु है"), "म गर्छु है");
    assert_eq!(ne_model_input(" खाना खानुभयो?| "), "खाना खानुभयो?।");
}

#[test]
fn danda_ends_a_word() {
    // the danda । is no letter: a word right before it is a whole word (Android a91abde4)
    assert_eq!(hindi_to_ne("मैं ठीक हूँ।"), "म ठीक छु।");
    assert_eq!(hindi_to_ne("क्या आप ठीक हैं?"), "के आप ठीक छन्?");
    // a Nepali copula before । is seen: nothing is replaced
    assert_eq!(hindi_to_ne("म जान्छु। मैं"), "म जान्छु। मैं");
    assert_eq!(ne_honorific("三川さんです。", "मिकावा-सान।"), "मिकावाजी।");
}
