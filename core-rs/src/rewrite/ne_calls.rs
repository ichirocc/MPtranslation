//! NeCalls: the person spoken to, at the start or the end of a Nepali sentence (दिदी म घर
//! जान्छु, के गर्ने सर). It is no part of the sentence, speech recognition writes no comma
//! after it, and the model read it as the one who acts: दिदी मैले औषधि खाएँ ("I have taken
//! the medicine") as 姉は薬を飲みました. The verb agrees with the one who acts and is polite
//! for an elder, so the end of the clause tells the two apart.
use super::person_names;
use super::tables::{self, Pat};
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static P: LazyLock<HashMap<&'static str, Pat>> = LazyLock::new(|| tables::pats("NeCalls"));
static FAMILY: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| tables::map("NeCalls.FAMILY"));
static END_MARKS: LazyLock<Regex> = LazyLock::new(|| j::p("[\\s।.?!…]+$"));
static REST_OF: LazyLock<Regex> = LazyLock::new(|| j::p("\\s*[।?!].*$"));
static PLAIN_PAST: LazyLock<Regex> = LazyLock::new(|| j::full("(?:.*\\s)?त?्?यो"));

const BOSS: [&str; 3] = ["सर", "म्याडम", "म्याम"];
const YOUNG: [&str; 8] = ["बाबु", "नानी", "छोरा", "छोरी", "भाइ", "भाई", "बहिनी", "बैनी"];
const OLD: [&str; 7] = ["हजुरआमा", "हजुरबुबा", "आमा", "बुबा", "बुवा", "बाबा", "डाक्टर"];
const SAN: [&str; 3] = ["सान", "जी", "ज्यू"];

fn p(name: &str) -> &'static Pat {
    &P[name]
}

/// The Japanese for the person `ne` is said to, to be put in front of the translation (or
/// ""), and the rest of `ne` (or "").
pub fn split(ne: &str) -> (String, String) {
    if let Some(only) = p("ONLY").whole().captures(ne).ok().flatten() {
        // दिदी!: excuse me
        let name = only.name("name").map(|m| m.as_str());
        let title = only.name("title").map_or("", |m| m.as_str());
        let who = name.and_then(person_names::kana);
        if name.is_none() || who.is_some() {
            return (
                who.map_or_else(|| to(title).to_string(), |w| format!("{w}さん、")),
                String::new(),
            );
        }
    }
    if let Some(y) = p("YES").re().captures(ne).ok().flatten() {
        let after = &ne[y.get(0).unwrap().end()..];
        let (call, rest) = split(after);
        if rest == after {
            return (String::new(), ne.to_string());
        }
        let call = if call == "すみません、" || call == "ねえ、" {
            String::new()
        } else {
            call
        };
        let yes = j::group(&y, 1);
        let rest = if rest.is_empty() {
            format!("{yes}।")
        } else {
            format!("{yes}, {rest}")
        };
        return (call, rest);
    }
    let Some(m) = p("FIRST").re().captures(ne).ok().flatten() else {
        return (String::new(), ne.to_string());
    };
    let name = m.name("name").map(|m| m.as_str());
    let title_m = m.name("title").unwrap();
    let title = title_m.as_str();
    let rest = &ne[m.get(0).unwrap().end()..];
    let comma = m.name("comma").is_some();
    let san = SAN.contains(&title);
    let kana = name.and_then(|n| person_names::kana(j::trim(n)));
    if if name.is_none() {
        san
    } else {
        !san && kana.is_none()
    } {
        return (String::new(), ne.to_string());
    }
    if comma && p("LISTED").looking_at(rest) {
        return (String::new(), ne.to_string());
    }
    if !comma && (title == "मिस" || !said(title, rest)) {
        return (String::new(), ne.to_string());
    }
    if let Some(k) = kana {
        return (format!("{k}さん、"), rest.to_string());
    }
    if san {
        // तानाका सान: the model writes the name
        let t = if comma {
            ne.to_string()
        } else {
            format!("{}, {rest}", &ne[..title_m.end()])
        };
        return (String::new(), t);
    }
    let to = to(title);
    let call = if to == "すみません、" && p("SORRY").found(rest) {
        ""
    } else {
        to
    };
    (call.to_string(), rest.to_string())
}

/// A colleague is no sister (お姉さん).
fn to(title: &str) -> &'static str {
    if YOUNG.contains(&title) {
        "ねえ、"
    } else {
        FAMILY.get(title).copied().unwrap_or("すみません、")
    }
}

