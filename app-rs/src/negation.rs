//! A "ない" the reader left a character of: 使わな, 置かなでください, 予約がなとできません, 置かいでください,
//! 使わなし、. Read on as it is, the sentence can turn into its opposite. Only shapes that are no Japanese
//! as they stand are taken: none of them is in 67,000 lines of ordinary text.
use fancy_regex::Regex;
use std::sync::LazyLock;

/// What was read, and what stood there.
static SHAPES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    let k = "[一-龥々]";
    // the sound a verb has before ない
    let v = "[かがさただばまらわしせてけげべめれえじね]";
    [
        (format!("(?<={v})な(?=で(?:くだ|くた|下さ))"), "ない"),
        (
            format!("(?:(?<={k}[がたばまらわれ])|(?<=[てで]い)|(?<=[なか]ら))な(?=こと|よう[に注])"),
            "ない",
        ),
        (
            format!(
                "(?:(?<={k}[がばまらわ])|(?<=[ばは]なら)|(?<=[てで]い)|(?<=分から))な(?=[。.]?(?:$|\\n(?![ぁ-ん])))"
            ),
            "ない",
        ),
        (
            format!("(?:(?<={k}が)|(?<=痛みが))なと(?=[きこす、で])"),
            "ないと",
        ),
        (
            format!("(?:(?<={k}[かがたばまらわ])|(?<=[てで]い))なし、(?=。?$|\\n|こと|で|よう)"),
            "ない",
        ),
        (format!("(?<={k}[かがさたばまらわ])い(?=で(?:くだ|くた|下さ))"), "ない"),
    ]
    .into_iter()
    .map(|(p, to)| (Regex::new(&p).unwrap(), to))
    .collect()
});

/// Words that only look so: 平らなこと, 新たなこと, さかなでください, ひらがなでください.
const WORDS: [&str; 11] = [
    "平らな",
    "新たな",
    "柔らな",
    "さかな",
    "らがな",
    "りがな",
    "みがな",
    "平がな",
    "振がな",
    "送りがな",
    "仮名がな",
];

/// The text with each lost "ない" put back, and for each the word (as it should be, as read).
/// `goes_on`: the sentence may go on after the end of the text, so an end there proves nothing.
pub fn restore(t: &str, goes_on: bool) -> (String, Vec<(String, String)>) {
    let mut t = t.to_string();
    let mut found = Vec::new();
    for (shape, to) in SHAPES.iter() {
        let mut out = String::with_capacity(t.len() + 3);
        let mut from = 0;
        for m in shape.find_iter(&t).flatten() {
            let first = m.as_str().chars().next().map_or(0, char::len_utf8);
            let with = &t[..m.start() + first];
            if WORDS.iter().any(|w| with.ends_with(w)) || goes_on && m.end() == t.len() {
                continue;
            }
            // the word for the mark: from its kanji on, five characters at most
            let head: Vec<char> = t[..m.start()].chars().rev().take(5).collect();
            let kanji = |c: &char| ('一'..='龥').contains(c);
            let n = head
                .iter()
                .position(kanji)
                .map_or(2.min(head.len()), |i| i + 1);
            let head: String = head[..n].iter().rev().collect();
            let read = m.as_str().trim_end_matches('、');
            found.push((format!("{head}{to}"), format!("{head}{read}")));
            out.push_str(&t[from..m.start()]);
            out.push_str(to);
            from = m.end();
        }
        out.push_str(&t[from..]);
        t = out;
    }
    (t, found)
}

#[cfg(test)]
mod tests {
    use super::restore;

    #[test]
    fn a_lost_nai_is_put_back() {
        for (read, right) in [
            ("使った手袋は再び使わな", "使った手袋は再び使わない"),
            ("使った手袋は再び使わなし、", "使った手袋は再び使わない"),
            (
                "廊下に物を置かなでください。",
                "廊下に物を置かないでください。",
            ),
            (
                "廊下に物を置かいでください。",
                "廊下に物を置かないでください。",
            ),
            (
                "食後すぐに横にならなでくたさい",
                "食後すぐに横にならないでくたさい",
            ),
            ("予約がなとできません。", "予約がないとできません。"),
            ("コードを踏まなよう注意", "コードを踏まないよう注意"),
            ("一人で立たなこと。", "一人で立たないこと。"),
            ("水にぬれていなこと", "水にぬれていないこと"),
            ("再び使わな\n9.手すり", "再び使わない\n9.手すり"),
        ] {
            assert_eq!(restore(read, false).0, right);
            assert_eq!(restore(right, false), (right.into(), vec![]));
        }
        assert_eq!(
            restore("物を置かなでください。", false).1,
            [("置かない".to_string(), "置かな".to_string())]
        );
    }

    #[test]
    fn ordinary_words_stay() {
        for t in [
            "静かなようす",
            "小さなこと",
            "平らなこと",
            "新たなことを始める",
            "さかなでください",
            "ひらがなでください",
            "ひらがなとカタカナ",
            "急いでください",
            "脱いでください",
            "おいでください",
            "塞いでください",
            "さまざまなこと",
            "だからな。",
            "話しなし、",
            "頭をなでてください",
            "味わい。",
            "再び使わな\nいこと",
        ] {
            assert_eq!(restore(t, false), (t.into(), vec![]));
        }
        assert_eq!(restore("再び使わな", true).0, "再び使わな");
    }
}
