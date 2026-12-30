//! The translator by strings, for the app's JNI (`jni_text.rs`, jane/RustPlamo.java): the state goes in and comes back
//! with the answer, so that the app holds the conversation, and the app is asked through one function.
use super::{vi, Answer, Books, Call, Fail, Host, State, Way, BETWEEN};
use crate::plamo::prompt::Turn;

/// between two fields of an answer
const FIELD: char = '\u{1e}';

/// Asks the app `what` with the arguments: "=" and the answer, "-" for none, "!" or "?" and the message when it failed
/// ("?": as an IOException).
pub trait Ask {
    fn ask(&mut self, what: &str, args: &[&str]) -> String;
}

struct App<'a, A>(&'a mut A);

impl<A: Ask> App<'_, A> {
    fn tried(&mut self, what: &str, args: &[&str]) -> Result<Option<String>, Fail> {
        let a = self.0.ask(what, args);
        let fail = |io: bool| Fail {
            io,
            message: a.get(1..).unwrap_or_default().to_string(),
        };
        match a.chars().next() {
            Some('=') => Ok(Some(a[1..].to_string())),
            Some('-') => Ok(None),
            Some('?') => Err(fail(true)),
            _ => Err(fail(false)),
        }
    }

    fn got(&mut self, what: &str, args: &[&str]) -> Option<String> {
        self.tried(what, args).ok().flatten()
    }

    fn number(&mut self, what: &str, args: &[&str]) -> i64 {
        let n = self.got(what, args).and_then(|n| n.parse().ok());
        n.unwrap_or(-1)
    }
}

impl<A: Ask> Host for App<'_, A> {
    fn now(&mut self) -> i64 {
        self.number("now", &[])
    }

    fn complete(&mut self, call: &Call) -> Result<String, Fail> {
        let (slot, max) = (call.slot.to_string(), call.max_tokens.to_string());
        let repeats = call.repeats.to_string();
        let draft = call.draft.map(|d| format!("={d}")).unwrap_or_default();
        let args = [&slot[..], call.prompt, &max, &repeats, &draft];
        Ok(self.tried("complete", &args)?.unwrap_or_default())
    }

    fn unread(&mut self, slot: i32, prefix: &str) -> i32 {
        self.number("unread", &[&slot.to_string(), prefix]) as i32
    }

    fn backlog(&mut self) -> bool {
        self.got("backlog", &[]).is_some()
    }

    fn far(&mut self, src: &str, tgt: &str, text: &str, conversation: &[Turn]) -> Option<String> {
        let turns = conversation.iter().flat_map(|(a, b)| [&a[..], b]);
        let args: Vec<&str> = [src, tgt, text].into_iter().chain(turns).collect();
        self.got("far", &args)
    }

    fn alone(&mut self, src: &str, tgt: &str, text: &str) -> Option<String> {
        self.got("alone", &[src, tgt, text])
    }

    fn rescue(&mut self, text: &str, src: &str, tgt: &str) -> Result<Option<String>, Fail> {
        self.tried("rescue", &[text, src, tgt])
    }

    fn parts(&mut self, line: &str) {
        self.got("parts", &[line]);
    }

    fn draw(&mut self, slot: i32, prompt: &str, max_tokens: usize) -> Result<String, Fail> {
        let args = [&slot.to_string()[..], prompt, &max_tokens.to_string()];
        Ok(self.tried("draw", &args)?.unwrap_or_default())
    }

    fn read_ahead(&mut self, slot: i32, prefix: &str) -> Result<bool, Fail> {
        let read = self.tried("read_ahead", &[&slot.to_string(), prefix])?;
        Ok(read.is_some())
    }

    fn stop(&mut self) -> bool {
        self.got("stop", &[]).is_some()
    }
}

