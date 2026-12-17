//! Translation meaning checks for ja <-> ne (port of MagiCheck, itself a port of
//! MagiTranslator's jane/TranslationValidator).
//!
//! Every pattern is compiled once (LazyLock) and is Send + Sync, so the
//! checks run on any thread at the same time, with no lock and no call into
//! the host: the translation thread calls them directly.
pub mod ir;
pub mod ja;
pub mod jregex;
pub mod ne;
pub mod numbers;
pub mod person;
pub mod traps;

use fancy_regex::Regex;
use ir::{Currency, LanguageIr, Modality, Tense, PLACES};
use jregex::{self as j, p};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
pub enum Kind {
    NUMBER_LOST,
    NUMBER_ADDED,
    NUMBER_ORDER_CHANGED,
    COUNTER_MISMATCH,
    NEGATION_LOST,
    NEGATION_ADDED,
    TERM_MISSING,
    UNTRANSLATED_SOURCE_SCRIPT,
    EMPTY,
    QUESTION_LOST,
    REPETITION,
    QUESTION_WORD_LOST,
    CURRENCY_MISMATCH,
    PLACE_MISSING,
    PLACE_ADDED,
    WH_LOST,
    OBLIGATION_LOST,
    REQUEST_LOST,
    PAST_LOST,
    CONJECTURE_LOST,
    PERMISSION_LOST,
    NAME_EXTRA_VOWEL,
    PERSON_REVERSED,
    ADVERB_REVERSED,
    DIRECTION_REVERSED,
    MEDICINE_VERB,
    GUIDANCE_REVERSED,
    WATCH_OVER_LOST,
    CARE_WORD_SWAPPED,
    WORD_SENSE,
    ANTONYM_SWAPPED,
    ALTERNATIVE_LOST,
    SEASONAL_REVERSED,
}

impl Kind {
    pub fn name(self) -> String {
        format!("{self:?}")
    }
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub kind: Kind,
    pub hard: bool,
    pub detail: Option<String>,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {:?}",
            if self.hard { "HARD" } else { "soft" },
            self.kind
        )?;
        if let Some(d) = &self.detail {
            write!(f, "({d})")?;
        }
        Ok(())
    }
}

fn add(v: &mut Vec<Issue>, kind: Kind, hard: bool, detail: Option<&str>) {
    v.push(Issue {
        kind,
        hard,
        detail: detail.map(str::to_string),
    });
}

static JA_NEG_MEANING: LazyLock<Regex> = LazyLock::new(|| {
    p("だめ|ダメ|駄目|いいえ|^いえ|[、。\\s]いえ[、。]|けっこう|結構|まだ(?:です|[。]|$)|嫌い|きらい|防[ぐぎ]|避け|づらい|にくい|違[いうっ]|おかしい|悪い|わるい|不在|無意識|残念|大丈夫|ゆっくりで|[るぐむぶつすくう]な[！!]|[るぐむぶつすく]なって|せず(?![っつ])|でなく|いやです")
});
static NE_DIRECTION: LazyLock<Regex> = LazyLock::new(|| p("उत्तर|दक्षिण|पूर्व|पश्चिम"));
static NE_ANSWER_NO: LazyLock<Regex> =
    LazyLock::new(|| p("^\\s*(?:होइन|हैन|अहँ|अँह|अहं)\\s*[,،।]?\\s*"));
static JA_ANSWER_NO: LazyLock<Regex> =
    LazyLock::new(|| p("^\\s*(?:いいえ|いえ|いや)\\s*[、,。]?\\s*"));
static JA_SCRIPT: LazyLock<Regex> = LazyLock::new(|| p("[\\u3040-\\u30FF\\u4E00-\\u9FFF]"));
static NE_SCRIPT: LazyLock<Regex> = LazyLock::new(|| p("[\\u0900-\\u097F]"));
static NE_YUAN: LazyLock<Regex> = LazyLock::new(|| p("युआन|युवान|चिनियाँ\\s*युआन"));
static DIR: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    PLACES
        .iter()
        .map(|pl| p(&format!("[北南東西]{}", j::quote(pl[0]))))
        .collect()
});

