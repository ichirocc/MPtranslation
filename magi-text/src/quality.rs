//! How good a translation candidate is (QualityScorer.java): the back-translation against the source by
//! chrF, less for numbers, terms, script and register that went wrong. The numbers are the Java's, bit by bit.
use crate::check::jregex::{self as j, p};
use crate::check::{contains_term_loose, numbers};
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// characters; good for both Japanese and Devanagari
const CHRF_N: usize = 4;
const BETA: f64 = 2.0;
static STRIP: LazyLock<Regex> = LazyLock::new(|| p("[\\s。、！？!?,.।]"));
static LATIN_WORD: LazyLock<Regex> = LazyLock::new(|| p("[A-Za-z][A-Za-z0-9\\-]*"));
static LETTER: LazyLock<Regex> = LazyLock::new(|| p("\\p{L}"));
static POLITE_JA: LazyLock<Regex> =
    LazyLock::new(|| p("(です|ます|ました|ません|でした|ください|ございます|いただ)"));
static INFORMAL_NE: LazyLock<Regex> =
    LazyLock::new(|| p("(^|[\\s,।])(तिमी|तिमीलाई|तिम्रो|तँ|तेरो|तँलाई)(?=$|[\\s,।?])"));

fn strip(s: &str) -> String {
    j::replace(&STRIP, &j::nfc(s), "", 0)
}

fn ngrams(s: &[char], n: usize) -> HashMap<&[char], usize> {
    let mut counts = HashMap::new();
    for g in s.windows(n) {
        *counts.entry(g).or_insert(0) += 1;
    }
    counts
}

/// QualityScorer.chrF: character n-grams of `hypothesis` found in `reference`, recall counting double.
pub fn chrf(hypothesis: &str, reference: &str) -> f64 {
    let (h, r) = (strip(hypothesis), strip(reference));
    let (h, r): (Vec<char>, Vec<char>) = (h.chars().collect(), r.chars().collect());
    let (mut precision, mut recall, mut orders) = (0.0, 0.0, 0.0);
    for n in 1..=CHRF_N.min(h.len()).min(r.len()) {
        let there = ngrams(&r, n);
        let found = |(g, k): (&&[char], &usize)| *k.min(there.get(*g).unwrap_or(&0));
        let both: usize = ngrams(&h, n).iter().map(found).sum();
        precision += both as f64 / (h.len() + 1 - n) as f64;
        recall += both as f64 / (r.len() + 1 - n) as f64;
        orders += 1.0;
    }
    let (precision, recall) = (precision / orders, recall / orders);
    // no order at all: an empty text
    if orders == 0.0 || precision + recall == 0.0 {
        return 0.0;
    }
    let b2 = BETA * BETA;
    (1.0 + b2) * precision * recall / (b2 * precision + recall)
}

/// QualityScorer.foreignLetterRatio: the share of letters that are not Devanagari. A Latin word of the
/// source (a name, Wi-Fi, LINE) is not foreign.
fn foreign_letters(ne: &str, source: &str) -> f64 {
    let source = j::nfkc(source);
    let own = LATIN_WORD.find_iter(&source).flatten();
    let own: HashSet<String> = own.map(|m| m.as_str().to_lowercase()).collect();
    let t = j::replace_all_with(&LATIN_WORD, ne, |c| {
        let word = j::group(c, 0);
        match own.contains(&word.to_lowercase()) {
            true => String::new(),
            false => word.to_string(),
        }
    });
    let (mut letters, mut foreign) = (0, 0);
    // the Java reads UTF-16 units: a letter outside the BMP is none there
    for m in LETTER.find_iter(&t).flatten() {
        let c = m.as_str().chars().next().unwrap_or(' ');
        if c <= '\u{FFFF}' {
            letters += 1;
            foreign += i32::from(!('\u{0900}'..='\u{097F}').contains(&c));
        }
    }
    match letters {
        0 if own.is_empty() => 1.0,
        0 => 0.0,
        n => f64::from(foreign) / f64::from(n),
    }
}

/// QualityScorer.score: a Nepali candidate by its back-translation and what it must keep.
pub fn score(ja: &str, ne: &str, back: &str, required: &[&str]) -> f64 {
    let mut s = chrf(back, ja);
    // numbers in the source must survive
    let mut there = numbers::of(ne);
    for n in numbers::of(&numbers::to_digits(ja)) {
        match there.iter().position(|t| *t == n) {
            Some(i) => {
                there.remove(i);
            }
            None => s -= 0.15,
        }
    }
    // ... and none may be invented; "1" is left alone: एक is also the article "a"
    for _ in there.iter().filter(|n| *n != "1") {
        s -= 0.15;
    }
    for _ in required.iter().filter(|t| !contains_term_loose(ne, t)) {
        s -= 0.10;
    }
    s -= 0.5 * foreign_letters(ne, ja);
    // register: a polite source must not become informal Nepali (तिमी / तँ forms)
    if j::is_match(&POLITE_JA, ja) && j::is_match(&INFORMAL_NE, ne) {
        s -= 0.10;
    }
    // Nepali in Devanagari is typically 0.8x-3x the Japanese character count
    let length = |t: &str| strip(t).encode_utf16().count();
    let ratio = length(ne) as f64 / length(ja).max(1) as f64;
    if !(0.5..=4.0).contains(&ratio) {
        s -= 0.2;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_as_the_java() {
        assert_eq!(chrf("", "はい"), 0.0);
        assert_eq!(chrf("薬を飲む。", "薬を飲む"), 1.0);
        assert_eq!(chrf("猫", "犬"), 0.0);
        let good = score(
            "薬を2錠飲みます。",
            "म दुई चक्की औषधि खान्छु।",
            "薬を2錠飲みます。",
            &["औषधि"],
        );
        assert_eq!(good, 1.0);
        // the number gone, the term missing
        let bad = score(
            "薬を2錠飲みます。",
            "म औषधि खान्छु।",
            "薬を2錠飲みます。",
            &["चक्की"],
        );
        assert_eq!(bad, 1.0 - 0.15 - 0.10);
        assert_eq!(foreign_letters("LINE मा", "LINEで"), 0.0);
        assert_eq!(foreign_letters("OK", ""), 1.0);
    }
}
