//! Glossary hints beside the text: fixed expressions (FixedTerms: 明後日 -> पर्सि, अस्ति ->
//! おととい), everyday words the model does not know (HintWords, `rules/hint_words.tsv`), and
//! the glossary entries that make this model's translation worse (HintSkip).
use super::{tables, verb_hint, vi_names};
use crate::check::jregex as j;
use crate::glossary::Term;
use crate::in_use::InUse;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

const FIXED: &str = include_str!("../rules/fixed_terms.tsv");
/// this version only: the Android tables are written over at each sync
const OWN: &str = include_str!("../rules/fixed_terms_own.tsv");
const SKIP: &str = include_str!("../rules/hint_skip.tsv");
const WORDS: &str = include_str!("../rules/hint_words.tsv");
/// Hints for everyday words in one text.
const MAX: usize = 8;

/// A pattern compiled when it is first needed: a text meets a few of the many.
struct Lazy {
    java: String,
    re: OnceLock<Regex>,
}

impl Lazy {
    fn new(java: String) -> Lazy {
        Lazy {
            java,
            re: OnceLock::new(),
        }
    }
    fn get(&self) -> &Regex {
        self.re.get_or_init(|| j::p(&self.java))
    }
}

fn optional(java: &str) -> Option<Lazy> {
    (!java.is_empty()).then(|| Lazy::new(java.to_string()))
}

fn way(src: &str, tgt: &str) -> String {
    format!("{src}>{tgt}")
}

// ---------------- FixedTerms ----------------

struct Rule {
    re: Lazy,
    out: &'static str,
    /// words in the text with which the expression is another one
    unless: Option<Lazy>,
}

type Fixed = HashMap<String, (Vec<Rule>, j::Near)>;

static RULES: LazyLock<Fixed> = LazyLock::new(|| read(FIXED));
static OWN_RULES: LazyLock<Fixed> = LazyLock::new(|| read(OWN));

fn read(rows: &'static str) -> Fixed {
    let mut m: HashMap<String, Vec<Rule>> = HashMap::new();
    for l in tables::lines(rows) {
        let c: Vec<&str> = l.split('\t').collect();
        m.entry(way(c[0], c[1])).or_default().push(Rule {
            re: Lazy::new(c[2].to_string()),
            out: c[3],
            unless: optional(c[4]),
        });
    }
    let near = |rules: &[Rule]| j::Near::new(rules.iter().map(|r| r.re.java.as_str()));
    m.into_iter()
        .map(|(way, rules)| {
            let near = near(&rules);
            (way, (rules, near))
        })
        .collect()
}

/// `terms` and the hints for the fixed expressions of `text`.
pub fn fixed(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let glossary = terms.len();
    add_fixed(&RULES, src, tgt, text, terms, glossary)
}

/// The same for the expressions only this version has.
pub fn own(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let glossary = terms.len();
    add_fixed(&OWN_RULES, src, tgt, text, terms, glossary)
}

/// Both, as FixedTerms.addFixed: only an entry of `terms` keeps a rule's hint out, not another rule's hint.
pub fn all_fixed(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let glossary = terms.len();
    let terms = add_fixed(&RULES, src, tgt, text, terms, glossary);
    add_fixed(&OWN_RULES, src, tgt, text, terms, glossary)
}

/// `glossary`: how many of `terms` are the glossary's
fn add_fixed(
    all: &Fixed,
    src: &str,
    tgt: &str,
    text: &str,
    mut terms: Vec<Term>,
    glossary: usize,
) -> Vec<Term> {
    let Some((rules, near)) = all.get(&way(src, tgt)) else {
        return terms;
    };
    let nfc;
    let text = if src == "vi" {
        nfc = j::nfc(text); // họ in two characters is not "ho"
        &nfc
    } else {
        text
    };
    // bà Yamada tỉnh rồi is found as bà tỉnh rồi
    let bare = if src == "vi" {
        vi_names::unnamed(text)
    } else {
        None
    };
    for r in near.of_either(rules, text, bare.as_ref().map(|b| b.text.as_str())) {
        let in_text = j::captures(r.re.get(), text).map(|c| (c, text));
        let found = in_text.or_else(|| {
            let bare = bare.as_ref()?;
            Some((bare.captures(r.re.get())?, bare.text.as_str()))
        });
        let Some((c, within)) = found else {
            continue;
        };
        if r.unless
            .as_ref()
            .is_some_and(|u| j::is_match(u.get(), within))
        {
            continue;
        }
        let said = j::group(&c, 0);
        // a glossary entry for the same words is kept instead
        if terms[..glossary].iter().any(|t| t.source.contains(said)) {
            continue;
        }
        let target = if r.out.contains("$1") {
            r.out.replace("$1", &j::nfkc(j::group(&c, 1)))
        } else if tgt == "ne" {
            verb_hint::fit(text, said, r.out)
        } else {
            r.out.to_string()
        };
        terms.push(Term {
            source: said.to_string(),
            target,
        });
    }
    terms
}

