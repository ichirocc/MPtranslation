//! Number extraction (jane.text.Numbers) and kanji numerals (jane.text.KanjiNumber).
use super::jregex::{self as j, group, p};
use fancy_regex::{Captures, Regex};
use std::sync::LazyLock;

static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| p("(?:(?<![0-9A-Za-z\\u0900-\\u0963\\u0966-\\u097F])-)?\\d+(?:\\.\\d+)?"));
static NE_NUMBER_WORD: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])(उन्नाइस|पन्ध्र|पच्चीस|सत्तरी|बाह्र|तेह्र|सोह्र|चालीस|नब्बे|पाँच|एघार|अठार|पचास|साठी|दुई|तीन|चार|सात|चौध|बीस|तीस|असी|एक्लै|(?<![-‑])एक(?!\\s*(?:छिन|पटक|चोटि|चोटी|गाँस|किसिम|प्रकार|दम|साथ|-|‑))|आठ|नौ|दश|दस)(?=(?:(?<!एक)ै)?(?:वटा|ओटा|जना|एस)?(?![\\u0900-\\u0963\\u0966-\\u097F]))")
});
static NE_REPEATED: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])((उन्नाइस|पन्ध्र|पच्चीस|सत्तरी|बाह्र|तेह्र|सोह्र|चालीस|नब्बे|पाँच|एघार|अठार|पचास|साठी|दुई|तीन|चार|सात|चौध|बीस|तीस|असी|एक्लै|एक|आठ|नौ|दश|दस)(?:वटा|ओटा)?)[\\s\\-‑]+\\1(?![\\u0900-\\u0963\\u0966-\\u097F])")
});
static NE_HALF_PAST: LazyLock<Regex> = LazyLock::new(|| p("साढे\\s*(\\d+)\\s*(?=बजे)"));
static NE_ORDINAL: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])(?:(दोस्रो|तेस्रो|चौथो)(?![\\u0900-\\u0963\\u0966-\\u097F])|(पाँच|पाच|छैट|छैठ|छठ|सात|आठ|नव|एघार|बाह्र|तेह्र|चौध|पन्ध्र|सोह्र|सत्र|अठार|उन्नाइस|पच्चीस)(?:ौँ|ौं|औँ|औं)(?=(?:को|का|की|मा|बाट)?(?![\\u0900-\\u0963\\u0966-\\u097F])))")
});
static NE_MULTIPLIED: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\d.])(\\d+(?:\\.\\d+)?)\\s*(सय|हजार|लाख|करोड|अर्ब|खर्ब|मिलियन|बिलियन)(?![\\u0900-\\u0963\\u0966-\\u097F])")
});
static NE_SCALES: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\d.])\\d{1,9}\\s+(?:हजार|लाख|करोड|अर्ब)(?:\\s+\\d{1,3}\\s+(?:सय|हजार|लाख|करोड))+(?![\\u0900-\\u0963\\u0966-\\u097F])")
});
/// A minus said in words before a number is its sign (माइनस ५ डिग्री = -5度); ऋण also
/// means "loan", so only before degrees.
static NE_MINUS: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])(?:माइनस|शून्यभन्दा\\s*तल(?:को)?|ऋण(?=\\s*\\d+(?:\\.\\d+)?\\s*डिग्री))\\s*(?=\\d)")
});
static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| p("(?<=\\d),(?=\\d{3})"));
/// digits of a name, not a count: SpO2 (written अक्सिजनको मात्रा in Nepali), CO2, HbA1c. This version only.
static NAME_DIGITS: LazyLock<Regex> =
    LazyLock::new(|| p("(?i)(?<![A-Za-z])(?:(?:SpO|SaO|PaO|PaCO|CO|O)2|HbA1c|A1c)(?![A-Za-z0-9])"));
static LEADING_ZEROS: LazyLock<Regex> = LazyLock::new(|| p("^(-?)0+(?=\\d)"));