fn ja_for_neg_cover(ne: &str, ja: &str) -> String {
    let rest = j::replace(&NE_ANSWER_NO, ne, "", 1);
    if rest != ne && ne::has_negation(&rest) {
        return j::replace(&JA_ANSWER_NO, ja, "", 1);
    }
    ja.to_string()
}

/// ja -> ne
pub fn validate_ja_to_ne(src: &str, out: &str, required: &[String]) -> Vec<Issue> {
    let mut v = Vec::new();
    if j::blank(out) {
        add(&mut v, Kind::EMPTY, true, None);
        return v;
    }
    let (s, t) = (ja::analyze(src), ne::analyze(out));
    check_numbers(&s.numbers_normalized, &t.numbers_normalized, &mut v);
    if s.negated && !t.negated {
        add(&mut v, Kind::NEGATION_LOST, true, None);
    }
    if !s.negated && t.negated {
        add(&mut v, Kind::NEGATION_ADDED, false, None);
    }
    for term in required {
        if !contains_term(out, term) {
            add(&mut v, Kind::TERM_MISSING, true, Some(term));
        }
    }
    if j::is_match(&JA_SCRIPT, out) {
        add(&mut v, Kind::UNTRANSLATED_SOURCE_SCRIPT, true, None);
    }
    if s.question && !t.question {
        add(&mut v, Kind::QUESTION_LOST, false, None);
    }
    agreement_ja_to_ne(&s, &t, &mut v);
    currency_ja_to_ne(&s, &t, &mut v);
    v
}

fn currency_ja_to_ne(s: &LanguageIr, t: &LanguageIr, v: &mut Vec<Issue>) {
    let (sc, tc) = (&s.currencies, &t.currencies);
    use Currency::*;
    let mm = Kind::CURRENCY_MISMATCH;
    if sc.contains(&Yen) && !tc.contains(&Yen) {
        add(v, mm, true, Some("येन"));
    }
    if sc.contains(&Rupee) && !tc.contains(&Rupee) {
        add(v, mm, true, Some("रुपैयाँ"));
    }
    if !sc.contains(&Rupee) && tc.contains(&Rupee) {
        add(v, mm, true, Some("रुपैयाँ"));
    }
    if !sc.contains(&Dollar) && tc.contains(&Dollar) {
        add(v, mm, true, Some("डलर"));
    }
    if sc.contains(&Dollar) && !tc.contains(&Dollar) {
        add(v, mm, true, Some("डलर"));
    }
    if !sc.contains(&Yen) && tc.contains(&Yen) {
        add(v, mm, true, Some("येन"));
    }
    if j::is_match(&NE_YUAN, &t.original) {
        add(v, mm, true, Some("युआन"));
    }
}

/// ne -> ja
pub fn validate_ne_to_ja(src: &str, out: &str) -> Vec<Issue> {
    let mut v = Vec::new();
    if j::blank(out) {
        add(&mut v, Kind::EMPTY, true, None);
        return v;
    }
    let (s, t) = (ne::analyze(src), ja::analyze(out));
    check_numbers(&s.numbers, &t.numbers_normalized, &mut v);
    if s.negated
        && !t.negated
        && !j::is_match(&JA_NEG_MEANING, &ja_for_neg_cover(&s.original, &t.original))
    {
        add(&mut v, Kind::NEGATION_LOST, true, None);
    }
    if !s.negated && t.negated {
        add(&mut v, Kind::NEGATION_ADDED, false, None);
    }
    if j::is_match(&NE_SCRIPT, &t.original) {
        add(&mut v, Kind::UNTRANSLATED_SOURCE_SCRIPT, true, None);
    }
    if t.degenerate_repeat {
        add(&mut v, Kind::REPETITION, true, None);
    }
    meaning_ne_to_ja(&s, &t, &mut v);
    if person::ne_third_person_as_first(&s.original, &t.original) {
        add(&mut v, Kind::PERSON_REVERSED, true, None);
    }
    if traps::alternative_lost(&s.original, &t.original) {
        add(&mut v, Kind::ALTERNATIVE_LOST, true, None);
    }
    v
}

