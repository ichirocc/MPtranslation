//! Requests not to do something that the public model read as something else (this app only,
//! 110 sentences of care, 2026-12-27). Only what the model reads changes.
use super::requests::do_not_leave;
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// For Nepali
pub fn ne(ja: &str) -> String {
    // 柵を外して行かないで: "remove the rail and do not go"
    static LEFT_SO: LazyLock<Regex> =
        LazyLock::new(|| j::p("(外し|抜い|はずし|ぬい|下げ|下ろし)て(?:行|い)かないで"));
    // 手を洗わないで触らないで: "do not wash your hands, do not touch"
    static UNWASHED: LazyLock<Regex> =
        LazyLock::new(|| j::p("手を洗わ(?:ないで|ずに)(?=[^。、！!？?]{1,10}ないで)"));
    if !ja.contains("ないで") {
        return ja.to_string();
    }
    let t = j::replace_all_with(&LEFT_SO, &do_not_leave(ja), |c| {
        format!("{}たまま行かないで", j::group(c, 1))
    });
    j::replace_all_with(&UNWASHED, &t, |_| "手を洗う前に".to_string())
}

/// For Vietnamese
pub fn vi(ja: &str) -> String {
    static SOMEBODY: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.SOMEBODY"));
    // 水を飲ませないで: "do not give me water", ほかの人の薬を飲ませないで "do not let others take medicine"
    static MADE_TO: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(?<=^|[。、！!？?])([^。、！!？?]{0,20}?)",
            "(飲ませ|食べさせ|入浴させ|寝かせ|行かせ)(ないで(?:ください|下さい|ね|[。！!]|$))"
        ))
    });
    static A_PERSON: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(?:人|方|子|子ども|子供|孫|父|母|夫|妻|娘|兄|姉|弟|妹|患者|相手|みんな|さん|様|さま|くん|君|ちゃん|家族|者|誰|だれ|私|わたし|僕|俺)[にを]")
    });
    // 他の人に触らないで with gloves on: "do not let others touch you"
    static TOUCH: LazyLock<Regex> =
        LazyLock::new(|| j::p("((?:ほか|他)の(?:人|方|利用者さん))に触らないで"));
    if !ja.contains("ないで") {
        return ja.to_string();
    }
    let t = j::replace_all_with(&TOUCH, ja, |c| format!("{}に触れないで", j::group(c, 1)));
    j::replace_all_with(&MADE_TO, &t, |c| {
        let (before, verb, end) = (j::group(c, 1), j::group(c, 2), j::group(c, 3));
        let others = before.replace("ほかの人の", "").replace("他の人の", "");
        if j::is_match(&A_PERSON, &others) || j::is_match(&SOMEBODY, &others) {
            return j::group(c, 0).to_string();
        }
        let to = if matches!(verb, "飲ませ" | "食べさせ") {
            "に"
        } else {
            "を"
        };
        format!("利用者さん{to}{before}{verb}{end}")
    })
}
