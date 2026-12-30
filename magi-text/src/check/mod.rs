//! Translation meaning checks for ja <-> ne (port of MagiCheck, itself a port of
//! MagiTranslator's jane/TranslationValidator).
//!
//! In step with the Android app's checker as of its commit a91abde4
//! (2026-12-18): `examples/check_tsv` prints the issues of each line of a TSV
//! file in the format of `java_parity.tsv`, so a run can be diffed against the
//! Java code on the same lines.
//!
//! Every pattern is compiled once (LazyLock) and is Send + Sync, so the
//! checks run on any thread at the same time, with no lock and no call into
//! the host: the translation thread calls them directly.
pub mod answer;
pub mod ir;
pub mod ja;
pub mod jregex;
pub mod ne;
pub mod numbers;
pub mod person;
pub mod pieces;
pub mod safety;
pub mod same_meaning;
pub mod traps;
pub mod units;
pub mod zeros;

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
    /// a short answer came out the other way (`answer::flipped`)
    ANSWER_FLIPPED,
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
    p("ませんか|だめ|思わぬ|なけれ|苦手|よかったら|ないように|ううん|ダメ|駄目|いいえ|^いえ|[、。\\s]いえ[、。]|けっこう|結構|まだ(?:です|[。]|$)|嫌い|きらい|防[ぐぎ]|避け|づらい|にくい|違[いうっ]|おかしい|悪い|わるい|不在|無意識|残念|大丈夫|ゆっくりで|[るぐむぶつすくう]な[！!]|[るぐむぶつすく]なって|せず(?![っつ])|(?:(?<=[^あ絶敢]え)|(?<=[けげてねべめれ])|(?<=でき)|(?<=起き)|(?<=足り))ず(?=[一-龯])|でなく|いやです|やめた方|久しぶり|不足|不勉強|拒否|席を外|予防|平気|禁食|滑り止め|洗い残し|抜けて|しか[^。！？]{0,12}?(?:ない|ません)|まだなん|遠慮しておきます|遠慮します|(?<!よう)に気をつけ")
});
/// magi.180: a "cannot" form in Japanese (potential + ない) and "difficult" in
/// the Nepali say the same (都合がつけられない -> गाह्रो).
static JA_POTENTIAL_NEG: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:られ|[えけげせねべめれ])(?:ない(?!で(?![すし]))|ません)|そうに(?:ない|ありません|もない)")
});
static NE_DIFFICULT: LazyLock<Regex> = LazyLock::new(|| p("गाह्रो|मुस्किल|कठिन"));
static NE_DIRECTION: LazyLock<Regex> = LazyLock::new(|| p("उत्तर|दक्षिण|पूर्व|पश्चिम"));
/// Nepali month names (English months), index = month - 1, with the spelling
/// variants PLaMo writes. A case ending may follow (डिसेम्बरमा = in December,
/// from 12月に), and so may the danda.
static NE_MONTHS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        "जनवरी",
        "फेब्रुअरी|फेब्रुवरी|फेब्रुअरि",
        "मार्च",
        "अप्रिल|अप्रैल",
        "मे",
        "जुन|जून",
        "जुलाई|जुलाइ",
        "अगस्ट|अगस्त|अगष्ट",
        "सेप्टेम्बर|सेप्टेम्बर|सेप्टेम्वर",
        "अक्टोबर|अक्टुबर|अक्टोम्बर",
        "नोभेम्बर|नोवेम्बर",
        "डिसेम्बर|दिसम्बर",
    ]
    .iter()
    .map(|m| {
        p(&format!(
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])(?:{m})(?:मा|को|देखि|सम्म|बाट)?(?![\\u0900-\\u0963\\u0966-\\u097F])"
        ))
    })
    .collect()
});
static JA_MONTH: LazyLock<Regex> = LazyLock::new(|| p("(?<![0-9])(1[0-2]|[1-9])月"));
/// A Nepali echo word (ढुकढुक, झल-झल): its Japanese is a doubled katakana word.
static NE_ECHO: LazyLock<Regex> =
    LazyLock::new(|| p("([\\u0900-\\u0963\\u0966-\\u097F]{2,})[\\s-]?\\1"));
static NE_ANSWER_NO: LazyLock<Regex> =
    LazyLock::new(|| p("^\\s*(?:होइन|हैन|अहँ|अँह|अहं)\\s*[,،।]?\\s*"));
static JA_ANSWER_NO: LazyLock<Regex> =
    LazyLock::new(|| p("^\\s*(?:いいえ|いえ|(?:いや)+)\\s*[、,。]?\\s*"));
