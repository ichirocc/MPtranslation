//! A sentence that is only a list of short nouns (マカオ、マニラ、トマト、ピザ。) lost one item in
//! the translation, another one on the next try: a weakness of the model, no word a rule can
//! mend. Counted here, so that the translator asks once more and keeps the translation that
//! has every item (the Android app's jane.ListItems).

/// not in an item: particles, the endings of verbs and adjectives
const NOT_IN_ITEM: &str = "、。！!？? \t\n\u{3000},はがをにでとてたすまもよねかるい";

/// The items of a Japanese sentence that is nothing but a list of three or more, else 0.
fn items(ja: &str) -> usize {
    let t = ja.trim().trim_end_matches(['。', '！', '!']);
    let item = |p: &str| {
        let p = p.trim();
        (1..=12).contains(&p.chars().count()) && !p.contains(|c| NOT_IN_ITEM.contains(c))
    };
    let n = t.split('、').count();
    if n >= 3 && t.split('、').all(item) {
        n
    } else {
        0
    }
}

/// The items of a translation, split at commas and at the word for "and".
fn output_items(out: &str, lang: &str) -> usize {
    let ands: &[&str] = if lang == "vi" {
        &["và"]
    } else {
        &["र", "तथा"]
    };
    let t = out
        .trim()
        .trim_end_matches(['।', '.', '!', '?', '？', '。', ' ']);
    let parts = t.split([',', '、', '،']);
    parts
        .map(|p| {
            let words: Vec<&str> = p.split_whitespace().collect();
            let pieces = words.split(|w| ands.contains(w));
            pieces.filter(|w| !w.is_empty()).count()
        })
        .sum()
}

/// The translation has fewer items than the Japanese list. More is no loss: 金銀銅 may give three.
pub fn dropped(ja: &str, out: &str, lang: &str) -> bool {
    let n = items(ja);
    n > 0 && output_items(out, lang) < n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_lost_from_a_list_is_seen() {
        let long = "リスボン、パリ、金銀銅、トマト、ピザ、チョコレート。";
        assert_eq!(items(long), 6);
        assert_eq!(items("ラーメン、餃子。"), 0);
        assert_eq!(items("大人になると、驚いて、困ります。"), 0);
        assert_eq!(items("トマト、ピザ、チョコ？"), 0);
        let all = "लिस्बन, पेरिस, सुन, चाँदी, तामा, पिज्जा, चकलेट।";
        assert!(!dropped(long, all, "ne"));
        let five = "リスボン、パリ、トマト、ピザ、チョコレート。";
        assert!(dropped(five, "लिस्बन, पेरिस, पिज्जा र चकलेट।", "ne"));
        let four = "リスボン、パリ、トマト、ピザ。";
        assert!(!dropped(four, "लिस्बन, पेरिस, गोलभेँडा र पिज्जा।", "ne"));
        assert!(dropped(four, "Lisbon, Paris, pizza.", "vi"));
        assert!(!dropped(four, "Lisbon, Paris, cà chua và pizza.", "vi"));
        assert!(!dropped("お茶を飲みました。", "चिया पिएँ।", "ne"));
    }
}
