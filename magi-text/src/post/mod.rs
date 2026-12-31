//! Output finishing, as the Android app does it: jane.JaNeTranslator.finishJa /
//! finishNe, NePostEditor, NeWordFix and CareRegister. Japanese loses spaces,
//! list marks and looped clauses; Nepali gets clean spacing, the danda, its
//! own words for the Hindi ones the model slips in, and the care-training
//! wording of the owner's NG/OK table.
//!
//! In step with the Android app's commit ff366521 (2026-12-18). Pure
//! functions; every pattern is compiled once and shared by all threads.
use crate::check::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

mod care;
pub mod ja_about;
pub mod ja_tone;
pub mod ja_unsaid;
pub mod ne_digits;
pub mod vi_unsaid;
pub use care::care_fix;

#[cfg(test)]
mod tests;

// ---------------------------------------------------------------- Japanese

/// Java's `\s` as Android reads it.
fn is_space(c: char) -> bool {
    j::space(c)
}

/// JaNeTranslator.finishJa: no spaces (one stays between two Latin letters or
/// digits: "New York", "iPhone 15"), no leading list mark, no looped clause.
pub fn finish_ja(ja: &str) -> String {
    let t = j::trim(ja);
    let mut out = String::with_capacity(t.len());
    // the last character before a run of spaces (runs are maximal, so never a space)
    let mut before: Option<char> = None;
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if is_space(c) {
            while it.peek().copied().is_some_and(is_space) {
                it.next();
            }
            let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            if latin(before) && latin(it.peek().copied()) {
                out.push(' ');
            }
            continue;
        }
        // Java marks the kept gaps with U+0000 and turns every U+0000 into a space
        out.push(if c == '\0' { ' ' } else { c });
        before = Some(c);
    }
    collapse_ja(strip_list_marker(&out))
}

/// Java's Character.isDigit on one UTF-16 unit: the decimal digits of the BMP.
fn java_is_digit(c: char) -> bool {
    matches!(c,
        '\u{0030}'..='\u{0039}' | '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}'
        | '\u{07C0}'..='\u{07C9}' | '\u{0966}'..='\u{096F}' | '\u{09E6}'..='\u{09EF}'
        | '\u{0A66}'..='\u{0A6F}' | '\u{0AE6}'..='\u{0AEF}' | '\u{0B66}'..='\u{0B6F}'
        | '\u{0BE6}'..='\u{0BEF}' | '\u{0C66}'..='\u{0C6F}' | '\u{0CE6}'..='\u{0CEF}'
        | '\u{0D66}'..='\u{0D6F}' | '\u{0DE6}'..='\u{0DEF}' | '\u{0E50}'..='\u{0E59}'
        | '\u{0ED0}'..='\u{0ED9}' | '\u{0F20}'..='\u{0F29}' | '\u{1040}'..='\u{1049}'
        | '\u{1090}'..='\u{1099}' | '\u{17E0}'..='\u{17E9}' | '\u{1810}'..='\u{1819}'
        | '\u{1946}'..='\u{194F}' | '\u{19D0}'..='\u{19D9}' | '\u{1A80}'..='\u{1A89}'
        | '\u{1A90}'..='\u{1A99}' | '\u{1B50}'..='\u{1B59}' | '\u{1BB0}'..='\u{1BB9}'
        | '\u{1C40}'..='\u{1C49}' | '\u{1C50}'..='\u{1C59}' | '\u{A620}'..='\u{A629}'
        | '\u{A8D0}'..='\u{A8D9}' | '\u{A900}'..='\u{A909}' | '\u{A9D0}'..='\u{A9D9}'
        | '\u{A9F0}'..='\u{A9F9}' | '\u{AA50}'..='\u{AA59}' | '\u{ABF0}'..='\u{ABF9}'
        | '\u{FF10}'..='\u{FF19}')
}

/// JaNeTranslator.stripListMarker: a leading list mark ("- こんにちは", "・はい")
/// goes, but not the sign of a negative number ("-5度", "・-5度" keeps "-5度").
pub fn strip_list_marker(t: &str) -> &str {
    const MARKS: &str = "-‐‑–—・*−";
    const MINUS: &str = "-‐‑–−";
    let mut n = 0;
    let mut last = None;
    for c in t.chars() {
        if !MARKS.contains(c) {
            break;
        }
        n += c.len_utf8();
        last = Some(c);
    }
    let Some(last) = last else {
        return t;
    };
    let mut rest = t[n..].chars();
    let digit_next = match rest.next() {
        Some('.') => rest.next().is_some_and(java_is_digit),
        Some(c) => java_is_digit(c),
        None => false,
    };
    if digit_next && MINUS.contains(last) {
        n -= last.len_utf8();
    }
    &t[n..]
}

