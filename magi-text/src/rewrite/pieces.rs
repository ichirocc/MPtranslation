//! How many of a thing, said after it (औषधि दुईवटा दिनुहोस्): the public model read the count as
//! days or times (この薬を2日分ください). With the count as digits it is read as pieces, one
//! medicine only with थान, and with how often a day as "twice a day, two at a time"
//! (measured with 60 sentences, 2026-12-25). Only for the model: the conversation keeps what
//! was said. The Android app does so only for
//! a translation that came out wrong (`check/pieces.rs`), as its own model reads most of them right.
use crate::check::jregex::{self as j, group, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

const COUNT: &str = "(एउटा|दुईटा|दुइटा|दुईवटा|दुइवटा|तीनटा|तीनवटा|चारवटा|पाँचवटा)";
const MEDICINE: &str = "औषधि|औषधी|दबाई|दवाई|दवा|ट्याब्लेट|क्याप्सुल|सिटामोल";
const OFTEN: &str = "दिन(?:को|मा) (\\S+ (?:पटक|चोटि|चोटी|पल्ट))";
const NO_LETTER: &str = "(?<![\\u0900-\\u0963\\u0966-\\u097F])";

/// the thing, then the count and what is done with it
static AFTER: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!("{NO_LETTER}([\\u0900-\\u0963\\u0966-\\u097F]{{2,}}) {COUNT}(?= (?:मात्रै? )?(?:खाना |खाजा |दिनु|दिए|दिएँ|दिन्छ|दिने|खानु|खाए|खान्छ|खाने|खुवाउ|खुवाए|लिनु|लिए|ल्याउ|ल्याए|बाँकी|चाहि|राख))"))
});
/// not a thing: a person (आमालाई), a place, a time
static NO_THING: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:लाई|ले|मा|बाट|को|का|की|र|पनि)$|^(?:पटक|चोटि|चोटी|पल्ट|खाना|यो|त्यो|यी|ती|अर्को|फेरि|अब|आज|भोलि|हिजो|बिहान|दिउँसो|बेलुका|राति)$")
});
static A_MEDICINE: LazyLock<Regex> = LazyLock::new(|| p(&format!("^(?:{MEDICINE})$")));
static THEN_OFTEN: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{NO_LETTER}({MEDICINE}) {COUNT} {OFTEN}(?= )(?: (?=खाना |खाजा ))?"
    ))
});
static OFTEN_THEN: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{NO_LETTER}({MEDICINE}) {OFTEN} {COUNT}(?= )(?: (?=खाना |खाजा ))?"
    ))
});

fn digit(word: &str) -> u32 {
    match word.chars().next() {
        Some('ए') => 1,
        Some('द') => 2,
        Some('त') => 3,
        Some('च') => 4,
        _ => 5,
    }
}

pub fn as_digits(s: &str) -> String {
    let each = |medicine: &str, often: &str, count: &str| {
        // "औषधि दिनको" alone was read as the day of the medicine
        format!("{medicine} दैनिक {often}, एक पटकमा {} वटा", digit(count))
    };
    let each = |all: &str, medicine: &str, often: &str, count: &str| {
        // खाना खाएपछि after it: a pause, or the count is read as meals
        let end = if all.ends_with(' ') { ", " } else { "" };
        each(medicine, often, count) + end
    };
    let s = j::replace_all_with(&THEN_OFTEN, s, |c| {
        each(group(c, 0), group(c, 1), group(c, 3), group(c, 2))
    });
    let s = j::replace_all_with(&OFTEN_THEN, &s, |c| {
        each(group(c, 0), group(c, 1), group(c, 2), group(c, 3))
    });
    j::replace_all_with(&AFTER, &s, |c| {
        let thing = group(c, 1);
        if j::is_match(&NO_THING, thing) {
            return group(c, 0).to_string();
        }
        let n = digit(group(c, 2));
        let one = n == 1 && j::is_match(&A_MEDICINE, thing);
        format!("{thing} {n} {}", if one { "थान" } else { "वटा" })
    })
}

