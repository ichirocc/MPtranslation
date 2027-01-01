//! Decimals, "two or three" and blood pressures in kanji as digits, before the kanji numbers are
//! read (JaAmounts). In words the model made another amount of them (made-up sentences,
//! 2026-12-31): 二点五ミリグラム "2 tablets of 5 mg", 四五日前 "45 days ago", 二三百ミリリットル
//! "2300 ml", 血圧は九十の六十 "960". Only what has one reading: 血圧は百五十 is 150.

use crate::check::jregex as j;
use crate::check::numbers;
use crate::rewrite::tables;
use fancy_regex::{Captures, Regex};
use std::sync::LazyLock;

struct Table {
    decimal: Regex,
    decimal_value: Regex,
    point_only: Regex,
    fever: Regex,
    fever_short: Regex,
    fever_whole: Regex,
    half: Regex,
    pair_bare: Regex,
    pair_teens: Regex,
    pair_times: Regex,
    two_tens: Regex,
    nine_ten: Regex,
    litre: Regex,
    pressure: Regex,
    pressure_run: Regex,
    counted: Regex,
    measured: Regex,
    room: Regex,
}

static T: LazyLock<Table> = LazyLock::new(|| {
    let of = |name: &str| tables::pattern(&format!("JaAmounts.{name}"));
    Table {
        decimal: of("DECIMAL"),
        decimal_value: of("DECIMAL_VALUE"),
        point_only: of("POINT_ONLY"),
        fever: of("FEVER"),
        fever_short: of("FEVER_SHORT"),
        fever_whole: of("FEVER_WHOLE"),
        half: of("HALF"),
        pair_bare: of("PAIR_BARE"),
        pair_teens: of("PAIR_TEENS"),
        pair_times: of("PAIR_TIMES"),
        two_tens: of("TWO_TENS"),
        nine_ten: of("NINE_TEN"),
        litre: of("LITRE"),
        pressure: of("PRESSURE"),
        pressure_run: of("PRESSURE_RUN"),
        counted: of("COUNTED"),
        measured: of("MEASURED"),
        room: of("ROOM"),
    }
});

/// JaAmounts.toDigits
pub fn to_digits(text: &str) -> String {
    let t = j::replace_all_with(&T.decimal, text, decimal);
    let t = j::replace_all_with(&T.decimal_value, &t, decimal);
    let t = j::replace_all_with(&T.point_only, &t, |c| format!("0.{}", each(j::group(c, 1))));
    let t = j::replace_all_with(&T.fever, &t, |c| {
        let tenths = match c.get(3) {
            Some(_) => "5".to_string(),
            None => each(j::group(c, 2)),
        };
        format!("{}.{tenths}度", each(j::group(c, 1)))
    });
    let mut t = t;
    for _ in 0..4 {
        if !j::is_match(&T.fever_short, &t) {
            break;
        }
        t = j::replace_all_with(&T.fever_short, &t, |c| {
            let (degrees, tenths) = (each(j::group(c, 2)), each(j::group(c, 3)));
            format!("{}3{degrees}.{tenths}度", j::group(c, 1))
        });
    }
    let t = j::replace_all_with(&T.fever_whole, &t, |c| {
        format!("{}度", each(j::group(c, 1)))
    });
    let t = j::replace_all_with(&T.pair_bare, &t, |c| pair(j::group(c, 1), 0, 1));
    let t = j::replace_all_with(&T.pair_teens, &t, |c| {
        let tens = j::group(c, 1).chars().next().map_or(1, digit);
        pair(j::group(c, 2), 10 * tens, 1)
    });
    let t = j::replace_all_with(&T.pair_times, &t, |c| {
        let times = match j::group(c, 2) {
            "十" => 10,
            "百" => 100,
            _ => 1000,
        };
        pair(j::group(c, 1), 0, times)
    });
    let t = j::replace_all_with(&T.two_tens, &t, |c| {
        let (a, b) = (
            numbers::parse(j::group(c, 1)),
            numbers::parse(j::group(c, 2)),
        );
        if matches!(b - a, 1 | 5 | 10) {
            format!("{a}〜{b}")
        } else {
            j::group(c, 0).to_string()
        }
    });
    let t = j::replace(&T.nine_ten, &t, "9〜10", 0);
    let t = j::replace_all_with(&T.litre, &t, |c| {
        let hundreds = match j::group(c, 2) {
            "" => "1".to_string(),
            h => each(h),
        };
        format!("{}.{hundreds}リットル", each(j::group(c, 1)))
    });
    let t = j::replace_all_with(&T.half, &t, |c| {
        format!("{}.5{}", each(j::group(c, 1)), j::group(c, 2))
    });
    let t = if t.contains("血圧") {
        let t = j::replace_all_with(&T.pressure, &t, pressure);
        j::replace_all_with(&T.pressure_run, &t, pressure)
    } else {
        t
    };
    // 百五歳 came out as 15, 二百四号室 as 24
    let t = j::replace_all_with(&T.counted, &t, |c| whole(j::group(c, 1)));
    let t = j::replace_all_with(&T.measured, &t, |c| whole(j::group(c, 1)));
    j::replace_all_with(&T.room, &t, |c| each(j::group(c, 1)))
}

