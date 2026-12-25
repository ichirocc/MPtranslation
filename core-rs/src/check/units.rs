//! The unit after an amount: 5 mg that became 5 g is a thousand times the dose, and the
//! number alone does not show it.
use super::jregex::{self as j, p};
use crate::text_util::digit_runs;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// A unit and the ways the four languages write it. Not kilometres (5キロメートル), nor a
/// letter that begins a word (5 gói).
const UNITS: [(&str, &str); 6] = [
    ("mcg", "mcg|μg|µg|㎍|マイクログラム|माइक्रो ?ग्राम|एमसीजी|microgam"),
    ("mg", "mg|㎎|ミリグラム|मि(?:लि|ली) ?ग्राम|मि\\.? ?ग्रा|एम\\.? ?जी|mi-?li-?gam|miligram"),
    ("kg", "kg|㎏|キログラム|キロ(?!メートル|カロリー)|कि(?:लो|ली) ?ग्राम|किलो(?!मिटर|मीटर)|के\\.? ?जी|ki-?lô-?gam|kilogam|cân|ký"),
    ("ml", "ml|cc|㎖|ミリリットル|मि(?:लि|ली) ?लि?टर|मि\\.? ?लि|एम\\.? ?एल|mi-?li-?lít"),
    ("g", "g|グラム|ग्राम|gam|gram"),
    ("l", "l|ℓ|リットル|लि?टर|lít"),
];

static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    let units: Vec<String> = UNITS.iter().map(|u| format!("({})", u.1)).collect();
    p(&format!(
        "(?i)([0-9０-９०-९](?:[0-9０-９०-९.,．，]*[0-9０-９०-९])?) ?(?:{})(?![a-zA-Zà-ɏạ-ỹ\\u0300-\\u036F])",
        units.join("|")
    ))
});

/// The amounts of a text: the number as digits, and its unit.
fn amounts(text: &str) -> Vec<(String, &'static str)> {
    let mut found = Vec::new();
    for c in AMOUNT.captures_iter(text).flatten() {
        let unit = (0..UNITS.len()).find(|&i| c.get(i + 2).is_some());
        let number = digit_runs(j::group(&c, 1)).pop();
        if let (Some(i), Some(n)) = (unit, number) {
            found.push((n, UNITS[i].0));
        }
    }
    found
}

/// False when a number stands in the translation with another unit than it had. A number
/// without a unit there says nothing (the unit may be written in another way), and a number
/// that is gone is for `numbers_consistent`.
pub fn units_consistent(src: &str, out: &str) -> bool {
    let there = amounts(out);
    amounts(src).iter().all(|(n, unit)| {
        let mut same = there.iter().filter(|(m, _)| m == n).peekable();
        same.peek().is_none() || same.any(|(_, u)| u == unit)
    })
}

// AddedDay.java of magi.494
static PER_DAY: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:(?<![0-9０-９一二三四五六七八九十月第])[1１一]日(?:に|あたり)?|毎日)(?=[0-9０-９]{1,3}(?:[.．][0-9０-９]{1,2})?(?:錠|回|カプセル|包|滴))")
});
/// दिनुहोस् (please give) is not दिन (a day)
static GIVE: LazyLock<Regex> = LazyLock::new(|| p("दिनु|दिनहोस्"));
static DAY: LazyLock<Regex> = LazyLock::new(|| {
    p("(?i)दिन|दैनिक|रोज|नित्य|हरेक|प्रति|बिहान|बेलुका|बेलुकी|साँझ|राति|दिउँसो|सधै|नियमित|२४|24|ngày|hằng|hàng|mỗi|sáng|trưa|chiều|tối|đêm|luôn|thường xuyên|đều đặn")
});

/// The Japanese without a "1日" the source does not say: ०.५ mg को चक्की एउटा दिनुहोस् ("give
/// one tablet") came out as 「1日1錠投与してください」, a hint notwithstanding.
pub fn without_added_day(src: &str, ja: &str) -> String {
    let said = j::nfc(&j::replace(&GIVE, src, "", 0));
    if j::is_match(&DAY, &said) {
        return ja.to_string();
    }
    j::replace(&PER_DAY, ja, "", 0)
}

