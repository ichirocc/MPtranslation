//! ViRequests: Vietnamese requests before vi -> ja. giúp tôi, hộ, với, đi after the verb ask
//! for something, but the model read them as what the speaker does (Chị thay giúp em ga giường
//! nhé -> 替えますね); with hãy in front it reads a request. What the speaker does, the other
//! way round, was read as a request (Để em lấy giúp bà cái khăn): written Em sẽ ..., or Tôi ...
//! được không ạ? for what the speaker asks leave to do. Statements and questions stay.
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const SETS: &[&str] = &[
    "ASKED",
    "LISTENER",
    "COLLEAGUE",
    "LISTENERS",
    "SPEAKER",
    "PEOPLE",
    "OTHER",
    "FOR",
    "SOFT_END",
    "NOT_FOR",
    "BEFORE_HO",
    "TOLD",
    "EFFECT",
    "NOT_THING",
    "PAST",
    "GO_ALONG",
    "NOT_GO",
    "TURN",
    "ONESELF",
    "HELP",
    "LET",
    "CARE",
    "DAY",
    "OPENING",
    "CHILD",
    "ELDER",
    "TOLD_SELF",
    "CLOSER",
    "BODY",
    "NOT_OFFERED",
    "DRESS",
    "POSTURE",
    "A_LITTLE",
    "STAFF",
    "SPASM",
];

static T: LazyLock<HashMap<&'static str, HashSet<&'static str>>> = LazyLock::new(|| {
    SETS.iter()
        .map(|n| (*n, tables::words(&format!("ViRequests.{n}"))))
        .collect()
});
// the southern giùm, dùm is read as an umbrella (dù)
static GIUM: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViRequests.GIUM"));

static YOUNGER: LazyLock<Regex> = LazyLock::new(|| tables::pattern("ViRequests.YOUNGER"));

/// em, con, cháu when `before` ends by calling somebody younger (em ơi, ...): that word is then
/// the listener and not the speaker.
fn younger(before: &str) -> Option<String> {
    j::captures(&YOUNGER, before).map(|c| j::group(&c, 1).to_lowercase())
}

fn is(set: &str, w: &str) -> bool {
    T[set].contains(w)
}

fn starts_upper(s: &str) -> bool {
    s.starts_with(char::is_uppercase)
}

fn capital(s: &str) -> String {
    let mut it = s.chars();
    it.next()
        .map_or(String::new(), |c| c.to_uppercase().chain(it).collect())
}

