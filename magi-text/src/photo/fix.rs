//! Likely misreadings in the text of a photo as small changes the user can take or leave (PhotoFix.java): from the lines
//! Gemini Nano wrote again, and the characters read least surely. Places and lengths are in UTF-16 units, as the app
//! counts them.
use super::{digit, katakana, letter_or_digit, lines, Char};
use crate::check::jregex as j;
use crate::retry::java_is_whitespace;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// Characters of the lines in one question.
const CHUNK_CHARS: usize = 120;
const MAX_CHUNKS: usize = 20;
/// A longer change is a new wording, not a misread character.
const MAX_CHANGE: usize = 4;
const MAX_ADDED: usize = 2;
const AROUND: usize = 3;
const PUNCTUATION: &str = "。、．，.,!?！？・…「」『』\"' 　:：;；()（）[]［］【】";
/// Added or taken away, these turn the sentence round.
const NEGATIONS: &str = "ぬ不無非未否禁可";
const KANJI_NUMBERS: &str = "〇一二三四五六七八九十百千万億";
/// So much of a line comes back in its corrected form.
const SAME_LINE: f64 = 0.7;
/// Below this the reading itself is doubtful, whatever the sentence says.
const DOUBTFUL: f32 = 0.5;
const MAX_DOUBTFUL: usize = 6;

const INSTRUCTION: &str = "次は、写真の印刷物や手書きから文字認識で読み取った文章です。形の似た別の文字に読み間違えていることがあります。\
書いた人が漢字を間違えていることもあります（専問は専門、講議は講義）。\
漢字（待と持、末と未、士と土）、ひらがな（はとほ、るとろ）、カタカナ（ソとン、シとツ）、長音のーと漢数字の一、\
数字とアルファベット（0とO、1とl、5とS、8とB）、記号のどれにもあります。\
前後の文脈から見て明らかな間違いだけを正しい文字に直し、それ以外は一字も変えないでください。言い換えや書き足しはしないでください。\
直すところがない行は、そのまま書いてください。\
各行を同じ番号で「番号: 文」の形で出力し、説明は書かないでください。\n";

/// One change in the text: `before` at `start` becomes `after`; the same: only to be looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub start: usize,
    pub before: String,
    pub after: String,
    /// the change with the characters around it, to show
    pub shown_before: String,
    pub shown_after: String,
    /// a number is concerned: only the paper can tell which is right
    pub number: bool,
    /// characters shown before the change
    pub head: usize,
}

impl Candidate {
    /// The characters it changes, one at least.
    pub fn span(&self) -> std::ops::Range<usize> {
        self.start..self.start + units(&self.before).len().max(1)
    }

    pub fn meets(&self, o: &Candidate) -> bool {
        let (a, b) = (self.span(), o.span());
        a.start < b.end && b.start < a.end
    }
}

/// Lines `from` (inclusive) to `to` (exclusive) of the text, asked in one question.
pub struct Chunk {
    pub from: usize,
    pub to: usize,
    pub prompt: String,
    pub chars: usize,
}

pub(super) fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub(super) fn string(u: &[u16]) -> String {
    String::from_utf16_lossy(u)
}

/// A unit as a character; half of one outside the BMP is none.
pub(super) fn unit(u: u16) -> char {
    char::from_u32(u.into()).unwrap_or('\0')
}

fn line_end(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// PhotoLines.split: the lines of a text, without the empty ones.
fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(line_end).map(j::trim).filter(|l| !l.is_empty())
}