/// the blanks of the Android checker's newer patterns, with NBSP and the full-width space
const WS: &str = "[ \\t\\n\\u000B\\f\\r\\u00A0\\u3000]";
static JA_ANSWER_IYA: LazyLock<Regex> =
    LazyLock::new(|| p(&format!("^{WS}*(?:いや)+{WS}*[、,。]")));
/// the "no" as an answer word of its own: a separator must follow (not होइन भने, होइन यो)
static NE_ANSWER_NO_ALONE: LazyLock<Regex> =
    LazyLock::new(|| p(&format!("^{WS}*(?:होइन|हैन|अहँ|अँह|अहं){WS}*[,،।]{WS}*")));
static JA_SWALLOW_WHOLE: LazyLock<Regex> = LazyLock::new(|| p("丸[飲呑]み"));
static NE_UNCHEWED: LazyLock<Regex> = LazyLock::new(|| p("नचपाई(?:कन)?"));
/// साढे ६ महिना is 6.5 months, not 半年
static NE_SIX_MONTHS: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "(?<![0-9०-९.])(?<!(?:साढे|साढ़े|सा\\u095Dे)[ \\t\\n\\u000B\\f\\r\\u00A0\\u3000-]{{0,3}})[6६]{WS}*महिना"
    ))
});
static NE_90_DEG: LazyLock<Regex> = LazyLock::new(|| p("(?<![0-9०-९.])(90|९०)\\s*डिग्री"));
static NE_TWO_WEEKS_AGO: LazyLock<Regex> =
    LazyLock::new(|| p("(दुई|२|2)\\s*हप्ता\\s*(अगाडि|अघि|पहिले)"));
static JA_SCRIPT: LazyLock<Regex> = LazyLock::new(|| p("[\\u3040-\\u30FF\\u4E00-\\u9FFF]"));
static NE_SCRIPT: LazyLock<Regex> = LazyLock::new(|| p("[\\u0900-\\u097F]"));
static NE_YUAN: LazyLock<Regex> = LazyLock::new(|| p("युआन|युवान|चिनियाँ\\s*युआन"));
static DIR: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    PLACES
        .iter()
        .map(|pl| p(&format!("[北南東西]{}", j::quote(pl[0]))))
        .collect()
});

/// A leading いや、 / いやいや、 is the "no" of a leading होइन, only when the rest of the
/// Nepali is not negated.
fn answer_no_kept(ne: &str, ja: &str) -> bool {
    let rest = j::replace(&NE_ANSWER_NO_ALONE, ne, "", 1);
    rest != ne && !ne::has_negation(&rest) && j::is_match(&JA_ANSWER_IYA, ja)
}

/// नचपाई निल्नु (swallow without chewing) = 丸飲み: the only negation of the Nepali is
/// that adverb.
fn swallow_whole_kept(ne: &str, ja: &str) -> bool {
    if !j::is_match(&JA_SWALLOW_WHOLE, ja) {
        return false;
    }
    let rest = j::replace(&NE_UNCHEWED, ne, "", 0);
    rest != ne && !ne::has_negation(&rest)
}

/// Numbers the Japanese says in a word without a numeral count as kept: ६ महिना = 半年,
/// ९० डिग्री = 直角, दुई हप्ता अगाडि = 先々週.
fn with_word_numbers(ne: &str, ja: &str, ja_numbers: &[String]) -> Vec<String> {
    let mut out = ja_numbers.to_vec();
    for (word, r, n) in [
        ("半年", &NE_SIX_MONTHS, "6"),
        ("直角", &NE_90_DEG, "90"),
        ("先々週", &NE_TWO_WEEKS_AGO, "2"),
    ] {
        if ja.contains(word) && j::is_match(r, ne) {
            out.push(n.to_string());
        }
    }
    out
}