/// Splits at Java's `\s+`.
fn split(body: &str) -> Vec<String> {
    j::split_spaces(body)
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn lower(w: &[String]) -> Vec<String> {
    w.iter().map(|x| x.to_lowercase()).collect()
}

/// The word after the last ơi (chị ơi lấy giúp em ...).
fn after_call(low: &[String]) -> usize {
    low.iter().rposition(|x| x == "ơi").map_or(0, |i| i + 1)
}

/// "Lấy giúp em cái khăn với ạ" -> "Hãy lấy cái khăn ạ"; the text itself when nothing is asked.
pub fn rewrite(text: &str) -> String {
    const ENDS: &str = ".,!?;:…\n\"”“";
    let mut out = String::with_capacity(text.len() + 16);
    let (mut from, mut done) = (0, 0);
    while from < text.len() {
        let to = text[from..]
            .find(|c| ENDS.contains(c))
            .map_or(text.len(), |i| from + i);
        let mark = text[to..].chars().next();
        let part = &text[from..to];
        let first = text[..from]
            .chars()
            .next_back()
            .is_none_or(|c| ".!?\n".contains(c));
        let called = younger(&text[..from]);
        let asked = own_deed(part, first, called.as_deref()).or_else(|| {
            if mark == Some('?') {
                None
            } else {
                clause(part, called.is_some())
            }
        });
        if let Some(asked) = asked {
            out.push_str(&text[done..from]);
            out.push_str(&asked);
            done = to;
            // its own question mark
            if asked.ends_with('?') && matches!(mark, Some('.' | ',' | '?')) {
                done += 1;
            }
        }
        from = to + mark.map_or(1, char::len_utf8);
    }
    out.push_str(&text[done..]);
    j::replace(&GIUM, &out, "giúp", 0)
}

/// "Để em lấy giúp bà cái khăn" -> "Em sẽ lấy cái khăn cho bà"; "Cho tôi về nhà" -> "Tôi về nhà
/// được không ạ?"; `first`: the sentence starts here.
fn own_deed(part: &str, first: bool, called: Option<&str>) -> Option<String> {
    let body = j::trim(part);
    let mut w = split(body);
    let low = lower(&w);
    let size = w.len();
    let l = |i: usize| low.get(i).map_or("", String::as_str);
    let from = after_call(&low);
    let mut at = from;
    while at < size && is("OPENING", l(at)) {
        at += 1;
    }
    let mut listener = None;
    if at < size && is("LISTENER", l(at)) {
        listener = Some(w[at].clone());
        at += 1;
    }
    if at + 2 >= size {
        return None;
    }
    let give = l(at) == "cho";
    let own = is("SPEAKER", l(at));
    let leave = own && l(at + 1) == "xin" && l(at + 2) == "phép";
    if !give && !own && l(at) != "để" {
        return None;
    }
    let me = if own {
        at
    } else if give && l(at + 1) == "phép" {
        at + 2
    } else {
        at + 1
    };
    let mut verb = if leave { at + 3 } else { me + 1 };
    if give && l(verb) == "được" {
        verb += 1;
    }
    if verb >= size || !is("SPEAKER", l(me)) {
        return None;
    }
    let mut last = size - 1;
    while last > verb
        && (is("SOFT_END", l(last)) || (give && l(last) == "với" && !is("GO_ALONG", l(last - 1))))
    {
        last -= 1;
    }
    let may = last > verb + 1 && l(last) == "không" && l(last - 1) == "được";
    if may {
        last -= 2;
    }
    if give && l(last) == "với" {
        return None; // cho tôi đi với: take me along
    }
    if (verb..=last).any(|i| is("TOLD_SELF", l(i))) {
        return None;
    }
    if own {
        if l(verb) == "về" {
            return None; // em về trước được không ạ? is read right as it stands
        }
        let call = younger(&low[..from].join(" "));
        let called = if from > 0 { call.as_deref() } else { called };
        if !leave && !may && called != Some(l(me)) && offers(&low, me, last) {
            w.insert(verb, "sẽ".to_string());
            return Some(put(part, body, 0, &w));
        }
        // em đo huyết áp cho bà được không ạ? (may I ...), con xin phép thay tã cho bác nhé:
        // somebody younger speaks politely
        let reads = if leave {
            is("CARE", l(verb))
        } else {
            l(me) != "tôi"
                && may
                && l(size - 1) == "ạ"
                && (is("HELP", l(verb)) || is("LET", l(verb)))
        };
        if !reads {
            return None;
        }
        if let Some(i) =
            (verb + 1..last).find(|&i| (is("FOR", l(i)) || l(i) == "cho") && is("PEOPLE", l(i + 1)))
        {
            w.drain(i..i + 2);
            last -= 2;
        }
        // Java's subList: empty when the verb itself went
        let what = w.get(verb..last + 1).unwrap_or(&[]);
        return Some(joined(part, body, &w[..from], what));
    }
    let child = is("CHILD", l(me));
    let soft = last < size - 1;
    if give {
        let reads = if child {
            is("CARE", l(verb))
                && (soft || l(last) == "chút")
                && listener
                    .as_ref()
                    .is_none_or(|x| is("ELDER", &x.to_lowercase()))
        } else {
            is("LET", l(verb))
        };
        return reads.then(|| joined(part, body, &w[..from], &w[verb..=last]));
    }
    let help = (verb + 1..=last)
        .find(|&i| (is("FOR", l(i)) || l(i) == "cho") && (i == last || is("PEOPLE", l(i + 1))));
    if !is("HELP", l(verb)) && !(help.is_some() && is("ASKED", l(verb))) {
        return (first && !child && is("LET", l(verb)))
            .then(|| joined(part, body, &w[..from], &w[verb..=last]));
    }
    let mut out: Vec<String> = w[..from].to_vec();
    out.push(if child || l(me) == "em" { "em" } else { "tôi" }.to_string());
    out.push("sẽ".to_string());
    // kê gối cho bà dễ ngủ stays as it is
    let move_to = help.filter(|&h| h == last || l(h) != "cho");
    let mut whom = listener.clone();
    let mut i = verb;
    while i <= last {
        if move_to == Some(i) {
            if i < last {
                i += 1;
                whom = Some(w[i].clone());
            }
        } else {
            out.push(w[i].clone());
        }
        i += 1;
    }
    if move_to.is_some() || (help.is_none() && listener.is_some()) {
        out.push(whom.map_or("cho".to_string(), |x| format!("cho {}", x.to_lowercase())));
    }
    out.extend_from_slice(&w[last + 1..]);
    Some(put(part, body, from, &out))
}

/// "em tắt đèn nhé": the speaker offers to do it, read as asked of the listener; "em ơi, em
/// tắt đèn nhé" is asked. giữ sức khỏe nhé, đưa tay ra nhé: the listener does it.
fn offers(low: &[String], me: usize, last: usize) -> bool {
    let l = |i: usize| low.get(i).map_or("", String::as_str);
    let what = l(me + 1);
    let whom = low.iter().position(|x| x == "cho").unwrap_or(0);
    let elder = whom > me && whom < last && is("ELDER", l(whom + 1));
    if l(me) == "mình"
        || !is("CLOSER", l(low.len() - 1))
        || !(is("HELP", what) || (elder && is("DRESS", what)))
        || is("NOT_OFFERED", what)
        || (what == "bỏ" && l(me + 2) == "qua")
        || l(last) == "đi"
        // em lấy giúp chị cái khăn nhé: chị asks
        || (me + 2..last).any(|i| is("FOR", l(i)) && is("COLLEAGUE", l(i + 1)))
    {
        return false;
    }
    elder || last < me + 2 || !is("BODY", l(me + 2))
}

/// "bác há miệng ra ạ": a direction and ạ ask for it (read as 口を開けています without hãy);
/// without ạ it may be told of him (ông ngồi xuống).
fn politely(low: &[String], verb: usize, last: usize, who: bool) -> bool {
    if last == verb || !is("ONESELF", &low[verb]) {
        return false;
    }
    let end = low[last].as_str();
    let turn = low[verb + 1..=last]
        .iter()
        .any(|x| is("TURN", x) || x == "sang");
    if low.last().is_some_and(|x| x == "ạ") {
        is("TURN", end) || (who && (turn || is("POSTURE", end)))
    } else {
        who && turn && is("A_LITTLE", end)
    }
}

/// The words up to the call, then "tôi ... được không ạ?"; a day said last (về sớm hôm nay)
/// goes first, or it is read as asked of the listener.
fn joined(part: &str, body: &str, call: &[String], what: &[String]) -> String {
    let mut out = call.to_vec();
    let mut what = what;
    if let [.., a, b] = what {
        let day = format!("{} {}", a.to_lowercase(), b.to_lowercase());
        if what.len() >= 3 && is("DAY", &day) {
            out.push(day);
            what = &what[..what.len() - 2];
        }
    }
    out.push("tôi".to_string());
    out.extend_from_slice(what);
    out.push("được không ạ?".to_string());
    put(part, body, call.len(), &out)
}

fn put(part: &str, body: &str, from: usize, out: &[String]) -> String {
    let mut t = out.join(" ");
    if from == 0 && starts_upper(body) {
        t = capital(&t);
    }
    let (a, b) = around(part, body);
    format!("{a}{t}{b}")
}

/// What stands before and after the trimmed text.
fn around<'a>(part: &'a str, body: &str) -> (&'a str, &'a str) {
    let i = part.find(body).unwrap_or(0);
    (&part[..i], &part[i + body.len()..])
}