/// The lines of the text; a paragraph too long for one question is cut, after a sentence where there is one.
fn pieces(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines_of(text) {
        let mut line = line.to_string();
        loop {
            let u = units(&line);
            if u.len() <= CHUNK_CHARS {
                break;
            }
            let ends = |i: &usize| "。！？!?、".contains(unit(u[i - 1]));
            let mut places = (CHUNK_CHARS / 3 + 1..=CHUNK_CHARS).rev();
            let mut cut = places.find(ends).unwrap_or(CHUNK_CHARS);
            if (0xd800..0xdc00).contains(&u[cut - 1]) {
                cut -= 1;
            }
            out.push(j::trim(&string(&u[..cut])).to_string());
            line = j::trim(&string(&u[cut..])).to_string();
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

/// The questions for this text (lines without Japanese only help as context), and whether they leave out its end.
pub fn chunks(text: &str) -> (Vec<Chunk>, bool) {
    let lines = pieces(text);
    let long: Vec<usize> = lines.iter().map(|l| super::utf16(l)).collect();
    let context = |l: &str| string(&units(l).into_iter().take(60).collect::<Vec<_>>());
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut i = 0;
    while i < lines.len() && chunks.len() < MAX_CHUNKS {
        if !lines::has_japanese(&lines[i]) {
            i += 1;
            continue;
        }
        let from = i;
        let mut chars = 0;
        let mut body = String::new();
        while i < lines.len() && (chars == 0 || chars + long[i] <= CHUNK_CHARS) {
            body += &format!("{}: {}\n", i - from + 1, lines[i]);
            chars += long[i];
            i += 1;
        }
        let mut prompt = INSTRUCTION.to_string();
        if from > 0 {
            prompt += &format!(
                "前の行（参考、出力しない）: {}\n",
                context(&lines[from - 1])
            );
        }
        if let Some(next) = lines.get(i) {
            prompt += &format!("次の行（参考、出力しない）: {}\n", context(next));
        }
        prompt += "文章:\n";
        prompt += &body;
        chunks.push(Chunk {
            from,
            to: i,
            prompt,
            chars,
        });
    }
    let asked = chunks.last().map_or(0, |c| c.to);
    let short = lines[asked..].iter().any(|l| lines::has_japanese(l));
    (chunks, short)
}

/// The changes Nano's answer to the question about lines `from` to `to` makes, in the order of the text.
pub fn candidates(text: &str, from: usize, to: usize, answer: &str) -> Option<Vec<Candidate>> {
    let lines = pieces(text);
    let answers = answers(lines.get(from..to)?, answer);
    let mut found = Vec::new();
    let mut at = 0;
    for (i, line) in lines[..to].iter().enumerate() {
        let Some(start) = super::find(text, line, at) else {
            break;
        };
        at = start + line.len();
        let answer = i.checked_sub(from).and_then(|i| answers[i].as_ref());
        if let Some(answer) = answer.filter(|_| lines::has_japanese(line)) {
            found.extend(changes(line, answer, super::utf16(&text[..start])));
        }
    }
    Some(found)
}

/// The answer for each line of the question. The number says which line it is, unless the characters say otherwise: the
/// numbers may be missing or counted anew, and a line may begin with a time (10:30).
fn answers(lines: &[String], answer: &str) -> Vec<Option<String>> {
    // "3: text", and the other ways a model numbers its lines: "3. text", "(3) text", "- **3:** text"
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        j::full(r"[(（]?([0-9０-９]{1,3})[)）]?\**[ 　]*[:：.．、)）]?\**[ 　]*(.+)")
    });
    static MARKED: LazyLock<Regex> =
        LazyLock::new(|| j::full(r"[(（]?[0-9０-９]{1,3}[)）]?\**[ 　]*[:：.．、)）].*"));
    static LISTED: LazyLock<Regex> = LazyLock::new(|| j::p(r"^(?:[-*・>]+[ 　]+|\*\*)"));
    let mut answers: Vec<Option<String>> = vec![None; lines.len()];
    let mut next = 0;
    for raw in answer.split(line_end) {
        let row = j::replace(&LISTED, j::trim(raw), "", 1);
        let row = j::trim(&row);
        if row.is_empty() {
            continue;
        }
        let read = j::captures(&ROW, row).and_then(|m| {
            let n: usize = j::nfkc(j::group(&m, 1)).parse().ok()?;
            Some((n, j::trim(j::group(&m, 2)).to_string()))
        });
        let body = read.as_ref().map(|r| r.1.as_str());
        let n = read.as_ref().and_then(|r| r.0.checked_sub(1));
        let n = n.filter(|n| answers.get(*n).is_some_and(|a| a.is_none()));
        let by = n.zip(body).map_or(0.0, |(n, b)| likeness(&lines[n], b));
        let mut best = 0.0;
        let mut taken: Option<(usize, &str)> = None;
        for k in 0..lines.len() {
            let i = (next + k) % lines.len(); // of lines that are alike the next one
            if answers[i].is_some() {
                continue;
            }
            let whole = likeness(&lines[i], row);
            let without = body.map_or(0.0, |b| likeness(&lines[i], b));
            if whole.max(without) > best {
                best = whole.max(without);
                taken = Some((i, body.filter(|_| whole < without).unwrap_or(row)));
            }
        }
        if let Some((line, text)) = taken.filter(|_| best >= SAME_LINE && best > by + 0.2) {
            answers[line] = Some(text.to_string());
            next = line + 1;
        } else if let Some((n, body)) = n.zip(body).filter(|_| j::is_match(&MARKED, row)) {
            answers[n] = Some(body.to_string());
            next = n + 1;
        }
    }
    answers
}

/// 0 (nothing in common) to 1 (the same), by the characters that come in the same order.
fn likeness(a: &str, b: &str) -> f64 {
    let (x, y) = (units(&j::nfkc(a)), units(&j::nfkc(b)));
    let both = x.len() + y.len();
    if both == 0 {
        return 0.0;
    }
    2.0 * common(&x, &y) as f64 / both as f64
}

/// The place lies inside a character of two units (𠮷): a change there would leave half of it.
pub(super) fn halves(u: &[u16], of: &std::ops::Range<usize>) -> bool {
    inside(u, of.start) || inside(u, of.end)
}

fn inside(u: &[u16], at: usize) -> bool {
    at > 0 && u.get(at).is_some_and(|c| (0xdc00..0xe000).contains(c))
}

/// How many units come in both in the same order.
pub(super) fn common(x: &[u16], y: &[u16]) -> usize {
    let mut row = vec![0; y.len() + 1];
    for a in x {
        let mut corner = 0;
        for (j, b) in y.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if a == b {
                corner + 1
            } else {
                above.max(row[j])
            };
            corner = above;
        }
    }
    row[y.len()]
}