// ---------------- HintSkip ----------------

struct Skip {
    way: &'static str,
    word: &'static str,
    target: &'static str,
    /// the hint stays when the text has this
    unless: Option<Lazy>,
}

static SKIPS: LazyLock<Vec<Skip>> = LazyLock::new(|| {
    tables::lines(SKIP)
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            Skip {
                way: c[0],
                word: c[1],
                target: c[2],
                unless: optional(c[3]),
            }
        })
        .collect()
});

/// `terms` without the built-in entries the model is better off without. A facility's own
/// translation of the word stays.
pub fn skip(src: &str, tgt: &str, text: &str, mut terms: Vec<Term>) -> Vec<Term> {
    let way = way(src, tgt);
    terms.retain(|t| {
        !SKIPS.iter().any(|s| {
            s.way == way
                && s.word == t.source
                && s.target == t.target
                && !s
                    .unless
                    .as_ref()
                    .is_some_and(|u| j::is_match(u.get(), text))
        })
    });
    terms
}

// ---------------- HintWords ----------------

pub(crate) struct Word {
    key: String,
    target: String,
    re: Lazy,
}

type WordLists = HashMap<&'static str, Vec<Word>>;

/// "ja>ne" ...: longest key first. The user can change this table in the settings.
pub(crate) static WORD_LISTS: InUse<WordLists> = InUse::new(|| read_words(WORDS));

pub(crate) fn read_words(rows: &str) -> WordLists {
    let mut m: WordLists = HashMap::new();
    let mut at: HashMap<(&str, String), usize> = HashMap::new();
    for l in tables::lines(rows) {
        let l = j::nfc(l);
        let c: Vec<&str> = l.split('\t').collect();
        if c.len() < 6 {
            continue;
        }
        for (way, forms, target) in [
            ("ja>ne", c[0], c[1]),
            ("ja>vi", c[0], c[2]),
            ("ne>ja", c[4], c[3]),
            ("vi>ja", c[5], c[3]),
        ] {
            if forms == "-" || target == "-" {
                continue;
            }
            let lang = &way[..2];
            let list = m.entry(way).or_default();
            for f in forms.split('|').filter(|f| !f.is_empty()) {
                // a spelling stands once in the list; when a row the user added has it too, that row is used
                match at.get(&(way, f.to_string())) {
                    Some(&i) => list[i].target = target.to_string(),
                    None => {
                        at.insert((way, f.to_string()), list.len());
                        list.push(Word {
                            key: key(lang, f),
                            target: target.to_string(),
                            re: Lazy::new(word_pattern(lang, f)),
                        });
                    }
                }
            }
        }
    }
    for v in m.values_mut() {
        v.sort_by_key(|w| std::cmp::Reverse(w.key.chars().count()));
    }
    m
}

/// What the cheap test compares: Vietnamese without case, ँ/ं as one.
fn key(lang: &str, s: &str) -> String {
    if lang == "vi" {
        vi_tone(&s.to_lowercase())
    } else {
        s.replace('ँ', "ं")
    }
}