/// पाँचौँ पटक = 5回目 (magi.606, NUMBER_LOST on a right translation). दशौँ, बीसौँ, पचासौँ are left out: also "tens of", "scores of"
const NE_ORDINALS: [(&str, &str); 21] = [
    ("दोस्रो", "2"),
    ("तेस्रो", "3"),
    ("चौथो", "4"),
    ("पाँच", "5"),
    ("पाच", "5"),
    ("छैट", "6"),
    ("छैठ", "6"),
    ("छठ", "6"),
    ("सात", "7"),
    ("आठ", "8"),
    ("नव", "9"),
    ("एघार", "11"),
    ("बाह्र", "12"),
    ("तेह्र", "13"),
    ("चौध", "14"),
    ("पन्ध्र", "15"),
    ("सोह्र", "16"),
    ("सत्र", "17"),
    ("अठार", "18"),
    ("उन्नाइस", "19"),
    ("पच्चीस", "25"),
];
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

/// Numbers as canonical ASCII strings: full-width (NFKC) and Devanagari digits
/// become ASCII, thousands separators go ("1,000" / "१,०००" -> "1000"),
/// decimals and a minus sign stay ("2.5", "-5"), and Nepali number words,
/// ordinals and multipliers are read as numbers (तीनवटा = 3, दोस्रो = 2,
/// १.५ लाख = 150000, साढे २ बजे = 2 30).
pub fn of(s: &str) -> Vec<String> {
    let t = j::nfkc(s);
    let ascii: String = t
        .chars()
        .map(|c| {
            if ('\u{0966}'..='\u{096F}').contains(&c) {
                char::from(b'0' + (c as u32 - 0x0966) as u8)
            } else if c == '\u{2212}' {
                '-'
            } else {
                c
            }
        })
        .collect();
    // the patterns below are slow, and most sentences have nothing for them
    let ascii = match ascii.contains(['1', '2']) && ascii.contains(['O', 'o', 'C', 'c']) {
        true => j::replace(&NAME_DIGITS, &ascii, " ", 0),
        false => ascii,
    };
    let a = match ascii.contains(',') {
        true => j::replace(&THOUSANDS, &ascii, "", 0),
        false => ascii,
    };
    let a = match a.contains(|c| ('\u{0900}'..='\u{097F}').contains(&c)) {
        true => nepali_words(&a),
        false => a,
    };
    NUMBER
        .find_iter(&a)
        .flatten()
        .map(|m| LEADING_ZEROS.replace(m.as_str(), "$1").into_owned())
        .collect()
}

/// Number words, ordinals, minus signs and scales of a Nepali text as digits
fn nepali_words(a: &str) -> String {
    // दुईवटा दुईवटा, एक-एक (= 2個ずつ, 一つずつ): one number
    let words = NE_WORDS.iter().any(|(w, _)| a.contains(w));
    let a = match words {
        true => j::replace_all_with(&NE_REPEATED, a, |c| group(c, 1).to_string()),
        false => a.to_string(),
    };
    // दोस्रो वर्ष = 2年目, दोस्रो तला = 2階
    let ordinal = |c: &Captures<str>| {
        let w = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
        let n = NE_ORDINALS.iter().find(|(o, _)| *o == w);
        n.map(|(_, n)| n.to_string()).unwrap_or_default()
    };
    let a = match a.contains("स्रो") || a.contains("चौथो") || a.contains(['ौ', 'औ'])
    {
        true => j::replace_all_with(&NE_ORDINAL, &a, ordinal),
        false => a,
    };
    let number = |c: &Captures<str>| {
        let word = NE_WORDS.iter().find(|(w, _)| *w == group(c, 1));
        word.map(|(_, n)| n.to_string()).unwrap_or_default()
    };
    let a = match words {
        true => j::replace_all_with(&NE_NUMBER_WORD, &a, number),
        false => a,
    };
    if !a.contains(|c: char| c.is_ascii_digit()) {
        return a;
    }
    // माइनस पाँच = -5 (the number word is a digit now)
    let a = j::replace(&NE_MINUS, &a, " -", 0);
    // साढे दुई बजे = 2時半 (2:30)
    let a = j::replace_all_with(&NE_HALF_PAST, &a, |c| format!("{} 30 ", group(c, 1)));
    let a = j::replace_all_with(&NE_SCALES, &a, |c| scales(group(c, 0)));
    j::replace_all_with(&NE_MULTIPLIED, &a, |c| {
        let d = group(c, 1);
        // up to 12 digits before the point are multiplied; a longer run stays as written
        if d.split('.').next().unwrap_or("").len() > 12 {
            return c.get(0).unwrap().as_str().to_string();
        }
        shift_point(d, zeros_of(group(c, 2)))
    })
}

