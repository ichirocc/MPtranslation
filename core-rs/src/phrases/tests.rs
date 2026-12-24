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
    let got = ex.similar("お薬を飲みましょうか", "ja", 3, 0.3);
    assert_eq!(got[0].0, "お薬を飲みましょうね");
    // one sentence once, and nothing unrelated
    assert_eq!(got.len(), 2);
    // the input itself is no example of itself; a short input gets none
    assert!(ex
        .similar("今日は天気がいいですね", "ja", 3, 0.3)
        .iter()
        .all(|(s, _)| s != "今日は天気がいいですね"));
    assert!(ex.similar("お薬", "ja", 3, 0.0).is_empty());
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
    assert_eq!(v.lookup_ja_vi("大丈夫です").as_deref(), None);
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
fn whole_sentence_only_lines_are_no_examples() {
    let (b, parsed) = PhraseBook::from_text(
        "#!jane phrases\n一緒です\tउही हो।\tja>ne=\n息子と一緒に住んでいます\tछोरासँग बस्छु।\tja>ne\n",
    );
    assert_eq!(parsed.rejected, 0);
    assert_eq!(b.lookup_ja_ne("一緒です。").as_deref(), Some("उही हो।"));
    assert_eq!(b.lookup_ne_ja("उही हो।"), None, "not read back");
    assert_eq!(b.examples().len(), 1);
}

#[test]
fn builtin_lines_are_all_read() {
    let parsed = parse(BUILTIN);
    assert_eq!((parsed.rejected, parsed.other_kind), (0, false));
    assert!(parsed.entries.iter().any(|e| e.whole_only));
}

#[test]
fn usual_spelling_and_greetings() {
    let (b, _) = PhraseBook::from_text(
        "こんばんは\tशुभ सन्ध्या।\nよろしくお願いします\tसहयोग गर्नुहोला।\nかわいいですね\tराम्रो छ है।\nお水\tपानी।\n",
    );
    assert_eq!(
        b.lookup_ja_ne("可愛いですねぇ").as_deref(),
        Some("राम्रो छ है।")
    );
    assert_eq!(
        b.lookup_ja_ne("こんばんは、よろしくお願いします。")
            .as_deref(),
        Some("शुभ सन्ध्या। सहयोग गर्नुहोला।")
    );
    assert_eq!(
        b.lookup_ja_ne("お水、よろしくお願いします"),
        None,
        "one request, for the model"
    );
}
