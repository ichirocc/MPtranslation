//! Amounts in a picture whose digits were not read for certain. The Japanese reader takes the
//! zeros of a pixel font for a letter of their shape (100ml -> 1圓ml), and the model then
//! translated "2圓ml" as two yen: a wrong amount of what somebody drank. Such a number is read
//! again (`ui::ocr`); one that stays unread is translated as unknown, never as another number.

/// not in use for anything else today: money is written 円
const SURE: &str = "圓囗";
/// a zero only beside a digit and before a unit (2口 is two sips)
const PERHAPS: &str = "口ロ〇○OQD";
const UNKNOWN: &str = "（量は不明）";

/// The unit that begins at `i`, spaces before and inside it (m l) left out: its right form and
/// the place behind it.
fn unit(cs: &[char], i: usize) -> Option<(&'static str, usize)> {
    let next = |i: usize| (i..cs.len()).find(|&k| cs[k] != ' ');
    let a = next(i)?;
    let b = next(a + 1).filter(|b| b - a <= 2);
    let two = b.map(|b| (cs[a], cs[b]));
    let (name, end) = match two {
        // l read as a letter of its shape
        Some(('m', 'l' | 'L' | 'レ' | 'し' | 'リ' | '|' | '」' | '1' | 'I')) => ("ml", b? + 1),
        Some(('c', 'c')) => ("cc", b? + 1),
        Some(('m', 'g')) => ("mg", b? + 1),
        _ => match cs[a] {
            // the ml of a pixel font read as one kanji (125引を); 引く and 引き are words
            '引' if !cs.get(a + 1).is_some_and(|c| "くきいっかけこ".contains(*c)) => {
                ("ml", a + 1)
            }
            '㎖' => ("ml", a + 1),
            '㏄' => ("cc", a + 1),
            _ => return None,
        },
    };
    let ends = cs.get(end).is_none_or(|c| !c.is_ascii_alphanumeric());
    ends.then_some((name, end))
}

/// What stands before a number says that it is an amount: 飲み物：, 水分量：.
fn named(before: &str) -> bool {
    let t = before.trim_end();
    let name = t.trim_end_matches([':', '：', '.']);
    name.len() < t.len() && name.trim_end().ends_with(['量', '物', '分', '食', '汁'])
}

/// The numbers of `t` that were not read for certain: from, to (letters, the unit left out).
pub fn unsure(t: &str) -> Vec<(usize, usize)> {
    let cs: Vec<char> = t.chars().collect();
    let of = |i: usize| {
        cs[i].is_ascii_digit() || SURE.contains(cs[i]) || PERHAPS.contains(cs[i]) || cs[i] == ' '
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if !of(i) {
            i += 1;
            continue;
        }
        let mut from = i;
        while i < cs.len() && of(i) {
            i += 1;
        }
        let mut to = i;
        while from < to && cs[from] == ' ' {
            from += 1;
        }
        while to > from && cs[to - 1] == ' ' {
            to -= 1;
        }
        let own = &cs[from..to];
        let digit = own.iter().any(char::is_ascii_digit);
        let sure = own.iter().any(|c| SURE.contains(*c));
        let perhaps = digit && own.iter().any(|c| PERHAPS.contains(*c));
        // nobody writes down that 0 ml were drunk: 100cc lost its first digits
        let zero = own.iter().all(|c| matches!(c, '0' | ' ')) && digit;
        let part = from > 0 && ".:/：．".contains(cs[from - 1]) && from > 1;
        let of_time = part && cs[from - 2].is_ascii_digit();
        // 4/1ロ of a meal: a part of ten
        let share = part && cs[from - 1] == '/' && perhaps;
        let amount = unit(&cs, to).is_some();
        let label = perhaps && named(&cs[..from].iter().collect::<String>());
        if share || !of_time && (sure || label || (perhaps || zero) && amount) {
            out.push((from, to));
        }
    }
    out
}

/// `t` with `new` for the unsure number `was`: that number only, not the same digits inside
/// another one (the 0 of 10/10 before 水分0cc).
pub fn put(t: &str, was: &str, new: &str) -> Option<String> {
    let cs: Vec<char> = t.chars().collect();
    let own = |&(a, b): &(usize, usize)| cs[a..b].iter().collect::<String>() == was;
    let (from, to) = unsure(t).into_iter().find(own)?;
    let all = cs[..from].iter().copied().chain(new.chars());
    Some(all.chain(cs[to..].iter().copied()).collect())
}