/// The zeros of a scale word: २१.५ मिलियन = 21500000 (magi.511).
fn zeros_of(scale: &str) -> usize {
    match scale {
        "सय" => 2,
        "हजार" => 3,
        "लाख" => 5,
        "मिलियन" => 6,
        "करोड" => 7,
        "अर्ब" | "बिलियन" => 9,
        "खर्ब" => 11,
        _ => 0,
    }
}

/// ३ लाख ५० हजार = 350000: 35万 written so was marked as lost, and translated again (3 of 12
/// sentences, 2026-12-25). As it stands when the scales do not go down.
fn scales(t: &str) -> String {
    let same = || t.to_string();
    let words: Vec<&str> = t.split_whitespace().collect();
    let (mut sum, mut above) = (0u64, u64::MAX);
    for pair in words.chunks(2) {
        let [n, scale] = pair else { return same() };
        let scale = 10u64.pow(zeros_of(scale) as u32);
        let part = n.parse::<u64>().ok().and_then(|n| n.checked_mul(scale));
        match part.filter(|p| *p < above) {
            Some(part) => sum = sum.saturating_add(part),
            None => return same(),
        }
        above = scale;
    }
    sum.to_string()
}

/// `digits` (ASCII, at most one point) times 10^`zeros`, exactly, written as
/// BigDecimal.stripTrailingZeros().toPlainString() writes it.
fn shift_point(digits: &str, zeros: usize) -> String {
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let mut whole = String::from(int);
    let moved: String = frac.chars().take(zeros).collect();
    whole.push_str(&moved);
    whole.extend(std::iter::repeat_n('0', zeros - moved.chars().count()));
    let rest = frac.chars().skip(zeros).collect::<String>();
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let rest = rest.trim_end_matches('0');
    if rest.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{rest}")
    }
}

const DIGITS: &str = "〇一二三四五六七八九";
static NUM_COUNTER: LazyLock<Regex> = LazyLock::new(|| {
    p("((?:[〇一二三四五六七八九十百千万億兆]*[百千万億兆][〇一二三四五六七八九十百千万億兆]*(?=ドル|ユーロ|ウォン|ポンド|ルピー|件|店|社|台|株|世帯|軒|戸|トン))|[〇一二三四五六七八九十百千万億兆]+(?=時|分|秒|円|人|名|日|月|年|歳|才|個|回|本|枚|階|週間|時間|ヶ月|か月|キロ|メートル))")
});
/// magi.336 (review of magi.326): body temperatures only (34-42 度): もう一度五分後に became もう1.5度後に
static KANJI_TEMP: LazyLock<Regex> =
    LazyLock::new(|| p("(三十[四五六七八九]|四十[一二]?)度(?=[〇一二三四五六七八九]分)"));
/// a fraction (三分の一 = one third) is not minutes, checked where a numeral ends
static FRACTION_AT: LazyLock<Regex> = LazyLock::new(|| p("^分の[〇一二三四五六七八九十0-9０-９]"));
static HALF_HOUR: LazyLock<Regex> = LazyLock::new(|| p("(\\d+)時半"));
/// idioms whose numerals are not quantities (一度 = once, 一番 = most, 一人前 = full-fledged ...)
const IDIOMS: [&str; 31] = [
    "一時金",
    "何十",
    "も一日",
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
    "一時中断",
    "一時外出",
    "一時退院",
    "一時預かり",
    "五分五分",
    "九分九厘",
];
/// a bare 一時 before 、/は/の is "for a while / at one point" (いっとき), unless the text talks about
/// clock times (一時は空いていますが、二時は予約済み): decided before any numeral is converted
static ICHIJI: LazyLock<Regex> =
    LazyLock::new(|| p("(?<![〇一二三四五六七八九十百千0-9０-９])一時(?=[、,はの])"));
static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
    p("午前|午後|時半|[0-9０-９]+分|(?<![〇一二三四五六七八九十百千0-9０-９])(?:[〇二三四五六七八九十0-9０-９][〇一二三四五六七八九十0-9０-９]*|一[〇一二三四五六七八九十0-9０-９]+)時(?!間|期|的|代)")
});
/// 十分 (じゅうぶん) means "enough"; it is 10 minutes only after an hour (三時十分) or before a
/// duration/relative marker (十分間, 十分後, 十分ほど ...); 十分間に合う is "in good time", not "in 10 minutes"
static JUPPUN_AFTER: LazyLock<Regex> =
    LazyLock::new(|| p("^分(?:間(?!に合|にあ)|後|前|以内|ほど|くらい|ぐらい|程度|おき|ごと)"));