/// a count in words or digits, and the verbs it was read as days before
const ANY_COUNT: &str = "(एउटा|दुईटा|दुइटा|दुईवटा|दुइवटा|तीनटा|तीनवटा|चारवटा|पाँचवटा|(?:एक|दुई|दुइ|तीन|चार|पाँच) वटा|[1-9१-९] ?(?:वटा|ओटा|थान))";
const GIVE: &str = "(?= (?:मात्रै? )?(?:दिनु|दिए|दिएँ|दिन्छ|दिने))";
const TAKE: &str = "(?= (?:मात्रै? )?(?:दिनु|दिए|दिएँ|दिन्छ|दिने|खानु|खाए|खान्छ|खाने|खुवाउ|खुवाए))";
/// to whom and when: what may stand between a medicine and its count
const WHEN: &str = "((?:(?:[\\u0900-\\u0963]+लाई|आज|भोलि|अब|फेरि|बिहान|दिउँसो|बेलुका|बेलुकी|साँझ|राति|र|(?:खाना|खाजा) (?:खाएपछि|खाएर|खानुअघि|खानु अघि)|सुत्नुअघि|सुत्नु अघि|सुत्ने बेला) ){1,5})";

/// यो दुईवटा दिनुहोस्, आमालाई दुईवटा दिनुहोस्: a count with no name of the thing
static NAMELESS: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "((?:^|[।?!,] ?)(?:यो |त्यो )?|(?:लाई|को|मा|पछि|बिहान|दिउँसो|बेलुका|राति|अब|फेरि|आज) (?:यो |त्यो )?){ANY_COUNT}{GIVE}"
    ))
});
static MEDICINE_SAID: LazyLock<Regex> = LazyLock::new(|| p(MEDICINE));
static FAR: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{NO_LETTER}((?:(?:यो|त्यो) )?(?:{MEDICINE})) {WHEN}{ANY_COUNT}{TAKE}"
    ))
});
static FAR_TWICE: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{NO_LETTER}((?:(?:यो|त्यो) )?(?:{MEDICINE})) {WHEN}{ANY_COUNT}(,| र|, र) {WHEN}{ANY_COUNT}{TAKE}"
    ))
});
static A_DAY: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{NO_LETTER}({MEDICINE}) दिन(?:को|मा) {ANY_COUNT}{TAKE}"
    ))
});

fn value(count: &str) -> u32 {
    let c = count.chars().next().unwrap_or('1');
    match "०१२३४५६७८९".chars().position(|x| x == c) {
        Some(n) => n as u32,
        None => c.to_digit(10).unwrap_or_else(|| digit(count)),
    }
}

fn tablets(count: &str) -> String {
    let n = value(count);
    format!("{n} {}", if n == 1 { "थान" } else { "वटा" })
}

/// What the model reads for a count far from its medicine (यो औषधि आमालाई दुईवटा दिनुहोस्:
/// "two days", "twice"), which goes next to it, and for a count with no name of the thing
/// (यो दुईवटा दिनुहोस्: "two days"), which gets सामान, "thing". Measured with 250 sentences,
/// 2026-12-26. `unnamed` takes the word out of the Japanese again.
pub fn for_model(s: &str) -> String {
    if j::is_match(&MEDICINE_SAID, s) {
        let s = j::replace_all_with(&FAR_TWICE, s, |c| {
            let (med, one, two) = (group(c, 1), group(c, 3), group(c, 6));
            let (when, and, then) = (group(c, 2), group(c, 4), group(c, 5));
            format!(
                "{when}{med} {}{and} {then}{med} {}",
                tablets(one),
                tablets(two)
            )
        });
        let s = j::replace_all_with(&FAR, &s, |c| {
            format!("{}{} {}", group(c, 2), group(c, 1), tablets(group(c, 3)))
        });
        return j::replace_all_with(&A_DAY, &s, |c| {
            format!("{} दिनमा {}", group(c, 1), tablets(group(c, 2)))
        });
    }
    j::replace_all_with(&NAMELESS, s, |c| {
        format!("{}{} वटा सामान", group(c, 1), value(group(c, 2)))
    })
}

const JA_COUNT: &str = "(?:[0-9０-９]{1,2}|[一二三四五六七八九])[つ個点]";
static THIS_THING: LazyLock<Regex> = LazyLock::new(|| p("([こそあ])の(?:品物|物)(?=[をは])"));
static THING_THEN: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "(?:品物|(?<![\\p{{Han}}べみりきいけせ])物)を(?={JA_COUNT})"
    ))
});
static THEN_THING: LazyLock<Regex> =
    LazyLock::new(|| p(&format!("({JA_COUNT}(?:だけ)?)の?(?:品物|物)を")));

/// The Japanese without the 品物 that only `for_model` said.
pub fn unnamed(src: &str, ja: &str) -> String {
    if src.contains("सामान") || !for_model(src).contains("सामान") {
        return ja.to_string();
    }
    let s = j::replace_all_with(&THIS_THING, ja, |c| format!("{}れ", group(c, 1)));
    let s = j::replace_all_with(&THING_THEN, &s, |_| String::new());
    j::replace_all_with(&THEN_THING, &s, |c| group(c, 1).to_string())
}

