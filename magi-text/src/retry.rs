//! When a translation is made once more, and the loop guard: the Android app's
//! PlamoTranslator (copiedTurn, repeatsLastShort, droppedSentence, withSubject,
//! withJaSubject), its JaPerson, and its engine's PlamoEngine.loopCut.
//!
//!  * A translation with the conversation that gives back an earlier turn's
//!    translation for a different input (a garbled short input returned
//!    もう眠くなります。 word for word) is thrown away and made without it.
//!  * Two or more sentences in, fewer out: each sentence on its own, kept unless
//!    it is worse.
//!  * The Japanese ending fixes who acts (お薬を飲んでいただけますか: the listener)
//!    but the Nepali says someone else: once more with あなたが / 私が written out.
//!  * A Nepali first person past with no subject (ब्रेक लगाउन बिर्सें) read as a
//!    request or in the present: once more with मैले in front.
//!  * While a translation is generated, the same 1-4 words three times in a row
//!    (one more than the Japanese says them) stop it; the first copy is kept.
//!
//! The patterns are the Java ones (crate::check::jregex); every function is
//! checked line by line against the Java code (examples/prep_tsv.rs).
use crate::check::jregex::{self as j, p};
use crate::rewrite::kana_devanagari::transliterate;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Java's Character.isWhitespace: the space separators other than the no-break
/// ones, the line and paragraph separators, \t \n \u000B \f \r and U+001C-001F.
pub fn java_is_whitespace(c: char) -> bool {
    matches!(
        c,
        // ascii: Character.isWhitespace is no regex class, the same on Android
        '\t'..='\r'
            | '\u{1C}'..='\u{1F}'
            | ' '
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

// ---------------- who acts (JaPerson) ----------------

/// The person a Japanese ending fixes for its subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Person {
    /// the speaker: a feeling or wish stated (痛い, 〜たい), an intention, humble speech, giving
    Me,
    /// the listener: a request (〜てください, 〜ていただけますか), a feeling or wish asked about
    You,
    /// not the speaker: respect speech (いらっしゃる), receiving (〜てくださった, 〜てくれた)
    NotMe,
}

const TAIL: &str = r"(?:よ|ね|わ|ぜ|な|ね|の|かな|かしら)*[。！？!?…\s]*$";

static NAMED_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    p("(私|わたし|僕|俺|あなた|君|お前|さん|様|先生|彼|彼女|こちら|そちら|皆)(は|が|も|で)")
});
static YOU: LazyLock<Regex> = LazyLock::new(|| {
    p(&[
        "[てで](いただけますか|いただけませんか|もらえますか|もらえませんか|もらえる[？?]|もらえない[？?]|くれますか|くれませんか",
        "|くれる[？?]|くれない[？?]|くださいますか|くださいませんか|ください|下さい)",
        TAIL,
        "|なさい",
        TAIL,
        // a sensation or wish asked about, also as a negative question (寒くない？)
        "|(痛|寒|暑|眠|苦し|つら|辛|だる|た)(い|くない)(ですか|の|ん)?[？?]",
        TAIL,
    ]
    .concat())
});
static ME: LazyLock<Regex> = LazyLock::new(|| {
    // Java's (?<!そう|がって|みたい|らしい), one look-behind per word
    p(&[
        "(?<!そう)(?<!がって)(?<!みたい)(?<!らしい)(痛い|眠い|嬉しい|うれしい|悲しい|怖い|寂しい|苦しい|だるい|つらい|お腹(が)?すいた)(です)?",
        TAIL,
        "|(?<![らが])たい(です)?",
        TAIL,
        "|(しよう|ようと思います|つもりです|つもりだ|ことにしました|ことにした)",
        TAIL,
        r"|(?<!お願い)(いたします|致します|いたしました|参ります|申します|伺います|拝見します|させていただきます|お(?!願い)[^をがは「」、。\s]{1,6}します)",
        TAIL,
        "|[てで](あげる|あげます|さしあげます|おきます|おくね|おく)",
        TAIL,
    ]
    .concat())
});
static NOT_ME: LazyLock<Regex> = LazyLock::new(|| {
    p(&[
        "(いらっしゃいました|いらっしゃった|お見えになりました|[てで]くださいました|[てで]くださった|[てで]くれました|[てで]くれた)",
        TAIL,
    ]
    .concat())
});