/// magi.336: a body temperature only (34-42 度): もう1度5分後に is "once more, 5 minutes later", not 1.5度
static TEMP_BU: LazyLock<Regex> = LazyLock::new(|| p("(?<![0-9])(3[4-9]|4[0-2])度(\\d)分"));
/// か: 時間を割かれる; 8割から is a share. Not a team's age limit: ユー23割と話題 (U-23, 割と = rather) became ユー230%
static WARI: LazyLock<Regex> =
    LazyLock::new(|| p("(?<![0-9]|[UuＵｕ][-‐－]?|ユー|アンダー)(\\d+)割(?![引増合り]|か(?!ら))"));
/// 3-10割, 3割～8割, 3から8割: both ends are shares ("3-100%" reads as almost nothing to all
/// of it); 3、4割, too
static WARI_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\d/:.,．，])(\\d|10)(割?)([-－‐–—−ー~～〜、]|から)(\\d|10)割(?![引増合り]|か(?!ら))")
});
/// magi.239: digits with 万 / 千 / 百 / 億 (4万5千円, 50万, 1億2000万) as one number, as Nepali writes it.
/// magi.485: a bare 千 / 百 is a unit only before 万 / 億 (2億5千万; 5万千葉 is 50000 and Chiba); a
/// kanji part after digits belongs to the number when it has a unit of its own (2億五千万) and
/// does not begin a word (3万八千代さん). magi.486: a bare 千 / 百 / 十 also before what is
/// counted (1万千円, 3百六十五日).
static MIXED: LazyLock<Regex> = LazyLock::new(|| {
    let amount = "[0-9０-９]+(?:[.．][0-9０-９]+)?";
    let kanji = "[一二三四五六七八九]";
    let counted = "(?=[円人名個枚本年日歳歩件回台冊食杯分])";
    p(&format!(
        "(?<![0-9０-９.,．])({amount}(?:[千百]?[億万]|[千百])\
         (?:{amount}(?:[千百]?[億万]|[千百十])\
         |(?:{kanji}?[十百千][億万]|{kanji}[億万十百千])(?![葉代鳥合貨屋里])(?:{kanji}{counted})?\
         |{kanji}?[千百十](?=[一二三四五六七八九千百十]*{counted})(?:{kanji}{counted})?)*\
         [0-9０-９]*)(?![0-9０-９])"
    ))
});

/// 一時 that means a period of time, rewritten to 一時期 (一時の keeps its 一時: a marker
/// that `to_digits` turns back).
pub fn ichiji_period(text: &str) -> String {
    if !text.contains("一時") || j::is_match(&CLOCK, text) {
        return text.to_string();
    }
    j::replace_all_with(&ICHIJI, text, |c| {
        let end = c.get(0).map_or(0, |m| m.end());
        if text[end..].starts_with('の') {
            "\u{E002}".to_string()
        } else {
            "一時期".to_string()
        }
    })
}

/// Kanji numerals before a counter into digits (三時半 -> 3時30分), 4万5千 as one number, and
/// values as the other language writes them (38度2分 -> 38.2度, 8割 -> 80%), so that the model
/// copies numbers instead of guessing them and the checks can compare them
/// (jane.text.KanjiNumber.toDigits).
pub fn to_digits(text: &str) -> String {
    let mut text = ichiji_period(text);
    let mut saved: Vec<&str> = Vec::new();
    for idiom in IDIOMS {
        if text.contains(idiom) {
            saved.push(idiom);
            text = text.replace(idiom, &format!("\u{E000}{}\u{E001}", saved.len() - 1));
        }
    }
    let mut converted = to_digits_raw(&mixed(&text));
    for (i, s) in saved.iter().enumerate() {
        converted = converted.replace(&format!("\u{E000}{i}\u{E001}"), s);
    }
    same_value(&converted.replace('\u{E002}', "一時"))
}

/// Devanagari and full-width digits as 0-9: Java's parseInt reads them, and `\d` finds them on Android.
fn plain_digits(n: &str) -> String {
    let plain = |c: char| match c {
        '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        _ => c,
    };
    n.chars().map(plain).collect()
}

