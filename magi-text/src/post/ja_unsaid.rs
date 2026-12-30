//! JaUnsaidPerson.java: Vietnamese -> Japanese, the 彼 / 彼女 the model put in for
//! bà, ông, bác without ấy (Bà giận con hả?: 彼女は私に怒っているのですか) goes.
//! Kept when the Vietnamese speaks of a third person or of a girl or boy friend.
use crate::check::jregex::{self as j, nfc, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

static VI_THIRD: LazyLock<Regex> = LazyLock::new(|| {
    p("(?iu)(?<!\\p{L})(?:(?:ông|bà|cô|chú|bác|cụ|anh|chị|em|cậu|dì|bạn|cháu|con|người|hắn|thằng|đứa) (?:ấy|ta|đó|kia|nọ|này)|ổng|bả|họ|nó|hắn|gã|bạn (?:gái|trai)|người (?:yêu|tình)|bồ)(?!\\p{L})")
});
static VI_BA: LazyLock<Regex> =
    LazyLock::new(|| p("(?iu)(?<!\\p{L})(?<!đàn )bà(?!\\p{L}|\\s(?:con|mẹ|xã|chủ|bầu)(?!\\p{L}))"));
static VI_ONG: LazyLock<Regex> =
    LazyLock::new(|| p("(?iu)(?<!\\p{L})(?<!đàn )ông(?!\\p{L}|\\s(?:xã|chủ|trời)(?!\\p{L}))"));
/// what needs 彼の before it: 彼のために, 彼の方を, これは彼の分です, 彼のことが心配です
const NOT_ALONE: &str = "こと(?!ば)|よう[なにだで]|ため|せい|おかげ|ほう|ぶん|とこ|場合|件(?!数)|方(?![法針向位面式言角])|所(?![属有持得])|もと[にへで]|番(?!号)|分(?![析別解布野岐])|前[でにへを]|後[でにろを]";
/// the 彼の / 彼女の that has to be said
pub static OWNER: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "彼女?の(?={NOT_ALONE}|(?:もの|物)(?:[。、？?！!」]|です|だ|でし|では|でも|じゃ|か|が|を|は|も|に|と|$)|です|だ|でし|では|じゃ|[。？?！!]|$)"
    ))
});
static FOR: LazyLock<Regex> = LazyLock::new(|| p("彼女?のために[、,]?"));
static GUESSED: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "彼女?(?:のこと[がをは][、,]?|[はがを]|に(?![はもとよつ対関])|と(?=一緒|いっしょ)|の(?!{NOT_ALONE}|もの|物(?!語)|です|だ|でし|では|じゃ|[。、？?！!]|$))|(?<=^|[。！？!?])彼女?[、,]"
    ))
});

/// the Japanese without that 彼 / 彼女 (おばあさんの, おじいさんの before a word
/// that cannot stand alone); as it was otherwise
pub fn drop(vi: &str, ja: &str) -> String {
    let v = nfc(vi);
    if !ja.contains('彼') || j::is_match(&VI_THIRD, &v) {
        return ja.to_string();
    }
    let mut t = j::replace(&FOR, ja, "", 0);
    let ba = j::is_match(&VI_BA, &v);
    if ba != j::is_match(&VI_ONG, &v) {
        t = j::replace(
            &OWNER,
            &t,
            if ba {
                "おばあさんの"
            } else {
                "おじいさんの"
            },
            0,
        );
    }
    let t = j::replace(&GUESSED, &t, "", 0);
    let t = t.trim_start_matches(['、', ',']).replace("。、", "。");
    if t.chars().all(|c| j::space(c) || "。、！？!?".contains(c)) {
        ja.to_string()
    } else {
        t
    }
}
