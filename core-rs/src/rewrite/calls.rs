//! NeCalls: the person spoken to, at the start or the end of a Nepali sentence (दिदी म घर जान्छु, के
//! गर्ने सर). It is no part of the sentence, speech recognition writes no comma after it, and the
//! model read it as the one who acts (दिदी मैले औषधि खाएँ as 姉は薬を飲みました). The verb agrees with the
//! one who acts and is polite for an elder, so the end of the clause tells the two apart.
use super::{names, ne_spelling, tables};
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

const BOSS: &[&str] = &["सर", "म्याडम", "म्याम"];

struct Tables {
    polite: Regex,
    first_person: Regex,
    request: Regex,
    copula: Regex,
    finite: Regex,
    after_or_if: Regex,
    says: Regex,
    by: Regex,
    asks: Regex,
    who: Regex,
    named: Regex,
    over: Regex,
    where_went: Regex,
    he_acts: Regex,
    else_acts: Regex,
    hers: Regex,
    sorry: Regex,
    what_to_do: Regex,
    first: Regex,
    last: Regex,
    yes: Regex,
    object: Regex,
    given: Regex,
    not_a_call: Regex,
    i: Regex,
    you: Regex,
    yours: Regex,
    seen: Regex,
    somebody: Regex,
    to_me: Regex,
    he_did: Regex,
    something: Regex,
    who_did: Regex,
    old_too: Regex,
    listed: Regex,
    no_name: Regex,
    happened: Regex,
    where_is: Regex,
    only: Regex,
    who_came: Regex,
    young: Regex,
    old: Regex,
    end_marks: Regex,
    first_end: Regex,
    fetch: Regex,
    this: Regex,
    family: HashMap<&'static str, &'static str>,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let name = |n: &str| format!("NeCalls.{n}");
    let p = |n: &str| tables::pattern(&name(n));
    // Matcher.lookingAt
    let ahead = |n: &str| j::ahead(tables::text(&name(n)));
    let full = |n: &str| j::full(tables::text(&name(n)));
    Tables {
        polite: p("POLITE"),
        first_person: p("FIRST_PERSON"),
        request: p("REQUEST"),
        copula: p("COPULA"),
        finite: p("FINITE"),
        after_or_if: p("AFTER_OR_IF"),
        says: p("SAYS"),
        by: p("BY"),
        asks: p("ASKS"),
        who: p("WHO"),
        named: p("NAMED"),
        over: p("OVER"),
        where_went: p("WHERE_WENT"),
        he_acts: p("HE_ACTS"),
        else_acts: p("ELSE_ACTS"),
        hers: p("HERS"),
        sorry: p("SORRY"),
        what_to_do: p("WHAT_TO_DO"),
        first: p("FIRST"),
        last: p("LAST"),
        yes: p("YES"),
        object: ahead("OBJECT"),
        given: ahead("GIVEN"),
        not_a_call: ahead("NOT_A_CALL"),
        i: ahead("I"),
        you: ahead("YOU"),
        yours: ahead("YOURS"),
        seen: ahead("SEEN"),
        somebody: ahead("SOMEBODY"),
        to_me: ahead("TO_ME"),
        he_did: ahead("HE_DID"),
        something: ahead("SOMETHING"),
        who_did: ahead("WHO_DID"),
        old_too: ahead("OLD_TOO"),
        listed: ahead("LISTED"),
        no_name: ahead("NO_NAME"),
        happened: ahead("HAPPENED"),
        where_is: ahead("WHERE_IS"),
        only: full("ONLY"),
        who_came: full("WHO_CAME"),
        young: full("YOUNG"),
        old: full("OLD"),
        end_marks: j::p(r"[\s।.?!…]+$"),
        first_end: j::p(r"\s*[।?!].*$"),
        fetch: j::full("(?:ल्याउ|लैजा|पठा|हेर्).*"),
        this: j::full(r"(?:.*\s)?त?्?यो"),
        family: tables::map("NeCalls.FAMILY"),
    }
});

/// The Japanese for the person `ne` is said to, to be put in front of the translation (or ""),
/// and the rest of `ne` (or "").
pub fn split(ne: &str) -> (String, String) {
    let t = &*T;
    let none = || (String::new(), ne.to_string());
    if let Some(c) = j::captures(&t.only, ne) {
        // दिदी!: excuse me
        match j::named(&c, "name") {
            None => {
                return (
                    to(j::named(&c, "title").unwrap_or("")).to_string(),
                    String::new(),
                )
            }
            Some(n) => {
                if let Some(who) = names::kana(n) {
                    return (format!("{who}さん、"), String::new());
                }
            }
        }
    }
    if let Some(c) = j::captures(&t.yes, ne) {
        let after = &ne[c.get(0).map_or(0, |m| m.end())..];
        let (call, rest) = split(after);
        if rest == after {
            return none();
        }
        let yes = j::group(&c, 1);
        let call = if matches!(call.as_str(), "すみません、" | "ねえ、") {
            String::new()
        } else {
            call
        };
        return (
            call,
            if rest.is_empty() {
                format!("{yes}।")
            } else {
                format!("{yes}, {rest}")
            },
        );
    }
    let Some(c) = j::captures(&t.first, ne) else {
        return none();
    };
    let title = j::named(&c, "title").unwrap_or("");
    let rest = &ne[c.get(0).map_or(0, |m| m.end())..];
    let comma = c.name("comma").is_some();
    let san = is_san(title);
    let name = j::named(&c, "name");
    let kana = name.and_then(|n| names::kana(j::trim(n)));
    if match name {
        None => san,
        Some(_) => !san && kana.is_none(),
    } {
        return none();
    }
    if (comma && j::is_match(&t.listed, rest)) || (!comma && (title == "मिस" || !said(title, rest)))
    {
        return none();
    }
    if let Some(k) = kana {
        return (format!("{k}さん、"), rest.to_string());
    }
    if san {
        // तानाका सान: the model writes the name
        let title_end = c.name("title").map_or(0, |m| m.end());
        return (
            String::new(),
            if comma {
                ne.to_string()
            } else {
                format!("{}, {rest}", &ne[..title_end])
            },
        );
    }
    let to = to(title);
    let sorry = to == "すみません、" && j::is_match(&t.sorry, rest);
    (if sorry { "" } else { to }.to_string(), rest.to_string())
}