/// nhờ anh, phiền chị, em nhờ anh ...: the index of the listener after the words that open a
/// request, `from` when there are none.
fn opened(low: &[String], from: usize) -> usize {
    let l = |i: usize| low.get(i).map_or("", String::as_str);
    let ask = |i: usize| matches!(l(i), "nhờ" | "phiền");
    let mut i = from;
    if l(i) == "cho" && is("SPEAKER", l(i + 1)) && l(i + 2) == "nhờ" {
        i += 2;
    } else if (is("SPEAKER", l(i)) || l(i) == "làm") && ask(i + 1) {
        i += 1;
    }
    if i + 1 < low.len() && ask(i) {
        i + 1
    } else {
        from
    }
}

fn clause(part: &str, young: bool) -> Option<String> {
    let body = j::trim(part);
    let mut w = split(body);
    let low = lower(&w);
    let size = w.len();
    let l = |i: usize| low.get(i).map_or("", String::as_str);
    let open = after_call(&low);
    if open >= size {
        return None;
    }
    let from = opened(&low, open);
    let please = from > open;
    let mut verb = from;
    if from + 1 < size && is("LISTENERS", &format!("{} {}", l(from), l(from + 1))) {
        verb = from + 2;
    } else if is("LISTENER", l(from)) {
        verb = from + 1;
    }
    let who = verb > from;
    if verb >= size || !is("ASKED", l(verb)) || (please && !who) {
        return None;
    }
    let mut last = size - 1;
    while last > verb && is("SOFT_END", l(last)) {
        last -= 1;
    }
    let soft = last < size - 1;
    let first = if verb < last { l(verb + 1) } else { "" };
    // để em: let me; bà co giật gọi cấp cứu đi: a fit, not "bend"
    if l(last) == "rồi"
        || (l(verb) == "co" && is("SPASM", first))
        || (l(verb) == "để" && (first.is_empty() || is("PEOPLE", first) || is("NOT_THING", first)))
        || (l(verb) == "làm" && first == "ơn")
    {
        return None;
    }
    let mut whether = false; // xem có sốt không: whether, not a question
    for i in verb..=last {
        let x = l(i);
        if matches!(x, "xem" | "coi") {
            whether = true;
        } else if (i > verb && is("TOLD", x) && !(whether && matches!(x, "không" | "chưa")))
            || (x == "qua" && i > 0 && is("PAST", l(i - 1)))
        {
            return None;
        }
    }
    let help = (verb + 1..=last).find(|&i| {
        is("FOR", l(i))
            && !(i < last && is("NOT_FOR", l(i + 1)))
            && !(l(i) == "hộ" && is("BEFORE_HO", l(i - 1)))
    });
    let with =
        last > verb && l(last) == "với" && !(l(verb) == "cho" && is("GO_ALONG", l(last - 1)));
    if let Some(help) = help {
        // em ơi lấy giúp chị cái khăn: the elder one speaks
        let elder = help < last
            && is("LISTENER", l(help + 1))
            && (young
                || younger(&low[..open].join(" ")).is_some()
                // lấy giúp chị cái khăn: chị is the one speaking
                || (!who && !please && verb == from && matches!(l(help + 1), "chị" | "anh")));
        let me = help < last
            && (elder || is("SPEAKER", l(help + 1)))
            && !(help + 2 < size && (is("OTHER", l(help + 2)) || starts_upper(&w[help + 2])));
        // chị lấy giúp bà cái khăn: she does it for her; bà gấp quần áo giúp em: she does,
        // unless a particle asks for it
        if who && !please && !(me && (soft || with || is("COLLEAGUE", l(from)) || verb == from + 2))
        {
            return None;
        }
        let someone = help < last && is("PEOPLE", l(help + 1));
        let bare =
            !someone && help < last && l(help) == "giúp" && !matches!(l(help + 1), "với" | "cái");
        let then = if someone { help + 2 } else { help + 1 }; // the word after giúp tôi
        if (bare && help > verb + 2)
            || (then <= last && is("EFFECT", l(then)) && (bare || (!soft && !with)))
        {
            return None;
        }
        if me {
            w[help + 1].clear();
        }
        if me || !someone {
            w[help].clear();
        }
        if help + 1 == last && l(last) == "cái" {
            w[last].clear(); // mở cửa hộ cái
        }
        if with {
            w[last].clear();
        }
    } else if with {
        w[last].clear();
    } else if politely(&low, verb, last, who) && !(verb == from + 2 && is("STAFF", l(from + 1))) {
        // hãy is added below; bác sĩ quay lại ạ: the doctor came back
    } else if !please
        && (last == verb
            || l(last) != "đi"
            || is("NOT_GO", l(last - 1))
            || (who && !is("TURN", l(last - 1)) && !is("ONESELF", l(verb))))
    {
        return None;
    }
    for x in &mut w[open..from] {
        x.clear();
    }
    if please && open == 0 && starts_upper(body) {
        w[from] = capital(&w[from]);
    }
    w[verb] = if verb == 0 && starts_upper(&w[verb]) {
        format!("Hãy {}", l(verb))
    } else {
        format!("hãy {}", w[verb])
    };
    let (a, b) = around(part, body);
    let kept: Vec<&str> = w
        .iter()
        .filter(|x| !x.is_empty())
        .map(String::as_str)
        .collect();
    // a blank between, also after leading text without one
    let gap = if a.is_empty() || a.ends_with(crate::retry::java_is_whitespace) {
        ""
    } else {
        " "
    };
    Some(format!("{a}{gap}{}{b}", kept.join(" ")))
}