/// A line of a picture as it is given to the model: a number that is not known for certain is
/// said to be unknown, the digits and the unit of the others stand together (2 0 0 m l).
pub fn to_translate(t: &str) -> String {
    let cs: Vec<char> = t.chars().collect();
    let bad = unsure(t);
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if let Some(&(_, to)) = bad.iter().find(|b| b.0 == i) {
            out.push_str(UNKNOWN);
            i = unit(&cs, to).map_or(to, |u| u.1);
            continue;
        }
        if !cs[i].is_ascii_digit() {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        // digits with one space between them, before a unit or after 量： and 物：
        let mut to = i;
        let mut n = String::new();
        while to < cs.len() {
            if cs[to].is_ascii_digit() {
                n.push(cs[to]);
            } else if cs[to] != ' ' || !cs.get(to + 1).is_some_and(char::is_ascii_digit) {
                break;
            }
            to += 1;
        }
        let named = named(&out);
        let u = unit(&cs, to);
        if u.is_some() || named {
            out.push_str(&n);
        } else {
            out.extend(&cs[i..to]);
        }
        if let Some((name, end)) = u {
            out.push_str(name);
            to = end;
        }
        i = to;
    }
    out
}

/// The digits of an unsure number that no second reading helped with: in all pictures measured
/// one 圓 stood for two zeros side by side (2圓 for 200) and ロ for one. Not where its first
/// digit is missing (ロ圓, 0). The user is asked to look at it all the same.
pub fn by_shape(was: &str) -> Option<String> {
    let t: String = was.chars().filter(|c| *c != ' ').collect();
    let first = t.chars().next()?;
    if !('1'..='9').contains(&first) || t.contains(['Q', 'D']) {
        return None;
    }
    let t = t.replace(['圓', '囗'], "00");
    let t = t.replace(|c| PERHAPS.contains(c), "0");
    (t.len() <= 4).then_some(t)
}