fn meaning_ne_to_ja(s: &LanguageIr, t: &LanguageIr, v: &mut Vec<Issue>) {
    for (c, w) in &s.wh_words {
        if !t.wh_cover.contains(c) {
            add(v, Kind::QUESTION_WORD_LOST, true, Some(w));
        }
    }
    let (sc, tc) = (&s.currencies, &t.currencies);
    use Currency::*;
    let mm = Kind::CURRENCY_MISMATCH;
    if sc.contains(&Rupee) && !tc.contains(&Rupee) {
        add(v, mm, true, Some("ルピー"));
    }
    if !sc.contains(&Yen) && tc.contains(&Yen) {
        add(v, mm, true, Some("円"));
    }
    if !sc.contains(&Dollar) && tc.contains(&Dollar) {
        add(v, mm, true, Some("ドル"));
    }
    if sc.contains(&Yen) && !tc.contains(&Yen) {
        add(v, mm, true, Some("円"));
    }
    if sc.contains(&Dollar) && !tc.contains(&Dollar) {
        add(v, mm, true, Some("ドル"));
    }
    for (i, pl) in PLACES.iter().enumerate() {
        let place = pl[0];
        let in_src = s.places.contains(&place);
        if in_src && !t.places.contains(&place) {
            add(v, Kind::PLACE_MISSING, true, Some(place));
        }
        if !in_src && t.places_as_place.contains(&place) {
            add(v, Kind::PLACE_ADDED, true, Some(place));
        }
        if in_src && !j::is_match(&NE_DIRECTION, &s.original) {
            if let Some(d) = j::find(&DIR[i], &t.original) {
                add(v, Kind::PLACE_ADDED, true, Some(d));
            }
        }
    }
    if let Some(a) = traps::antonym_swapped(&s.original, &t.original, false) {
        add(v, Kind::ANTONYM_SWAPPED, true, Some(a));
    }
}

fn agreement_ja_to_ne(s: &LanguageIr, t: &LanguageIr, v: &mut Vec<Issue>) {
    if s.question {
        for (c, w) in &s.wh_words {
            if !t.wh_cover.contains(c) {
                add(v, Kind::WH_LOST, true, Some(w));
            }
        }
    }
    for (m, k, hard) in [
        (Modality::Obligation, Kind::OBLIGATION_LOST, true),
        (Modality::Request, Kind::REQUEST_LOST, true),
        (Modality::Conjecture, Kind::CONJECTURE_LOST, false),
        (Modality::Permission, Kind::PERMISSION_LOST, false),
    ] {
        if s.modalities.contains(&m) && !t.modality_cover.contains(&m) {
            add(v, k, hard, None);
        }
    }
    if s.tense == Tense::Past && t.tense != Tense::Past {
        add(v, Kind::PAST_LOST, true, None);
    }
    let (sj, tn) = (s.original.as_str(), t.original.as_str());
    if person::ja_states_own_action(sj) && person::ne_only_listener_imperative(tn) {
        add(v, Kind::PERSON_REVERSED, true, None);
    }
    if traps::adverb_reversed(sj, tn) {
        add(v, Kind::ADVERB_REVERSED, true, None);
    }
    if traps::direction_reversed(sj, tn) {
        add(v, Kind::DIRECTION_REVERSED, true, None);
    }
    if traps::medicine_drink(sj, tn) {
        add(v, Kind::MEDICINE_VERB, false, None);
    }
    if traps::guidance_reversed(sj, tn) {
        add(v, Kind::GUIDANCE_REVERSED, true, None);
    }
    if traps::watch_over_lost(sj, tn) {
        add(v, Kind::WATCH_OVER_LOST, false, None);
    }
    if traps::care_word_swapped(sj, tn) {
        add(v, Kind::CARE_WORD_SWAPPED, true, None);
    }
    if let Some(a) = traps::antonym_swapped(sj, tn, true) {
        add(v, Kind::ANTONYM_SWAPPED, true, Some(a));
    }
    if let Some(w) = traps::word_sense(sj, tn) {
        add(v, Kind::WORD_SENSE, false, Some(w));
    }
    if traps::seasonal_reversed(sj, tn) {
        add(v, Kind::SEASONAL_REVERSED, true, None);
    }
    if let Some(c) = traps::counter_mismatch(&numbers::to_digits(sj), tn) {
        add(v, Kind::COUNTER_MISMATCH, false, Some(&c));
    }
    if let Some(l) = traps::ne_loop(tn) {
        add(v, Kind::REPETITION, true, Some(&l));
    }
}

