//! TranslationValidator.answerDirection: a short answer whose meaning the question decided
//! (`prep::clarify`) must not come out the other way, a decline as a yes, a consent as a
//! refusal. Only a clear flip counts: a correct, politely worded answer costs no second try.
use super::jregex::{self as j, p};
use super::ne;
use crate::prep::Meant;
use fancy_regex::Regex;
use std::sync::LazyLock;

struct Lang {
    /// "not needed" / "no" in the translation of a decline
    decline: Regex,
    /// a clear acceptance ("thank you" alone can be both and is none)
    accept: Regex,
    /// a refusal at the start, or a ban, in the translation of a consent
    refuse: Regex,
}

static NE: LazyLock<Lang> = LazyLock::new(|| Lang {
    decline: p("पर्दैन|चाहिँदैन|चाहिंदैन|चाहिदैन|चाहिन्न|छैन|होइन|नचाहिने|नपर्ने|पर्नेछैन|हुँदैन|अहँ|नाइँ"),
    accept: p("^[\\s\"'“]*हुन्छ|लिन्छु|दिनुहोस्|(?<!न)गर्नुहोस्|(?<!न)गरिदिनुहोस्|कृपया"),
    refuse: p("^[\\s\"'“]*(होइन|मिल्दैन|अहँ|नाइँ)|नगर्नुहोस्|नहुने"),
});
static VI: LazyLock<Lang> = LazyLock::new(|| {
    Lang {
    decline: p("(?i)không|khỏi|thôi|chưa cần|(?<!\\p{L})ổn(?!\\p{L})|(được|đủ) rồi|tự làm"),
    accept: p("(?i)^[\\s\"'“]*(dạ,?\\s*)?(vâng|được)(?!\\p{L})|(?<!\\p{L})xin(?!\\p{L})(?! (cảm ơn|lỗi))|(?<!\\p{L})nhờ(?!\\p{L})"),
    refuse: p("(?i)^[\\s\"'“]*(dạ,?\\s*|xin lỗi,?\\s*)?(không được|không thể|đừng|không\\s*([.!]|,(?!\\s*không (sao|có vấn đề|vấn đề))))"),
}
});
/// "..., được không?" asks: its không is no refusal
static VI_ASKS: LazyLock<Regex> =
    LazyLock::new(|| p("(?i)(được|có|phải) không(?=[^\\p{L}]*[?？])"));

/// The answer came out the other way round. `lang`: "ne" or "vi".
pub fn flipped(meant: Meant, out: &str, lang: &str) -> bool {
    let t = j::nfc(j::trim(out));
    let r = match lang {
        "ne" => &*NE,
        "vi" => &*VI,
        _ => return false,
    };
    if meant == Meant::Consent {
        return j::is_match(&r.refuse, &t);
    }
    let kept = if lang == "vi" {
        j::is_match(&r.decline, &j::replace(&VI_ASKS, &t, "", 0))
    } else {
        j::is_match(&r.decline, &t) || ne::analyze(&t).negated
    };
    !kept && j::is_match(&r.accept, &t)
}