/// JaNeTranslator.collapseJa: a clause the model looped ("ありがとう。ありがとう。")
/// is kept once. Clauses end after 。！？、.
pub fn collapse_ja(ja: &str) -> String {
    let mut out = String::with_capacity(ja.len());
    // the clause kept last (a skipped clause equals it)
    let mut last = "";
    let mut start = 0;
    let ends = ja
        .char_indices()
        .filter(|&(_, c)| matches!(c, '。' | '！' | '？' | '、'))
        .map(|(i, c)| i + c.len_utf8())
        .chain((!ja.is_empty()).then_some(ja.len()));
    for end in ends {
        if end <= start {
            continue;
        }
        let part = &ja[start..end];
        if part != last {
            out.push_str(part);
        }
        last = part;
        start = end;
    }
    out
}

static NE_KIN_VOCATIVE: LazyLock<Regex> =
    LazyLock::new(|| p(r"^\s*(दिदी|दाइ|दाजु|भाइ|बहिनी)\s*[,،]"));
static JA_KIN_VOCATIVE: LazyLock<Regex> = LazyLock::new(|| {
    p("^(お姉さん|姉さん|お姉ちゃん|お兄さん|兄さん|お兄ちゃん|お父さん|父さん|弟|妹|弟さん|妹さん)[、,]")
});
static NE_HONORIFIC_THIRD: LazyLock<Regex> = LazyLock::new(|| p("उहा[ँं]"));
static NE_GENDERED_PERSON: LazyLock<Regex> = LazyLock::new(|| {
    p("केटा|केटी|श्रीमान|श्रीमती|दाइ|दिदी|बहिनी|भाइ|आमा|बुबा|बाबा|हजुरबा|हजुरआमा|महिला|पुरुष|छोरा|छोरी|अंकल|आन्टी|म्याडम|दाजु")
});
// 彼は / 彼女の ... not 彼ら / 彼女たち (plural) nor a word such as 彼岸 (no particle follows)
static JA_GUESSED_PRONOUN: LazyLock<Regex> = LazyLock::new(|| p("彼女?([はがのを])"));
static JA_GUESSED_ELSE: LazyLock<Regex> = LazyLock::new(|| p("彼女?(?=[にもとへ])"));

/// 800 मिलि मात्र पिउनुभयो came out as 800mlしか飲まれました (2026-12-31): しか after an amount
/// with no ない in its clause is だけ.
static ONLY_WITHOUT_NOT: LazyLock<Regex> = LazyLock::new(|| {
    p(
        "(?<=[0-9０-９一二三四五六七八九十半](?:[A-Za-zａ-ｚ㎎㎏㏄%％℃]{1,3}|ミリ|リットル|グラム|キロ|錠|個|回|人|名|杯|本|口|滴|枚|分|粒|包|時間|日|歩|単位|切れ|度|つ)?)しか(?=(?:(?!な[いくか]|無[いく]|ません|ず|ぬ)[^。、！!？?]){1,24}(?:ました|ます|です|でした|た|る)(?:[。、！!？?]|$))",
    )
});

/// JaNeTranslator.finishJa(ja, sourceNe): as `finish_ja`; a call at the start of
/// the Nepali (दिदी, / दाइ,) is a colleague called, not a sister or a father
/// (すみません、); a 彼 / 彼女 the model guessed for the honorific उहाँ (no
/// gender) is あの方, once, unless the source names a gendered person.
pub fn finish_ja_from_ne(ja: &str, source_ne: &str) -> String {
    let mut t = j::replace(&ONLY_WITHOUT_NOT, &finish_ja(ja), "だけ", 0);
    if j::is_match(&NE_KIN_VOCATIVE, source_ne) {
        t = j::replace(&JA_KIN_VOCATIVE, &t, "すみません、", 1);
    }
    if !j::is_match(&NE_HONORIFIC_THIRD, source_ne) || j::is_match(&NE_GENDERED_PERSON, source_ne) {
        return t;
    }
    // यो उहाँको होइन: これは彼のものではありません said "this is not a thing" without 彼の
    let d = j::replace(&ja_unsaid::OWNER, &t, "あの方の", 0);
    let mut d = j::replace(&JA_GUESSED_ELSE, &d, "あの方", 0);
    // the first one says whom it is about, the ones after it go
    if !d.contains("あの方") {
        d = j::replace_java(&JA_GUESSED_PRONOUN, &d, "あの方$1", 1);
    }
    j::replace(&JA_GUESSED_PRONOUN, &d, "", 0).replace("。、", "。")
}

