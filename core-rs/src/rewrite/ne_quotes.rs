//! NeQuotes: what somebody says, put in quotation marks before the model reads it (तानाका सान
//! म घर जान्छु भन्नुहुन्छ: "Mr. Tanaka says, I am going home"). Without the marks the model
//! took "I" for the speaker or a refusal for an order. Only words with "I" in them, a verb in
//! the first person, or an order: the model gets the others right.
use super::tables::{self, Pat};
use crate::check::jregex as j;
use std::collections::HashMap;
use std::sync::LazyLock;

static P: LazyLock<HashMap<&'static str, Pat>> = LazyLock::new(|| tables::pats("NeQuotes"));

fn p(name: &str) -> &'static Pat {
    &P[name]
}

pub fn mark(ne: &str) -> String {
    if !ne.contains("भन") && !ne.contains("सोध") {
        return ne.to_string();
    }
    j::split(ne, p("SENTENCE").re())
        .iter()
        .map(|s| one(s))
        .collect()
}

fn one(s: &str) -> String {
    let Some(m) = p("TELLS").re().captures(s).ok().flatten() else {
        return s.to_string();
    };
    let g = |i: usize| m.get(i).map(|x| x.as_str());
    let who = g(1).unwrap_or("");
    let mut said = g(5).map(str::to_string);
    let asked = g(6);
    let mut words = g(4).unwrap_or("").to_string();
    let to = g(3).map_or(String::new(), |t| format!(" {t}"));
    let end = g(7).unwrap_or("");
    let by = g(2).is_some();
    let asks = p("ASKS").found(&words);
    if p("NO_QUOTE").found(&words)
        || !p("WHOLE").found(&words)
        || (p("TO").found(&words) && !p("GIVE").found(&words))
    {
        return s.to_string();
    }
    let quoted = if asked.is_some() {
        asks
    } else {
        p("MINE").found(&words)
            || (by && p("ORDER").found(&words))
            || (p("ASKS_FOR").found(&words) && !p("STAFF").found(who))
    };
    if !quoted {
        return s.to_string();
    }
    if said.is_some()
        && p("OF_ME").found(who)
        && !p("I_DO").found(&words)
        && !p("ORDER").found(&words)
    {
        return s.to_string();
    }
    // two things told, only the last one said
    if p("TWO").found(&words) || (p("PRONOUN").found(who) && p("AGAIN").found(&words)) {
        return s.to_string();
    }
    if p("I_DO").found(&words) && !p("I").found(&words) {
        words = format!("म {words}"); // आज नुहाउँदिन alone was read as 今日はお風呂に入らないで
    }
    if said.as_deref() == Some("भन्नुहुन्छ") {
        said = Some("भन्दै हुनुहुन्छ".to_string()); // と言っています
    }
    let le = if by || said.as_deref().is_some_and(|s| s.starts_with("भन्दै")) {
        if by {
            "ले"
        } else {
            ""
        }
    } else {
        "ले"
    };
    let verb = match asked {
        Some(a) => format!("भनेर {a}"),
        None => said.unwrap_or_else(|| "null".to_string()),
    };
    format!(
        "{who}{le}{to} \"{words}{}\" {verb}{}",
        if asks { "?" } else { "" },
        end.replace('?', "।")
    )
}