/// 38度2分 -> 38.2度 (body temperature: 分 is a tenth of a degree; the model read it as
/// minutes, ३७ डिग्री २ मिनेट), 8割 -> 80%. 半年 stays (6か月 made आधा वर्ष look like a lost 6).
fn same_value(t: &str) -> String {
    let t = TEMP_BU.replace_all(t, "${1}.${2}度").into_owned();
    if !t.contains('割') {
        return t;
    }
    let t = j::replace_all_with(&WARI_RANGE, &t, |c| {
        let n = |i| plain_digits(group(c, i)).parse::<u32>().unwrap_or(0);
        let (a, b) = (n(1), n(4));
        let to = match group(c, 3) {
            // 2、3割 is about two or three; 居室1、8割 is a room and a share, 8割、10割 two shares
            "、" if b != a + 1 || !group(c, 2).is_empty() => {
                return c.get(0).map_or("", |m| m.as_str()).to_string();
            }
            "、" => "、",
            "から" => "%から",
            _ => "-",
        };
        format!("{}{to}{}%", a * 10, b * 10)
    });
    j::replace_all_with(&WARI, &t, |c| {
        match plain_digits(group(c, 1))
            .parse::<u64>()
            .ok()
            .and_then(|v| v.checked_mul(10))
        {
            Some(v) => format!("{v}%"),
            None => c.get(0).map_or("", |m| m.as_str()).to_string(),
        }
    })
}

/// A decimal number `m / 10^s` (BigDecimal in Java, for `mixed`).
#[derive(Clone, Copy)]
struct Dec {
    m: i128,
    s: u32,
}

impl Dec {
    const ZERO: Dec = Dec { m: 0, s: 0 };
    const ONE: Dec = Dec { m: 1, s: 0 };

    fn parse(t: &str) -> Option<Dec> {
        let (int, frac) = t.split_once('.').unwrap_or((t, ""));
        let mut m: i128 = 0;
        for c in int.chars().chain(frac.chars()) {
            m = m.checked_mul(10)?.checked_add(c.to_digit(10)? as i128)?;
        }
        Some(Dec {
            m,
            s: frac.len() as u32,
        })
    }

    fn scaled(self, s: u32) -> Option<i128> {
        self.m.checked_mul(10i128.checked_pow(s - self.s)?)
    }

    fn add(self, o: Dec) -> Option<Dec> {
        let s = self.s.max(o.s);
        Some(Dec {
            m: self.scaled(s)?.checked_add(o.scaled(s)?)?,
            s,
        })
    }

    fn mul(self, k: i128) -> Option<Dec> {
        Some(Dec {
            m: self.m.checked_mul(k)?,
            s: self.s,
        })
    }

    /// Plain digits without trailing zeros after the point (stripTrailingZeros().toPlainString()).
    fn plain(mut self) -> String {
        while self.s > 0 && self.m % 10 == 0 {
            self.m /= 10;
            self.s -= 1;
        }
        let d = self.m.to_string();
        if self.s == 0 {
            return d;
        }
        let d = format!("{d:0>w$}", w = self.s as usize + 1);
        let (a, b) = d.split_at(d.len() - self.s as usize);
        format!("{a}.{b}")
    }
}

/// magi.239: 4万5千円 read as 4 and 51000 (a right ४५,००० was rejected), 50万 as 50 against ५ लाख.
fn mixed(t: &str) -> String {
    if !t.contains(['万', '千', '百', '億']) {
        return t.to_string();
    }
    // 1億9,200万円 became 100000009,200万円, 3万2,000円 30002,000円: thousands commas next to 万 / 億 / 兆 go first
    static GROUPED: LazyLock<Regex> = LazyLock::new(|| {
        p("(?<![0-9０-９.,，．])[0-9]{1,3}(?:[,，][0-9]{3})+(?![0-9０-９,，])(?=[千百]?[万億兆])|(?<=[万億兆])[0-9]{1,3}(?:[,，][0-9]{3})+(?![0-9０-９,，．.])")
    });
    let grouped;
    let t = if t.contains([',', '，']) {
        grouped = j::replace_all_with(&GROUPED, t, |c| {
            c.get(0).map_or("", |m| m.as_str()).replace([',', '，'], "")
        });
        grouped.as_str()
    } else {
        t
    };
    j::replace_all_with(&MIXED, t, |c| {
        mixed_value(group(c, 1)).unwrap_or_else(|| c.get(0).map_or("", |m| m.as_str()).to_string())
    })
}