#[cfg(test)]
mod tests {
    use super::{as_digits, for_model, unnamed};

    #[test]
    fn a_count_far_from_its_thing_or_without_one() {
        for (said, read) in [
            ("यो दुईवटा दिनुहोस्।", "यो 2 वटा सामान दिनुहोस्।"),
            ("२ वटा मात्र दिनुहोस्।", "2 वटा सामान मात्र दिनुहोस्।"),
            ("आमालाई एउटा दिनुहोस्।", "आमालाई 1 वटा सामान दिनुहोस्।"),
            (
                "यो औषधि आमालाई बिहान एउटा दिनुहोस्।",
                "आमालाई बिहान यो औषधि 1 थान दिनुहोस्।",
            ),
            (
                "औषधि बिहान र बेलुका दुई वटा खानुहोस्।",
                "बिहान र बेलुका औषधि 2 वटा खानुहोस्।",
            ),
            (
                "औषधि बिहान दुईवटा, बेलुका एउटा दिनुहोस्।",
                "बिहान औषधि 2 वटा, बेलुका औषधि 1 थान दिनुहोस्।",
            ),
            ("औषधि दिनको तीनवटा दिनुहोस्।", "औषधि दिनमा 3 वटा दिनुहोस्।"),
            // the thing is named, or the count is read right
            ("बिस्कुट 2 वटा दिनुहोस्।", "बिस्कुट 2 वटा दिनुहोस्।"),
            ("दुईवटा बिस्कुट दिनुहोस्।", "दुईवटा बिस्कुट दिनुहोस्।"),
            ("यो औषधि 2 वटा दिनुहोस्।", "यो औषधि 2 वटा दिनुहोस्।"),
            ("दुईवटा खानुहोस्।", "दुईवटा खानुहोस्।"),
            ("12 वटा दिनुहोस्।", "12 वटा दिनुहोस्।"),
            ("दुई दिन दिनुहोस्।", "दुई दिन दिनुहोस्।"),
        ] {
            assert_eq!(for_model(said), read);
        }
        for (src, ja, want) in [
            (
                "आमालाई दुईवटा दिनुहोस्।",
                "母に品物を2個ください。",
                "母に2個ください。",
            ),
            ("दुईवटा दिनुहोस्।", "2つの品物をください。", "2つください。"),
            (
                "यो एउटा दिनुहोस्।",
                "この品物を1個ください。",
                "これを1個ください。",
            ),
            (
                "एउटा मात्र दिनुहोस्।",
                "1個だけ品物をください。",
                "1個だけください。",
            ),
            (
                "दुईवटा सामान दिनुहोस्।",
                "品物を2個ください。",
                "品物を2個ください。",
            ),
            (
                "बिस्कुट 2 वटा दिनुहोस्।",
                "食べ物を2個ください。",
                "食べ物を2個ください。",
            ),
            (
                "आमालाई दुईवटा दिनुहोस्।",
                "母に食べ物を2個ください。",
                "母に食べ物を2個ください。",
            ),
        ] {
            assert_eq!(unnamed(src, ja), want);
        }
    }

    #[test]
    fn a_count_after_the_thing() {
        for (said, read) in [
            ("यो औषधि एउटा दिनुहोस्।", "यो औषधि 1 थान दिनुहोस्।"),
            ("यो औषधि दुईवटा मात्र दिनुहोस्।", "यो औषधि 2 वटा मात्र दिनुहोस्।"),
            ("बिस्कुट एउटा दिनुहोस्।", "बिस्कुट 1 वटा दिनुहोस्।"),
            (
                "औषधि दुईवटा दिनको तीन पटक दिनुहोस्।",
                "औषधि दैनिक तीन पटक, एक पटकमा 2 वटा दिनुहोस्।",
            ),
            (
                "औषधि दिनको तीन पटक दुईवटा दिनुहोस्।",
                "औषधि दैनिक तीन पटक, एक पटकमा 2 वटा दिनुहोस्।",
            ),
            // read right as it is, or not a count of the thing
            ("एउटा औषधि दिनुहोस्।", "एउटा औषधि दिनुहोस्।"),
            ("आमालाई एउटा दिनुहोस्।", "आमालाई एउटा दिनुहोस्।"),
            ("यो एउटा दिनुहोस्।", "यो एउटा दिनुहोस्।"),
            ("बिहान एउटा खानुहोस्।", "बिहान एउटा खानुहोस्।"),
            ("कुरा एउटा भन्नुहोस्।", "कुरा एउटा भन्नुहोस्।"),
        ] {
            assert_eq!(as_digits(said), read);
        }
    }
}
