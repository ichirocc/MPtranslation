//! How many of a thing, said after it (यो औषधि दुईवटा दिनुहोस्: "give two of this medicine"),
//! came out as days or times (この薬を2日分ください): seen here (jane/NePieces.java, magi.514).
//! `rewrite/pieces.rs` writes the count as digits for the model beforehand.
use super::jregex::{self as j, group, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

const BEFORE: &str = "(?<![\\u0900-\\u0963\\u0966-\\u097F])";

static SAID: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!("{BEFORE}(?:(एउटा|दुईटा|दुइटा|दुईवटा|दुइवटा|तीनटा|तीनवटा|चारवटा|पाँचवटा|(?:एक|दुई|दुइ|तीन|चार|पाँच) वटा)|([1-9१-९]) ?(?:वटा|ओटा|थान|चक्की))(?![\\u0900-\\u0963\\u0966-\\u097F])"))
});
/// एउटा is "a" as well: one piece only of a medicine
static DOSE: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{BEFORE}(?:औषधि|औषधी|दबाई|दवाई|दवा|ट्याब्लेट|क्याप्सुल|सिटामोल|चक्की|गोली)"
    ))
});
/// a day or a time is spoken of in the Nepali too (दिनुहोस् "give" is no दिन)
static TIME: LazyLock<Regex> = LazyLock::new(|| {
    p("दिन(?!ु|े|्|छ|होस)|पटक|चोटि|चोटी|पल्ट|हप्ता|महिना|महीना|गते|तारिख|खुराक|मात्रा|छाक|रोज|सधैं|सधैँ|हरेक|प्रति|दैनिक")
});
static DAYS_OR_TIMES: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![0-9０-９一二三四五六七八九十月第])([1-9１-９一二三四五六七八九])(?:日|回)(?!目)")
});
/// every so many days, or for so many days: also beside a real "once a day"
static EVERY_DAYS: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![0-9０-９一二三四五六七八九十月第])([2-9２-９二三四五六七八九])日(?:に|おき|ごと|毎|分)")
});
static DAYS_SAID: LazyLock<Regex> =
    LazyLock::new(|| p("([1-9१-९]|दुई|दुइ|तीन|चार|पाँच|छ|सात|आठ|नौ)\\s*दिन(?!ु|े|्|छ|होस)"));

/// A number of one digit, or the word that begins so.
fn number(word: &str) -> u32 {
    let c = word.chars().next().unwrap_or('0');
    let of = |all: &str| all.chars().position(|x| x == c).map(|i| i as u32);
    match word {
        _ if word.starts_with('ए') => 1,
        _ if word.starts_with('द') => 2,
        _ if word.starts_with('त') => 3,
        _ if word.starts_with('च') => 4,
        _ if word.starts_with('प') => 5,
        "छ" => 6,
        "सात" => 7,
        "आठ" => 8,
        "नौ" => 9,
        _ => of("०१२३४५६७८९")
            .or_else(|| of("０１２３４５６７８９"))
            .or_else(|| of("〇一二三四五六七八九"))
            .or_else(|| c.to_digit(10))
            .unwrap_or(0),
    }
}

/// The count that became days or times in the Japanese.
pub fn lost(ne: &str, ja: &str) -> Option<String> {
    let src = j::nfc(ne);
    let mut said: Vec<u32> = SAID
        .captures_iter(src.as_str())
        .flatten()
        .map(|c| {
            number(if c.get(1).is_some() {
                group(&c, 1)
            } else {
                group(&c, 2)
            })
        })
        .collect();
    if said.is_empty() {
        return None;
    }
    if !j::is_match(&DOSE, &src) {
        said.retain(|n| *n != 1);
    }
    for c in DAYS_SAID.captures_iter(src.as_str()).flatten() {
        let day = number(group(&c, 1));
        said.retain(|n| *n != day);
    }
    let out = if j::is_match(&TIME, &src) {
        &EVERY_DAYS
    } else {
        &DAYS_OR_TIMES
    };
    let found = out
        .captures_iter(ja)
        .flatten()
        .map(|c| number(group(&c, 1)))
        .find(|n| said.contains(n));
    found.map(|n| n.to_string())
}