/// A question word inside an instruction to check or report (कहाँबाट धुवाँ ... जाँच
/// गर्नुहोस् -> 火元を確認して) is no question of its own: the Japanese may say it with a
/// noun. Only within the question word's own sentence.
fn ne_embedded_wh(src: &str, surface: &str) -> bool {
    let Some(rest) = src.find(surface).map(|i| &src[i + surface.len()..]) else {
        return false;
    };
    let stop = rest
        .find(['?', '？', '।', '.', '!', '！'])
        .unwrap_or(rest.len());
    ["जाँच गर्नुहोस्", "जानकारी दिनुहोस्", "पक्का भइसकेको"]
        .iter()
        .any(|w| rest[..stop].contains(w))
}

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
    // 三人 = 3, and एक्लै (alone) = 1 for 一人で; 12月 = डिसेम्बर
    let kept = with_months(&s.original, out, &t.numbers_normalized);
    check_numbers(&s.numbers_normalized, &kept, &mut v);
    // 都合がつけられない / 飲み込めない / 間に合いそうにない -> गाह्रो (difficult):
    // the usual Nepali for "cannot"
    if s.negated
        && !t.negated
        && ja::has_negation(&same_meaning::rest_ja(&s.original, out))
        && !(j::is_match(&JA_POTENTIAL_NEG, &s.original) && j::is_match(&NE_DIFFICULT, out))
    {
        add(&mut v, Kind::NEGATION_LOST, true, None);
    }
    if let Some(m) = crate::prep::meant(src).filter(|m| answer::flipped(*m, out, "ne")) {
        // the more precise of the two
        v.retain(|i| i.kind != Kind::NEGATION_LOST);
        let what = match m {
            crate::prep::Meant::Decline => "decline",
            crate::prep::Meant::Consent => "consent",
        };
        add(&mut v, Kind::ANSWER_FLIPPED, true, Some(what));
    }
    if !s.negated && t.negated {
        add(&mut v, Kind::NEGATION_ADDED, false, None);
    }
    for term in required {
        if !contains_term_loose(out, term) {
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
    if let Some(n) = units::wrong(src, out) {
        add(&mut v, Kind::COUNTER_MISMATCH, true, Some(&n));
    }
    v
}

/// 12月 is डिसेम्बर in Nepali, with no numeral: the month numbers of the source
/// whose month name the translation writes count as kept (12月5日 -> डिसेम्बर ५).
fn with_months<'a>(ja: &str, ne: &str, ne_numbers: &'a [String]) -> std::borrow::Cow<'a, [String]> {
    if !ja.contains('月') {
        return std::borrow::Cow::Borrowed(ne_numbers);
    }
    let digits = numbers::to_digits(ja);
    let mut out: Option<Vec<String>> = None;
    for c in JA_MONTH.captures_iter(digits.as_str()).flatten() {
        let month = j::group(&c, 1);
        let i: usize = month.parse().unwrap_or(0);
        // the numeral already there (५ मार्च ३): nothing to add
        if ne_numbers.iter().any(|n| n == month)
            || !(1..=12).contains(&i)
            || !j::is_match(&NE_MONTHS[i - 1], ne)
        {
            continue;
        }
        out.get_or_insert_with(|| ne_numbers.to_vec())
            .push(month.to_string());
    }
    match out {
        Some(v) => std::borrow::Cow::Owned(v),
        None => std::borrow::Cow::Borrowed(ne_numbers),
    }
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
    let kept = with_word_numbers(&s.original, &t.original, &t.numbers_normalized);
    check_numbers(&s.numbers, &kept, &mut v);
    if s.negated
        && !t.negated
        && ne::has_negation(&same_meaning::rest_ne(&s.original, &t.original))
        && !j::is_match(&JA_NEG_MEANING, &ja_for_neg_cover(&s.original, &t.original))
        && !answer_no_kept(&s.original, &t.original)
        && !swallow_whole_kept(&s.original, &t.original)
    {
        add(&mut v, Kind::NEGATION_LOST, true, None);
    }
    if !s.negated && t.negated {
        add(&mut v, Kind::NEGATION_ADDED, false, None);
    }
    if j::is_match(&NE_SCRIPT, &t.original) {
        add(&mut v, Kind::UNTRANSLATED_SOURCE_SCRIPT, true, None);
    }
    // a 2-letter katakana echo word (ドキドキ) is a translation when the Nepali has
    // an echo word too (ढुकढुक)
    if t.degenerate_repeat
        && (j::is_match(&ja::KATAKANA_LOOP, &t.original) || !j::is_match(&NE_ECHO, &s.original))
    {
        add(&mut v, Kind::REPETITION, true, None);
    }
    meaning_ne_to_ja(&s, &t, &mut v);
    // two of a medicine became two days: a dose
    if let Some(n) = pieces::lost(&s.original, &t.original) {
        add(&mut v, Kind::COUNTER_MISMATCH, true, Some(&n));
    }
    if person::ne_third_person_as_first(&s.original, &t.original) {
        add(&mut v, Kind::PERSON_REVERSED, true, None);
    }
    if person::ne_told_as_request(&s.original, &t.original) {
        add(&mut v, Kind::PAST_LOST, true, None);
    }
    if traps::alternative_lost(&s.original, &t.original) {
        add(&mut v, Kind::ALTERNATIVE_LOST, true, None);
    }
    if let Some(n) =
        units::wrong(src, out).filter(|_| pieces::lost(&s.original, &t.original).is_none())
    {
        add(&mut v, Kind::COUNTER_MISMATCH, true, Some(&n));
    }
    v
}

