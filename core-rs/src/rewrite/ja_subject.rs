//! JaSubject: Japanese leaves out "I", and the model then wrote "you": 担々麺を食べました after
//! 何を食べましたか？ came out as "you ate". What the speaker likes, has once done, or does
//! in answer to a question gets 私は in front. And 元気です。あなたは？ came out as "where are
//! you?": the question back at the end is translated on its own (`AND_YOU`).
use super::tables::{self, Pat};
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static P: LazyLock<HashMap<&'static str, Pat>> = LazyLock::new(|| tables::pats("JaSubject"));
static SENTENCE: LazyLock<Regex> = LazyLock::new(|| j::p("(?<=[。！!？?])"));

/// "and you?" after the answer
pub const AND_YOU: &str = "तपाईं नि?";

fn p(name: &str) -> &'static Pat {
    &P[name]
}

/// `ja` for the model. `q`: the Japanese of the question the other speaker just asked;
/// `turns`: the conversation, oldest first (Japanese, Nepali), with that question as its
/// last turn.
pub fn add(ja: &str, q: Option<&str>, turns: &[(String, String)]) -> String {
    if ja.is_empty() || p("SOMEBODY").found(ja) {
        return ja.to_string();
    }
    let n = turns.len() as i64 - if q.is_some() { 1 } else { 0 };
    // the last two turns spoke of somebody else
    let others = (0.max(n - 2)..n).any(|i| p("OTHERS").found(&turns[i as usize].0));
    if let Some(q) = q {
        if n < 0 || turns[n as usize].0 != q {
            return ja.to_string(); // whom the question asked about is not known
        }
        let ne = &turns[n as usize].1;
        if p("ASKED_ABOUT").found(q) {
            return ja.to_string();
        }
        if p("OF_OTHERS").found(ne)
            || (!p("TO_YOU").found(ne) && (others || !p("HONORIFIC").found(ne)))
        {
            return ja.to_string();
        }
    } else if others {
        return ja.to_string();
    }
    let mut from = 0;
    for s in j::split(ja, &SENTENCE) {
        let said = if q.is_none() {
            s.to_string()
        } else {
            j::replace(p("SOFTLY").re(), s, "ね", 1)
        };
        if says(&said, q.is_some()) {
            let at = p("LEAD")
                .re()
                .find(&said)
                .ok()
                .flatten()
                .map_or(0, |m| m.end());
            return format!(
                "{}{}私は{}{}",
                &ja[..from],
                &said[..at],
                &said[at..],
                &ja[from + s.len()..]
            );
        }
        from += s.len();
    }
    ja.to_string()
}

/// `ja` without the question back at its end (あなたは？).
pub fn without_back(ja: &str) -> String {
    j::replace(p("BACK").re(), ja, "", 1)
}

/// Whether the sentence of `ja` around the byte `at` names somebody other than the speaker
/// as the one who acts.
pub fn someone_else(ja: &str, at: usize) -> bool {
    let mut from = 0;
    for s in j::split(ja, &SENTENCE) {
        if at < from + s.len() {
            return p("SOMEONE_ELSE").found(s);
        }
        from += s.len();
    }
    false
}

fn says(s: &str, asked: bool) -> bool {
    if p("NOT_MINE").found(s) || p("WRITTEN").found(s) {
        return false;
    }
    if p(if asked { "LIKES_ASKED" } else { "LIKES" }).found(s) {
        return true;
    }
    if p("ONCE").found(s) && !p("CARE").found(s) {
        return true;
    }
    asked && !p("SUBJECT").found(s) && p("DOES").found(s)
}