/// 四五, 四、五: 4〜5, each with `tens` before it or `times` after it
fn pair(two: &str, tens: u32, times: u32) -> String {
    let a = tens + two.chars().next().map_or(0, digit);
    format!("{}〜{}", a * times, (a + 1) * times)
}

fn decimal(c: &Captures<str>) -> String {
    let (whole, part) = (whole(j::group(c, 1)), each(j::group(c, 3)));
    // 二・三錠: two or three
    let next =
        |d: &str| d.len() == 1 && part.len() == 1 && part.as_bytes()[0] == d.as_bytes()[0] + 1;
    if j::group(c, 2) == "・" && next(&whole) {
        return j::group(c, 0).to_string();
    }
    format!("{whole}.{part}")
}

fn pressure(c: &Captures<str>) -> String {
    let of = |g: usize| whole(j::group(c, g)).parse::<i64>().unwrap_or(0);
    let (a, b) = (of(1), of(2));
    if (60..=260).contains(&a) && (30..=130).contains(&b) && a - b >= 15 {
        format!("{a}/{b}")
    } else {
        j::group(c, 0).to_string()
    }
}

fn digit(c: char) -> u32 {
    match c {
        '零' => 0,
        '０'..='９' => c as u32 - '０' as u32,
        '0'..='9' => c as u32 - '0' as u32,
        _ => "〇一二三四五六七八九"
            .chars()
            .position(|k| k == c)
            .unwrap_or(0) as u32,
    }
}

/// Digit by digit: 二五 25, 〇五 05
fn each(s: &str) -> String {
    s.chars().map(|c| digit(c).to_string()).collect()
}

/// 十二 12, 百二十五 125, 三七 37, ゼロ 0
fn whole(s: &str) -> String {
    if s == "ゼロ" || s == "れい" {
        "0".to_string()
    } else if s.contains(['十', '百', '千']) {
        numbers::parse(s).to_string()
    } else {
        each(s)
    }
}

#[cfg(test)]
mod tests {
    /// Every plain number stays as it was said (九十錠 was read as "9 or 10 tablets").
    #[test]
    fn plain_numbers_stay() {
        for n in 1..1000u32 {
            let mut said = String::new();
            for (place, name) in [(100, "百"), (10, "十"), (1, "")] {
                let d = n / place % 10;
                if d > 1 || (d == 1 && place == 1) {
                    said.extend("〇一二三四五六七八九".chars().nth(d as usize));
                }
                if d > 0 {
                    said += name;
                }
            }
            for unit in ["錠", "分", "日間", "回", "ミリグラム", "単位", "度", "歳"] {
                let text = format!("薬は{said}{unit}です。");
                let got = super::to_digits(&text);
                assert!(
                    got == text || got == format!("薬は{n}{unit}です。"),
                    "{text} -> {got}"
                );
            }
        }
    }
}