/// JaPerson.of: the person the last sentence's ending fixes, or None (plain です /
/// ます fixes nobody, and a sentence that names its subject needs nothing).
pub fn ja_person(ja: &str) -> Option<Person> {
    let last = crate::prep::last_sentence(ja);
    if last.is_empty() || j::is_match(&NAMED_SUBJECT, last) {
        return None;
    }
    if j::is_match(&YOU, last) {
        Some(Person::You)
    } else if j::is_match(&ME, last) {
        Some(Person::Me)
    } else if j::is_match(&NOT_ME, last) {
        Some(Person::NotMe)
    } else {
        None
    }
}

// Nepali subject / verb person, last sentence only. मलाई / मेरो / तपाईंको are
// objects or owners, not subjects.
static NE_FIRST: LazyLock<Regex> = LazyLock::new(|| {
    p(
        r"(?<![\u0900-\u0963\u0966-\u097F])(म|मैले|हामी|हामीले)(?![\u0900-\u0963\u0966-\u097F])|(छु|छौं|छौँ|एँ|ें|नेछु|नेछौं|ूँ|ुँला|ौँला|सक्छु)(?=$|[\s,।?!])",
    )
});
static NE_OTHER: LazyLock<Regex> = LazyLock::new(|| {
    p(
        r"(?<![\u0900-\u0963\u0966-\u097F])(तपाईं|तपाईँ|तिमी|उहाँ|उनी|ऊ)(ले)?(?=$|[\s,।?!])|(नुहुन्छ|नुभयो|नुहोस्|नुहोला|छौ|छन्|यौ|ौ)(?=$|[\s,।?!])",
    )
});
static NE_SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| p("(?<=[।?!])"));

fn last_ne_sentence(ne: &str) -> &str {
    j::split(j::trim(ne), &NE_SENTENCE_END)
        .into_iter()
        .rev()
        .map(j::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
}

/// JaPerson.contradicts: whether the Nepali's last sentence says another person
/// than the one the Japanese ending fixes.
pub fn contradicts(who: Option<Person>, ne: &str) -> bool {
    let Some(who) = who else {
        return false;
    };
    let last = last_ne_sentence(ne);
    let first = j::is_match(&NE_FIRST, last);
    let other = j::is_match(&NE_OTHER, last);
    match who {
        Person::Me => other && !first,
        Person::You | Person::NotMe => first && !other,
    }
}

/// JaPerson.withSubject: the Japanese with the fixed subject written out before
/// its last sentence (私が / あなたが), for the model only.
pub fn with_subject(ja: &str, who: Option<Person>) -> String {
    let subject = match who {
        Some(Person::Me) => "私が",
        Some(Person::You) => "あなたが",
        _ => return ja.to_string(),
    };
    let last = crate::prep::last_sentence(ja);
    match ja.rfind(last) {
        Some(at) => format!("{}{subject}{}", &ja[..at], &ja[at..]),
        None => ja.to_string(),
    }
}

// ---------------- a first person past (withSubject) ----------------

static LEADING_WATASHI: LazyLock<Regex> = LazyLock::new(|| p("^(私|わたし)(は|が)、?"));
// last word of the text: a first person past (बिर्सें, लेखिसकें, भएँ) or its negative (बुझिनँ, गरिनँ)
static NE_FIRST_PERSON_PAST: LazyLock<Regex> = LazyLock::new(|| p(r"(ें|ेँ|एँ|िनँ|इनँ)[।?!\s]*$"));
static NE_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    p(r"(?<![\u0900-\u0963\u0966-\u097F])(म|मैले|हामी|हामीले)(?![\u0900-\u0963\u0966-\u097F])")
});
// Japanese ending in a request or an invitation, with no past tense
static JA_REQUEST_END: LazyLock<Regex> =
    LazyLock::new(|| p("(ください|下さい|ましょう|ましょうか|なさい|しよう)[。！？!?]*$"));