/// Large numbers for the model: 1500万円 written as 15000000円 came out ten or a hundred times
/// too large or too small (8 of 24 right in Nepali, 10 in Vietnamese; 24 and 24 in this form,
/// 2026-12-25). `converted` is `to_digits` of `original`. Long digits that count nothing (a
/// telephone number, 20261225) stay as they are. Not in the Android app, which has its own model.
pub fn large(original: &str, converted: &str) -> String {
    static LONG: LazyLock<Regex> = LazyLock::new(|| p("(?<![\\d.,/-])[1-9]\\d{5,15}(?![\\d.,/-])"));
    let original = j::nfkc(original);
    j::replace_all_with(&LONG, converted, |c| {
        let Some(m) = c.get(0) else {
            return String::new();
        };
        let same = m.as_str().to_string();
        let counts = converted[m.end()..].starts_with(['円', '人', '名', '個', '件', '本', '枚']);
        if original.contains(&same) && !counts {
            return same;
        }
        let Ok(n) = same.parse::<u64>() else {
            return same;
        };
        if n % 10_000 != 0 {
            // 1,234,567
            let mut out = String::new();
            for (i, d) in same.chars().enumerate() {
                if i > 0 && (same.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(d);
            }
            return out;
        }
        let parts = [
            (n / 1_000_000_000_000, '兆'),
            (n / 100_000_000 % 10_000, '億'),
            (n / 10_000 % 10_000, '万'),
        ];
        let some = parts.iter().filter(|p| p.0 > 0);
        some.map(|(n, unit)| format!("{n}{unit}")).collect()
    })
}

/// The value of 4万5千 / 1.5万 / 1億2000万 (None: too large).
fn mixed_value(g: &str) -> Option<String> {
    let (mut total, mut man, mut section) = (Dec::ZERO, Dec::ZERO, Dec::ZERO);
    let mut num = String::new();
    for c in g.chars() {
        let c = match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '．' => '.',
            '一'..='龠' if DIGITS.contains(c) => {
                let d = DIGITS.chars().position(|d| d == c).unwrap_or(0);
                char::from(b'0' + d as u8)
            }
            c => c,
        };
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let n = match (num.is_empty(), c) {
            (false, _) => Dec::parse(&num)?,
            (true, '万' | '億') => Dec::ZERO,
            (true, _) => Dec::ONE,
        };
        num.clear();
        match c {
            '十' => section = section.add(n.mul(10)?)?,
            '百' => section = section.add(n.mul(100)?)?,
            '千' => section = section.add(n.mul(1000)?)?,
            '万' => {
                man = man.add(section.add(n)?.mul(10_000)?)?;
                section = Dec::ZERO;
            }
            _ => {
                total = total.add(man.add(section)?.add(n)?.mul(100_000_000)?)?;
                (man, section) = (Dec::ZERO, Dec::ZERO);
            }
        }
    }
    if !num.is_empty() {
        section = section.add(Dec::parse(&num)?)?;
    }
    Some(total.add(man)?.add(section)?.plain())
}

fn to_digits_raw(text: &str) -> String {
    // magi.326: a kanji body temperature (三十七度五分): the degrees too, so that it becomes 37.5度 like digits
    let text = j::replace_all_with(&KANJI_TEMP, text, |c| {
        let k = group(c, 1);
        let v = parse(k);
        format!("{}度", if v < 0 { k.to_string() } else { v.to_string() })
    });
    let r = j::replace_all_with(&NUM_COUNTER, &text, |c| {
        let (start, end) = c.get(0).map_or((0, 0), |m| (m.start(), m.end()));
        let k = group(c, 1);
        let v = if is_quantity(&text, k, start, end) {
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
    // a bare 万 is not "10000" (万年筆, 万一): real amounts are written 一万
    if k == "万" || k == "億" || k == "兆" {
        return false;
    }
    // a bare 千 before 歳 / 才 is a given name (千歳), not an age of 1000
    if k == "千" && (text[end..].starts_with('歳') || text[end..].starts_with('才')) {
        return false;
    }
    // magi.326: a fraction (三分の一 = one third) is not minutes
    if j::is_match(&FRACTION_AT, &text[end..]) {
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
