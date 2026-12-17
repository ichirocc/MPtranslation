//! Number extraction (jane.text.Numbers) and kanji numerals (jane.text.KanjiNumber).
use super::jregex::{self as j, group, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| p("\\d+(?:\\.\\d+)?"));
static NE_NUMBER_WORD: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])(उन्नाइस|पन्ध्र|पच्चीस|सत्तरी|बाह्र|तेह्र|सोह्र|चालीस|नब्बे|पाँच|एघार|अठार|पचास|साठी|दुई|तीन|चार|सात|चौध|बीस|तीस|असी|एक्लै|(?<![-‑])एक(?!\\s*(?:छिन|पटक|चोटि|चोटी|गाँस|किसिम|प्रकार|दम|साथ|-|‑))|आठ|नौ|दश|दस)(?![\\u0900-\\u0963\\u0966-\\u097F])")
});
static NE_MULTIPLIED: LazyLock<Regex> =
    LazyLock::new(|| p("(\\d+)\\s*(सय|हजार|लाख|करोड)(?![\\u0900-\\u0963\\u0966-\\u097F])"));
static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| p("(?<=\\d),(?=\\d{3})"));
static LEADING_ZEROS: LazyLock<Regex> = LazyLock::new(|| p("^0+(?=\\d)"));

const NE_WORDS: [(&str, &str); 28] = [
    ("एक", "1"),
    ("एक्लै", "1"),
    ("दुई", "2"),
    ("तीन", "3"),
    ("चार", "4"),
    ("पाँच", "5"),
    ("सात", "7"),
    ("आठ", "8"),
    ("नौ", "9"),
    ("दश", "10"),
    ("दस", "10"),
    ("एघार", "11"),
    ("बाह्र", "12"),
    ("तेह्र", "13"),
    ("चौध", "14"),
    ("पन्ध्र", "15"),
    ("सोह्र", "16"),
    ("अठार", "18"),
    ("उन्नाइस", "19"),
    ("बीस", "20"),
    ("पच्चीस", "25"),
    ("तीस", "30"),
    ("चालीस", "40"),
    ("पचास", "50"),
    ("साठी", "60"),
    ("सत्तरी", "70"),
    ("असी", "80"),
    ("नब्बे", "90"),
];

/// Numbers as canonical ASCII strings ("1,000" / "१,०००" -> "1000", decimals kept).
pub fn of(s: &str) -> Vec<String> {
    let t = j::nfkc(s);
    let ascii: String = t
        .chars()
        .map(|c| {
            if ('\u{0966}'..='\u{096F}').contains(&c) {
                char::from(b'0' + (c as u32 - 0x0966) as u8)
            } else {
                c
            }
        })
        .collect();
    let a = j::replace(&THOUSANDS, &ascii, "", 0);
    let a = j::replace_all_with(&NE_NUMBER_WORD, &a, |c| {
        let w = group(c, 1);
        NE_WORDS
            .iter()
            .find(|(k, _)| *k == w)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    });
    let a = j::replace_all_with(&NE_MULTIPLIED, &a, |c| {
        let d = group(c, 1);
        if d.len() > 12 {
            return c.get(0).unwrap().as_str().to_string();
        }
        let b: u128 = d.parse().unwrap_or(0);
        let mult: u128 = match group(c, 2) {
            "सय" => 100,
            "हजार" => 1000,
            "लाख" => 100_000,
            _ => 10_000_000,
        };
        (b * mult).to_string()
    });
    NUMBER
        .find_iter(&a)
        .flatten()
        .map(|m| j::replace(&LEADING_ZEROS, m.as_str(), "", 1))
        .collect()
}

