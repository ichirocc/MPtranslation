//! PLaMo 3 Translate's prompts (jane/PlamoPrompt): the conversation, the glossary right before the
//! input, then an `output` element whose body the model writes.
use crate::check::jregex as j;
use crate::glossary::{without_note, Term};
use fancy_regex::Regex;
use std::sync::LazyLock;

const TAG: &str = "<|plamo:tag|>";
const MSG: &str = "<|plamo:msg|>";
const KEY: &str = "<|plamo:key|>";
const VAL: &str = "<|plamo:val|>";
const INDEX: &str = "<|plamo:index|>";
const ITEM: &str = "<|plamo:item|>";

/// A text and its translation, in the direction of the request.
pub type Turn = (String, String);

/// Text without PLaMo's control markers: one typed or heard would break the prompt.
pub fn clean(text: &str) -> String {
    static CONTROL: LazyLock<Regex> = LazyLock::new(|| j::p(r"<\|plamo:[a-z_]+\|>"));
    j::trim(&j::replace(&CONTROL, text, "", 0)).to_string()
}

fn input(p: &mut String, lang: &str, text: &str) {
    let text = clean(text);
    p.extend([TAG, "input", KEY, "lang", VAL, lang, MSG, &text]);
}

fn output(p: &mut String, lang: &str, polite: bool) {
    p.extend([TAG, "output", KEY, "lang", VAL, lang]);
    if polite {
        p.extend([KEY, "form", VAL, "polite"]);
    }
    p.push_str(MSG);
}

/// The start of every prompt with this conversation: the header and the turns, oldest first.
pub fn prefix(src: &str, tgt: &str, history: &[Turn]) -> String {
    let mut p = String::with_capacity(256);
    p.extend([TAG, "dataset", MSG, "translation"]);
    for (said, translated) in history {
        input(&mut p, src, said);
        output(&mut p, tgt, false);
        p.push_str(&clean(translated));
    }
    p
}

/// `polite`: Japanese output in polite style.
pub fn build(
    src: &str,
    tgt: &str,
    text: &str,
    history: &[Turn],
    terms: &[(Term, bool)],
    polite: bool,
) -> String {
    let mut p = prefix(src, tgt, history);
    if !terms.is_empty() {
        p.extend([TAG, "glossary"]);
        for (t, _) in terms {
            let (source, target) = (clean(&t.source), without_note(&clean(&t.target)));
            p.extend([INDEX, &source, ITEM, &target]);
        }
    }
    input(&mut p, src, text);
    output(&mut p, tgt, polite && tgt == "ja");
    p
}
