//! A typed or pasted text of several lines, or with a list mark in front (jane/TextLines): what the
//! model reads of each line, and what is put back around it as it was.
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// One line, or a sentence broken over several: mark + text, then the line break. No text: nothing to
/// translate.
#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub mark: String,
    pub text: String,
    pub end: String,
}

// digits alone are no mark: 「5、6人」, 「3.5度」, 「7時」 and 「**38**度」 are part of the sentence
static MARK: LazyLock<Regex> = LazyLock::new(|| {
    j::p(concat!(
        "^[ \\t\\u3000]*(?:(?:#{1,6}|>|[-*+])[ \\t\\u3000]+)?",
        "(?:(?:\\*\\*[(（]?[0-9०-९]{1,3}[.)．）:：]?\\*\\*[.)．）:：]?(?:[ \\t\\u3000]+|$))",
        "|(?:[(（][0-9०-९]{1,3}[)）]|[0-9०-९]{1,3}(?:[)）]|[.．](?=[ \\t\\u3000]|[^0-9０-９०-९]))|[\\u2460-\\u2473])[ \\t\\u3000]*",
        "|[・•●○◆◇■□▪][ \\t\\u3000]*)?"
    ))
});
static BREAK: LazyLock<Regex> = LazyLock::new(|| j::p(r"\r\n|\r|\n"));
static LETTER: LazyLock<Regex> = LazyLock::new(|| j::p(r"\p{L}"));

/// The lines; None: one plain line, translated as it is.
pub fn split(text: &str, ja: bool) -> Option<Vec<Line>> {
    let mut out: Vec<Line> = Vec::new();
    let mut at = 0;
    for m in BREAK.find_iter(text).flatten() {
        add(&mut out, &text[at..m.start()], m.as_str(), ja);
        at = m.end();
    }
    if at < text.len() {
        add(&mut out, &text[at..], "", ja);
    }
    if let [one] = &out[..] {
        if j::blank(&one.mark) || one.text.is_empty() {
            return None;
        }
    }
    out.iter().any(|l| !l.text.is_empty()).then_some(out)
}

fn add(out: &mut Vec<Line>, line: &str, end: &str, ja: bool) {
    let end = end.to_string();
    if !has_words(line, ja) {
        return out.push(Line {
            mark: line.to_string(),
            text: String::new(),
            end,
        });
    }
    let mark = j::find(&MARK, line).unwrap_or_default();
    let (mark, text) = match &line[mark.len()..] {
        text if has_words(text, ja) => (mark, j::trim(text)),
        _ => ("", j::trim(line)),
    };
    if let Some(last) = out.last_mut() {
        if !last.text.is_empty() && j::blank(mark) && goes_on(&last.text, ja) {
            last.text += if ja { "" } else { " " };
            last.text += text;
            last.end = end;
            return;
        }
    }
    out.push(Line {
        mark: mark.to_string(),
        text: text.to_string(),
        end,
    });
}

/// Something to translate: not empty, only marks and digits, a code fence, or already in the other
/// language.
fn has_words(line: &str, ja: bool) -> bool {
    let t = j::trim(line);
    if t.starts_with("```") {
        return false;
    }
    let (mut letter, mut japanese, mut nepali) = (false, false, false);
    for m in LETTER.find_iter(t).flatten() {
        letter = true;
        match m.as_str().chars().next().unwrap_or_default() {
            '\u{0900}'..='\u{097F}' => nepali = true,
            '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{9FFF}'
            | '\u{FF66}'..='\u{FF9F}'
            | '\u{20000}'.. => japanese = true,
            _ => {}
        }
    }
    letter
        && !if ja {
            nepali && !japanese
        } else {
            japanese && !nepali
        }
}

/// The line breaks off inside a sentence (a copied page): the next line belongs to it.
fn goes_on(t: &str, ja: bool) -> bool {
    t.ends_with(|c| {
        if ja {
            "、，,をにがはのへと"
        } else {
            ","
        }
        .contains(c)
    })
}