fn answer(a: Answer) -> Vec<String> {
    let mut out = vec![a.text];
    if let Some(c) = a.chosen {
        out.extend([c.label, c.input, c.output]);
        for i in a.issues {
            let hard = if i.hard { "1" } else { "" };
            let detail = i.detail.map(|d| format!("+{d}")).unwrap_or_default();
            let kind = i.kind.name();
            out.push(format!("{kind}{BETWEEN}{hard}{BETWEEN}{detail}"));
        }
    }
    out
}

fn failed(e: Fail) -> String {
    format!("{}{}", if e.io { "?" } else { "!" }, e.message)
}

/// Japanese <-> Vietnamese: "text", "from", "to", "books" (the two stamps of [`vi::Books::given`]) and the flags of
/// [`vi::Way`]. An empty field, then "=" and the text, "-" for another engine, or the failure.
fn vietnamese(host: &mut impl Ask, pairs: &[[&str; 2]]) -> Option<String> {
    let mut way = vi::Way::default();
    let (mut text, mut books) = (None, None);
    for [name, value] in pairs {
        let on = *value == "1";
        match *name {
            "text" => text = Some(*value),
            "from" => way.from_ja = *value == "ja",
            "to" => {}
            "books" => {
                let (terms, mine) = value.split_once(' ')?;
                books = Some(vi::Books::given(terms, mine)?);
            }
            "tight_ja_cap" => way.tight_ja_cap = on,
            "keep_shorter" => way.keep_shorter = on,
            "safety_check" => way.safety_check = on,
            "alone" => way.alone = on,
            "draft" => way.draft = on,
            _ => return None,
        }
    }
    Some(match vi::translate(&mut App(host), &books?, text?, way) {
        Ok(Some(t)) => format!("{FIELD}={FIELD}{t}"),
        Ok(None) => format!("{FIELD}-"),
        Err(e) => format!("{FIELD}{}", failed(e)),
    })
}

/// `fields`: names and values of `State::set`, a pair each, then those of the request:
/// "text" with "from" ("ja" or "ne") and the flags of `Way` ("no_history", "last_turn", "no_examples", "apart", "alone",
/// "draft"), or "warm" to read the conversation ahead; "books": the four stamps of [`Books::given`].
///
/// The fields of the state after it, a name and a value each, and, behind an empty field, "=" with the text, the label,
/// the input and the output of the candidate and its issues, or "!" and "?" with the message, as `Ask`. None: a field or
/// a book that is not known.
pub fn run(host: &mut impl Ask, fields: &[&str]) -> Option<String> {
    let (pairs, []) = fields.as_chunks::<2>() else {
        return None;
    };
    if pairs.iter().any(|[name, _]| *name == "to") {
        return vietnamese(host, pairs);
    }
    let mut state = State::default();
    let mut way = Way::default();
    let (mut text, mut from, mut books) = (None, "", None);
    for [name, value] in pairs {
        match *name {
            "text" => text = Some(*value),
            "from" => from = value,
            "warm" => {}
            "books" => {
                let stamps: Vec<&str> = value.split(' ').collect();
                let [ja_ne, ne_ja, phrases, mine] = stamps[..] else {
                    return None;
                };
                books = Some(Books::given(ja_ne, ne_ja, phrases, mine)?);
            }
            "no_history" => way.no_history = true,
            "last_turn" => way.last_turn = true,
            "no_examples" => way.no_examples = true,
            "apart" => way.apart = true,
            "alone" => way.alone = true,
            "draft" => way.draft = true,
            _ if state.set(name, value) => {}
            _ => return None,
        }
    }
    let mut app = App(host);
    let done = match text {
        Some(text) => state.translate(&mut app, &books?, text, from == "ja", way),
        None => state.warm_up(&mut app).map(|_| Answer::default()),
    };
    let mut out: Vec<String> = Vec::new();
    for (name, value) in state.parts() {
        out.extend([name.to_string(), value]);
    }
    out.push(String::new());
    match done {
        Ok(a) => {
            out.push("=".to_string());
            out.extend(answer(a));
        }
        Err(e) => out.push(failed(e)),
    }
    Some(out.join(&FIELD.to_string()))
}
