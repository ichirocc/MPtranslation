//! A sentence of a photo that is one of the phrase books but for a few letters lost, or read as letters of their shape
//! (PhotoPhrases.java, where the numbers are explained): the phrase is offered, never put in without a tap.
use super::fix::{shown, string, unit, units, Candidate};
use super::lines::has_japanese;
use super::utf16;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

const MAX: usize = 6;
const SHORTEST: usize = 6;
const MOST: usize = 3;
const MOST_LOST: usize = 2;
const PUNCTUATION: &str = "、,。.！!？?…ー";
/// Letters read for each other (the voiced marks and the small letters are the first to go).
const SHAPES: [&str; 48] = [
    "かがカガ力",
    "きぎさざちぢらうキギ",
    "くぐへべぺクグヘベペ<~〜",
    "けげはばぱほぼぽま",
    "こごニ二",
    "しじレ",
    "すずむ",
    "せぜ",
    "そぞ",
    "ただ大",
    "っつづ",
    "てで",
    "とどトド卜",
    "ひびぴ",
    "ふぶぷ",
    "のめぬ",
    "ょよ",
    "ゃや",
    "ゅゆ",
    "るろ",
    "わねれ",
    "あめ",
    "ぁあ",
    "いり",
    "ぃい",
    "ぉお",
    "んえ人入",
    "んへ",
    "リり",
    "ソンゾリ",
    "シジツヅッミ",
    "ウワラフクヴブプ",
    "ヌスズタ夕ダ",
    "マアムァ",
    "コユエ工ゴュェ",
    "チヂテデナメ千",
    "ノソ",
    "ロ口",
    "ハバパ八",
    "サザ",
    "ケゲ",
    "セゼ",
    "ヒビピ",
    "ホボポ",
    "ャヤ",
    "ョヨ",
    "ィイ",
    "ォオ",
];
/// Letters that stand for each other in sentences of another meaning.
const OTHERS: [&str; 31] = [
    "前後",
    "左右",
    "上下",
    "内外中",
    "朝昼夕夜晩",
    "男女",
    "有無",
    "増減",
    "高低",
    "開閉",
    "入出",
    "多少",
    "強弱",
    "父母兄弟姉妹",
    "春夏秋冬",
    "寒暑熱冷温",
    "起寝座立",
    "早遅",
    "近遠",
    "大小",
    "長短",
    "始終",
    "先次",
    "今昨明",
    "着脱",
    "手足腕",
    "目耳鼻口歯",
    "月火水木金土日",
    "押引",
    "胸腹背腰",
    "茶薬水湯",
];
const FIGURES: &str = "0123456789一二三四五六七八九十百千万半";
const NOT: &str = "不無未非否禁";
const STROKES: &str = "一-—|丨";

/// Letters as they are compared, and the place of each in the text.
struct Plain {
    letters: Vec<u16>,
    at: Vec<usize>,
}

impl Plain {
    fn new(text: &[u16]) -> Plain {
        let (mut letters, mut at) = (Vec::new(), Vec::new());
        for (i, u) in text.iter().enumerate() {
            let one = match char::from_u32((*u).into()) {
                Some(c) => units(&j::nfkc(c.encode_utf8(&mut [0; 4]))),
                None => vec![*u],
            };
            for u in one {
                let c = unit(u);
                if c == ' ' || c == '\t' || PUNCTUATION.contains(c) {
                    continue;
                }
                letters.push(u);
                at.push(i);
            }
        }
        Plain { letters, at }
    }
}

/// The phrases, and which of them hold two letters side by side.
#[derive(Default)]
struct Books<'a> {
    phrases: Vec<(&'a str, Plain)>,
    known: HashSet<Vec<u16>>,
    pairs: HashMap<[u16; 2], Vec<usize>>,
}

impl<'a> Books<'a> {
    fn new(phrases: impl Iterator<Item = &'a str>) -> Self {
        let mut books = Self::default();
        for p in phrases {
            let plain = Plain::new(&units(p));
            if plain.letters.is_empty()
                || !books.known.insert(plain.letters.clone())
                || plain.letters.len() < SHORTEST
            {
                continue;
            }
            for pair in pairs(&plain.letters) {
                let of = books.pairs.entry(pair).or_default();
                of.push(books.phrases.len());
            }
            books.phrases.push((p, plain));
        }
        books
    }
}

fn pairs(letters: &[u16]) -> HashSet<[u16; 2]> {
    letters.windows(2).map(|w| [w[0], w[1]]).collect()
}

/// `phrases`: the Japanese of the phrase books.
pub fn find<'a>(text: &str, phrases: impl Iterator<Item = &'a str>) -> Vec<Candidate> {
    let books = Books::new(phrases);
    let mut found = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let mark = utf16(&line[..mark_end(line)]);
        let line = units(line);
        let mut from = mark;
        for i in mark..=line.len() {
            if found.len() == MAX {
                break;
            }
            if line
                .get(i)
                .is_some_and(|u| !"。！？!?\t".contains(unit(*u)))
            {
                continue;
            }
            found.extend(sentence(&line, from..i, start, &books));
            from = i + 1;
        }
        start += line.len() + 1;
    }
    found
}

