//! What can hurt somebody and other checks let through between Japanese and Vietnamese (jane/SafetyCheck): the unit of a
//! number, an order not to do something or a "not yet" that lost its "not". And the numbers of the source that the
//! translation has lost (jane/SourceNumbers).
use super::jregex as j;
use crate::rewrite::tables::pattern;
use fancy_regex::Regex;
use std::sync::LazyLock;

macro_rules! table {
    ($($name:ident $row:literal)*) => { $(static $name: LazyLock<Regex> = LazyLock::new(|| pattern($row));)* };
}
table! {
    JA_NEED_NOT "SafetyCheck.JA_NEED_NOT"
    JA_NOT "SafetyCheck.JA_NOT"
    JA_ANY_NOT "SafetyCheck.JA_ANY_NOT"
    JA_ASKS "SafetyCheck.JA_ASKS"
    JA_ONLY "SafetyCheck.JA_ONLY"
    VI_ANY_NOT "SafetyCheck.VI_ANY_NOT"
    VI_NOT "SafetyCheck.VI_NOT"
    VI_ASKS "SafetyCheck.VI_ASKS"
    VI_ASKS_SPOKEN "SafetyCheck.VI_ASKS_SPOKEN"
    VI_ONLY "SafetyCheck.VI_ONLY"
    VI_FORGOT "SafetyCheck.VI_FORGOT"
    OTHER_SCRIPT "SafetyCheck.OTHER_SCRIPT"
    DIGITS "SourceNumbers.DIGITS"
    ONE_BY_ONE "SourceNumbers.ONE_BY_ONE"
    GROUPED "SourceNumbers.GROUPED"
    EACH_TIME "SourceNumbers.EACH_TIME"
}

/// Letters of a third script that the source does not have: never shown, another engine translates.
pub fn other_script(text: &str, out: &str) -> bool {
    j::is_match(&OTHER_SCRIPT, out) && !j::is_match(&OTHER_SCRIPT, text)
}

/// The number whose unit changed, "not" when a ban or a "not yet" was lost.
pub fn wrong(from_ja: bool, text: &str, out: &str) -> Option<String> {
    if j::blank(out) {
        return None;
    }
    if other_script(text, out) {
        return Some("script".to_string());
    }
    if let Some(unit) = super::units::wrong(text, out) {
        return Some(unit);
    }
    let vi = j::nfc(if from_ja { out } else { text }).to_lowercase();
    let lost = if from_ja {
        let text = match j::is_match(&VI_ONLY, &vi) {
            true => j::replace(&JA_ONLY, text, "だけ", 0),
            false => text.to_string(),
        };
        (j::is_match(&JA_NOT, &text) || j::is_match(&JA_NEED_NOT, &text))
            && !j::is_match(&VI_ANY_NOT, &vi)
    } else {
        let vi = match out.contains("忘れ") {
            true => j::replace(&VI_FORGOT, &vi, "quên", 0),
            false => vi,
        };
        let asks = |r: &Regex| j::is_match(r, &vi);
        asks(&VI_NOT)
            && !asks(&VI_ASKS)
            && !j::is_match(&JA_ANY_NOT, out)
            && !(asks(&VI_ASKS_SPOKEN) && j::is_match(&JA_ASKS, out))
    };
    lost.then(|| "not".to_string())
}

fn half_digits(s: &str) -> String {
    let half = |c| match c {
        '０'..='９' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        c => c,
    };
    s.chars().map(half).collect()
}

/// A Japanese 1 that Vietnamese says in words: after the 1, and what is then said. Not for the time of day (1時).
fn one_in_words(after: &str, out: &str) -> bool {
    static SAID: LazyLock<Vec<(Regex, Regex)>> = LazyLock::new(|| {
        [
            ("日(?!目)", "ngày"),
            ("分間?(?!目)", "phút"),
            ("時間(?!目)", "(?:giờ|tiếng)"),
            ("週間?(?!目)", "tuần"),
            ("[かカヵヶケ箇]月(?!目)", "tháng"),
            ("滴", "giọt"),
            ("[錠粒](?!目)", "viên"),
            ("回(?!目)", "lần"),
            ("杯", "(?:ly|cốc|chén|bát|tách|thìa|muỗng)"),
            ("人(?!目)", "người"),
        ]
        .map(|(unit, said)| {
            let said = format!(
                "(?i)(?<![\\p{{L}}\\p{{M}}])(?:một|mỗi|hàng|hằng) {said}(?![\\p{{L}}\\p{{M}}])"
            );
            (j::ahead(unit), j::p(&said))
        })
        .into()
    });
    let mut units = SAID.iter();
    let unit = units.find(|(unit, _)| j::is_match(unit, after));
    unit.is_some_and(|(_, said)| j::is_match(said, out))
}