// ---------------------------------------------------------------- Nepali

// words Nepali never says twice in a row (unlike धेरै धेरै, बिस्तारै बिस्तारै, which are kept)
static NEVER_DOUBLED: LazyLock<Regex> = LazyLock::new(|| {
    p(
        r"(?<![\u0900-\u0963\u0966-\u097F])(कृपया|पनि|तर|तपाईं|तपाईंले|तपाईंलाई)(?:\s+\1)+(?![\u0900-\u0963\u0966-\u097F])",
    )
});
// a case ending written twice on one word (बिरामीलाईलाई, घरकोको); मा alone is not taken (आमामा, मामा)
static DOUBLED_POSTPOSITION: LazyLock<Regex> = LazyLock::new(|| {
    p(
        r"(?<=[\u0900-\u0963\u0966-\u097F])(लाई|ले|को|बाट|सँग|सित|देखि|सम्म|हरू)\1(?![\u0900-\u0963\u0966-\u097F])",
    )
});
static SPACE_BEFORE_PUNCT: LazyLock<Regex> = LazyLock::new(|| p(r"\s+([।?!,])"));
static DANDAS: LazyLock<Regex> = LazyLock::new(|| p("।{2,}"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| p(r"\s+"));

/// NePostEditor.edit: NFC, `|` as the danda, a Latin full stop as the danda
/// (not after an abbreviation), no space before punctuation, one danda, looped
/// words collapsed, words Nepali never doubles, a case ending written twice,
/// the Hindi words of `ne_word_fix`.
pub fn ne_edit(ne: &str) -> String {
    let t = j::nfc(ne).replace('|', "।");
    let t = period_to_danda(&t);
    let t = j::replace_java(&SPACE_BEFORE_PUNCT, &t, "$1", 0);
    let t = j::replace(&DANDAS, &t, "।", 0);
    let t = collapse_repeats(&j::split(j::trim(&t), &SPACES));
    let t = j::replace_java(&NEVER_DOUBLED, &t, "$1", 0);
    let t = j::replace_java(&DOUBLED_POSTPOSITION, &t, "$1", 0);
    j::trim(&ne_word_fix(&t)).to_string()
}

// Nepali abbreviations written with a Latin period: रु. 100 (Rs.), डा. (Dr.), प्रा. (Prof.),
// नं. (No.), वि.सं. / ई.सं. (calendar eras), कि.मि. (km) ...: their period is no full stop
const ABBREVIATIONS: &[&str] = &[
    "रु",
    "डा",
    "प्रा",
    "नं",
    "सं",
    "वि",
    "ई",
    "कि",
    "मि",
    "से",
    "पृ",
    "जि",
    "गा",
    "पा",
    "न",
    "स",
    "प्र",
    "उ",
    "अ",
    "क्र",
    "इ",
    "श्री",
];
// a Devanagari word (letters and signs, no digits, no danda) directly before a Latin period
static WORD_PERIOD: LazyLock<Regex> =
    LazyLock::new(|| p(r"([\u0900-\u0963\u0970-\u097F]+)\s*\.(?=\s|$)"));

/// NePostEditor.periodToDanda: a Latin period after a Devanagari word is the
/// danda, except after an abbreviation or a digit (१. a list item).
pub fn period_to_danda(t: &str) -> String {
    j::replace_all_with(&WORD_PERIOD, t, |c| {
        let w = j::group(c, 1);
        let mark = if ABBREVIATIONS.contains(&w) {
            '.'
        } else {
            '।'
        };
        format!("{w}{mark}")
    })
}

/// NePostEditor.collapseRepeats: a loop of the model ("घर घर घर घर"). Nepali
/// also doubles words on purpose (धेरै धेरै, बिस्तारै बिस्तारै), so one word said
/// three or more times is kept twice, a phrase of two or three words said three
/// or more times once, and anything said twice stays.
pub fn collapse_repeats(words: &[&str]) -> String {
    let mut v: Vec<&str> = words.iter().copied().filter(|w| !w.is_empty()).collect();
    'again: loop {
        for n in (1..=3).rev() {
            let mut i = 0;
            while i + 3 * n <= v.len() {
                let mut reps = 1;
                while i + (reps + 1) * n <= v.len()
                    && v[i..i + n] == v[i + reps * n..i + (reps + 1) * n]
                {
                    reps += 1;
                }
                if reps >= 3 {
                    let keep = if n == 1 { 2 } else { 1 };
                    v.drain(i + keep * n..i + reps * n);
                    continue 'again;
                }
                i += 1;
            }
        }
        break;
    }
    v.join(" ")
}

