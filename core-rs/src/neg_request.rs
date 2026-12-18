//! A Japanese request not to do something (〜ないでください, 〜てはいけません) and
//! whether the Nepali still asks not to (नखानुहोस्, गर्नु हुँदैन).
//!
//! The meaning check (crate::check) only asks whether the Nepali has some negation;
//! a translation made with phrase-book examples could turn 飲ませないでください into
//! "give it" while another word kept a न, and pass. This check is the Windows app's
//! own (not in the Android app): it decides only whether a translation made with
//! examples is made once more without them.
use fancy_regex::Regex;
use std::sync::LazyLock;

/// 〜ないでください / 〜ないでね / 〜ないで。, 〜てはいけません / 〜ちゃだめ; not the
/// obligation 〜なくちゃいけない / 〜なくてはいけない.
static JA_NOT_TO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "ないで(?:ください|下さい|くれ|ほしい|欲しい|もらえ|いただけ|頂け|おいて|ね|よ|[。！!]|$)\
         |(?<!なく)(?:ては|では|ちゃ|じゃ)(?:いけ|だめ|ダメ|駄目)",
    )
    .expect("pattern")
});

/// A negative request in one word: न + a letter, ending as a request
/// (नखानुहोस्, नछुनू, नलेऊ, नआओस्, नगर्ने गरी).
static NE_NOT_TO_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "^न[\\x{0915}-\\x{0939}\\x{0905}-\\x{0914}].*(?:नुहोस्|नुहोला|नुस्|नू|नु|ऊ|ओ|ोस्|नुपर्छ|नुपर्दछ|ने)$",
    )
    .expect("pattern")
});

/// A prohibition in more words (गर्नु हुँदैन, छुन पाइँदैन, नबोक है).
static NE_NOT_TO_PHRASE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "न[\\x{0915}-\\x{0939}][\\x{0900}-\\x{0963}]* है|हुँदैन|हुन्न|पाइँदैन|पाइन्न|मिल्दैन|मनाही|निषेध",
    )
    .expect("pattern")
});

fn is_match(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

/// The Japanese asks the listener not to do something.
pub fn ja_asks_not_to(ja: &str) -> bool {
    is_match(&JA_NOT_TO, ja)
}

/// The Nepali asks not to do something.
pub fn ne_asks_not_to(ne: &str) -> bool {
    if is_match(&NE_NOT_TO_PHRASE, ne) {
        return true;
    }
    // words: Devanagari letters and signs, not the danda (U+0964, U+0965)
    let letter = |c: char| matches!(c, '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{097F}');
    let words: Vec<&str> = ne
        .split(|c: char| !letter(c))
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| is_match(&NE_NOT_TO_WORD, w))
        // a negated noun before a request of गर्नु (नचर्चा गर्नुहोला, नबहस गर्नुहोस्): the
        // न word is a negation as the meaning check reads it (not नयाँ, नर्स ...)
        || words.windows(2).any(|p| {
            p[0].starts_with('न')
                && crate::check::ne::has_negation(p[0])
                && is_match(&NE_DO_REQUEST, p[1])
        })
}

/// गर्नु as a request (गर्नुहोस्, गर्नुहोला, गर्नुस्, गर्नू, गर).
static NE_DO_REQUEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^गर(?:्नुहोस्|्नुहोला|्नुस्|्नू|्नु)?$").expect("pattern"));

/// The Japanese asks not to do something and the Nepali does not.
pub fn lost(ja: &str, ne: &str) -> bool {
    ja_asks_not_to(ja) && !ne_asks_not_to(ne)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_requests_not_to() {
        for s in [
            "この薬は今は飲ませないでください。",
            "気にしないでね。",
            "1ケアごとに手袋を替えて、そのまま他の人に触れないで。",
            "ここで走ってはいけません。",
            "触っちゃだめだよ。",
            "勝手に出さないで下さい",
        ] {
            assert!(ja_asks_not_to(s), "{s}");
        }
        for s in [
            "色々やらなくちゃいけないですね。",
            "書かなくてはいけません。",
            "声をかけずに座ります。",
            "薬を飲みませんでした。",
            "食べないでいると体に悪いです。",
        ] {
            assert!(!ja_asks_not_to(s), "{s}");
        }
    }

    #[test]
    fn nepali_requests_not_to() {
        for s in [
            "यो औषधि अहिले नखुवाउनुहोस्।",
            "आफ्नो बिरामी कार्ड नबिर्सनुहोस्।",
            "अघि सिनियरले भन्नुभएको कुरामा धेरै चिन्ता नलेऊ है।",
            "सङ्कोच नमान है।",
            "कतै पनि काट्न बाँकी ठाउँ छोड्नु हुँदैन।",
            "कृपया सेवाग्राहीको जानकारी बाहिर नचर्चा गर्नुहोला।",
        ] {
            assert!(ne_asks_not_to(s), "{s}");
        }
        for s in [
            "यो औषधि अहिले खुवाउनुहोस्।",
            // a negation, but no request not to
            "उहाँले खाना खानुभएन, औषधि खुवाउनुहोस्।",
            "नमस्ते, बस्नुहोस्।",
            "कोठा नयाँ गर्नुहोस्।",
            "नर्स गर्नुहोस्।",
        ] {
            assert!(!ne_asks_not_to(s), "{s}");
        }
    }

    #[test]
    fn lost_request() {
        assert!(lost("薬を飲ませないでください。", "औषधि खुवाउनुहोस्।"));
        assert!(lost(
            "食事中は話しかけないでください。",
            "खाना नखाएको बेला कुरा गर्नुहोस्।"
        ));
        assert!(!lost("薬を飲ませないでください。", "औषधि नखुवाउनुहोस्।"));
        assert!(!lost("薬を飲ませてください。", "औषधि खुवाउनुहोस्।"));
    }
}