/// 1回1滴: the 1滴 is the amount and 1回 only "each time", which "nhỏ một giọt" leaves out rightly. Not before 2 or more.
fn each_time(after: &str, out: &str) -> bool {
    let found = EACH_TIME.find(after).ok().flatten();
    let found = found.filter(|m| m.start() == 0);
    found.is_some_and(|m| one_in_words(&after[m.end() + 1..], out))
}

/// The first number written in digits in the source that is not in the translation.
pub fn number_lost(src: &str, out: &str) -> Option<String> {
    let out = half_digits(out);
    let read = j::replace(&ONE_BY_ONE, &half_digits(src), "", 0);
    let joined = j::replace(&GROUPED, &out, "", 0); // 32.500 yên, 1,000,000円
    let kept = |n: &str, end: usize| {
        let in_man = match n.strip_suffix("0000") {
            Some(man) if n.len() > 4 && n.len() < 9 => format!("{man}万"),
            _ => n.to_string(),
        };
        out.contains(n)
            || joined.contains(n)
            || joined.contains(&in_man)
            || n == "1" && (one_in_words(&read[end..], &out) || each_time(&read[end..], &out))
    };
    let mut numbers = DIGITS.find_iter(&read).flatten();
    let lost = numbers.find(|m| !kept(m.as_str(), m.end()));
    lost.map(|m| m.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::{number_lost, wrong};

    #[test]
    fn a_lost_not() {
        assert_eq!(
            wrong(true, "食べないでください。", "Hãy ăn đi."),
            Some("not".into())
        );
        assert_eq!(wrong(true, "食べないでください。", "Đừng ăn."), None);
        assert_eq!(
            wrong(false, "Đừng đứng dậy.", "立ってください。"),
            Some("not".into())
        );
        assert_eq!(
            wrong(false, "Bác uống thuốc chưa", "お薬は飲みましたか。"),
            None
        );
    }

    #[test]
    fn instead_of() {
        let source = "うがい薬は飲み込まないで、吐き出してください。";
        let out = "Hãy nhổ nước súc miệng ra thay vì nuốt vào.";
        assert_eq!(wrong(true, source, out), None);
    }

    #[test]
    fn a_third_script() {
        let script = Some("script".to_string());
        assert_eq!(wrong(false, "Mở cửa ra", "\u{5dc}\u{5d4}"), script);
        assert_eq!(wrong(true, "手を出して。", "Đưa ра tay."), script);
        assert_eq!(wrong(false, "Đau α", "αが痛い、OK。"), None);
        assert_eq!(wrong(true, "パクさんは박です。", "Anh Park là 박."), None);
    }

    #[test]
    fn each_time_one() {
        let lost = |a, b| number_lost(a, b).is_some();
        let drops = "目薬は1回1滴、両目にさしてください。";
        assert!(!lost(
            drops,
            "Hãy nhỏ một giọt thuốc nhỏ mắt vào cả hai mắt."
        ));
        assert!(lost(drops, "Hãy nhỏ thuốc vào cả hai mắt."));
        assert!(lost("1回2錠飲んでください。", "Hãy uống 2 viên."));
        assert!(lost("1日1回1錠飲んでください。", "Hãy uống một viên."));
        assert!(lost("1回10滴です。", "Mười giọt."));
    }

    #[test]
    fn numbers() {
        let lost = |a, b| number_lost(a, b);
        assert_eq!(
            lost("3時に来てください。", "Đến lúc ba giờ.").as_deref(),
            Some("3")
        );
        assert_eq!(lost("１日３回です。", "Mỗi ngày 3 lần."), None);
        assert_eq!(lost("1個ずつ取ってください。", "Lấy từng cái một."), None);
        assert_eq!(lost("1500000円です。", "1.500.000 yên."), None);
        assert_eq!(lost("Giá 1500000 yên.", "150万円です。"), None);
    }
}