/// NeWordFix: whole-word replacements in a Nepali translation (Hindi words the
/// models slip in: हाँ, आईना, अब से). The words are data (`ne_word_fix.tsv`,
/// wrong TAB right), the same file as the Android app's.
static WORD_FIX: LazyLock<Vec<(Regex, String)>> = LazyLock::new(|| {
    include_str!("ne_word_fix.tsv")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 2 || f[0].is_empty() {
                return None;
            }
            let pat = format!(
                r"(?<![\u0900-\u0963\u0966-\u097F]){}(?![\u0900-\u0963\u0966-\u097F])",
                j::quote(f[0])
            );
            Some((p(&pat), f[1].to_string()))
        })
        .collect()
});

pub fn ne_word_fix(ne: &str) -> String {
    let mut t = ne.to_string();
    for (wrong, right) in WORD_FIX.iter() {
        if j::is_match(wrong, &t) {
            t = j::replace(wrong, &t, right, 0);
        }
    }
    t
}

// a bracketed part in Japanese script inside the Nepali: the model copied the source's abbreviation
static JA_IN_BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| p(r"\s*[（(][\s\p{IsHan}\p{IsHiragana}\p{IsKatakana}ー・、]+[)）]"));
static LATIN_MIDDLE_DOT: LazyLock<Regex> = LazyLock::new(|| p("(?<=[A-Za-z0-9])・(?=[A-Za-z0-9])"));

/// JaNeTranslator.finishNe: `ne_edit`; a bracketed Japanese abbreviation (特養)
/// copied from the source goes; the Japanese middle dot is no Nepali (JCS・GCS ->
/// JCS/GCS, otherwise a space); a dropped half hour comes back; the source's
/// full stop, question or exclamation mark is given to a Nepali without one.
pub fn finish_ne(ne: &str, source_ja: &str) -> String {
    let t = j::replace(&JA_IN_BRACKETS, &ne_edit(ne), "", 0);
    let t = j::replace(&LATIN_MIDDLE_DOT, j::trim(&t), "/", 0).replace('・', " ");
    let mut t = half_hour(&t, source_ja);
    let Some(last) = t.chars().last() else {
        return t;
    };
    if !"।?!॥".contains(last) {
        match j::trim(source_ja).chars().last() {
            Some('。' | '．' | '.') => t.push('।'),
            Some('？' | '?') => t.push('?'),
            Some('！' | '!') => t.push('!'),
            _ => {}
        }
    }
    t
}

static JA_HALF_HOUR: LazyLock<Regex> = LazyLock::new(|| p("([0-9０-９]{1,2})時(?:半|30分|三十分)"));
const NE_DIGITS: [char; 10] = ['०', '१', '२', '३', '४', '५', '६', '७', '८', '९'];

/// JaNeTranslator.halfHour: 10時半 came out as १० बजे (the model drops the half
/// hour); it is put back as १०:३० बजे, the form the model writes itself.
pub fn half_hour(ne: &str, ja: &str) -> String {
    if ne.contains("३०") || ne.contains("30") || ne.contains("साढे") {
        return ne.to_string();
    }
    let ja = j::nfkc(ja);
    let mut ne = ne.to_string();
    for c in JA_HALF_HOUR.captures_iter(ja.as_str()).flatten() {
        let h = j::group(&c, 1);
        let dev: String = h
            .chars()
            .map(|d| NE_DIGITS[d as usize - '0' as usize])
            .collect();
        for hh in [dev.as_str(), h] {
            if let Some(at) = hour_before_baje(&ne, hh) {
                ne.insert_str(at + hh.len(), if hh == h { ":30" } else { ":३०" });
                break;
            }
        }
    }
    ne
}

/// Where `hh` stands as an hour: not after a digit or a colon, and before बजे
/// (`(?<![०-९0-9:])hh\s*बजे`, the first such place).
fn hour_before_baje(ne: &str, hh: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(k) = ne[from..].find(hh) {
        let at = from + k;
        let free = ne[..at]
            .chars()
            .last()
            .is_none_or(|c| !matches!(c, '०'..='९' | '0'..='9' | ':'));
        if free
            && ne[at + hh.len()..]
                .trim_start_matches(is_space)
                .starts_with("बजे")
        {
            return Some(at);
        }
        from = at + hh.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The Nepali output of a Japanese source, as the Android app finishes a
/// model's translation: `finish_ne`, then है for a Japanese ね and जी for a
/// copied honorific (`prep::ne_particles`), then the care-training wording.
pub fn finish_ne_output(source_ja: &str, ne: &str) -> String {
    care_fix(
        source_ja,
        &crate::prep::ne_particles(source_ja, &finish_ne(ne, source_ja)),
    )
}