/// The old tone placement (hoà, khoẻ, thuỷ) moved to the first vowel (hòa, khỏe, thủy); one
/// character for one, case kept.
pub fn vi_tone(s: &str) -> String {
    let mut c: Vec<char> = s.chars().collect();
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let like = |c: char, of: char| {
        if of.is_uppercase() {
            c.to_uppercase().next().unwrap_or(c)
        } else {
            c
        }
    };
    let at = |list: &str, c: char| list.chars().position(|x| x == c);
    for i in 0..c.len().saturating_sub(1) {
        let (v, n) = (low(c[i]), low(c[i + 1]));
        let (k, to, plain) = match v {
            'o' => match (at("àáảãạ", n), at("èéẻẽẹ", n)) {
                (Some(k), _) => (k, "òóỏõọ", 'a'),
                (_, Some(k)) => (k, "òóỏõọ", 'e'),
                _ => continue,
            },
            'u' => match at("ỳýỷỹỵ", n) {
                Some(k) => (k, "ùúủũụ", 'y'),
                None => continue,
            },
            _ => continue,
        };
        c[i] = like(to.chars().nth(k).unwrap_or(v), c[i]);
        c[i + 1] = like(plain, c[i + 1]);
    }
    c.into_iter().collect()
}

// 今日銀行に行く, 最近息切れが多い: the word before is a time word or an adverb, so 銀行 is a word
// of its own
const TIME: &str = "今日|明日|昨日|毎日|今朝|毎朝|今晩|毎晩|昨夜|今夜|午前|午後|先日|今週|先週|来週|毎週|今月|先月|来月|今年|去年|来年|最近|時々|普段|突然|全部|全然|一応|実際|夕方|夜中|深夜|早朝|昼間|日中|当日|翌日|翌朝|週末|平日|時|分|頃|前|後|回|度";
// 森さん, 桃ちゃん: a name, not the wood or the peach
const TITLE: &str = "さん|さま|様|氏|君|くん|ちゃん|殿|先生";
// a form all in hiragana is a word of its own only next to another script, a particle or a
// verb ending (もやしを買った, ねんざした), not inside a longer hiragana word (もやしました)
const HIRA_BEFORE: &str =
    r"(?:(?<![\u3041-\u309F])|(?<=[をがにはでともへやの])|(?<=から|まで|より))";
const HIRA_AFTER: &str = r"(?![\u3041-\u309F])|(?=[をがにはでともへやのか]|から|まで|より|など|だ|って|した|して|しま|しな|しち|しそう|です|でし|なら|しか|ばかり|くらい|ぐらい|さえ|こそ|ね|よ)";
const NE_CASE_MARKERS: &str =
    r"(?:मा|बाट|को|का|की|ले|लाई|सँग|तिर|देखि|सम्म|हरू|भन्दा|मै)(?![\u093E-\u094D])";

struct Beside {
    vi_not_before: HashMap<&'static str, &'static str>,
    vi_not_after: HashMap<&'static str, &'static str>,
    ne_not_before: HashMap<&'static str, &'static str>,
}

/// Words beside which a form is another word (măng tô: a coat, not bamboo shoots).
static BESIDE: LazyLock<Beside> = LazyLock::new(|| Beside {
    vi_not_before: tables::map("HintWords.VI_NOT_BEFORE"),
    vi_not_after: tables::map("HintWords.VI_NOT_AFTER"),
    ne_not_before: tables::map("HintWords.NE_NOT_BEFORE"),
});

/// Glossary.nepaliWord: a term at the start of a word, ending it or followed by a case
/// marker; with `~` at its end a verb stem, in any conjugation.
pub(crate) fn nepali_word(term: &str) -> String {
    let (stem, any) = match term.strip_suffix('~') {
        Some(s) => (s, true),
        None => (term, false),
    };
    let mut rx = String::from(r"(?<![\u0900-\u0963\u0966-\u097F])");
    for c in stem.chars() {
        match c {
            'ँ' | 'ं' => rx.push_str(r"[\u0901\u0902]"),
            c => rx.push_str(&j::quote(&c.to_string())),
        }
    }
    rx.push_str(&if any {
        r"[\u0900-\u0963\u0966-\u097F]*".to_string()
    } else {
        format!(r"(?=$|[^\u0900-\u0963\u0966-\u097F]|{NE_CASE_MARKERS})")
    });
    rx
}

pub(crate) fn is_han(c: char) -> bool {
    static HAN: LazyLock<Regex> = LazyLock::new(|| j::p(r"\p{IsHan}"));
    j::is_match(&HAN, c.encode_utf8(&mut [0; 4]))
}