#[cfg(test)]
mod tests {
    use super::{units_consistent, without_added_day};

    #[test]
    fn a_day_that_was_not_said_is_taken_out() {
        for (src, ja, want) in [
            (
                "०.५ mg को चक्की एउटा दिनुहोस्।",
                "0.5 mgの錠剤を1日1錠投与してください。",
                "0.5 mgの錠剤を1錠投与してください。",
            ),
            (
                "दिनमा एउटा चक्की खानुहोस्।",
                "１日に１錠飲んでください。",
                "１日に１錠飲んでください。",
            ),
            (
                "दिनको २ पटक दिनुहोस्।",
                "1日2回あげてください。",
                "1日2回あげてください。",
            ),
            (
                "Uống 1 viên mỗi ngày.",
                "1日1錠飲んでください。",
                "1日1錠飲んでください。",
            ),
            (
                "Uống 1 viên.",
                "1日1錠飲んでください。",
                "1錠飲んでください。",
            ),
            (
                "सधैं एउटा चक्की खानुहोस्।",
                "毎日1錠飲んでください。",
                "毎日1錠飲んでください。",
            ),
            ("11 तारिख 2 पटक", "11日2回です。", "11日2回です。"),
            ("जनवरी १ मा २ पटक", "1月1日2回です。", "1月1日2回です。"),
            ("राति एउटा चक्की दिनुहोस्।", "毎日1錠です。", "毎日1錠です。"),
            ("एउटा चक्की दिनहोस्।", "1日1錠です。", "1錠です。"),
            ("Ngày uống 1 viên.", "1日1錠です。", "1日1錠です。"),
            ("Đêm uống 1 viên.", "1日1錠です。", "1日1錠です。"),
            ("१ तारिख", "1日です。", "1日です。"),
        ] {
            assert_eq!(without_added_day(src, ja), want, "{src}");
        }
    }

    #[test]
    fn another_unit_is_seen() {
        for (src, out) in [
            ("५ mg को औषधि खानुहोस्।", "5グラムの薬を飲んでください。"),
            ("५ मिलिग्रामको औषधि", "5gの薬"),
            ("薬を5mg飲んでください。", "५ ग्राम औषधि खानुहोस्।"),
            ("0.5mgの錠剤", "०.५ ग्रामको चक्की"),
            ("この薬は25μgです。", "Thuốc này là 25 mg."),
            ("水を200ml飲ませてください。", "२०० लिटर पानी पिलाउनुहोस्।"),
            ("Uống thuốc 5 mg.", "5グラムの薬を飲んでください。"),
            ("朝5mg、夜10mg", "Sáng 5 mg, tối 10 g"),
        ] {
            assert!(!units_consistent(src, out), "{src} {out}");
        }
    }

    #[test]
    fn the_same_unit_in_another_script_is_fine() {
        for (src, out) in [
            ("५ mg को औषधि खानुहोस्।", "5ミリグラムの薬を飲んでください。"),
            ("5mgの薬", "५ मिलिग्रामको औषधि"),
            ("5mgの薬", "५ एमजीको औषधि"),
            ("5mgの薬", "५ मि.ग्रा. को औषधि"),
            ("２．５ｍｇ", "२.५ mg"),
            ("水を200ml", "200 mililít nước"),
            ("水を200cc", "२०० मिलिलिटर पानी"),
            ("体重が5kg減りました。", "तौल ५ किलो घट्यो।"),
            ("体重が50キロです。", "Nặng 50 cân."),
            ("5キロメートル歩きました。", "५ किलोमिटर हिँडेँ।"),
            ("5gください", "Cho tôi 5 gói."),
            ("2L飲みました。", "2 lít nước"),
            ("2人です", "2 lần"),
            ("120mg/dL", "120 mg/dL"),
            ("5mgの薬", "औषधि ५"),
            ("5mgと5g", "५ ग्राम र ५ मिलिग्राम"),
        ] {
            assert!(units_consistent(src, out), "{src} {out}");
        }
    }
}
