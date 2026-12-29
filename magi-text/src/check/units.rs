//! The unit after an amount: 5 mg that became 5 g is a thousand times the dose, and the
//! number alone does not show it.
use super::jregex::{self as j, p};
use super::numbers;
use crate::text_util::digit_runs;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// A bit for each unit (度 is a temperature or a count, giờ an hour or a time of day), and the ways
/// the four languages write it; the longer first. Not kilometres (5キロメートル), nor a letter that
/// begins a word (5 gói). The same table is in UnitCheck.java.
const UNITS: [(u32, &str); 21] = [
    (8, "mcg|μg|µg|㎍|マイクログラム|माइक्रो ?ग्राम|एमसीजी|microgam"),
    (16, "mg|㎎|ミリグラム|मि(?:लि|ली) ?ग्राम|मि\\.? ?ग्रा|एम\\.? ?जी|mi-?li-?gam|miligram"),
    (32, "kg|㎏|キログラム|キロ(?!メートル|カロリー)|कि(?:लो|ली) ?ग्राम|किलो(?!मिटर|मीटर)|के\\.? ?जी|ki-?lô-?gam|kilogam|cân|ký"),
    (64, "ml|cc|㎖|ミリリットル|シーシー|मि(?:लि|ली) ?लि?टर|मि\\.? ?लि|एम\\.? ?एल|सी ?सी(?!टी)|mi-?li-?lít"),
    (128, "g|グラム|ग्राम|gam|gram"),
    (256, "l|ℓ|リットル|लि?टर|लीटर|lít"),
    (1, "錠|カプセル|粒|包|चक्की|गोली|ट्याब्लेट|क्याप्सुल|पुरिया|viên|gói"),
    (2, "滴|थोपा|giọt"),
    (4, "単位|ユニット|युनिट|एकाइ|इकाई|đơn vị"),
    (512, "%|％|パーセント|प्रतिशत|phần trăm"),
    (1024, "℃|°|डिग्री|độ"),
    (3072, "度(?!目)"),
    (2048, "回|पटक|चोटि|चोटी|पल्ट|lần|nhịp"),
    (8192, "時間|घण्टा|घन्टा|tiếng"),
    (24576, "giờ"),
    (16384, "時|बजे|बज्"),
    (32768, "分(?!の[0-9０-９一二三四五六七八九十]|[0-9０-９])|मिनेट|मिनट|phút"),
    (65536, "秒|सेकेन्ड|सेकेण्ड|giây"),
    (131072, "週間|週|हप्ता|साता|tuần"),
    (262144, "(?:か|ヶ|カ|ヵ|ケ|箇)月|月|महिना|महीना|tháng"),
    (4096, "日|दिन(?!ु|े|्|छ|होस)|गते|ngày"),
];
const MASS_OR_VOLUME: u32 = 504;
const TIMES: u32 = 2048;
const HOUR: u32 = 8192;
const CLOCK: u32 = 16384;
const A_DAY: u32 = 4096;
const MONTH: u32 = 262144;
const WORDS: [(&str, u32); 20] = [
    ("दुई", 2),
    ("दुइ", 2),
    ("तीन", 3),
    ("तिन", 3),
    ("चार", 4),
    ("पाँच", 5),
    ("सात", 7),
    ("आठ", 8),
    ("नौ", 9),
    ("दश", 10),
    ("दस", 10),
    ("hai", 2),
    ("ba", 3),
    ("bốn", 4),
    ("năm", 5),
    ("sáu", 6),
    ("bảy", 7),
    ("tám", 8),
    ("chín", 9),
    ("mười", 10),
];

