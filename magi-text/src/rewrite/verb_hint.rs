//! NeVerbHint: the form in which a Nepali verb is given as a hint. The word lists hold the
//! infinitive (बढार्नु, to sweep), which is right for a request (掃いてください); in a statement the
//! model completed it to the polite "you" (掃きました -> बढार्नुभयो). So 掃きました gets बढारेँ,
//! 掃きませんでした बढारिनँ, 掃いて、 बढारेर; なめないで、呼んでください नचाटीकन, "without licking".
use super::{subject, tables};
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

struct Tables {
    /// what happens to somebody, not what he does
    happens: HashSet<&'static str>,
    negative: Regex,
    did: Regex,
    did_not: Regex,
    having: Regex,
    honorific: Regex,
    doer: Regex,
    clause_end: Regex,
    no: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("NeVerbHint.{n}"));
    Tables {
        happens: tables::words("NeVerbHint.HAPPENS"),
        negative: p("NEGATIVE"),
        did: p("DID"),
        did_not: p("DID_NOT"),
        having: p("HAVING"),
        honorific: p("HONORIFIC"),
        doer: p("DOER"),
        clause_end: p("CLAUSE_END"),
        no: j::p(r"(^| )न(?=\S+$)"),
    }
});

/// `target` as `text` asks for it; `source`: its words in `text`.
pub fn fit(text: &str, source: &str, target: &str) -> String {
    let same = || target.to_string();
    let Some(from) = text.find(source).filter(|_| !source.is_empty()) else {
        return same();
    };
    let goes_on = text[from + source.len()..].starts_with('、');
    // बन्द गर्नु हुँदैन, "must not": before 、 it is "without" as well (電気を消さないで、待ってください)
    if let Some(verb) = target.strip_suffix("नु हुँदैन") {
        if source.ends_with("ないで") && goes_on {
            let last = verb.rfind(' ').map_or(0, |i| i + 1);
            return without(source, &format!("{}न{}", &verb[..last], &verb[last..]));
        }
    }
    if let Some(request) = target.strip_suffix("नुहोस्") {
        return if source.ends_with("ないで") && goes_on {
            without(source, request)
        } else {
            same()
        };
    }
    if !target.ends_with("नु") {
        return same();
    }
    let mut at = from + source.len();
    // 掃いて, 拾った: the ending is in the words
    if let Some(c) = source
        .chars()
        .next_back()
        .filter(|c| "てでただ".contains(*c))
    {
        at -= c.len_utf8();
    }
    let t = &*T;
    let end = t.clause_end.find_from_pos(text, at).ok().flatten();
    let rest = &text[at..end.map_or(text.len(), |m| m.start())];
    let negative = j::is_match(&t.negative, target);
    if j::is_match(&t.having, rest) {
        return if negative {
            same()
        } else {
            stem(target, "ेर", "एर")
        };
    }
    let did = j::is_match(&t.did, rest);
    if t.happens.contains(target) {
        return if did {
            stem(target, "्यो", "यो")
        } else {
            same()
        };
    }
    if subject::someone_else(text, from)
        || j::is_match(&t.honorific, source)
        || j::is_match(&t.doer, &text[..from])
    {
        return same();
    }
    if did {
        return if negative {
            stem(&j::replace_java(&t.no, target, "$1", 1), "िनँ", "इनँ")
        } else {
            stem(target, "ेँ", "एँ")
        };
    }
    if !negative && j::is_match(&t.did_not, rest) {
        return stem(target, "िनँ", "इनँ");
    }
    same()
}

/// नचाट् -> नचाटीकन, नचलाउ -> नचलाईकन, नजा -> नगईकन: the request without its ending.
fn without(source: &str, request: &str) -> String {
    match source {
        // बन्द नगरीकन became "not without closing", फोहोर नगरीकन "without not dirtying"
        "閉めないで" | "しめないで" => return "नलगाईकन".to_string(),
        "汚さないで" => return "नफोहोरीकन".to_string(),
        _ => {}
    }
    let (before, last) = request.split_at(request.rfind(' ').map_or(0, |i| i + 1));
    let whole = match last {
        "नजा" => "नगईकन",
        "नलैजा" if before.is_empty() => "लैजानु नगरी",
        "नलैजा" => "नलगीकन",
        "नरु" => "नरोईकन",
        "नछु" => "नछोईकन",
        "नधु" => "नधोईकन",
        "नहु" => "नभईकन",
        _ => {
            let end = last.chars().next_back().unwrap_or(' ');
            let root = last.strip_suffix(['्', 'उ']).unwrap_or(last);
            let vowel = "उािीुूेैोौ".contains(end);
            return format!("{before}{root}{}", if vowel { "ईकन" } else { "ीकन" });
        }
    };
    format!("{before}{whole}")
}

/// बढार्नु -> बढार + ेँ, लगाउनु -> लगा + एँ, जानु -> ग + एँ
fn stem(verb: &str, after_consonant: &str, after_vowel: &str) -> String {
    let word = verb.rfind(' ').map_or(0, |i| i + 1);
    let (before, last) = verb.split_at(word);
    let (root, ending) = match last {
        "जानु" => ("ग", after_vowel),
        "रुनु" => ("रो", after_vowel),
        "धुनु" => ("धो", after_vowel),
        "आउनु" => ("आ", after_vowel),
        "बिर्सनु" => ("बिर्स", after_consonant),
        _ => match last.strip_suffix("्नु") {
            Some(r) => (r, after_consonant),
            None if last.ends_with("ाउनु") => {
                (last.strip_suffix("उनु").unwrap_or(last), after_vowel)
            }
            None => (last.strip_suffix("नु").unwrap_or(last), after_vowel),
        },
    };
    format!("{before}{root}{ending}")
}
