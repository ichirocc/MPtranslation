use super::*;

fn book(lines: &str) -> PhraseBook {
    PhraseBook::from_text(lines).0
}

#[test]
fn keys_ignore_the_end_but_not_a_question() {
    assert_eq!(key_ja("痛い。"), key_ja("痛い"));
    assert_eq!(key_ja("痛い？"), "痛い?");
    assert_eq!(key_ja("痛いですか"), "痛いですか?");
    assert_eq!(key_ja("お 水 。"), "お水");
    // spelling variants and spaces made one
    assert_eq!(key_ne("ठीक  छ।"), key_ne("ठिक छ"));
    assert_eq!(key_ne("ठिक छ?"), "ठिक छ?");
    // a question word makes a question without "?"
    assert!(key_ne("तपाईंलाई कस्तो छ").ends_with('?'));
}

#[test]
fn a_question_is_not_answered_with_a_statement() {
    let b = book("大丈夫です。\tठिक छ।\n");
    assert_eq!(b.lookup_ne_ja("ठिक छ").as_deref(), Some("大丈夫です。"));
    assert_eq!(b.lookup_ne_ja("ठिक छ?"), None);
    let b = book("大丈夫ですか\tठिक हुनुहुन्छ?\n");
    assert_eq!(
        b.lookup_ja_ne("大丈夫ですか？").as_deref(),
        Some("ठिक हुनुहुन्छ?")
    );
}

#[test]
fn one_way_and_ambiguous_lines() {
    let b = book("ありがとう\tधन्यवाद\tja>ne\nありがとうございます\tधन्यवाद\n");
    // two Japanese readings of one Nepali: not read back
    assert_eq!(b.lookup_ne_ja("धन्यवाद"), None);
    assert_eq!(b.lookup_ja_ne("ありがとう").as_deref(), Some("धन्यवाद"));
    // a ne>ja line is for ne -> ja only
    let b = book("お水。\tपानी।\tne>ja\n");
    assert_eq!(b.lookup_ne_ja("पानी").as_deref(), Some("お水。"));
    assert_eq!(b.lookup_ja_ne("お水"), None);
}

#[test]
fn the_fallback_is_asked_only_for_unknown_sentences() {
    let base = Arc::new(book("はい\tहजुर\nこんにちは\tनमस्ते\n"));
    let user = book("はい\tहो\nええ\tनमस्ते\tja>ne\n").with_fallback(base);
    // the user's line wins
    assert_eq!(user.lookup_ja_ne("はい").as_deref(), Some("हो"));
    assert_eq!(user.lookup_ja_ne("こんにちは").as_deref(), Some("नमस्ते"));
    // the user's book knows नमस्ते one way only: not handed to the fallback
    assert_eq!(user.lookup_ne_ja("नमस्ते"), None);
    assert_eq!(user.lookup_ne_ja("हजुर").as_deref(), Some("はい"));
}

#[test]
fn phrase_files() {
    let p = parse(
        "#!jane phrases\n# note\nはい\tहजुर\nはい\tहो\nहजुर\tはい\n痛い\tदुख्यो\tboth\nお水。\tपानी।\tne>ja\n\n",
    );
    assert_eq!(p.entries.len(), 2);
    // the second はい is a duplicate; swapped columns and an unknown flag are rejected
    assert_eq!((p.duplicates, p.rejected), (1, 2));
    assert!(p.entries[1].ne_to_ja_only);
    // no header is fine; another kind gives nothing
    assert_eq!(parse("はい\tहजुर").entries.len(), 1);
    let other = parse("#!jane ja-ne-terms\n血圧\tरक्तचाप\n");
    assert!(other.other_kind && other.entries.is_empty());
}

#[test]
fn examples_close_ones_first() {
    let mut b = book(
        "お薬を飲みましょうね\tऔषधि खाऔं है\n\
         お薬を飲みましたか\tऔषधि खानुभयो?\n\
         今日は天気がいいですね\tआज मौसम राम्रो छ है\n",
    );
    b.add("お薬を飲みましょうね。", "औषधि खाऔं है।", false, false);
    let ex = b.examples();
    let got = ex.similar("お薬を飲みましょうか", "ja", 3, 0.3, false);
    assert_eq!(got[0].0, "お薬を飲みましょうね");
    // one sentence once, and nothing unrelated
    assert_eq!(got.len(), 2);
    // the input itself is no example of itself; a short input gets none
    assert!(ex
        .similar("今日は天気がいいですね", "ja", 3, 0.3, false)
        .iter()
        .all(|(s, _)| s != "今日は天気がいいですね"));
    assert!(ex.similar("お薬", "ja", 3, 0.0, false).is_empty());
    // whole: only what the utterance holds word for word
    let whole = |t: &str| ex.similar(t, "ja", 3, 0.3, true);
    assert!(whole("お薬を飲みますか").is_empty());
    assert_eq!(whole("はい、お薬を飲みましたか")[0].0, "お薬を飲みましたか");
}