fn is_san(title: &str) -> bool {
    matches!(title, "सान" | "जी" | "ज्यू")
}

/// A colleague is no sister (お姉さん).
fn to(title: &str) -> &'static str {
    if j::is_match(&T.young, title) {
        "ねえ、"
    } else {
        T.family.get(title).copied().unwrap_or("すみません、")
    }
}

/// Is `rest` said to that person, not about them?
fn said(title: &str, rest: &str) -> bool {
    let p = &*T;
    let is = j::is_match;
    let all = j::replace(&p.end_marks, rest, "", 1);
    // दिदी लड्नुभयो! छिटो आउनुहोस्: she fell
    let one = j::replace(&p.first_end, &all, "", 1);
    let mut t = one.as_str();
    if title == "डाक्टर" && !is(&p.no_name, t) {
        return false; // डाक्टर ह्यानको सर्जरी: Dr. Han
    }
    // the first clause: मुर्छा पर्नुभयो छिटो आउनुहोस्
    if let Some(m) = p.finite.find(t).ok().flatten() {
        t = j::trim(&t[..m.end()]);
    }
    let old = is(&p.old, title);
    let first = is(&p.first_person, t);
    let request = is(&p.request, t);
    let copula = is(&p.copula, t);
    if old && is(&p.old_too, t) {
        return false; // हजुरबुबा हजुरआमा गाउँमा बस्नुहुन्छ: the two of them
    }
    if is(&p.who_came, t) {
        return true;
    }
    if is(&p.not_a_call, t)
        || is(&p.he_did, t)
        || (!t.contains(' ') && !first && !request)
        || is(&p.seen, t)
        || is(&p.object, t)
        || (is_san(title) && is(&p.fetch, t))
    {
        return false;
    }
    let polite = is(&p.polite, t);
    let somebody = is(&p.somebody, t);
    if !request
        && !first
        && (old || !somebody)
        && ((is(&p.says, t) && !is(&p.by, t)) || (polite && is(&p.given, t)))
    {
        return false;
    }
    if (is(&p.i, t) && !polite) || (is(&p.you, t) && !copula) || somebody {
        return true;
    }
    if is(&p.after_or_if, t) || is(&p.who_did, t) {
        return false;
    }
    if first || request {
        return true;
    }
    if polite {
        return false;
    }
    if is(&p.something, t) && (is(&p.request, &all) || is(&p.first_person, &all)) {
        return true;
    }
    if is(&p.who, t) {
        return true;
    }
    if BOSS.contains(&title) {
        return is(&p.asks, t) || (!copula && is(&p.over, t)); // not सर जेम्स
    }
    if is(&p.to_me, t) || is(&p.what_to_do, t) {
        return true;
    }
    if is(&p.young, title) {
        return false; // भाइ स्कुल गयो: the plain verb is his
    }
    (!copula && ((is(&p.yours, t) && !is(&p.hers, t)) || is(&p.happened, t))) || is(&p.where_is, t)
}

/// `ne` without the person it is said to at its end: Japanese leaves it out (धन्यवाद दिदी:
/// ありがとうございます、お姉さん).
pub fn without_last(ne: &str) -> String {
    let t = &*T;
    let is = j::is_match;
    let same = || ne.to_string();
    let Some(c) = j::captures(&t.last, ne) else {
        return same();
    };
    let before = j::group(&c, 1);
    let last = before.rfind(['।', '?', '!']).map_or(before, |i| {
        &before[i + before[i..].chars().next().map_or(1, char::len_utf8)..]
    });
    let last = j::trim(last);
    let comma = c.get(2).is_some();
    let asks = is(&t.asks, last) || ne_spelling::restore(last).ends_with('?');
    let over = comma
        || last.is_empty()
        || if last.ends_with("ने") {
            asks
        } else {
            is(&t.over, last) && !is(&t.this, last)
        };
    // आउनुभयो दिदी, कहाँ छ दिदी: she came, where is she
    if !over
        || (!comma
            && (is(&t.where_went, last)
                || (is(&t.polite, last) && !asks && !is(&t.named, last))
                || (is(&t.young, j::group(&c, 3))
                    && is(&t.he_acts, last)
                    && !is(&t.else_acts, last))))
    {
        return same();
    }
    if last.is_empty() {
        before.to_string()
    } else {
        format!("{before}{}", j::group(&c, 4))
    }
}