/// The finer reader writes two zeros side by side as one now and then (200ml -> 20ml), or loses
/// the last (180 -> 18). Where Windows read the same digits with a zero more, that is taken.
/// `t`: the finer reading, `windows`: the other of the same place. The new text and what to
/// show the user of each number; None where nothing changes.
pub fn lost_zeros(t: &str, windows: &str) -> Option<(String, Vec<String>)> {
    let of = |c: char| c.is_ascii_digit() || SURE.contains(c) || PERHAPS.contains(c) || c == ' ';
    let there: Vec<String> = windows
        .split(|c| !of(c))
        .filter(|n| n.contains(|c: char| c.is_ascii_digit()))
        .filter_map(by_shape)
        .collect();
    let cs: Vec<char> = t.chars().collect();
    let (mut out, mut shown) = (String::new(), Vec::new());
    let mut i = 0;
    while i < cs.len() {
        let to = (i..cs.len()).find(|&k| !cs[k].is_ascii_digit());
        let to = to.unwrap_or(cs.len());
        if to == i {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        let own: String = cs[i..to].iter().collect();
        let amount = unit(&cs, to).is_some() || cs.get(to) == Some(&'m') || named(&out);
        let more = format!("{own}0");
        // (a 0 behind a space is its own last digit: 18 0)
        let whole = !(cs.get(to) == Some(&' ') && cs.get(to + 1) == Some(&'0'));
        if amount && whole && own.len() >= 2 && !there.contains(&own) && there.contains(&more) {
            shown.push(format!("{more}か{own}"));
            out.push_str(&more);
        } else {
            out.push_str(&own);
        }
        i = to;
    }
    (!shown.is_empty()).then_some((out, shown))
}

/// Where the letters `from..to` of a printed line stand, as shares of its width: a digit is
/// half as wide as a kanji; the reader's own spaces take no room.
pub fn place(t: &str, from: usize, to: usize) -> (f32, f32) {
    let wide = |c: char| match c {
        ' ' => 0.0,
        c if c.is_ascii() => 1.0,
        _ => 2.0,
    };
    let sum = |n: usize| t.chars().take(n).map(wide).sum::<f32>();
    let all = sum(usize::MAX).max(1.0);
    (sum(from) / all, sum(to) / all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_that_was_not_read_is_unknown() {
        for (t, want) in [
            ("水分1圓c c", "水分（量は不明）"),
            ("飲み物: 1圓、汁: 10/10", "飲み物: （量は不明）、汁: 10/10"),
            ("飲み物ロ圓、汁", "飲み物（量は不明）、汁"),
            ("麦茶2圓mlとプリン", "麦茶（量は不明）とプリン"),
            ("麦茶2ロ0mlとプリン", "麦茶（量は不明）とプリン"),
            ("水分0c c", "水分（量は不明）"),
            ("飲み物: 1 8 ロ、汁", "飲み物: （量は不明）、汁"),
            ("汁: 4/1ロ お茶", "汁: 4/（量は不明） お茶"),
        ] {
            assert_eq!(to_translate(t), want, "{t}");
        }
    }

    #[test]
    fn what_was_read_stays() {
        for (t, want) in [
            ("麦茶2 0 0 m lとプリン", "麦茶200mlとプリン"),
            ("ジュース1 25mレを飲む", "ジュース125mlを飲む"),
            ("ジュース125引を飲む", "ジュース125mlを飲む"),
            ("飲み物: 1 80、汁 : 10/10", "飲み物: 180、汁 : 10/10"),
            ("ビタミン2 0 0 mg開始", "ビタミン200mg開始"),
        ] {
            assert_eq!(to_translate(t), want, "{t}");
        }
        for t in [
            "お茶を2口飲まれる",
            "お茶200mlを飲まれる",
            "12/24 8:30 体温 36.8",
            "3 5 7号室",
            "10分程で帰られる",
            "10引くと5になる",
            "500円をお預かりする",
            "窓口で1回",
            "10:圓",
            "尿 180m",
            "5 mgを1錠",
        ] {
            let want = t.replace("5 mg", "5mg");
            assert_eq!(to_translate(t), want, "{t}");
        }
    }

    #[test]
    fn only_the_unsure_number_is_replaced() {
        for (t, was, new, want) in [
            (
                "10:30 汁10/10 水分0cc",
                "0",
                "100",
                "10:30 汁10/10 水分100cc",
            ),
            ("2圓mlと12圓ml", "12圓", "1200", "2圓mlと1200ml"),
        ] {
            assert_eq!(put(t, was, new).as_deref(), Some(want), "{t}");
        }
        assert_eq!(put("10:30 200ml", "0", "100"), None);
    }

    #[test]
    fn zeros_known_by_their_shape() {
        for (was, want) in [
            ("2圓", "200"),
            ("1 8 ロ", "180"),
            ("1ロ", "10"),
            ("12圓", "1200"),
        ] {
            assert_eq!(by_shape(was).as_deref(), Some(want), "{was}");
        }
        for was in ["ロ圓", "0", "圓", "0圓", "1圓圓"] {
            assert_eq!(by_shape(was), None, "{was}");
        }
    }

    #[test]
    fn a_zero_lost_by_the_finer_reader() {
        let new = |t: &str, w: &str| lost_zeros(t, w).map(|n| n.0);
        for (t, windows, want) in [
            ("麦茶20 mlとゼリー", "麦茶2圓とゼリー", "麦茶200 mlとゼリー"),
            (
                "飲み物：18、汁：10/10",
                "飲み物: 1 8 ロ、汁: 1 0/1 0",
                "飲み物：180、汁：10/10",
            ),
            ("水分量：20", "水分量: 200", "水分量：200"),
        ] {
            assert_eq!(new(t, windows).as_deref(), Some(want), "{t}");
        }
        for (t, windows) in [
            ("麦茶20mlとゼリー", "麦茶2 0mlとゼリー"),
            ("飲み物：18 0、汁", "飲み物: 180、汁"),
            ("体温 36 午前10時", "体温360 午前100時"),
            ("麦茶200ml", "麦茶2圓ml"),
            ("麦茶25ml、水20ml", "麦茶20ml、水25ml"),
        ] {
            assert_eq!(new(t, windows), None, "{t}");
        }
    }

    #[test]
    fn the_place_of_a_number() {
        let (a, b) = place("水分1圓c c", 2, 4);
        assert!((a - 4.0 / 9.0).abs() < 0.01 && (b - 7.0 / 9.0).abs() < 0.01);
    }
}