fn check_numbers(a: &[String], b: &[String], v: &mut Vec<Issue>) {
    let mut rest: Vec<&String> = b.iter().collect();
    for n in a {
        if let Some(i) = rest.iter().position(|x| *x == n) {
            rest.remove(i);
        } else {
            add(v, Kind::NUMBER_LOST, true, Some(n));
        }
    }
    for n in &rest {
        add(v, Kind::NUMBER_ADDED, false, Some(n));
    }
    if a.len() >= 2 && rest.is_empty() && a.len() == b.len() {
        let (mut sa, mut sb) = (a.to_vec(), b.to_vec());
        sa.sort();
        sb.sort();
        if sa == sb && a != b {
            add(v, Kind::NUMBER_ORDER_CHANGED, false, None);
        }
    }
}

/// Term containment that ignores spelling variants (NFKC, candrabindu vs anusvara).
pub fn contains_term(text: &str, term: &str) -> bool {
    j::canon(text).contains(&j::canon(term))
}

pub fn hard_count(v: &[Issue]) -> usize {
    v.iter().filter(|i| i.hard).count()
}

/// Weight of a hard issue: a lost number or negation outweighs two currency or place issues.
pub fn severity_of(k: Kind) -> i64 {
    use Kind::*;
    match k {
        EMPTY => 1000,
        NUMBER_LOST | NEGATION_LOST => 250,
        CURRENCY_MISMATCH | PLACE_ADDED | PLACE_MISSING => 100,
        QUESTION_WORD_LOST
        | WH_LOST
        | REPETITION
        | UNTRANSLATED_SOURCE_SCRIPT
        | PERSON_REVERSED
        | ADVERB_REVERSED
        | DIRECTION_REVERSED
        | GUIDANCE_REVERSED
        | CARE_WORD_SWAPPED
        | WORD_SENSE
        | ANTONYM_SWAPPED
        | ALTERNATIVE_LOST
        | SEASONAL_REVERSED => 60,
        OBLIGATION_LOST | REQUEST_LOST | PAST_LOST | QUESTION_LOST => 40,
        TERM_MISSING => 30,
        NAME_EXTRA_VOWEL => 10,
        _ => 20,
    }
}

pub fn severity(v: &[Issue]) -> i64 {
    v.iter()
        .filter(|i| i.hard)
        .map(|i| severity_of(i.kind))
        .sum()
}

/// Distinct kinds of the hard issues, comma-separated.
pub fn hard_kinds(v: &[Issue]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for i in v.iter().filter(|i| i.hard) {
        let n = i.kind.name();
        if !seen.contains(&n) {
            seen.push(n);
        }
    }
    seen.join(",")
}

/// Lower is better: 0 = no hard issue, -1 = pair not checked (only ja <-> ne are).
pub fn score(source: &str, src_lang: &str, output: &str, dst_lang: &str) -> (i32, Vec<Issue>) {
    let v = match (src_lang, dst_lang) {
        ("ja", "ne") => validate_ja_to_ne(source, output, &[]),
        ("ne", "ja") => validate_ne_to_ja(source, output),
        _ => return (-1, Vec::new()),
    };
    let hard = hard_count(&v) as i64;
    if hard == 0 {
        return (0, v);
    }
    let s = severity(&v).min(2_000_000) * 1000 + hard.min(999);
    (s.min(i32::MAX as i64) as i32, v)
}

#[cfg(test)]
mod tests;
