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

#[cfg(test)]
mod tests {
    use super::as_digits;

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