const DIGITS: &str = "〇一二三四五六七八九";
static NUM_COUNTER: LazyLock<Regex> = LazyLock::new(|| {
    p("([〇一二三四五六七八九十百千万億兆]+)(?=時|分|秒|円|人|名|日|月|年|歳|才|個|回|本|枚|階|週間|時間|ヶ月|か月|キロ|メートル)")
});
static HALF_HOUR: LazyLock<Regex> = LazyLock::new(|| p("(\\d+)時半"));
const IDIOMS: [&str; 28] = [
    "一人前",
    "一人っ子",
    "一人ひとり",
    "一日中",
    "一時的",
    "一回り",
    "二人三脚",
    "一枚岩",
    "十人十色",
    "一年中",
    "三日月",
    "三日坊主",
    "万年筆",
    "万年床",
    "一時停止",
    "一時期",
    "一時帰国",
    "一時保存",
    "二日酔い",
    "百人一首",
    "五月雨",
    "五月蝿",
    "一時は",
    "一時の",
    "一時中断",
    "一時外出",
    "一時退院",
    "一時預かり",
];
static JUPPUN_AFTER: LazyLock<Regex> =
    LazyLock::new(|| p("^分(?:間|後|前|以内|ほど|くらい|ぐらい|程度|おき|ごと)"));

/// Kanji numerals before a counter into digits.
pub fn to_digits(text: &str) -> String {
    let mut text = text.to_string();
    let mut saved: Vec<&str> = Vec::new();
    for idiom in IDIOMS {
        if text.contains(idiom) {
            saved.push(idiom);
            text = text.replace(idiom, &format!("\u{E000}{}\u{E000}", saved.len() - 1));
        }
    }
    let mut converted = to_digits_raw(&text);
    for (i, s) in saved.iter().enumerate() {
        converted = converted.replace(&format!("\u{E000}{i}\u{E000}"), s);
    }
    converted
}

fn to_digits_raw(text: &str) -> String {
    let r = j::replace_all_with(&NUM_COUNTER, text, |c| {
        let m = c.get(0).unwrap();
        let k = group(c, 1);
        let v = if is_quantity(text, k, m.start(), m.end()) {
            parse(k)
        } else {
            -1
        };
        if v < 0 {
            k.to_string()
        } else {
            v.to_string()
        }
    });
    HALF_HOUR.replace_all(&r, "${1}時30分").into_owned()
}

fn is_quantity(text: &str, k: &str, start: usize, end: usize) -> bool {
    if k == "万" || k == "億" || k == "兆" {
        return false;
    }
    if k == "十" && text[end..].starts_with('分') {
        let after_hour = text[..start].ends_with('時');
        return after_hour || j::is_match(&JUPPUN_AFTER, &text[end..]);
    }
    true
}

/// 二千三百十五 -> 2315, 二〇二六 -> 2026; -1 when malformed.
pub fn parse(k: &str) -> i64 {
    let digit = |c: char| DIGITS.chars().position(|d| d == c).map(|d| d as i64);
    let positional = !k.chars().any(|c| "十百千万億兆".contains(c));
    if positional {
        let mut v: i64 = 0;
        for c in k.chars() {
            match digit(c) {
                Some(d) => v = v.wrapping_mul(10).wrapping_add(d),
                None => return -1,
            }
        }
        return v;
    }
    let (mut total, mut man, mut section, mut num) = (0i64, 0i64, 0i64, 0i64);
    let nz = |x: i64| if x == 0 { 1 } else { x };
    for c in k.chars() {
        if let Some(d) = digit(c) {
            num = d;
            continue;
        }
        match c {
            '十' => {
                section = section.wrapping_add(nz(num).wrapping_mul(10));
                num = 0;
            }
            '百' => {
                section = section.wrapping_add(nz(num).wrapping_mul(100));
                num = 0;
            }
            '千' => {
                section = section.wrapping_add(nz(num).wrapping_mul(1000));
                num = 0;
            }
            '万' => {
                man = man.wrapping_add(nz(section + num).wrapping_mul(10_000));
                section = 0;
                num = 0;
            }
            '億' => {
                total = total.wrapping_add(nz(man + section + num).wrapping_mul(100_000_000));
                man = 0;
                section = 0;
                num = 0;
            }
            '兆' => {
                total = total.wrapping_add(nz(man + section + num).wrapping_mul(1_000_000_000_000));
                man = 0;
                section = 0;
                num = 0;
            }
            _ => return -1,
        }
    }
    total
        .wrapping_add(man)
        .wrapping_add(section)
        .wrapping_add(num)
}