/// The word on its own: 椅子 not in 車椅子, スイカ not in スイカズラ, 桃 not in 桃さん, đùi not
/// in a longer word.
fn word_pattern(lang: &str, form: &str) -> String {
    if lang == "ne" {
        let not = BESIDE
            .ne_not_before
            .get(form)
            .map_or(String::new(), |n| format!("(?!{n})"));
        return nepali_word(form) + &not;
    }
    if lang == "vi" {
        let low = form.to_lowercase();
        let after = BESIDE
            .vi_not_before
            .get(low.as_str())
            .map_or(String::new(), |n| {
                format!(r"(?!\s+(?:{n})(?![\p{{L}}\p{{M}}]))")
            });
        let before = BESIDE
            .vi_not_after
            .get(low.as_str())
            .map_or(String::new(), |n| {
                format!(r"(?<!(?<![\p{{L}}\p{{M}}])(?:{n})\s)")
            });
        let q = j::quote(&vi_tone(form));
        return format!(r"(?i)(?<![\p{{L}}\p{{M}}]){before}{q}(?![\p{{L}}\p{{M}}]){after}");
    }
    let katakana = |c: char| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー');
    let chars: Vec<char> = form.chars().collect();
    let (Some(&first), Some(&last)) = (chars.first(), chars.last()) else {
        return j::quote(form);
    };
    let hiragana = chars.iter().all(|c| ('\u{3041}'..='\u{309F}').contains(c));
    let long = chars.len() > 3;
    let before = if is_han(first) {
        format!(r"(?:(?<!\p{{IsHan}})|(?<={TIME}))")
    } else if katakana(first) {
        r"(?<![\u30A1-\u30FA・ー])".to_string()
    } else if hiragana && !long {
        HIRA_BEFORE.to_string()
    } else {
        String::new()
    };
    let after = if form.ends_with("曲がらない") {
        // 膝が曲がらないように支える: so that it does not bend, not that it cannot
        "(?!よう)".to_string()
    } else if form.ends_with("ないで") {
        // 飲まないで(ください) asks not to; 飲まないで寝た is "without drinking", and so is
        // 飲まないで、待っていて (verb_hint gives नपिईकन)
        "(?:ください|下さい|(?=ね|よ|[、。！!」]|$))".to_string()
    } else if hiragana && (long || form.ends_with('を')) {
        // ひげを(そる) ends with its particle; a long word is no part of another one
        String::new()
    } else if chars.len() == 1 && is_han(first) {
        format!(r"(?!\p{{IsHan}}|{TITLE})")
    } else if is_han(last) {
        r"(?!\p{IsHan})".to_string()
    } else if katakana(last) {
        format!(r"(?![\u30A1-\u30FA・ー]|{TITLE})")
    } else if hiragana {
        format!("(?:{HIRA_AFTER})")
    } else {
        String::new()
    };
    format!("{before}{}{after}", j::quote(form))
}

/// Matches as character positions.
fn spans(re: &Regex, text: &[char]) -> Vec<(usize, usize)> {
    let s: String = text.iter().collect();
    let mut out = Vec::new();
    let (mut byte, mut n) = (0, 0);
    let mut at = |to: usize| {
        n += s[byte..to].chars().count();
        byte = to;
        n
    };
    for m in re.find_iter(&s).flatten() {
        let a = at(m.start());
        out.push((a, at(m.end())));
    }
    out
}

fn find(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| i + from)
}

struct OneOfTwo {
    body: Regex,
    thing: Regex,
    only: Regex,
    acts: Regex,
}

static ONE_OF_TWO: LazyLock<OneOfTwo> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("HintWords.{n}"));
    OneOfTwo {
        body: p("ONE_OF_BODY"),
        thing: p("ONE_THING"),
        only: p("ONLY_ONE"),
        acts: p("ONE_ACTS"),
    }
});

/// 片方 as "một chiếc" is one of a pair of things (靴, 補聴器), not a hand that does not move or
/// one of the parents.
fn one_of_things(text: &str) -> bool {
    let r = &*ONE_OF_TWO;
    let has = |re: &Regex| j::is_match(re, text);
    !has(&r.body)
        && (has(&r.thing)
            || if text.contains("片方しか") {
                has(&r.only)
            } else {
                !has(&r.acts)
            })
}