fn sentence(
    line: &[u16],
    place: std::ops::Range<usize>,
    offset: usize,
    books: &Books,
) -> Option<Candidate> {
    let from = place.start;
    let read = Plain::new(&line[place]);
    let a = &read.letters;
    if a.len() < SHORTEST || books.known.contains(a) {
        return None;
    }
    let own = pairs(a);
    let mut shared: BTreeMap<usize, usize> = BTreeMap::new();
    for b in own.iter().filter_map(|p| books.pairs.get(p)).flatten() {
        *shared.entry(*b).or_default() += 1;
    }
    let mut best = None;
    let mut least = MOST + 1;
    for (i, n) in shared {
        let b = &books.phrases[i].1.letters;
        let most = (a.len().max(b.len()) / 6).clamp(1, MOST);
        if a.len().abs_diff(b.len()) > most || 2 * n + 4 * most < own.len() {
            continue;
        }
        let d = left(a, b)[0][0];
        if d > most || d > least {
            continue;
        }
        // two phrases as near: which one is not known
        best = (d < least).then_some(i);
        least = d;
    }
    let (whole, phrase) = &books.phrases[best?];
    let (of, by) = misread(a, &phrase.letters)?;
    // from the first letter that differs to the last one, as they are written
    let i = match read.at.get(of.start) {
        Some(at) => *at,
        None => read.at.last()? + 1,
    };
    let end = match of.end {
        0 => i,
        n => (read.at[n - 1] + 1).max(i),
    };
    let after = &units(whole)[phrase.at[by.start]..=phrase.at[by.end - 1]];
    let (i, end) = (from + i, from + end);
    let (left, right) = (from.max(i.saturating_sub(3)), line.len().min(end + 3));
    let after = string(after);
    Some(shown(line, left, i..end, right, &after, false, offset))
}

/// Of the letters from each place on, how many are to be changed, lost or put in.
fn left(a: &[u16], b: &[u16]) -> Vec<Vec<usize>> {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0; m + 1]; n + 1];
    for i in (0..=n).rev() {
        for k in (0..=m).rev() {
            d[i][k] = if i == n {
                m - k
            } else if k == m {
                n - i
            } else {
                (d[i + 1][k + 1] + usize::from(a[i] != b[k])).min(1 + d[i + 1][k].min(d[i][k + 1]))
            };
        }
    }
    d
}

type Place = std::ops::Range<usize>;

/// What differs can come from the reader's eye: its place in both; None: another sentence.
fn misread(a: &[u16], b: &[u16]) -> Option<(Place, Place)> {
    let d = left(a, b);
    let mut of: Option<(Place, Place)> = None;
    let mut lost = 0;
    // the letter before was a kanji read for another
    let mut other = false;
    let (mut i, mut k) = (0, 0);
    while i < a.len() || k < b.len() {
        let both = i < a.len() && k < b.len();
        if both && a[i] == b[k] && d[i][k] == d[i + 1][k + 1] {
            (i, k, lost, other) = (i + 1, k + 1, 0, false);
            continue;
        }
        let begin = of.as_ref().map_or((i, k), |(x, y)| (x.start, y.start));
        // ですか for ですが asks
        let asks = k + 1 == b.len() && "かねよ".contains(unit(b[k]));
        if both && d[i][k] == 1 + d[i + 1][k + 1] {
            let (read, right) = (unit(a[i]), unit(b[k]));
            // 施設長 for 看護師 is another person: of two kanji side by side one is read right
            if !alike(read, right) || other && kanji(read) || asks {
                return None;
            }
            (i, k, lost, other) = (i + 1, k + 1, 0, kanji(read));
        } else if k < b.len() && d[i][k] == 1 + d[i][k + 1] {
            let c = unit(b[k]);
            lost += 1;
            if lost > MOST_LOST || FIGURES.contains(c) || NOT.contains(c) || asks {
                return None;
            }
            // 書いて is not 書かないで, できます not できません
            let next = b.get(k + 1).is_some_and(|u| "いくけ".contains(unit(*u)));
            if c == 'な' && next || c == 'ん' && k > 0 && unit(b[k - 1]) == 'せ' {
                return None;
            }
            k += 1;
        } else {
            if !STROKES.contains(unit(a[i])) {
                return None;
            }
            i += 1;
        }
        of = Some((begin.0..i, begin.1..k));
    }
    of.filter(|(_, by)| !by.is_empty()) // a stroke too many is no reason to ask
}

fn alike(read: char, right: char) -> bool {
    if read == 'ず' && right == 'す' {
        return false; // 飲まず is what is written: す would lose the "not"
    }
    let both = |s: &&str| s.contains(read) && s.contains(right);
    let plain = |c: char| kanji(c) && !FIGURES.contains(c) && !NOT.contains(c);
    SHAPES.iter().any(both) || plain(read) && plain(right) && !OTHERS.iter().any(both)
}

fn kanji(c: char) -> bool {
    ('一'..='龥').contains(&c)
}

/// The mark of an item (TextParts.MARK).
static MARK: LazyLock<Regex> = LazyLock::new(|| {
    j::p("^(?:[ 　]*(?:[・●■□◆◇▶►※★☆•‣✓✔☑☐→⇒➡]|[-－*＊](?=[ 　])|(?:[①-⑳]|[(（]?[0-9０-９]{1,2}[)）]|[0-9０-９]{1,2}[.．](?![ 　]*[0-9０-９]))(?![、，,~〜～・①-⑳])(?!(?:[をへ]|の(?![どみ])|は(?![いさしじ])|が(?!ん)|に(?![おぎ])|と(?![ろてなん])|で(?!き)|も(?![うしっち])|から|まで|番))))+[ 　]*")
});

/// Where the mark of an item before the words of a line ends, in bytes; 0 without one.
pub fn mark_end(line: &str) -> usize {
    let end = MARK.find(line).ok().flatten().map_or(0, |m| m.end());
    match has_japanese(&line[end..]) {
        true => end,
        false => 0,
    }
}