/// Is `rest` said to that person, not about them?
fn said(title: &str, rest: &str) -> bool {
    let all = j::replace(&END_MARKS, rest, "", 1);
    let mut t = j::replace(&REST_OF, &all, "", 1);
    if title == "डाक्टर" && !p("NO_NAME").looking_at(&t) {
        return false; // डाक्टर ह्यानको सर्जरी: Dr. Han
    }
    // the first clause: मुर्छा पर्नुभयो छिटो आउनुहोस्
    if let Some(f) = p("FINITE").re().find(&t).ok().flatten() {
        t = j::trim(&t[..f.end()]).to_string();
    }
    let t = t.as_str();
    let first = p("FIRST_PERSON").found(t);
    let request = p("REQUEST").found(t);
    let copula = p("COPULA").found(t);
    let old = OLD.contains(&title);
    if old && p("OLD_TOO").looking_at(t) {
        return false;
    }
    if p("WHO_CAME").matches(t) {
        return true;
    }
    if p("NOT_A_CALL").looking_at(t)
        || p("HE_DID").looking_at(t)
        || (!t.contains(' ') && !first && !request)
    {
        return false;
    }
    if p("SEEN").looking_at(t)
        || p("OBJECT").looking_at(t)
        || (SAN.contains(&title)
            && ["ल्याउ", "लैजा", "पठा", "हेर्"]
                .iter()
                .any(|w| t.starts_with(w)))
    {
        return false;
    }
    let polite = p("POLITE").found(t);
    let somebody = p("SOMEBODY").looking_at(t);
    if !request
        && !first
        && (old || !somebody)
        && ((p("SAYS").found(t) && !p("BY").found(t)) || (polite && p("GIVEN").looking_at(t)))
    {
        return false;
    }
    if (p("I").looking_at(t) && !polite) || (p("YOU").looking_at(t) && !copula) || somebody {
        return true;
    }
    if p("AFTER_OR_IF").found(t) || p("WHO_DID").looking_at(t) {
        return false;
    }
    if first || request {
        return true;
    }
    if polite {
        return false;
    }
    if p("SOMETHING").looking_at(t) && (p("REQUEST").found(&all) || p("FIRST_PERSON").found(&all)) {
        return true;
    }
    if p("WHO").found(t) {
        return true;
    }
    if BOSS.contains(&title) {
        return p("ASKS").found(t) || (!copula && p("OVER").found(t)); // not सर जेम्स
    }
    if p("TO_ME").looking_at(t) || p("WHAT_TO_DO").found(t) {
        return true;
    }
    if YOUNG.contains(&title) {
        return false; // भाइ स्कुल गयो: the plain verb is his
    }
    (!copula && ((p("YOURS").looking_at(t) && !p("HERS").found(t)) || p("HAPPENED").looking_at(t)))
        || p("WHERE_IS").looking_at(t)
}

/// `ne` without the person it is said to at its end: Japanese leaves it out (धन्यवाद दिदी:
/// ありがとうございます、お姉さん).
pub fn without_last(ne: &str) -> String {
    let Some(m) = p("LAST").re().captures(ne).ok().flatten() else {
        return ne.to_string();
    };
    let before = j::group(&m, 1);
    let cut = ['।', '?', '!']
        .iter()
        .filter_map(|c| before.rfind(*c).map(|i| i + c.len_utf8()))
        .max()
        .unwrap_or(0);
    let last = j::trim(&before[cut..]);
    let comma = m.get(2).is_some();
    let asks = p("ASKS").found(last) || super::ne_punctuation(last).ends_with('?');
    let over = comma
        || last.is_empty()
        || if last.ends_with("ने") {
            asks
        } else {
            p("OVER").found(last) && !j::is_match(&PLAIN_PAST, last)
        };
    // आउनुभयो दिदी, कहाँ छ दिदी: she came, where is she
    if !over
        || (!comma
            && (p("WHERE_WENT").found(last)
                || (p("POLITE").found(last) && !asks && !p("NAMED").found(last))))
    {
        return ne.to_string();
    }
    if !comma
        && YOUNG.contains(&j::group(&m, 3))
        && p("HE_ACTS").found(last)
        && !p("ELSE_ACTS").found(last)
    {
        return ne.to_string();
    }
    if last.is_empty() {
        before.to_string()
    } else {
        format!("{before}{}", j::group(&m, 4))
    }
}