/// `terms` and the hints for the everyday words of `text`. A span that is a term already
/// (車椅子) is not read again for a shorter word (椅子); a term inside a longer word of the
/// table (体温 in 体温計) gives way to that word.
pub fn everyday(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let lists = WORD_LISTS.get();
    let Some(list) = lists.get(way(src, tgt).as_str()) else {
        return terms;
    };
    let nfc = j::nfc(text);
    let t = nfc.as_str();
    let read: Vec<char> = if src == "vi" {
        // matched on the new tone placement; as many characters as in t
        vi_tone(t).chars().collect()
    } else {
        t.chars().collect()
    };
    let t: Vec<char> = t.chars().collect();
    let key_text = key(src, &t.iter().collect::<String>());
    let key_chars: Vec<char> = key_text.chars().collect();
    let mut work = read.clone();
    let blank = |work: &mut [char], (a, b): (usize, usize)| {
        let end = b.min(work.len());
        work[a.min(end)..end].fill('\0');
    };
    let mut out = Vec::with_capacity(terms.len());
    for g in terms {
        let gk = key(src, &j::nfc(&g.source));
        let gc: Vec<char> = gk.chars().collect();
        let mut longer = Vec::new();
        if !gc.is_empty() {
            for w in list {
                if w.key.chars().count() <= gc.len() {
                    break; // longest first
                }
                if w.key.contains(&gk) && key_text.contains(&w.key) {
                    longer.extend(spans(w.re.get(), &read));
                }
            }
        }
        let mut own = longer.is_empty();
        let mut at = find(&key_chars, &gc, 0);
        while let Some(i) = at {
            let end = i + gc.len();
            let inside = longer
                .iter()
                .any(|&(a, b)| a <= i && end <= b && b - a > gc.len());
            if !inside {
                own = true;
                blank(&mut work, (i, end));
            }
            at = find(&key_chars, &gc, end);
        }
        if own {
            out.push(g);
        }
    }
    let mut found: Vec<(usize, Term)> = Vec::new();
    for w in list {
        // cheap test before the pattern
        if !key_text.contains(&w.key) {
            continue;
        }
        let one = tgt == "vi" && matches!(w.key.as_str(), "片方" | "片方しか");
        if one && !one_of_things(&nfc) {
            continue;
        }
        // one at a time: a blanked match can free or stop the next one
        let mut first = None;
        let mut from = 0;
        while let Some(&(a, b)) = spans(w.re.get(), &work).iter().find(|s| s.0 >= from) {
            // 飲まないで、…: "without"; đừng uống is right only for a request (我慢しないで、
            // 呼んで is one all the same)
            let without = tgt == "vi"
                && w.key.ends_with("ないで")
                && !w.key.contains("慢し")
                && !w.key.contains("まんし");
            if without && first.is_none() && t.get(b) == Some(&'、') {
                break;
            }
            first.get_or_insert((a, b));
            blank(&mut work, (a, b));
            from = b;
        }
        if let Some((a, b)) = first {
            let source: String = t[a..b].iter().collect(); // as written
            let target = if tgt == "ne" {
                verb_hint::fit(&nfc, &source, &w.target)
            } else {
                w.target.clone()
            };
            found.push((a, Term { source, target }));
        }
    }
    found.sort_by_key(|f| f.0); // in the order of the text
    out.extend(found.into_iter().take(MAX).map(|f| f.1));
    out
}

/// All of FixedTerms.add but the user's own words, for terms of which the translation must hold some.
pub(crate) fn to_given(
    src: &str,
    tgt: &str,
    text: &str,
    given: Vec<(Term, bool)>,
) -> Vec<(Term, bool)> {
    let kept = given.iter().flat_map(|(t, required)| match required {
        true => vec![t.clone()],
        false => skip(src, tgt, text, vec![t.clone()]),
    });
    let t = all_fixed(src, tgt, text, kept.collect());
    let t = everyday(src, tgt, text, super::names::add(src, tgt, text, t));
    crate::glossary::with_flags(t, &given)
}

/// The number of rules and words, every pattern compiled (for the tests).
#[cfg(test)]
pub fn check_all() -> usize {
    let mut n = 0;
    for r in RULES.values().flat_map(|r| &r.0) {
        r.re.get();
        if let Some(u) = &r.unless {
            u.get();
        }
        n += 1;
    }
    for s in SKIPS.iter() {
        if let Some(u) = &s.unless {
            u.get();
        }
        n += 1;
    }
    for w in WORD_LISTS.get().values().flatten() {
        w.re.get();
        n += 1;
    }
    n
}