/// Where two texts differ: the places of what is only in the one and only in the other, between what both have.
pub(super) fn differences(
    a: &[u16],
    b: &[u16],
) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    // the same character, whatever its width
    let key = |u: &u16| match char::from_u32((*u).into()) {
        Some(c) => j::nfkc(c.encode_utf8(&mut [0; 4])),
        None => format!("\0{u}"),
    };
    let (x, y): (Vec<_>, Vec<_>) = (a.iter().map(key).collect(), b.iter().map(key).collect());
    let (n, m) = (x.len(), y.len());
    let mut same = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            same[i][j] = if x[i] == y[j] {
                same[i + 1][j + 1] + 1
            } else {
                same[i + 1][j].max(same[i][j + 1])
            };
        }
    }
    let both = |i: usize, j: usize| i < n && j < m && x[i] == y[j];
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if both(i, j) {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let (a, b) = (i, j);
        while (i < n || j < m) && !both(i, j) {
            if j >= m || i < n && same[i + 1][j] >= same[i][j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        out.push((a..i, b..j));
    }
    out
}

/// The small differences between a line and its corrected form; none when the line was worded anew.
fn changes(line: &str, fixed: &str, offset: usize) -> Vec<Candidate> {
    let (line, fixed) = (units(line), units(fixed));
    let mut found = Vec::new();
    let mut changed = 0;
    for (of, by) in differences(&line, &fixed) {
        if halves(&line, &of) || halves(&fixed, &by) {
            continue;
        }
        let (before, after) = (string(&line[of.clone()]), string(&fixed[by.clone()]));
        let mark = mark_in_number(&line, &of, &format!("{before}{after}"));
        if !mark && bare(&before) == bare(&after) {
            continue; // only punctuation or the width of a character
        }
        changed += of.len().max(by.len());
        let (head, tail) = (string(&line[..of.start]), string(&line[of.end..]));
        if of.len().max(by.len()) > MAX_CHANGE || !acceptable(&before, &after, &head, &tail) {
            continue;
        }
        let left = of.start.saturating_sub(AROUND);
        let right = (of.end + AROUND).min(line.len());
        let number = mark || number(&line, of.start, &before, &after);
        found.push(shown(&line, left, of, right, &after, number, offset));
    }
    if changed > MAX_CHANGE.max(line.len() * 3 / 10) {
        found.clear();
    }
    found
}

/// The change of `of` in `text`, shown from `left` to `right`.
pub(super) fn shown(
    text: &[u16],
    left: usize,
    of: std::ops::Range<usize>,
    right: usize,
    after: &str,
    number: bool,
    offset: usize,
) -> Candidate {
    let left = left + usize::from(inside(text, left));
    let right = right - usize::from(inside(text, right));
    let (head, tail) = (string(&text[left..of.start]), string(&text[of.end..right]));
    Candidate {
        start: offset + of.start,
        before: string(&text[of.clone()]),
        after: after.to_string(),
        shown_before: string(&text[left..right]),
        shown_after: format!("{head}{after}{tail}"),
        number,
        head: of.start - left,
    }
}

/// 05mg -> 0.5mg, 1000 -> 10:00: a mark between two digits makes another number (1000 -> 1,000 does not).
fn mark_in_number(line: &[u16], of: &std::ops::Range<usize>, changed: &str) -> bool {
    let figure = |i: Option<usize>| i.and_then(|i| line.get(i)).is_some_and(|u| digit(unit(*u)));
    figure(of.start.checked_sub(1))
        && figure(Some(of.end))
        && (changed.contains(['.', ':', '．', '：'])
            || changed.contains(',') && super::utf16(changed) > 1)
}

fn acceptable(before: &str, after: &str, head: &str, tail: &str) -> bool {
    if !before.is_empty() && !after.is_empty() {
        return true;
    }
    let only = if before.is_empty() { after } else { before };
    if super::utf16(only) > MAX_ADDED || only.contains(|c| NEGATIONS.contains(c)) {
        return false;
    }
    // な and ん are parts of many words (みなさん, りんご): only as a negation (触るな, 飲まない, 使えません)
    if let Some((_, rest)) = only.split_once('な') {
        let next = rest.chars().chain(tail.chars()).next();
        if next.is_none_or(|c| "いくけかし。、！!".contains(c)) {
            return false;
        }
    }
    !only.contains('ん') || !(tail.is_empty() || format!("{head}{only}").contains("せん"))
}

/// A figure is changed, comes or goes. 一 beside katakana is a misread ー (デ一タ), not a number.
fn number(line: &[u16], from: usize, before: &str, after: &str) -> bool {
    if has_figure(after) || has_digit(before) {
        return true;
    }
    let long_mark = before == "一" && after == "ー" && from > 0 && {
        let c = unit(line[from - 1]);
        katakana(c) || c == 'ー'
    };
    has_figure(before) && !long_mark
}

fn has_digit(s: &str) -> bool {
    s.contains(|c| digit(c) || "①②③④⑤⑥⑦⑧⑨⑩".contains(c))
}

fn has_figure(s: &str) -> bool {
    has_digit(s) || s.contains(|c| KANJI_NUMBERS.contains(c))
}

fn bare(s: &str) -> String {
    let letters: String = s.chars().filter(|c| !PUNCTUATION.contains(*c)).collect();
    j::nfkc(&letters)
}

/// For each place of the text the index of its character in the photo.
pub fn places(text: &[u16], chars: &[Char]) -> Vec<Option<usize>> {
    let mut at = vec![None; text.len()];
    let mut next = 0;
    let mut i = 0;
    while i < text.len() {
        if java_is_whitespace(unit(text[i])) {
            i += 1;
            continue;
        }
        let mut step = 1;
        // the two run side by side; a few characters may be missing on either side
        for (k, c) in chars.iter().enumerate().skip(next).take(4) {
            let s = units(&c.text);
            if s.is_empty() || !text[i..].starts_with(&s) {
                continue;
            }
            step = s.len();
            at[i..i + step].fill(Some(k));
            next = k + 1;
            break;
        }
        i += step;
    }
    at
}

/// The least surely read characters no change is offered for, in the order of the text: to be looked at.
pub fn doubtful(text: &str, chars: &[Char], offered: &[Candidate]) -> Vec<Candidate> {
    let text = units(text);
    let sure: Vec<Option<f32>> = places(&text, chars)
        .iter()
        .zip(&text)
        .map(|(p, u)| {
            let sure = chars[(*p)?].sure;
            (sure < DOUBTFUL && letter_or_digit(unit(*u))).then_some(sure)
        })
        .collect();
    let new_line = u16::from(b'\n');
    let mut found: Vec<(f32, Candidate)> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let run: Vec<f32> = sure[i..].iter().take(6).map_while(|s| *s).collect();
        if run.is_empty() {
            i += 1;
            continue;
        }
        let to = i + run.len();
        let known = |c: &Candidate| c.span().start < to && c.span().end > i;
        if !offered.iter().any(known) {
            let same_line = |u: &&u16| **u != new_line;
            let left = i - text[..i]
                .iter()
                .rev()
                .take(AROUND)
                .take_while(same_line)
                .count();
            let right = to + text[to..].iter().take(AROUND).take_while(same_line).count();
            let word = string(&text[i..to]);
            let number = word.contains(digit);
            let least = run.iter().copied().fold(f32::INFINITY, f32::min);
            found.push((least, shown(&text, left, i..to, right, &word, number, 0)));
        }
        i = to;
    }
    while found.len() > MAX_DOUBTFUL {
        let most = found.iter().map(|f| f.0).fold(f32::NEG_INFINITY, f32::max);
        let surest = found.iter().position(|f| f.0 == most).unwrap_or(0);
        found.remove(surest);
    }
    found.into_iter().map(|f| f.1).collect()
}