// a positive first person past (not बुझिनँ: わかりません is a right reading of "I did not understand")
static NE_POSITIVE_PAST: LazyLock<Regex> = LazyLock::new(|| p(r"(ें|ेँ|एँ)[।?!\s]*$"));
static JA_PAST_END: LazyLock<Regex> =
    LazyLock::new(|| p("(た|だ|ました|でした|ませんでした|かった)(よ|ね|けど)?[。！？!?]*$"));

/// A report in the first person past with the subject left out (ब्रेक लगाउन बिर्सें
/// "I forgot the brake").
pub fn first_person_past_without_subject(ne: &str) -> bool {
    j::is_match(&NE_FIRST_PERSON_PAST, ne) && !j::is_match(&NE_SUBJECT, ne)
}

pub fn request_or_volitional(ja: &str) -> bool {
    j::is_match(&JA_REQUEST_END, j::trim(ja))
}

/// The Japanese of a first person past report reads as a request, or (for a
/// positive past) not as past.
pub fn tense_lost(ne: &str, ja: &str) -> bool {
    if request_or_volitional(ja) {
        return true;
    }
    j::is_match(&NE_POSITIVE_PAST, ne) && !j::is_match(&JA_PAST_END, j::trim(ja))
}

/// The 私は the model adds for मैले taken off again (Japanese leaves it out).
pub fn strip_leading_watashi(ja: &str) -> String {
    j::replace(&LEADING_WATASHI, ja, "", 1)
}

// ---------------- an earlier turn given back (copiedTurn) ----------------

/// An output this close to an earlier translation is a copy of it, when the
/// inputs are this far apart.
pub const COPY_MIN_OUTPUT_OVERLAP: f64 = 0.85;
pub const COPY_MAX_INPUT_OVERLAP: f64 = 0.5;

fn bigrams(s: &str) -> HashMap<(char, char), u32> {
    let cp: Vec<char> = s.chars().filter(|&c| !java_is_whitespace(c)).collect();
    let mut m = HashMap::new();
    for w in cp.windows(2) {
        *m.entry((w[0], w[1])).or_insert(0) += 1;
    }
    m
}

/// Dice coefficient of the character bigrams (spaces left out, counted with
/// repeats) of two texts.
pub fn dice(a: &str, b: &str) -> f64 {
    let (ca, cb) = (bigrams(a), bigrams(b));
    let na: u32 = ca.values().sum();
    let nb: u32 = cb.values().sum();
    if na == 0 || nb == 0 {
        return 0.0;
    }
    let both: u32 = ca
        .iter()
        .map(|(k, v)| (*v).min(cb.get(k).copied().unwrap_or(0)))
        .sum();
    2.0 * both as f64 / (na + nb) as f64
}

static NOT_LETTER: LazyLock<Regex> = LazyLock::new(|| p(r"[\p{P}\p{S}\s]"));

fn letters(s: &str) -> usize {
    j::replace(&NOT_LETTER, s, "", 0).chars().count()
}

/// A kana input whose output is its own sound in Devanagari (a place name read
/// the same as the turn before, written in kanji there) is translated right
/// whatever the earlier turn gave (magi.638: the retry wrote it wrong).
pub fn sound_of_input(input: &str, output: &str) -> bool {
    let k = j::replace(&NOT_LETTER, input, "", 0);
    if len16(&k) < 2 {
        return false;
    }
    let kata: Option<String> = k
        .chars()
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60),
            'ァ'..='ヺ' | 'ー' => Some(c),
            _ => None,
        })
        .collect();
    let Some(sound) = kata.as_deref().and_then(transliterate) else {
        return false;
    };
    dice(&sound, &j::replace(&NOT_LETTER, output, "", 0)) >= COPY_MIN_OUTPUT_OVERLAP
}

/// The index of the turn (source, translation) whose translation the output
/// repeats for a different input; short replies (はい。) repeat honestly.
pub fn copied_turn(input: &str, output: &str, turns: &[(&str, &str)]) -> Option<usize> {
    if len16(j::trim(output)) < 5 || sound_of_input(input, output) {
        return None;
    }
    turns.iter().rposition(|(src, tr)| {
        dice(output, tr) >= COPY_MIN_OUTPUT_OVERLAP && dice(input, src) < COPY_MAX_INPUT_OVERLAP
    })
}

