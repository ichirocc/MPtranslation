//! A set phrase one language says with a negation, a past or a request and the other without
//! (構いません = हुन्छ, ご迷惑をおかけしました = माफ गर्नुहोला): the checks stopped such right
//! translations. Each row needs both sides, the Japanese phrase and the Nepali words that say it;
//! whatever else the sentence negates must still be there (jane/SameMeaning.java, magi.508).
use super::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

type Rows = LazyLock<Vec<(Regex, Regex)>>;

fn rows(t: &[(&str, &str)]) -> Vec<(Regex, Regex)> {
    t.iter().map(|(a, b)| (p(a), p(b))).collect()
}

/// the negative Japanese, and the Nepali that says it without one
static JA_NEGATED: Rows = LazyLock::new(|| {
    rows(&[
        ("開いて(?:い)?(?:ない|ません)", "बन्द"),
        ("悪く(?:は)?(?:ない|ありません)", "राम्र|ठिक|ठीक"),
        ("元気(?:が|は)?(?:ない|なさ|ありません)", "कमजोर|थकित|थाके|उदास"),
        ("麻痺(?:の|が)?ない(?=側|方|ほう|手|足|腕)", "राम्ररी चल्ने|स्वस्थ"),
        ("(?:構|かま)(?:い|わ)(?:ません|ない(?!で))", "(?<!न)हुन्छ|ठिक|ठीक|मिल्छ"),
        ("遠慮(?:し|なさら|せ)?(?:ないで|ず)", "नहिचकिचाई|(?:स[ङं]कोच|सङ्कोच)\\s*नमानी|नि[ःस]स[ंङ]्?कोच"),
        ("滅相も(?:ない|ありません|ございません)|めっそうもない|そんなわけ(?:が|は)?(?:ない|ありません)", "त्यस्तो[^।]{0,6}कहाँ"),
        ("感謝してもしきれ(?:ない|ません)|かたじけない", "धन्यवाद|आभार|अनुगृहीत"),
        ("すまな(?:い|かった)(?!か)", "माफ|गल्ती|क्षमा"),
        ("面目(?:が)?(?:ない|ありません|ございません)", "लाज"),
        ("(?:しょう|しよう)が(?:ない|ありません)|やむを得(?:ない|ません)", "के गर्नु|बाध्य"),
        ("(?:な(?:い|かった)|ません)か(?=も?[、]?[^。！？?]{0,16}?(?:聞い|聞き|きいて|声を|確かめ|尋ね|見て|見ま))", "(?<=[ \\u00a0])कि(?![\\u0900-\\u0963])"),
        ("問題(?:は|が)?ない(?:です|でしょう)か(?=。?$)", "छैन"),
        ("くない(?:です|でしょう)か(?=。?$)", "[?？][ \\u00a0]*$"),
    ])
});

/// the negative Nepali, and the Japanese that says it without one
static NE_NEGATED: Rows = LazyLock::new(|| {
    rows(&[
        ("नसुत्ने", "眠るまで|寝るまで|ねるまで"),
        ("मन\\s*नपर्ने", "好み|好き嫌い"),
        ("नभ्याउन", "乗り遅れ|間に合"),
        ("नहुनुपर्ने", "まさか"),
        ("नगरौ[ँं]", "やめ"),
        ("मिलेन", "変[だでな]"),
        (
            "छैन[ \\u00a0]*(?:नि|र|होला)?[ \\u00a0]*[?？]",
            "ない(?:です|でしょう)か|ません(?:でした)?か",
        ),
        ("नसक्ने|नसक्नु", "なくな[るっりら]"),
        (
            "(?:परिवर्तन|फरक|समस्या)[ \\u00a0]*छैन",
            "(?:変化|変わり|違い|問題)[はがも]なく(?=[、。])",
        ),
        ("सकेन", "ご無沙汰|ごぶさた"),
    ])
});

/// a past Japanese, and the Nepali that says it without a past the check knows
static PAST: Rows = LazyLock::new(|| {
    rows(&[
        ("(?:迷惑|心配|不安|手数|面倒)[^。]{0,4}おかけ(?:いた)?しました|お騒がせ(?:いた)?しました", "माफ|क्षमा"),
        ("畏まりました", "हस|हुन्छ"),
        ("した", "सक्यौ(?![\\u0900-\\u0963])"),
    ])
});

/// a request in Japanese, and the Nepali that says it as a statement
static REQUEST: Rows = LazyLock::new(|| {
    rows(&[
        (
            "(?:払い|カード|現金|持ち帰り)で、?お願いします",
            "तिर्छु|लैजान|लिएर जान्छु",
        ),
        ("あとは?お願いします", "छोडे[ँं]|जिम्मा"),
        (
            "聞いてください",
            "सोध्नुभए\\s*पनि\\s*हुन्छ|सोध्दा\\s*(?:पनि\\s*)?हुन्छ",
        ),
    ])
});

/// `ja` without the negative phrases that `ne` says in another way.
pub fn rest_ja(ja: &str, ne: &str) -> String {
    rest(&JA_NEGATED, j::nfkc(ja), &j::nfc(ne))
}

/// `ne` without the negative phrases that `ja` says in another way.
pub fn rest_ne(ne: &str, ja: &str) -> String {
    rest(&NE_NEGATED, j::nfc(ne), &j::nfkc(ja))
}

pub fn past_kept(ja: &str, ne: &str) -> bool {
    kept(&PAST, ja, ne)
}

pub fn request_kept(ja: &str, ne: &str) -> bool {
    kept(&REQUEST, ja, ne)
}

fn rest(rows: &[(Regex, Regex)], from: String, to: &str) -> String {
    rows.iter().fold(from, |s, (phrase, says)| {
        if j::is_match(says, to) {
            j::replace(phrase, &s, "", 0)
        } else {
            s
        }
    })
}

fn kept(rows: &[(Regex, Regex)], ja: &str, ne: &str) -> bool {
    let (ja, ne) = (j::nfkc(ja), j::nfc(ne));
    rows.iter()
        .any(|(a, b)| j::is_match(a, &ja) && j::is_match(b, &ne))
}