/// The same cases as JaNeLibraryTest.
#[test]
fn examples_of_another_meaning() {
    for (text, line, src, n) in [
        (
            "朝、車の雪を下ろしてから運転しないでください。",
            "朝、車の雪を下ろしてから運転してください",
            "ja",
            0,
        ),
        (
            "薬を飲めなかったときは看護師に報告してください。",
            "薬を飲まなかったときは看護師に報告してください",
            "ja",
            0,
        ),
        (
            "行動の後に、痛みや尿意がないか確認してください。",
            "行動の前に、痛みや尿意がないか確認してください",
            "ja",
            0,
        ),
        (
            "夜からずっと眠そうにしています。",
            "朝からずっと眠そうにしています。",
            "ja",
            0,
        ),
        (
            "移乗するときは、2人で支えてください。",
            "移乗するときは、3人で支えてください。",
            "ja",
            0,
        ),
        (
            "お風呂の前に、痛みや尿意がないか確認してください。",
            "行動の前に、痛みや尿意がないか確認してください",
            "ja",
            1,
        ),
        (
            "家族は面会に来ませんでしたか。",
            "家族が面会に来ませんでしたか。",
            "ja",
            1,
        ),
        ("यो औषधि अहिले नखुवाउनुहोस्।", "यो औषधि अहिले खुवाउनुहोस्।", "ne", 0),
        ("उहाँलाई अहिले ज्वरो छैन।", "उहाँलाई अहिले ज्वरो छ।", "ne", 0),
        (
            "कृपया दायाँ हात उठाउनुहोस्।",
            "कृपया बायाँ हात उठाउनुहोस्।",
            "ne",
            0,
        ),
        (
            "कृपया दायाँ हात उठाउनुहोस्।",
            "कृपया दायाँ खुट्टा उठाउनुहोस्।",
            "ne",
            1,
        ),
    ] {
        let mut b = PhraseBook::default();
        if src == "ja" {
            b.add(line, "ठीक छ।", true, false);
        } else {
            b.add("はい。", line, false, true);
        }
        let got = b.examples().similar(text, src, 3, 0.3, true);
        assert_eq!(got.len(), n, "{text} beside {line}");
    }
}

#[test]
fn built_in_books() {
    let b = PhraseBook::builtin();
    assert!(b.examples().len() > 500);
    // MPtranslation's own lines first
    assert_eq!(
        b.lookup_ne_ja("धन्यवाद।").as_deref(),
        Some("ありがとうございます。")
    );
    assert_eq!(b.lookup_ja_ne("トイレ").as_deref(), Some("शौचालय।"));
    assert!(b.lookup_ja_ne("こんにちは").is_some());
}

#[test]
fn vietnamese_phrases() {
    let v = ViPhrases::load(
        "# c\nこんにちは\tXin chào\t(note)\nこんにちは。\tChào\n大丈夫ですか\tBạn ổn không?\n",
    );
    assert_eq!(v.len(), 2);
    assert_eq!(v.duplicates, 1);
    assert_eq!(v.lookup_ja_vi("こんにちは！").as_deref(), Some("Xin chào"));
    assert_eq!(v.lookup_ja_vi("大丈夫です"), None);
}

#[test]
fn vietnamese_builtin_after_the_users() {
    let b = ViPhrases::builtin();
    assert_eq!(
        b.lookup_ja_vi("おはようございます。").as_deref(),
        Some("Xin chào buổi sáng")
    );
    let v = ViPhrases::load("おはようございます\tChào anh\n").with_builtin();
    assert_eq!(
        v.lookup_ja_vi("おはようございます").as_deref(),
        Some("Chào anh")
    );
    assert_eq!(
        v.lookup_ja_vi("こんばんは").as_deref(),
        Some("Chào buổi tối")
    );
    assert_eq!(v.duplicates, 0);
}

#[test]
fn several_sentences_when_all_are_in_the_book() {
    let mut b = PhraseBook::default();
    b.add("手袋をつけてください。", "पन्जा लगाउनुहोस्", true, false);
    b.add("薬は飲みましたか？", "औषधि खानुभयो?", true, false);
    b.add("大丈夫です。", "ठिक छ।", true, false);
    let hit = |ja: &str| b.lookup_ja_ne(ja);
    assert_eq!(
        hit("手袋をつけてください。薬は飲みましたか？").as_deref(),
        Some("पन्जा लगाउनुहोस्। औषधि खानुभयो?")
    );
    assert_eq!(
        hit("薬は飲みましたか？！ 手袋つけてね").as_deref(),
        Some("औषधि खानुभयो? पन्जा लगाउनुहोस्")
    );
    assert_eq!(hit("手袋をつけてください。手を洗ってください。"), None);
    assert_eq!(hit("薬は飲みましたか？大丈夫です。"), None);
}