static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    let words: Vec<&str> = WORDS.iter().map(|w| w.0).collect();
    p(&format!(
        "(?i)([0-9](?:[0-9.,]*[0-9])?)|(?<![\\p{{L}}\\p{{M}}])(?<!mười |mươi |trăm |सय |हजार )({})",
        words.join("|")
    ))
});
static UNIT: LazyLock<Regex> = LazyLock::new(|| {
    let units: Vec<String> = UNITS.iter().map(|u| format!("({})", u.1)).collect();
    p(&format!(
        "(?i)^[ -]?(?:{})(?![a-zA-Zà-ɏạ-ỹ\\u0300-\\u036F])",
        units.join("|")
    ))
});
static MORNING: LazyLock<Regex> =
    LazyLock::new(|| p("(?i)^ ?giờ (?:sáng|trưa|chiều|tối|đêm|đúng)"));
static GROUPS: LazyLock<Regex> = LazyLock::new(|| p(",(?=[0-9]{3}(?![0-9]))"));

fn ascii(c: char) -> char {
    match c {
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
        '．' => '.',
        '，' => ',',
        'Ａ'..='ｚ' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// The numbers of a text, each with the units it may stand for; 0: none that is known.
fn amounts(text: &str) -> Vec<(String, u32)> {
    let t = numbers::to_digits(&text.chars().map(ascii).collect::<String>());
    let mut found = Vec::new();
    for c in NUMBER.captures_iter(&t).flatten() {
        let Some(m) = c.get(0) else { continue };
        let (before, after) = (t[..m.start()].to_lowercase(), &t[m.end()..]);
        let mut units = match UNIT.captures(after) {
            Ok(Some(u)) => (0..UNITS.len())
                .find(|&i| u.get(i + 1).is_some())
                .map_or(0, |i| UNITS[i].0),
            _ => 0,
        };
        if let Some(w) = c.get(2) {
            // a number word counts beside a unit only
            let w = w.as_str().to_lowercase();
            if let Some(v) = WORDS.iter().find(|x| x.0 == w && units != 0) {
                found.push((v.1.to_string(), units));
            }
            continue;
        }
        // 10:30 बजे, 1/2 चक्की, thứ 2 tuần này: the unit is not this number's own
        if before.ends_with([':', '：', '/']) || before.ends_with("thứ ") {
            units = 0;
        } else if before.ends_with("tháng ") {
            units = MONTH;
        } else if before.ends_with("ngày ") && units == MONTH {
            units = A_DAY;
        } else if before.ends_with("lần ") && units != 0 {
            units |= TIMES;
        } else if units == HOUR | CLOCK {
            if before.ends_with("lúc ") || j::is_match(&MORNING, after) {
                units = CLOCK;
            } else if ["mỗi ", "cách ", "trong "]
                .iter()
                .any(|w| before.ends_with(w))
            {
                units = HOUR;
            }
        }
        found.push((plain(m.as_str()), units));
    }
    found
}

/// 1,000 is 1000; 38,5 (Vietnamese) is 38.5; 5.0 is 5
fn plain(n: &str) -> String {
    let mut s = j::replace(&GROUPS, n, "", 0).replace(',', ".");
    if s.contains('.') {
        s = s.trim_end_matches('0').to_string();
        s = s.strip_suffix('.').unwrap_or(&s).to_string();
    }
    let t = s.trim_start_matches('0');
    match t.starts_with(|c: char| c.is_ascii_digit()) {
        true => t.to_string(),
        false => s[s.len() - t.len() - 1..].to_string(),
    }
}

/// The first number of the source that stands in the translation with other units only: 64回/分
/// that became 64 minutes, 2錠 that became 2 days (magi.611). A number there without a unit this
/// table knows says nothing.
pub fn wrong(src: &str, out: &str) -> Option<String> {
    let there = amounts(out);
    let lost = |(n, units): &(String, u32)| {
        // 1日1回 is often said "daily": a 1 counts for a mass or a volume only
        if *units == 0 || n == "1" && units & MASS_OR_VOLUME == 0 {
            return false;
        }
        let mut same = there.iter().filter(|(m, _)| m == n).peekable();
        same.peek().is_some() && !same.any(|(_, u)| *u == 0 || u & units != 0)
    };
    amounts(src).into_iter().find(lost).map(|(n, _)| n)
}

static PIECES: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:(एउटा)|(दुईटा|दुइटा|दुईवटा|दुइवटा)|(तीनटा|तीनवटा)|(चारवटा)|(पाँचवटा)|([1-9१-९]) ?(?:वटा|ओटा|थान|चक्की))(?![\\u0900-\\u0963\\u0966-\\u097F])")
});
/// a day or a time is spoken of in the Nepali too
static NE_TIME: LazyLock<Regex> = LazyLock::new(|| {
    p("दिन(?!ु|े|्|छ|होस)|पटक|चोटि|चोटी|पल्ट|हप्ता|महिना|महीना|गते|तारिख|खुराक|मात्रा|छाक|रोज|सधैं|सधैँ|हरेक|प्रति|दैनिक")
});
static JA_TIMES: LazyLock<Regex> = LazyLock::new(|| p("([0-9０-９]+|[一二三四五])(?:日|回)(?!目)"));

