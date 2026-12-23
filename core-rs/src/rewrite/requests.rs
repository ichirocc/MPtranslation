//! Casual requests in the form the model reads as a request: JaRequests (〜てもらっていい？
//! was read as "may I ...?", タオルを取って as "take the towel away") and NeRequests (झ्याल
//! खोलिदिनु पर्‍यो "open the window, please" was read as something past).
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

struct Ja {
    may: Regex,
    want: Regex,
    hand: Regex,
    other: Regex,
    unsure: Regex,
    clause: Regex,
}

static JA: LazyLock<Ja> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("JaRequests.{n}"));
    Ja {
        may: p("MAY"),
        want: p("WANT"),
        hand: p("HAND"),
        other: p("OTHER"),
        unsure: p("UNSURE"),
        clause: p("CLAUSE"),
    }
});

/// JaRequests.rewrite
pub fn ja(ja: &str) -> String {
    if !["もらって", "しい", "取って"]
        .iter()
        .any(|w| ja.contains(w))
    {
        return ja.to_string();
    }
    let r = &*JA;
    let mut out = String::with_capacity(ja.len() + 24);
    let mut end = 0;
    for part in j::split(ja, &r.clause) {
        end += part.len();
        let mut t = j::replace(&r.hand, part, "を渡して", 0);
        // 先生に診てもらっていいですか: the doctor does it, nothing is asked of the listener
        if j::is_match(&r.other, &t) {
            out.push_str(&t);
            continue;
        }
        if let Some(m) = j::find(&r.may, &t) {
            // 〜てもらってもよろしいでしょうか keeps its politeness
            let polite = m.contains("よろしい") || m.contains("でしょう");
            let with = if polite {
                "いただけますか"
            } else {
                "もらえますか"
            };
            t = j::replace(&r.may, &t, with, 0);
        }
        // 来てほしいんだけど、無理かな: the speaker is not sure, so it stays as it is
        if !j::is_match(&r.unsure, &ja[end..]) {
            t = j::replace(&r.want, &t, "ください", 0);
        }
        out.push_str(&t);
    }
    out
}

struct Ne {
    asks: Regex,
    can: Regex,
    regret: Regex,
    agent: Regex,
    past: Regex,
    for_somebody: Regex,
    needs: Regex,
    sentence: Regex,
    may: Regex,
    when: Regex,
    what: Regex,
    where_: Regex,
    wanted: Regex,
    /// बसे -> बसे बस्न बस्दा: the infinitive, and the form after "when"
    verbs: HashMap<&'static str, Vec<&'static str>>,
}

static NE: LazyLock<Ne> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("NeRequests.{n}"));
    Ne {
        asks: p("ASKS"),
        can: p("CAN"),
        regret: p("REGRET"),
        agent: p("AGENT"),
        past: p("PAST"),
        for_somebody: p("FOR_SOMEBODY"),
        needs: p("NEEDS"),
        sentence: p("SENTENCE"),
        may: p("MAY"),
        when: p("WHEN"),
        what: p("WHAT"),
        where_: p("WHERE"),
        wanted: p("WANTED"),
        verbs: tables::pairs("NeRequests.VERBS")
            .into_iter()
            .map(|(k, v)| (k, v.split(' ').collect()))
            .collect(),
    }
});

/// यहाँ बसे हुन्छ? -> यहाँ बस्न मिल्छ?; कहाँ राखे हुन्छ? -> कहाँ राख्नु पर्छ?; कति बजे आए हुन्छ? ->
/// कति बजे आउँदा हुन्छ?
fn may(r: &Ne, s: &str) -> String {
    let Some(c) = r.may.captures(s).ok().flatten() else {
        return s.to_string();
    };
    let (Some(all), Some(v)) = (c.get(0), r.verbs.get(j::group(&c, 1))) else {
        return s.to_string();
    };
    let by = if j::is_match(&r.when, s) {
        format!("{} हुन्छ", v[2])
    } else if j::is_match(&r.where_, s) {
        format!("{}ु पर्छ", v[1])
    } else if j::is_match(&r.what, s) {
        all.as_str().to_string()
    } else {
        format!("{} मिल्छ", v[1])
    };
    format!("{}{by}{}", &s[..all.start()], &s[all.end()..])
}

/// NeRequests.rewrite
pub fn ne(ne: &str) -> String {
    if !["दिन", "दिए", "हुन्छ", "चाहियो"]
        .iter()
        .any(|w| ne.contains(w))
    {
        return ne.to_string();
    }
    let r = &*NE;
    let mut out = String::with_capacity(ne.len());
    for part in j::split(ne, &r.sentence) {
        let asked = match r.asks.find(part).ok().flatten() {
            Some(m) if !j::is_match(&r.regret, &part[m.end()..]) => true,
            _ => j::is_match(&r.can, part),
        };
        let mut s = part.to_string();
        if asked && !j::is_match(&r.agent, part) && !j::is_match(&r.past, part) {
            if j::is_match(&r.for_somebody, &s) {
                s = j::replace(&r.needs, &s, "दिनुपर्छ", 0);
            }
            s = j::replace(&r.asks, &s, "दिनुहोस्", 0);
            s = j::replace(&r.can, &s, "दिनुहुन्छ", 0);
        } else {
            s = may(r, &s);
        }
        if !j::is_match(&r.past, &s) {
            s = j::replace(&r.wanted, &s, "चाहिन्छ", 0);
        }
        out.push_str(&s);
    }
    out
}
