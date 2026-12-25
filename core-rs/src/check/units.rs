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

/// An injection that became something to eat or drink (インスリンを4単位打ってください ->
/// इन्सुलिन ४ एकाइ खुराउनुहोस्). Not when the Japanese itself speaks of a meal or a medicine.
pub fn injection_by_mouth(ja: &str, ne: &str) -> bool {
    let any = |t: &str, words: &[&str]| words.iter().any(|w| t.contains(w));
    any(ja, &["インスリン", "インシュリン", "注射", "ワクチン"])
        && !any(ja, &["食", "飲", "薬", "水", "ご飯", "ごはん", "おやつ"])
        && any(ne, &["खुरा", "खुवा", "पिउ", "पिला", "सेवन"])
}

#[cfg(test)]
mod tests {
    use super::{injection_by_mouth, units_consistent};

    #[test]
    fn an_injection_is_not_given_by_mouth() {
        let ja = "インスリンを4単位打ってください。";
        assert!(injection_by_mouth(ja, "इन्सुलिन ४ एकाइ खुराउनुहोस्।"));
        assert!(!injection_by_mouth(ja, "इन्सुलिन ४ एकाइ सुई लगाउनुहोस्।"));
        assert!(!injection_by_mouth(
            "食事の前にインスリンを打ってください。",
            "खाना खुवाउनु अघि इन्सुलिनको सुई लगाउनुहोस्।"
        ));
        assert!(!injection_by_mouth("お茶をどうぞ。", "चिया पिउनुहोस्।"));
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