/// दुईवटा (two of them) that became 2日分 or 2回.
fn pieces_as_days(src: &str, out: &str) -> bool {
    if j::is_match(&NE_TIME, src) {
        return false;
    }
    let said: Vec<usize> = PIECES
        .captures_iter(src)
        .flatten()
        .filter_map(|c| match c.get(6) {
            Some(d) => digit_runs(d.as_str()).pop()?.parse().ok(),
            None => (1..=5).find(|&i| c.get(i).is_some()),
        })
        .collect();
    !said.is_empty()
        && JA_TIMES.captures_iter(out).flatten().any(|c| {
            let n = j::group(&c, 1);
            let n = "一二三四五"
                .chars()
                .position(|k| n.starts_with(k))
                .map(|i| i + 1)
                .or_else(|| digit_runs(n).pop()?.parse().ok());
            n.is_some_and(|n| said.contains(&n))
        })
}

/// False when a number stands in the translation with another unit than it had. A number
/// without a unit there says nothing (the unit may be written in another way), and a number
/// that is gone is for `numbers_consistent`.
pub fn units_consistent(src: &str, out: &str) -> bool {
    if pieces_as_days(src, out) {
        return false;
    }
    wrong(src, out).is_none()
}

// AddedDay.java of magi.494
static PER_DAY: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:(?<![0-9０-９一二三四五六七八九十月第])[1１一]日(?:に|あたり)?|毎日)(?=[0-9０-９]{1,3}(?:[.．][0-9０-９]{1,2})?(?:錠|回|カプセル|包|滴))")
});
/// दिनुहोस् (please give) is not दिन (a day)
static GIVE: LazyLock<Regex> = LazyLock::new(|| p("दिनु|दिनहोस्"));
static DAY: LazyLock<Regex> = LazyLock::new(|| {
    p("(?i)दिन|दैनिक|रोज|नित्य|हरेक|प्रति|दैनिक|बिहान|बेलुका|बेलुकी|साँझ|राति|दिउँसो|सधै|नियमित|२४|24|ngày|hằng|hàng|mỗi|sáng|trưa|chiều|tối|đêm|luôn|thường xuyên|đều đặn")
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
    fn pieces_that_became_days_are_seen() {
        for (src, out, right) in [
            ("यो दुईवटा दिनुहोस्।", "これを２日ください。", false),
            ("यो औषधि दुईवटा दिनुहोस्।", "この薬を2日分ください。", false),
            ("यो एउटा दिनुहोस्।", "これは一日ください。", false),
            (
                "यो औषधि 1 वटा दिनुहोस्।",
                "この薬を1回服用してください。",
                false,
            ),
            ("यो औषधि दुईवटा दिनुहोस्।", "この薬を2錠ください。", true),
            (
                "यो औषधि दुईवटा दिनको २ पटक दिनुहोस्।",
                "この薬を2錠、1日2回ください。",
                true,
            ),
            ("यो औषधि एउटा दिनुहोस्।", "この薬を2日後にください。", true),
            ("२ दिन दिनुहोस्।", "2日ください。", true),
        ] {
            assert_eq!(units_consistent(src, out), right, "{src} {out}");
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
            ("5gください", "Cho tôi 5 gam."),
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