fn meaning_ne_to_ja(s: &LanguageIr, t: &LanguageIr, v: &mut Vec<Issue>) {
    for (c, w) in &s.wh_words {
        if !t.wh_cover.contains(c) && !ne_embedded_wh(&s.original, w) {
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
        let kept = m == Modality::Request && same_meaning::request_kept(&s.original, &t.original);
        if s.modalities.contains(&m) && !t.modality_cover.contains(&m) && !kept {
            add(v, k, hard, None);
        }
    }
    if s.tense == Tense::Past
        && t.tense != Tense::Past
        && !same_meaning::past_kept(&s.original, &t.original)
    {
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
    if let Some(l) = traps::ne_loop_beyond(sj, tn) {
        add(v, Kind::REPETITION, true, Some(&l));
    }
}

fn check_numbers(a: &[String], b: &[String], v: &mut Vec<Issue>) {
    let mut rest: Vec<&String> = b.iter().collect();
    let mut lost: Vec<&String> = Vec::new();
    for n in a {
        if let Some(i) = rest.iter().position(|x| *x == n) {
            rest.remove(i);
        } else {
            lost.push(n);
        }
    }
    // "1" is often said without the numeral (एक्लै / 一人で = alone, एकजना = a
    // person, 1日周期 -> दैनिक = daily): a lost 1 with no other number in its
    // place is soft; 1 -> 2 stays hard
    let only_ones = !lost.is_empty() && rest.is_empty() && lost.iter().all(|n| *n == "1");
    for n in &lost {
        add(v, Kind::NUMBER_LOST, !only_ones, Some(n));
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

/// A required glossary term, found also in a spelling Nepali writers use for
/// the same word: व्ह / ह्व, long / short i and u, nukta, ZWJ / ZWNJ; a verb
/// term in its dictionary form (पक्का गर्नु) also when conjugated (पक्का गर्नेछु).
/// Only for required terms: `contains_term` stays exact for the name checks.
pub fn contains_term_loose(text: &str, term: &str) -> bool {
    let (t, w) = (term_fold(text), term_fold(term));
    if t.contains(&w) {
        return true;
    }
    let Some(stem) = verb_stem(&w) else {
        return false;
    };
    // at the start of a word only (सार is in अनुसार and संसार); the danda ends a word
    // (।सारेर after a sentence with no space)
    let mut from = 0;
    while let Some(k) = t[from..].find(&stem) {
        let i = from + k;
        match t[..i].chars().next_back() {
            None => return true,
            Some(c) if !matches!(c, '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{097F}') => {
                return true
            }
            _ => {}
        }
        from = i + t[i..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The stem of a Nepali infinitive (…नु, dropping a halant before it), or None
/// when too short to be specific.
fn verb_stem(folded: &str) -> Option<String> {
    let s = folded.strip_suffix("\u{0928}\u{0941}")?;
    let s = s.strip_suffix('\u{094D}').unwrap_or(s);
    // a phrase (पक्का गर) keeps its first word; one word needs 3 characters of
    // stem (सार; खा, गर alone are everywhere)
    let phrase = s.find(' ').is_some_and(|i| i > 0);
    (phrase || s.encode_utf16().count() >= 3).then(|| s.to_string())
}

fn term_fold(s: &str) -> String {
    j::canon(s)
        .replace(['\u{200D}', '\u{200C}', '\u{093C}'], "")
        .replace("\u{0935}\u{094D}\u{0939}", "\u{0939}\u{094D}\u{0935}")
        .chars()
        .map(|c| match c {
            '\u{0940}' => '\u{093F}',
            '\u{0942}' => '\u{0941}',
            '\u{0908}' => '\u{0907}',
            '\u{090A}' => '\u{0909}',
            c => c,
        })
        .collect()
}

pub fn hard_count(v: &[Issue]) -> usize {
    v.iter().filter(|i| i.hard).count()
}

/// Weight of a hard issue: a lost number or negation outweighs two currency or place issues.
pub fn severity_of(k: Kind) -> i64 {
    use Kind::*;
    match k {
        EMPTY => 1000,
        NUMBER_LOST | NEGATION_LOST | ANSWER_FLIPPED | COUNTER_MISMATCH => 250,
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
        // "do not walk without holding on" is right as "only holding on"
        ("ne", "ja") => validate_ne_to_ja(&crate::rewrite::not_without(source), output),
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