/// A short output equal to the last turn's translation, for an input of at least
/// 4 letters unlike that turn's (なぜ。-> किन? then four other sentences all came
/// back as किन?); a short input (はい。 after はい。) repeats honestly.
pub fn repeats_last_short(input: &str, output: &str, turns: &[(&str, &str)]) -> bool {
    let Some((src, tr)) = turns.last() else {
        return false;
    };
    j::trim(output) == j::trim(tr)
        && letters(input) >= 4
        && !sound_of_input(input, output)
        && dice(input, src) < COPY_MAX_INPUT_OVERLAP
}

// ---------------- a sentence dropped (droppedSentence) ----------------

static JA_SENTENCE: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！？!?])"));
static NE_SENTENCE: LazyLock<Regex> = LazyLock::new(|| p("(?<=[।!?？])"));

fn count_in(re: &Regex, t: &str) -> usize {
    j::split(t, re)
        .into_iter()
        .filter(|x| !j::trim(x).is_empty())
        .count()
}

/// The source has two or more sentences and the output fewer (either direction;
/// `ja_source`: Japanese to Nepali).
pub fn dropped_sentence(source: &str, output: &str, ja_source: bool) -> bool {
    if ja_source {
        let n = count_in(&JA_SENTENCE, source);
        n >= 2 && count_in(&NE_SENTENCE, output) < n
    } else {
        let n = count_in(&NE_SENTENCE, source);
        n >= 2 && count_in(&JA_SENTENCE, output) < n
    }
}

/// The source's sentences, trimmed, blank ones left out.
pub fn sentences(text: &str, ja_source: bool) -> Vec<&str> {
    let re: &Regex = if ja_source {
        &JA_SENTENCE
    } else {
        &NE_SENTENCE
    };
    j::split(text, re)
        .into_iter()
        .map(j::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

// ---------------- the loop guard (PlamoEngine.loopCut) ----------------

/// The copies in a row that make a loop: 3, or one more than the source has.
pub fn loop_copies(source_repeats: usize) -> usize {
    if source_repeats >= 3 {
        source_repeats + 1
    } else {
        3
    }
}

static KEY_PUNCT: LazyLock<Regex> = LazyLock::new(|| p(r"[\p{P}।॥]"));

fn word_key(w: &str) -> String {
    j::replace(&KEY_PUNCT, w, "", 0)
}

/// Where a loop at the end of `t` starts to repeat: the last complete words are
/// one group of 1-4 words `loop_copies` times in a row (punctuation ignored).
/// Returns the byte index after the copies the source has (one when it says no
/// phrase three times): the text to keep. A word still being written (no space
/// after it) is not counted. `source_repeats`: the times the Japanese source
/// says one phrase in a row (crate::check::traps::ja_repeats; 0 for Nepali).
pub fn loop_cut(t: &str, source_repeats: usize) -> Option<usize> {
    let copies = loop_copies(source_repeats);
    // the copies the source has (copies - 1 when that is 3 or more), else one
    let keep = if copies > 3 { copies - 1 } else { 1 };
    // complete words only: the last one is still being written when no space follows it
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in t.char_indices() {
        if java_is_whitespace(c) {
            if let Some(s) = start.take() {
                words.push((s, i));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    let m = words.len();
    for g in 1..=4 {
        if m < copies * g {
            break;
        }
        let base = m - copies * g;
        let same = (0..g).all(|k| {
            let (s, e) = words[base + k];
            let a = word_key(&t[s..e]);
            len16(&a) >= 2
                && (1..copies).all(|c| {
                    let (s2, e2) = words[base + c * g + k];
                    word_key(&t[s2..e2]) == a
                })
        });
        if same {
            return Some(words[base + keep * g - 1].1);
        }
    }
    None
}

/// The most tokens a translation of `text` may take: generous for Nepali written
/// from short Japanese (more tokens per meaning), and it bounds a looping output
/// (PlamoTranslator.maxTokens).
pub fn max_tokens(text: &str) -> usize {
    (48 + 3 * len16(text)).min(512)
}

#[cfg(test)]
mod tests;
