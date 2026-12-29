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
    fn the_place_of_a_number() {
        let (a, b) = place("水分1圓c c", 2, 4);
        assert!((a - 4.0 / 9.0).abs() < 0.01 && (b - 7.0 / 9.0).abs() < 0.01);
    }
}
