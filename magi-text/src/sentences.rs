//! Where a text is cut into sentences (JaSegmenter, and what PlamoTranslator does around it), and whether a text
//! heard so far is a whole sentence already (SentenceEnd).
use crate::check::jregex::{self as j, p};
use crate::retry::java_is_whitespace as space;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// PlamoTranslator.MAX_PIECE_CHARS, PIECES_FROM_CHARS and PIECE_CHARS, in UTF-16 units
const MAX_PIECE: usize = 150;
const PIECES_FROM: usize = 50;
const PIECE: usize = 15;

const POLITE_ENDS: [&str; 9] = [
    "ませんでした",
    "ましょう",
    "ました",
    "ません",
    "ください",
    "でしょう",
    "でした",
    "ます",
    "です",
];
const CONTINUATIONS: [&str; 13] = [
    "が",
    "けど",
    "けれど",
    "から",
    "ので",
    "のに",
    "し",
    "と",
    "て",
    "で",
    "ね",
    "よ",
    "か",
];

static JA_SENTENCE: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！？!?])"));
static NE_SENTENCE: LazyLock<Regex> = LazyLock::new(|| p("(?<=[।॥?!？！])"));

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JaSegmenter.split: after 。！？ outside brackets, and in a text without them at a space after a polite ending.
pub fn split_ja(text: &str) -> Vec<String> {
    fn flush(cur: &mut String, out: &mut Vec<String>) {
        let mut s = j::trim(cur).to_string();
        cur.clear();
        if !s.is_empty() {
            if !s.ends_with(['。', '！', '？']) {
                s.push('。');
            }
            out.push(s);
        }
    }
    let t: Vec<char> = text.chars().collect();
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0);
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        i += 1;
        if "「『（(【".contains(c) {
            depth += 1;
        }
        if "」』）)】".contains(c) && depth > 0 {
            depth -= 1;
            // a quoted sentence that is complete, followed by another quote or the end, is one of its own;
            // 「…。」と言いました stays one
            let alone = |n: &char| "「『（(【".contains(*n) || space(*n);
            if depth == 0 && cur.ends_with(['。', '！', '？']) && t.get(i).is_none_or(alone) {
                cur.push(c);
                out.push(j::trim(&cur).to_string());
                cur.clear();
                continue;
            }
        }
        if space(c) && depth == 0 && ends_politely(&cur) && !goes_on(&t[i..]) {
            flush(&mut cur, &mut out);
            continue;
        }
        cur.push(c);
        if "。！？".contains(c) && depth == 0 {
            while let Some(&n) = t.get(i).filter(|n| "」』）)".contains(**n)) {
                cur.push(n);
                i += 1;
            }
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn ends_politely(s: &str) -> bool {
    let s = j::trim(s);
    let mut core = s;
    // ますよね
    for _ in 0..2 {
        core = core.strip_suffix(['よ', 'ね', 'か']).unwrap_or(core);
    }
    !s.ends_with("ますます") && POLITE_ENDS.iter().any(|e| core.ends_with(e))
}

/// A particle that continues the sentence comes next: only before a mark, a space or the end (から揚げ is a word).
fn goes_on(rest: &[char]) -> bool {
    let rest: String = rest.iter().skip_while(|c| space(**c)).collect();
    let over = |r: &str| r.starts_with(|c| space(c) || "、。！？".contains(c)) || r.is_empty();
    CONTINUATIONS
        .iter()
        .any(|c| rest.strip_prefix(c).is_some_and(over))
}

/// The pieces a text too long for the model is translated in (PlamoTranslator.translatePieces).
pub fn for_model(text: &str, ja: bool) -> Vec<String> {
    let sentences = if ja {
        split_ja(text)
    } else {
        let parts = j::split(text, &NE_SENTENCE).into_iter();
        let parts = parts.map(|s| j::trim(s).to_string());
        parts.filter(|s| !s.is_empty()).collect()
    };
    sentences.iter().flat_map(|s| capped(s)).collect()
}

/// PlamoTranslator.capLength: a sentence that is still too long, cut at the last comma or space before the limit,
/// else at the limit, never inside a syllable.
fn capped(sentence: &str) -> Vec<String> {
    static MARK: LazyLock<Regex> = LazyLock::new(|| p("^[\\p{Mn}\\p{Mc}]"));
    let mut out = Vec::new();
    let mut rest = sentence;
    while units(rest) > MAX_PIECE {
        // the byte after each character, up to the limit
        let mut ends = Vec::new();
        let mut n = 0;
        for (at, c) in rest.char_indices() {
            n += c.len_utf16();
            if n > MAX_PIECE {
                break;
            }
            ends.push((n, at + c.len_utf8(), c));
        }
        let late = || ends.iter().rev().filter(|e| e.0 > MAX_PIECE / 2);
        let comma = late().find(|e| "、，,;；".contains(e.2));
        let cut = comma.or_else(|| late().find(|e| space(e.2)));
        let mut k = cut.map_or(ends.len(), |e| ends.partition_point(|x| x.0 <= e.0));
        while k > 1 && (ends[k - 1].2 == '\u{094D}' || j::is_match(&MARK, &rest[ends[k - 1].1..])) {
            k -= 1;
        }
        let (head, tail) = rest.split_at(ends[k - 1].1);
        if !j::blank(head) {
            out.push(j::trim(head).to_string());
        }
        rest = j::trim(tail);
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// PlamoTranslator.sentencePieces: a long Japanese text cut after 。！？, so that its first sentence shows early; a
/// short piece goes with the next one, the last with the one before.
pub fn to_show(ja: &str) -> Vec<String> {
    let t = j::trim(ja);
    let whole = vec![t.to_string()];
    if units(t) < PIECES_FROM {
        return whole;
    }
    let (mut out, mut cur) = (Vec::<String>::new(), String::new());
    for s in j::split(t, &JA_SENTENCE) {
        cur += j::trim(s);
        if units(&cur) >= PIECE {
            out.push(std::mem::take(&mut cur));
        }
    }
    if let Some(last) = out.last_mut() {
        *last += &cur;
    }
    if out.len() < 2 {
        whole
    } else {
        out
    }
}

/// PlamoTranslator.fragmentJa: a piece cut after a particle; it is translated, but not kept in the conversation.
pub fn fragment(ja: &str) -> bool {
    let t = j::trim(ja);
    let mark = |c: char| "。．.、，,".contains(c) || j::space(c);
    let t = t.trim_end_matches(mark);
    let whole = ["こんにちは", "こんばんは", "では"];
    !whole.iter().any(|w| t.ends_with(w))
        && t.ends_with(['の', 'を', 'は', 'が', 'に', 'へ', 'と', 'も'])
}

/// The endings of one language in sentence_end.tsv
#[derive(Default)]
struct Ends {
    end: Vec<String>,
    open: Vec<String>,
    whole: Vec<String>,
    pairs: Vec<(String, String)>,
}

static ENDS: LazyLock<[Ends; 3]> = LazyLock::new(|| {
    let table = include_str!("rules/sentence_end.tsv");
    ["ja", "ne", "vi"].map(|lang| {
        let mut e = Ends::default();
        for l in table.lines().filter(|l| !l.starts_with('#')) {
            let [of, kind, text] = l.split('\t').collect::<Vec<_>>()[..] else {
                continue;
            };
            let x = j::nfc(j::trim(text));
            match kind {
                _ if of != lang => {}
                "end" => e.end.push(x),
                "open" => e.open.push(x),
                "whole" => e.whole.push(x),
                _ => e
                    .pairs
                    .extend(x.split_once(" … ").map(|(a, b)| (a.into(), b.into()))),
            }
        }
        e
    })
});

/// SentenceEnd.complete: whether the text heard so far is a whole sentence, so that the recording may be closed after
/// a short silence. What the table does not list is not over.
pub fn over(text: &str, lang: &str) -> bool {
    let Some(at) = ["ja", "ne", "vi"].iter().position(|l| *l == lang) else {
        return false;
    };
    let table = &ENDS[at];
    let t = j::nfc(text).to_lowercase();
    let t = j::trim(t.trim_end_matches(|c| " 　、。，．,.！？!?।…・\"'」』)）".contains(c)));
    let mut joined = String::new();
    let mut gap = false;
    for c in t.chars() {
        if !j::space(c) {
            joined.push(c);
        } else if lang != "ja" && !gap {
            joined.push(' ');
        }
        gap = j::space(c);
    }
    let t = joined;
    if t.is_empty() {
        return false;
    }
    if table.whole.contains(&t) {
        return true;
    }
    if table.open.contains(&t) {
        return false;
    }
    // the longest ending with something said before it
    let longest = |list: &[String]| {
        let fits = |e: &&String| {
            let x = e.strip_prefix('-').unwrap_or(e);
            let part = lang == "ja" || x.len() < e.len();
            t.strip_suffix(x)
                .is_some_and(|b| !b.is_empty() && (part || b.ends_with(' ')))
        };
        let len = |e: &String| units(e.strip_prefix('-').unwrap_or(e));
        list.iter().filter(fits).map(len).max().unwrap_or(0)
    };
    let (end, open) = (longest(&table.end), longest(&table.open));
    if open >= end && open > 0 {
        return false;
    }
    end > 0 || table.pairs.iter().any(|pair| asks(&t, pair))
}

/// Vietnamese "có … không", "đã … chưa": a question once its last word is said, unless a word before it denies.
fn asks(t: &str, (first, last): &(String, String)) -> bool {
    let Some(before) = t.strip_suffix(last.as_str()).filter(|b| b.ends_with(' ')) else {
        return false;
    };
    let words: Vec<&str> = before.split(' ').filter(|w| !w.is_empty()).collect();
    let denies = |w: &&str| ["không", "chưa", "vẫn", "cũng", "nhưng", "chẳng"].contains(w);
    words.contains(&first.as_str())
        && words.last() != Some(&first.as_str())
        && !words.iter().any(denies)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_sentences() {
        for (text, want) in [
            (
                "明日行きます。今日は帰ります",
                "明日行きます。|今日は帰ります。",
            ),
            (
                "明日行きます 今日は帰ります",
                "明日行きます。|今日は帰ります。",
            ),
            (
                "明日行きます けど 今日は帰ります",
                "明日行きます けど 今日は帰ります。",
            ),
            ("「痛い。」と言いました。", "「痛い。」と言いました。"),
            ("「痛い。」「どこ？」", "「痛い。」|「どこ？」"),
            ("ますます 元気です", "ますます 元気です。"),
            ("", ""),
        ] {
            assert_eq!(split_ja(text).join("|"), want);
        }
    }

    #[test]
    fn long_texts_in_pieces() {
        let long = format!("{}、{}", "あ".repeat(100), "い".repeat(200));
        let n: Vec<usize> = for_model(&long, true).iter().map(|p| units(p)).collect();
        assert_eq!(n, [101, 150, 51]);
        // not inside a syllable
        let ne = format!("{}स्त्री", "क".repeat(147));
        assert_eq!(for_model(&ne, false)[1], "स्त्री");
        let a = "きょうは朝から雨が降っていて、とても寒いです。はい。それでは、午後の予定を申し上げます。よろしくお願いします。";
        assert_eq!(to_show(a).len(), 2);
        assert_eq!(to_show("はい。いいえ。"), ["はい。いいえ。"]);
        assert!(fragment("以上の。") && !fragment("こんにちは。") && !fragment("行くの？"));
        assert!(fragment("痛いですが\u{3000}"));
    }

    #[test]
    fn a_sentence_is_over() {
        for (text, lang, want) in [
            ("薬を飲んでください。", "ja", true),
            ("薬を飲んで", "ja", false),
            ("今日はですね", "ja", false),
            ("おはよう", "ja", true),
            ("です", "ja", false),
            ("पानी पिउनुहोस्", "ne", true),
            ("Anh có đau không", "vi", true),
            ("Anh cũng không", "vi", false),
            ("Tôi có không", "vi", false),
            ("I am here", "en", false),
        ] {
            assert_eq!(over(text, lang), want, "{text}");
        }
    }
}
