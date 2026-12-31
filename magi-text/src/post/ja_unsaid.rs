//! JaUnsaidPerson.java: Vietnamese -> Japanese, the 彼 / 彼女 the model put in for
//! bà, ông, bác without ấy (Bà giận con hả?: 彼女は私に怒っているのですか) goes.
//! Kept when the Vietnamese speaks of a third person or of a girl or boy friend.
//! The other way round, the one a colleague is told about is said when the
//! Japanese names nobody (Chị ơi, hôm nay bà không khỏe.: 今日は体調が悪いです).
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

/// Chị ơi, tối qua ông không ngủ được: the one called is not the one told about
static VI_REPORT: LazyLock<Regex> = LazyLock::new(|| {
    p(concat!(
        "(?iu)^\\s*(?:dạ,? )?(?!(?:ông|bà|cụ|ngoại|nội)(?!\\p{L}))\\p{L}{1,7}(?: (?!ơi)\\p{L}{1,7}){0,3} ơi[,.!]? ",
        "(?:(?:(?:sáng|trưa|chiều|tối|đêm) (?:nay|qua|hôm qua)|hôm (?:nay|qua)|mấy (?:hôm|bữa|ngày) nay|cả (?:đêm|ngày)|lúc nãy|hồi nãy|vừa nãy|nãy giờ|từ (?:sáng|trưa|hôm qua|tối qua)(?: (?:đến|tới) giờ)?|hình như|sao|(?:tay|chân|da|mặt|lưng|huyết áp|nhiệt độ|vết thương)(?: của)?),? ){0,2}",
        "(ông cụ|cụ ông|bà cụ|cụ bà|ông|bà|cụ)(?: ấy)? (?!(?-i:\\p{Lu})|(?:nào|ngoại|nội|xã|chủ|con|mẹ|bầu|trời|nhà|khác)(?!\\p{L}))"
    ))
});
/// somebody else in the report: a name put in front would not say who does what
static VI_OTHER: LazyLock<Regex> = LazyLock::new(|| {
    p("(?iu)(?<!\\p{L})(?:em|tôi|tui|con|cháu|mình|chị|anh|cô|chú|bác|nó|họ|ai|người|bạn|chồng|vợ|mẹ|bố|má|cha|khách|y tá|nhau|gia đình)(?!\\p{L})")
});
/// bà không cho em đo huyết áp: 血圧を測らせてくれません
static VI_REFUSED: LazyLock<Regex> = LazyLock::new(|| {
    p("(?iu)^(?:không|chẳng|hổng|chả|cứ không|nhất định không) (?:chịu )?(?:cho|để) (?:em|tôi|con|cháu|mình|ai) ")
});
static CALLS: LazyLock<Regex> = LazyLock::new(|| {
    p("^(?:(?:はい|ええ|あの|あのう|ねえ|ねぇ|すみません|[^。！？!?、,]{1,12}さん)[、,。]\\s*)+")
});
static JA_PERSON: LazyLock<Regex> = LazyLock::new(|| {
    p("おばあ|おじい|お婆|お爺|祖母|祖父|ばあ|じい|利用者|患者|入居者|彼|[あこそ]の[人方子]|本人|(?<!たく)さん|様(?!子)|さま|旦那|主人|お年寄り|高齢者|女性|男性|誰|私|僕|俺")
});
static JA_ASKED: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:ください|下さい|なさい|ましょう|ましょうか|てね|てよ|お願いします|くれますか|もらえますか|いただけますか)[。！？!?\\s]*$")
});
static JA_REFUSED: LazyLock<Regex> = LazyLock::new(|| p("てくれ(?:ません|ない|なかった|なく)"));

/// すみません、今日は体調が悪いです -> すみません、おばあさんは今日は体調が悪いです
fn said(v: &str, ja: &str) -> String {
    let Some(m) = j::captures(&VI_REPORT, v) else {
        return ja.to_string();
    };
    let who = j::group(&m, 1).to_lowercase();
    let more = &v[m.get(0).map_or(0, |x| x.end())..];
    let from = CALLS.find(ja).ok().flatten().map_or(0, |c| c.end());
    let (ba, ong) = (who.contains("bà"), who.contains("ông"));
    let refused = j::is_match(&VI_REFUSED, more) && j::is_match(&JA_REFUSED, ja);
    if j::is_match(&VI_OTHER, more) && !refused
        || (ba || !ong) && j::is_match(&VI_ONG, more)
        || (ong || !ba) && j::is_match(&VI_BA, more)
        || ja[from..].encode_utf16().count() < 5
        || j::is_match(&JA_PERSON, &ja[from..])
        || j::is_match(&JA_ASKED, ja)
    {
        return ja.to_string();
    }
    let name = if ba {
        "おばあさんは"
    } else if ong {
        "おじいさんは"
    } else {
        "利用者さんは"
    };
    format!("{}{name}{}", &ja[..from], &ja[from..])
}

/// the Japanese without that 彼 / 彼女 (おばあさんの, おじいさんの before a word
/// that cannot stand alone), and with the one a colleague is told about; as it
/// was otherwise
pub fn drop(vi: &str, ja: &str) -> String {
    let v = nfc(vi);
    if !ja.contains('彼') {
        return said(&v, ja);
    }
    if j::is_match(&VI_THIRD, &v) {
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
        said(&v, &t)
    }
}
