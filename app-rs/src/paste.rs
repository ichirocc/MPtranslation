//! Pasted texts and pictures, without Win32: a text is translated in small pieces (see
//! `together`; a very long one does not fit), and the lines read from a picture are put together again.

/// The longest pasted text, in characters.
pub const MAX_PASTE: usize = 10_000;
/// A sentence longer than this (no full stops) is cut at a comma or a space.
pub const MAX_SENTENCE: usize = 300;

/// So many sentences of one line go to the model together, and so many characters.
const TOGETHER: (usize, usize) = (4, 150);

/// Sentences side by side as the model gets them, whichever button was pressed. Japanese and
/// Vietnamese go together: alone, 便は3日出ていません became "since 3 days" or "the 3rd" and
/// 今は寝ています "I am asleep" (26 texts read both ways, 2026-12-25). Nepali goes one by
/// one: together, some sentences were turned round.
fn together(all: Vec<String>, src: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let sep = if src == "ja" { "" } else { " " };
    for t in all {
        let fits = |l: &(String, usize)| {
            l.1 < TOGETHER.0
                && l.0.chars().count() + t.chars().count() < TOGETHER.1
                && to_translate(&l.0, src)
                && to_translate(&t, src)
        };
        match out.last_mut().filter(|l| src != "ne" && fits(l)) {
            Some(l) => {
                l.0 += sep;
                l.0 += &t;
                l.1 += 1;
            }
            None => out.push((t, 1)),
        }
    }
    out
}

/// One piece of a pasted text (a sentence, or a few). `lead` is what stands before its translation (line
/// breaks); a piece that holds nothing to translate (---, 140/90) is copied as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub lead: String,
    pub text: String,
    pub copy: bool,
    /// how many sentences
    pub count: usize,
    /// a heading with a translation of its own
    pub fixed: Option<&'static str>,
    /// the cell (or line) of the text it belongs to; empty ones do not count
    pub cell: usize,
    /// the marks around all of it (＜体の様子＞), put back around the translation
    around: Option<(char, char)>,
    /// the box before a choice of a form (`form`): it stands before the translation in the
    /// text, and in the picture its print is still there
    tick: Option<char>,
    /// the mark of a list before it (・, ①, 1.): put back before the translation
    mark: String,
}

/// Marks in pairs that say something is a name, a heading or somebody's words.
const MARKS: [(char, char); 10] = [
    ('「', '」'),
    ('『', '』'),
    ('【', '】'),
    ('＜', '＞'),
    ('〈', '〉'),
    ('《', '》'),
    ('［', '］'),
    ('〔', '〕'),
    ('“', '”'),
    ('<', '>'),
];

/// The marks around the whole of `t` and what is inside: the model lost one of them, or both.
fn unwrapped(t: &str) -> Option<((char, char), &str)> {
    let open = t.chars().next()?;
    let m = *MARKS.iter().find(|m| m.0 == open)?;
    let inside = t.strip_prefix(m.0)?.strip_suffix(m.1)?;
    (!inside.contains([m.0, m.1]) && !inside.trim().is_empty()).then_some((m, inside.trim()))
}

/// The pairs of marks in a text, in order: where each of the two stands (in bytes), its own
/// length, and whether it is a quotation mark or a bracket.
type Pair = (std::ops::Range<usize>, std::ops::Range<usize>, bool);

fn own_marks(t: &str) -> Vec<Pair> {
    let mut out = Vec::new();
    let mut open: Vec<(usize, (char, char))> = Vec::new();
    for (i, c) in t.char_indices() {
        if let Some(m) = MARKS.iter().find(|m| m.0 == c) {
            open.push((i, *m));
        } else if let Some(k) = open.iter().rposition(|o| o.1 .1 == c) {
            let (from, m) = open.remove(k);
            let quote = matches!(m.0, '「' | '『' | '“');
            out.push((from..from + m.0.len_utf8(), i..i + c.len_utf8(), quote));
        }
    }
    out.sort_by_key(|p| p.0.start);
    out
}

/// The same in a translation, where the model writes 'x' and "x" for 「x」 and [x] for 【x】.
fn models_marks(t: &str) -> Vec<Pair> {
    let mut out = own_marks(t);
    for (open, shut, quote) in [
        ("[[", "]]", false),
        ("[", "]", false),
        ("‘", "’", true),
        ("\"", "\"", true),
        ("'", "'", true),
    ] {
        let taken =
            |out: &[Pair], i: usize| out.iter().any(|p| p.0.contains(&i) || p.1.contains(&i));
        let mut from = 0;
        while let Some(a) = t[from..].find(open).map(|a| from + a) {
            from = a + open.len();
            // 'x' begins a word (it is no apostrophe)
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
            if taken(&out, a) || quote && word(t[..a].chars().next_back()) {
                continue;
            }
            let Some(b) = t[from..].find(shut).map(|b| from + b) else {
                break;
            };
            if taken(&out, b) {
                continue;
            }
            out.push((a..from, b..b + shut.len(), quote));
            from = b + shut.len();
        }
    }
    out.sort_by_key(|p| p.0.start);
    out
}

/// The translation `new` with the marks of `source` (『とろみA』, not 'x A'). Quotation marks
/// and brackets each by themselves; only where the translation has as many of them.
fn with_marks(source: &str, new: &str) -> String {
    let (own, there) = (own_marks(source), models_marks(new));
    let mut put: Vec<(std::ops::Range<usize>, &str)> = Vec::new();
    for quote in [true, false] {
        let of = |all: &[Pair]| all.iter().filter(|p| p.2 == quote).cloned().collect();
        let (a, b): (Vec<Pair>, Vec<Pair>) = (of(&own), of(&there));
        // all of one kind: it does not matter which is which
        let one = a
            .iter()
            .all(|p| source[p.0.clone()] == source[a[0].0.clone()]);
        if a.is_empty() || a.len() != b.len() && !one {
            continue;
        }
        for (i, p) in b.iter().enumerate() {
            let m = &a[i.min(a.len() - 1)];
            put.push((p.0.clone(), &source[m.0.clone()]));
            put.push((p.1.clone(), &source[m.1.clone()]));
        }
    }
    put.sort_by_key(|p| std::cmp::Reverse(p.0.start));
    let mut out = new.to_string();
    for (at, mark) in put {
        out.replace_range(at, mark);
    }
    out
}

/// A line cut at its arrows (とろみなし→【とろみA】に変更): the model left them out and made one
/// thing of both sides. Not between numbers (36→37).
fn at_arrows(t: String) -> Vec<String> {
    let cs: Vec<char> = t.chars().collect();
    let near = |c: Option<&char>| c.is_some_and(|c| !c.is_numeric());
    let mut out = vec![String::new()];
    for (i, c) in cs.iter().enumerate() {
        let before = cs[..i].iter().rev().find(|c| !c.is_whitespace());
        let after = cs[i + 1..].iter().find(|c| !c.is_whitespace());
        if "→⇒➡".contains(*c) && near(before) && near(after) {
            out.push(c.to_string());
            out.push(String::new());
        } else if let Some(l) = out.last_mut() {
            l.push(*c);
        }
    }
    let out = out.into_iter().map(|p| p.trim().to_string());
    out.filter(|p| !p.is_empty()).collect()
}

/// The name of a program with its version (見本ソフト Ver2.10.0045): not translated, and the
/// model shortened the number.
fn has_version(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    let after = |w: &str| t.split_once(w).map(|p| p.1.trim_start_matches([' ', '.']));
    let number = |r: &str| r.starts_with(|c: char| c.is_ascii_digit()) && r.contains('.');
    after("ver").is_some_and(number) && t.chars().count() <= 60
}

fn is_ja(c: char) -> bool {
    matches!(c as u32, 0x3041..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF66..=0xFF9F)
        && c != '・'
        && c != 'ー'
        || c == '々'
}

fn is_ne(c: char) -> bool {
    matches!(c as u32, 0x0904..=0x0963 | 0x0970..=0x097F)
}

fn to_translate(t: &str, src: &str) -> bool {
    match src {
        "ja" => t.chars().any(is_ja),
        "ne" => t.chars().any(is_ne),
        _ => t.chars().any(char::is_alphabetic),
    }
}

/// A cell that is a time or a number with a zero misread as a letter of its shape (10:圓,
/// 17:0口): it is copied as it was read, never translated (it came out as "10: ball").
pub fn misread_time(t: &str) -> bool {
    let t = t.trim();
    let shape = |c: char| "圓園円囗口ロ回〇○◯OoQDΟ".contains(c);
    let (n, odd) = t.chars().fold((0, 0), |(n, odd), c| {
        (n + c.is_numeric() as usize, odd + shape(c) as usize)
    });
    n > 0
        && (1..=2).contains(&odd)
        && t.contains([':', '：'])
        && t.chars()
            .all(|c| c.is_numeric() || shape(c) || " :：~〜～-－".contains(c))
}

/// The usual headings of a care record in Nepali and Vietnamese: alone in a cell the model
/// left them, or half of them, in Japanese (利用者名 -> सेवाग्राही 名).
const HEADS: &str = include_str!("heads.tsv");

fn heading(t: &str, dst: &str) -> Option<&'static str> {
    let at = match dst {
        "ne" => 1,
        "vi" => 2,
        _ => return None,
    };
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    HEADS
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|l| l[0] == t)
        .and_then(|l| l.get(at).copied())
}

/// Words a full stop belongs to: डा. राम, रु. ५००, BS. Lan.
const SHORT: &[&str] = &[
    "डा",
    "प्रा",
    "श्री",
    "सु",
    "रु",
    "नं",
    "मि",
    "कि",
    "वि",
    "सं",
    "ई",
    "पू",
    "ने",
    "लि",
    "Dr",
    "Mr",
    "Mrs",
    "No",
    "BS",
    "TS",
    "ThS",
    "TP",
    "Tr",
];

/// A full stop at `i` that ends a sentence: a space or the end after it, and before it no
/// number (१. औषधि) and no short form (डा.).
fn ends_at_period(cs: &[char], i: usize) -> bool {
    if cs.get(i + 1).is_some_and(|c| !c.is_whitespace()) {
        return false;
    }
    let from = cs[..i]
        .iter()
        .rposition(|c| c.is_whitespace() || *c == '.')
        .map_or(0, |p| p + 1);
    let word: String = cs[from..i].iter().collect();
    !word.is_empty() && !word.chars().all(char::is_numeric) && !SHORT.contains(&word.as_str())
}

/// The sentences of one line, trimmed.
fn sentences(line: &str) -> Vec<String> {
    let cs: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut push = |t: &[char]| {
        let t: String = t.iter().collect();
        if !t.trim().is_empty() {
            out.push(t.trim().to_string());
        }
    };
    // Quoted speech (「行きます。」と言った, "म आउँछु।" भन्नुभयो) is not cut inside; quotes that do
    // not pair are not counted.
    let count = |c: char| cs.iter().filter(|&&x| x == c).count();
    let plain = count('"') % 2 == 0;
    let pairs: Vec<(char, char)> = [
        ('「', '」'),
        ('『', '』'),
        ('“', '”'),
        ('(', ')'),
        ('（', '）'),
    ]
    .into_iter()
    .filter(|&(a, b)| count(a) == count(b))
    .collect();
    let (mut from, mut depth, mut quoted) = (0, 0i32, false);
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '"' && plain {
            quoted = !quoted;
        } else if pairs.iter().any(|p| p.0 == c) {
            depth += 1;
        } else if pairs.iter().any(|p| p.1 == c) {
            depth -= 1;
        }
        let end = matches!(c, '。' | '！' | '？' | '।' | '॥' | '|' | '!' | '?')
            || c == '.' && ends_at_period(&cs, i);
        if end && depth <= 0 && !quoted {
            // ！？ and ?! stay together
            while i + 1 < cs.len() && matches!(cs[i + 1], '。' | '！' | '？' | '।' | '!' | '?')
            {
                i += 1;
            }
            push(&cs[from..=i]);
            from = i + 1;
        }
        i += 1;
    }
    push(&cs[from..]);
    out
}

/// A sentence without an end for too long, cut after a comma or at a space.
fn cut_long(t: String) -> Vec<String> {
    let mut cs: Vec<char> = t.chars().collect();
    let mut out = Vec::new();
    while cs.len() > MAX_SENTENCE {
        let at = |f: &dyn Fn(char) -> bool| {
            cs[MAX_SENTENCE / 2..MAX_SENTENCE]
                .iter()
                .rposition(|&c| f(c))
                .map(|p| MAX_SENTENCE / 2 + p + 1)
        };
        let n = at(&|c| matches!(c, '、' | ',' | '，' | ';' | '；'))
            .or_else(|| at(&char::is_whitespace))
            .unwrap_or(MAX_SENTENCE);
        let rest = cs.split_off(n);
        out.push(cs.iter().collect::<String>().trim().to_string());
        cs = rest;
    }
    out.push(cs.iter().collect::<String>().trim().to_string());
    out.retain(|s| !s.is_empty());
    out
}

/// Headings of a table under which people's names stand.
const NAME_HEADS: &str = "担当 担当者 担当職員 氏名 名前 お名前 利用者 利用者名 利用者氏名 入居者 \
    入居者名 患者名 職員 職員名 記録者 作成者 記入者 報告者 確認者 実施者 介助者 スタッフ フリガナ ふりがな";
/// What is no name although it stands under such a heading or begins like one.
const NO_NAME: &str = "勤 番 員 師 士 長 医 看 介 助 未 定 全 各 者 家族 本人 他 休 欠 不在 不明 交代 中止 \
    なし 無 有 同 上 様子 病 院 薬 局 施設 室 階 棟 部 課 班 係 組 店 市 町 村 区 県 駅 記録 確認 訪問 \
    対応 入浴 食 朝 昼 夕 夜 年 月 日 時 分 内容 性別 備考 体温 電話 住所 名 さん達";
/// Common family names of two or more characters that are no words themselves.
const FAMILY: &str = "佐藤 鈴木 高橋 田中 伊藤 渡辺 渡邊 渡部 山本 中村 小林 加藤 吉田 山田 佐々木 山口 \
    松本 井上 木村 斎藤 斉藤 齋藤 清水 山崎 阿部 池田 橋本 山下 石川 中島 前田 藤田 小川 後藤 岡田 \
    長谷川 村上 近藤 石井 坂本 遠藤 青木 藤井 西村 福田 太田 三浦 藤原 岡本 松田 中川 中野 原田 小野 \
    田村 竹内 金子 和田 中山 石田 上田 森田 柴田 酒井 工藤 横山 宮崎 宮本 内田 高木 安藤 谷口 大野 \
    丸山 今井 高田 藤本 武田 村田 上野 杉山 増田 平野 大塚 千葉 久保 松井 小島 岩崎 桜井 野口 松尾 \
    野村 木下 菊地 菊池 佐野 大西 杉本 新井 浜田 市川 古川 水野 小松 島田 小山 山内 西田 菅原 川口 \
    福島 松岡 荒木 大久保 野田 川崎 飯田 矢野 吉川 本田 久保田 沢田 中田 秋山 服部 樋口 川上 永井";

/// Is this cell of a Japanese table a person's name? `head`: under a heading for names.
/// Names stay as they are: a wrong reading of one in other letters helps nobody.
fn is_name(cell: &str, head: bool) -> bool {
    let t = cell.trim();
    let bare = ["さん", "様", "氏", "殿"]
        .iter()
        .find_map(|e| t.strip_suffix(e))
        .unwrap_or(t);
    let letters: String = bare
        .chars()
        .filter(|c| !matches!(c, ' ' | '\u{3000}' | '・'))
        .collect();
    let family = FAMILY
        .split_whitespace()
        .filter(|f| letters.starts_with(f))
        .max_by_key(|f| f.len());
    // after a known family name only the rest can speak against it (長谷川, 村上)
    let rest = family.map_or(letters.as_str(), |f| &letters[f.len()..]);
    let n = rest.chars().count();
    (family.is_some() && n <= 3 || head && (1..=8).contains(&n))
        && rest.chars().all(|c| is_ja(c) || c == 'ー')
        && !NO_NAME.split_whitespace().any(|w| rest.contains(w))
}

/// 15:30
fn is_time(t: &str) -> bool {
    let two = |p: &str| (1..=2).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit());
    t.trim()
        .split_once([':', '：'])
        .is_some_and(|(h, m)| two(h) && two(m))
}

/// A family name and a given name with a space between them. Of a name that is not in the
/// table of names no reading can be sure.
fn in_halves(cell: &str) -> bool {
    let halves: Vec<&str> = cell.split_whitespace().collect();
    let [a, b] = halves[..] else { return false };
    let kanji = |t: &str| {
        (1..=3).contains(&t.chars().count())
            && t.chars().all(|c| ('一'..='龥').contains(&c) || c == '々')
    };
    kanji(a) && kanji(b) && is_name(cell, true)
}

/// The mark of a list at the start of a line (・, ※, ①, (1), 1.) with the space after it, and
/// the rest. Not ○月, not 1.5錠.
fn list_mark(t: &str) -> (&str, &str) {
    let from = t.len() - t.trim_start().len();
    let own = &t[from..];
    let digits = |t: &str| t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let number = |t: &str| Some(digits(t)).filter(|n| (1..=2).contains(n));
    let end = |i: usize, of: &str| {
        let c = own[i..].chars().next().filter(|c| of.contains(*c));
        c.map(|c| i + c.len_utf8())
    };
    let first = own.chars().next().unwrap_or(' ');
    let one = first.len_utf8();
    let len = match first {
        '・' | '•' | '●' | '■' | '◆' | '◇' | '▶' | '▲' | '△' | '★' | '☆' | '※' | '①'..='⑳' => {
            Some(one)
        }
        '○' | '◯' | '-' | '－' => own[one..].starts_with([' ', '\u{3000}']).then_some(one),
        '(' | '（' => number(&own[one..]).and_then(|n| end(one + n, ")）")),
        '0'..='9' => number(own).and_then(|n| end(n, ".．)）")),
        _ => None,
    };
    let Some(len) = len.map(|l| from + l) else {
        return ("", t);
    };
    let rest = t[len..].trim_start();
    // 1.5錠, 1)2)
    let digit = first.is_ascii_digit() && rest.len() == t.len() - len;
    if !rest.contains(is_ja) || digit && rest.starts_with(|c: char| c.is_ascii_digit()) {
        return ("", t);
    }
    t.split_at(t.len() - rest.len())
}

/// The phrase book has the whole sentence.
fn in_book(t: &str, dst: &str) -> bool {
    use magi_core::phrases::{PhraseBook, ViPhrases};
    static VI: std::sync::OnceLock<ViPhrases> = std::sync::OnceLock::new();
    match dst {
        "ne" => PhraseBook::builtin().lookup_ja_ne(t).is_some(),
        "vi" => {
            let book = VI.get_or_init(ViPhrases::builtin);
            book.lookup_ja_vi(t).is_some()
        }
        _ => false,
    }
}

/// The sentences of a pasted text in order; its lines and empty lines are kept.
pub fn pieces(text: &str, src: &str, dst: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut breaks = 0;
    // the columns of the table with names in them
    let mut under: Vec<bool> = Vec::new();
    let mut filled = 0;
    for line in text.replace("\r\n", "\n").split(['\n', '\r']) {
        // the cells of a copied table are apart, whatever they say
        let mut tabs = 0;
        let cells: Vec<&str> = line.split('\t').collect();
        let table = src == "ja" && cells.len() > 1;
        let heads = |c: &&str| NAME_HEADS.split_whitespace().any(|h| h == c.trim());
        if !table {
            under.clear();
        } else if cells.iter().any(heads) {
            under = cells.iter().map(heads).collect();
        }
        for (i, cell) in cells.iter().enumerate() {
            let head = under.get(i) == Some(&true) && !heads(cell);
            // a record: the name in two halves, then the time
            let timed = cells.get(i + 1).is_some_and(|c| is_time(c));
            let name = table && (is_name(cell, head) || timed && in_halves(cell));
            let bare = cell.trim_start().strip_prefix(['□', '☑']);
            let ticked = bare.filter(|t| src == "ja" && !t.trim().is_empty());
            let mut tick = ticked.and(cell.trim_start().chars().next());
            let cell = &ticked.unwrap_or(cell);
            let listed = (src == "ja" && !name).then_some(list_mark(cell));
            // a sign alone (・) stays with a sentence that goes to the model: without it one of six
            // orders came out as "I will do it"; ① goes, the model reads it as 1
            let known = |t: &str| sentences(t).iter().all(|t| in_book(t, dst));
            let sign =
                |m: &str| !m.contains(|c: char| c.is_ascii_digit() || ('①'..='⑳').contains(&c));
            let listed = listed.filter(|(m, t)| !sign(m) || known(t));
            let (mark, cell) = listed.unwrap_or(("", cell));
            let mut mark = mark.to_string();
            let all = sentences(cell).into_iter().flat_map(cut_long);
            let all: Vec<String> = match src {
                "ja" => all.flat_map(at_arrows).collect(),
                _ => all.collect(),
            };
            // each of them in the book: its answer, not one from the model for all together
            let known = src == "ja" && all.len() > 1 && all.iter().all(|t| in_book(t, dst));
            let all = match known {
                true => all.into_iter().map(|t| (t, 1)).collect(),
                false => together(all, src),
            };
            for (t, count) in all {
                let mut lead = String::new();
                if !out.is_empty() {
                    lead = "\n".repeat(breaks.min(2));
                }
                lead.extend(std::iter::repeat_n('\t', tabs));
                (breaks, tabs) = (0, 0);
                let signed = src == "ja" && crate::page::numbered_name(cell).is_some();
                let copy =
                    name || signed || !to_translate(&t, src) || misread_time(&t) || has_version(&t);
                let bare = unwrapped(&t).filter(|_| src == "ja" && !copy);
                let around = bare.map(|b| b.0);
                let t = bare.map_or_else(|| t.clone(), |b| b.1.to_string());
                let fixed = ((table || ticked.is_some()) && !name)
                    .then(|| heading(&t, dst))
                    .flatten();
                out.push(Piece {
                    lead,
                    text: t,
                    copy: copy || fixed.is_some(),
                    fixed,
                    count,
                    cell: filled,
                    around,
                    tick: tick.take(),
                    mark: std::mem::take(&mut mark),
                });
            }
            filled += !cell.trim().is_empty() as usize;
            tabs += 1;
        }
        breaks += 1;
    }
    out
}

/// A pasted text being translated, one sentence after the other.
#[derive(Debug)]
pub struct Job {
    pieces: Vec<Piece>,
    at: usize,
    /// between two sentences of one line: a space, but none in Japanese
    space: &'static str,
    pub out: String,
    pub failed: usize,
    /// the pieces that failed
    lost: Vec<usize>,
    /// the translations by piece
    parts: Vec<String>,
    /// pieces whose translation the checks doubt, and what in it
    doubt: Vec<(usize, String)>,
    /// the original is Japanese
    ja: bool,
    /// the piece the model translated last
    asked: usize,
}

impl Job {
    pub fn new(text: &str, src: &str, dst: &str) -> Job {
        let mut j = Job {
            pieces: pieces(text, src, dst),
            at: 0,
            space: if dst == "ja" { "" } else { " " },
            out: String::new(),
            failed: 0,
            lost: Vec::new(),
            parts: Vec::new(),
            doubt: Vec::new(),
            ja: src == "ja",
            asked: 0,
        };
        j.copy_on();
        j
    }

    /// Only these cells of a text (`page::Page::cells_of`), as they are treated in the whole.
    pub fn of_cells(text: &str, cells: std::ops::Range<usize>, src: &str, dst: &str) -> Job {
        let mut own: Vec<Piece> = pieces(text, src, dst);
        own.retain(|p| cells.contains(&p.cell));
        own.iter_mut().for_each(|p| p.cell -= cells.start);
        if let Some(p) = own.first_mut() {
            p.lead.clear();
        }
        let mut j = Job::new("", src, dst);
        j.pieces = own;
        j.copy_on();
        j
    }

    /// What the checks doubt, by cell.
    pub fn doubts(&self) -> impl Iterator<Item = (usize, &str)> {
        self.doubt
            .iter()
            .map(|(at, what)| (self.pieces[*at].cell, what.as_str()))
    }

    /// The sentence to translate now; None when all are done.
    pub fn current(&self) -> Option<&str> {
        self.pieces.get(self.at).map(|p| p.text.as_str())
    }

    /// Sentences in all.
    pub fn total(&self) -> usize {
        self.pieces.iter().map(|p| p.count).sum()
    }

    /// Sentences done.
    pub fn position(&self) -> usize {
        self.pieces[..self.at].iter().map(|p| p.count).sum()
    }

    /// The translation of each cell (or line) that is not empty, for the translated picture:
    /// None where nothing in it is translated (yet), or not all of it could be.
    pub fn cells(&self) -> Vec<Option<String>> {
        let n = self.pieces.last().map_or(0, |p| p.cell + 1);
        let mut out = vec![None; n];
        for (cell, out) in out.iter_mut().enumerate() {
            let own = || (0..self.pieces.len()).filter(|&i| self.pieces[i].cell == cell);
            // a sentence that failed stands in its cell with its mark, the others translated
            let done = |i: usize| {
                let p = &self.pieces[i];
                (!p.copy || p.fixed.is_some()) && !self.lost.contains(&i)
            };
            if own().all(|i| i < self.at) && own().any(done) {
                let t: Vec<&str> = own().map(|i| self.parts[i].as_str()).collect();
                *out = Some(t.join(self.space));
            }
        }
        out
    }

    /// The cells with nothing to translate in them (numbers, names): they stay as they are.
    pub fn kept(&self) -> Vec<bool> {
        let n = self.pieces.last().map_or(0, |p| p.cell + 1);
        let mut out = vec![true; n];
        for p in &self.pieces {
            out[p.cell] &= p.copy && p.fixed.is_none();
        }
        out
    }

    fn add(&mut self, t: &str) {
        let lead = &self.pieces[self.at].lead;
        if !lead.is_empty() {
            self.out.push_str(lead);
        } else if !self.out.is_empty() {
            self.out.push_str(self.space);
        }
        self.out.extend(self.pieces[self.at].tick);
        let t = format!("{}{t}", self.pieces[self.at].mark);
        self.out.push_str(&t);
        self.parts.push(t);
        self.at += 1;
    }

    fn copy_on(&mut self) {
        while let Some(p) = self.pieces.get(self.at) {
            if p.copy {
                let t = p.fixed.map_or_else(|| p.text.clone(), str::to_string);
                self.add(&t);
                continue;
            }
            // said before in this text (the name of a row, a button): the same words
            let same = |i: &usize| {
                let o = &self.pieces[*i];
                !o.copy && o.text == p.text && o.around == p.around && !self.lost.contains(i)
            };
            let Some(i) = (0..self.at).find(same) else {
                return;
            };
            let again = self.doubt.iter().filter(|d| d.0 == i).map(|d| d.1.clone());
            let again: Vec<String> = again.collect();
            self.doubt.extend(again.into_iter().map(|d| (self.at, d)));
            let t = self.parts[i][self.pieces[i].mark.len()..].to_string();
            self.add(&t);
        }
    }

    /// The translation of `current`; an empty one leaves the original, marked.
    pub fn done(&mut self, translated: &str) {
        let Some(now) = self.current().map(str::to_string) else {
            return;
        };
        let t = translated.trim();
        self.asked = self.at;
        if t.is_empty() {
            let t = format!("〔訳せませんでした：{now}〕");
            self.failed += 1;
            self.lost.push(self.at);
            self.add(&t);
        } else {
            let p = &self.pieces[self.at];
            let t = match self.ja {
                true => with_marks(&p.text, t),
                false => t.to_string(),
            };
            let t = match p.around {
                Some((a, b)) => format!("{a}{t}{b}"),
                None => t,
            };
            self.add(&t);
        }
        self.copy_on();
    }

    /// The checks doubt `what` (否定・数字) in the sentence translated last.
    pub fn doubted(&mut self, what: &str) {
        // and wherever the same sentence got the same translation since
        let text = self.pieces.get(self.asked).map(|p| p.text.clone());
        for at in self.asked..self.at {
            let p = &self.pieces[at];
            if !p.copy && Some(&p.text) == text.as_ref() {
                self.doubt.push((at, what.to_string()));
            }
        }
    }

    /// The line under the translation: how far it is, where it was stopped, and the
    /// sentences to look at, in Japanese (`ja_source`: the original is Japanese).
    pub fn note(&self, stopped: bool, ja_source: bool) -> String {
        const SHOWN: usize = 5;
        let mut l = Vec::new();
        if stopped {
            l.push(format!(
                "■ 中止：{}/{}文まで",
                self.position(),
                self.total()
            ));
        } else if self.current().is_some() {
            l.push(format!(
                "── 翻訳中 {}/{}文 ──",
                self.position() + 1,
                self.total()
            ));
        }
        for (at, what) in self.doubt.iter().take(SHOWN) {
            let t = if ja_source {
                &self.pieces[*at].text
            } else {
                &self.parts[*at]
            };
            let mut short: String = t.chars().take(40).collect();
            if short.len() < t.len() {
                short.push('…');
            }
            l.push(format!("⚠ {what}を確認：{short}"));
        }
        if self.doubt.len() > SHOWN {
            l.push(format!("⚠ ほかに{}文", self.doubt.len() - SHOWN));
        }
        l.join("\n")
    }

    /// What the status line says at the end.
    pub fn summary(&self) -> String {
        let mut s = format!("完了 ({}文)", self.total());
        if self.failed > 0 {
            s += &format!(" 訳せなかった文: {}", self.failed);
        }
        if !self.doubt.is_empty() {
            s += &format!(" ⚠ {}文の訳を確認してください", self.doubt.len());
        }
        s
    }
}

// ---------------- pictures ----------------

/// A piece of text with its place in the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Boxed {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One line from its words (Windows gives Japanese character by character): a space only
/// between Latin words or numbers that stand apart.
pub fn line_of(words: &[Boxed]) -> Option<Boxed> {
    let first = words.first()?;
    let mut l = first.clone();
    let high = words.iter().map(|w| w.h).fold(0.0, f32::max);
    for (a, b) in words.iter().zip(&words[1..]) {
        let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii() && !c.is_whitespace());
        if latin(a.text.chars().last())
            && latin(b.text.chars().next())
            && b.x - (a.x + a.w) > space(a, b) * high
        {
            l.text.push(' ');
        }
        l.text.push_str(&b.text);
        let (right, bottom) = ((l.x + l.w).max(b.x + b.w), (l.y + l.h).max(b.y + b.h));
        (l.x, l.y) = (l.x.min(b.x), l.y.min(b.y));
        (l.w, l.h) = (right - l.x, bottom - l.y);
    }
    Some(l)
}

/// The least gap that is a space, in line heights. A thin 1 or a point stands in a full
/// place of its own: 12:00 and 0.25 have gaps up to 0.38 inside, a space gives 0.5 and more
/// (measured on 143 spaces and 343 numbers read by Windows).
fn space(a: &Boxed, b: &Boxed) -> f32 {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let sign = |c: Option<char>| c.is_some_and(|c| ".,:/".contains(c));
    let (x, y) = (a.text.chars().last(), b.text.chars().next());
    match (digit(x), digit(y)) {
        (true, true) => 0.36,
        _ if sign(x) && digit(y) || digit(x) && sign(y) => 0.45,
        _ => 0.2,
    }
}

fn starts_item(t: &str) -> bool {
    let mut cs = t.chars();
    let Some(c) = cs.next() else { return true };
    if "・•●○◎■□◆◇▼▲★☆※-－*＊【「『（(".contains(c) || ('①'..='⑳').contains(&c)
    {
        return true;
    }
    // 18:00, also with its colon misread
    let four: String = t.chars().take(5).collect();
    let time: Vec<&str> = four.split([':', '：', '・', '.', ' ']).collect();
    if let [a, b] = time[..] {
        let all = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
        if all(a) && all(b) && b.len() == 2 {
            return true;
        }
    }
    c.is_numeric()
        && cs
            .find(|c| !c.is_numeric())
            .is_some_and(|c| ".．)）、:：".contains(c))
}

/// How much the text read from a picture looks like Japanese. A picture read upside down or
/// on its side gives rare kanji and odd signs (。準斛畢当コ。準ユ9 0t乙判Ø白): Windows does not
/// say how sure it is, so the characters tell the direction.
pub fn reading_score(t: &str) -> i32 {
    let mut s = 0;
    let mut kana = 0; // hiragana in a row
    for c in t.chars() {
        let hira = ('ぁ'..='ん').contains(&c);
        s += match c {
            // from the second on: words and endings, not one stray sign
            _ if hira => 1 + 2 * kana.min(1),
            '。' | '、' | '・' | '「' | '」' | 'ー' | '0'..='9' => 0,
            _ if is_ja(c) => 1,
            c if c.is_whitespace() || "()（）：:/.．％%-－~～!?！？+".contains(c) => 0,
            // a Latin letter alone is as likely misread as meant
            c if c.is_ascii_alphabetic() => -1,
            _ => -3,
        };
        kana = if hira { kana + 1 } else { 0 };
    }
    s
}

/// Plainly the right way up: the other directions need not be tried.
pub fn reads_well(t: &str) -> bool {
    let n = t.chars().filter(|c| c.is_alphabetic()).count() as i32;
    n >= 8 && reading_score(t) * 10 >= n * 13
}

/// Which direction to take (index of `texts`, the first is the picture as it is): another
/// one only when it is clearly better.
pub fn best_direction(texts: &[String]) -> usize {
    let as_is = texts.first().map_or(0, |t| reading_score(t)).max(0);
    let (i, s) = texts
        .iter()
        .enumerate()
        .map(|(i, t)| (i, reading_score(t)))
        .rev()
        .max_by_key(|x| x.1)
        .unwrap_or((0, 0));
    if s >= 3 && s * 2 > as_is * 3 {
        i
    } else {
        0
    }
}

/// Endings after which a new line is a new item, although nothing marks the end.
const FINISHED: &[&str] = &[
    "です",
    "ます",
    "ました",
    "ません",
    "ください",
    "下さい",
    "お知らせ",
    "お願い",
    "ご案内",
    "円",
];

/// The text `a` of a full line can go on in the next one, `b` (as PhotoLines in the Android
/// app): signs and lists have short lines of the same width.
fn unfinished(a: &str, b: &str) -> bool {
    let (Some(last), Some(first)) = (a.chars().last(), b.chars().next()) else {
        return false;
    };
    if last.is_numeric() || "%％℃".contains(last) || FINISHED.iter().any(|e| a.ends_with(e)) {
        return false;
    }
    let hira = |c: char| ('ぁ'..='ん').contains(&c);
    match a.chars().count() {
        0..=7 => "をはがにでてのと、".contains(last),
        8..=15 => {
            last == '、'
                || hira(last)
                || hira(first)
                || last.is_ascii_alphanumeric() && first.is_ascii_alphanumeric()
        }
        _ => true,
    }
}

/// Signs that never begin a line of Japanese.
const NO_START: [char; 24] = [
    '。', '、', '」', '』', '）', '】', '！', '？', '，', '．', 'ー', '々', 'っ', 'ゃ', 'ゅ', 'ょ',
    'ッ', 'ャ', 'ュ', 'ョ', 'ァ', 'ィ', 'ェ', 'ォ',
];

/// Without the small kana printed over a line to tell how it is read (furigana): inside the
/// text they would tear the sentences apart.
pub fn without_furigana(lines: &mut Vec<Boxed>) {
    let kana = |c: char| ('ぁ'..='ヿ').contains(&c) || c.is_whitespace();
    let all = lines.clone();
    lines.retain(|l| {
        let under = |b: &Boxed| {
            let gap = b.y - (l.y + l.h);
            l.h < 0.65 * b.h
                && gap.abs() < 0.4 * b.h
                && l.x > b.x - 0.5 * b.h
                && l.x + l.w < b.x + b.w + 0.5 * b.h
                && b.text.contains(|c: char| ('一'..='龥').contains(&c))
        };
        !(l.text.chars().all(kana) && all.iter().any(under))
    });
}

/// The text of a picture: a line that runs to the right edge goes on in the next one (the
/// sentence was only wrapped); every other line stays a line.
pub fn text_of(lines: &[Boxed]) -> String {
    let right = lines.iter().map(|l| l.x + l.w).fold(0.0, f32::max);
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            let a = &lines[i - 1];
            let ended = a
                .text
                .trim_end()
                .ends_with(['。', '！', '？', '!', '?', '：', ':', '」', '）', ')']);
            let big = a.h.max(l.h);
            // 。 and small ゃ never begin a line of Japanese, 「 never ends one: a narrow box
            // of an old program cut the sentence there
            let cut = l.text.trim_start().starts_with(NO_START)
                || a.text.trim_end().ends_with(['「', '『', '（', '【']);
            // the box of a 。 alone is small and low in its line: its foot counts, not its top
            let small = cut && l.h < 0.6 * a.h && l.text.trim().chars().count() <= 2;
            let gap = l.y - (a.y + a.h) - if small { a.h - l.h } else { 0.0 };
            let near = l.y > a.y && gap < 1.2 * big && l.x < a.x + 3.0 * a.h;
            let whole = !ended
                && !starts_item(&l.text)
                && unfinished(a.text.trim(), l.text.trim())
                && a.x + a.w > right - 2.5 * a.h
                && (a.h - l.h).abs() < 0.4 * big;
            let wrapped = near && (cut || whole);
            if !wrapped {
                out.push('\n');
            } else if out.ends_with(|c: char| c.is_ascii_alphanumeric())
                && l.text.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                out.push(' ');
            }
        }
        out.push_str(l.text.trim());
    }
    out
}

/// Whether the text read from a picture holds Japanese at all.
pub fn has_japanese(t: &str) -> bool {
    t.chars().any(is_ja)
}

/// The clipboard's picture (CF_DIB: a bitmap without its file header) as a .bmp file.
pub fn bmp_file(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at =
        |i: usize| -> Option<u32> { Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?)) };
    let header = u32_at(0)? as usize;
    if !(40..=256).contains(&header) {
        return None;
    }
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?) as u32;
    // the colour masks stand after the plain header, inside the longer ones
    let masks = match (header, u32_at(16)?) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let colours = match u32_at(32)? {
        0 if bits <= 8 => 1usize.checked_shl(bits)?,
        n if n <= 256 => n as usize,
        _ => 0,
    };
    let pixels = 14 + header + masks + 4 * colours;
    let size = 14 + dib.len();
    if pixels >= size {
        return None;
    }
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(u32::try_from(size).ok()?).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(pixels as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// A part (left, top, right, bottom) of a picture of 32-bit pixels, its first row on top, as a
/// bitmap without its file header.
pub fn part_dib(px: &[u8], (w, h): (usize, usize), [l, t, r, b]: [usize; 4]) -> Vec<u8> {
    let (r, b) = (r.min(w), b.min(h));
    let (l, t) = (l.min(r), t.min(b));
    let (pw, ph) = (r - l, b - t);
    let row = (pw * 3).div_ceil(4) * 4;
    let mut out = Vec::with_capacity(40 + row * ph);
    for v in [40, pw as u32, ph as u32, 1 | 24 << 16, 0, (row * ph) as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&[0; 16]);
    // from the last row up, as a bitmap has them
    for y in (t..b).rev() {
        let from = out.len();
        for p in px[4 * (y * w + l)..4 * (y * w + r)].chunks_exact(4) {
            out.extend_from_slice(&p[..3]);
        }
        out.resize(from + row, 0);
    }
    out
}

/// Picture files that can be pasted from Explorer.
pub fn is_picture(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [
        ".png", ".jpg", ".jpeg", ".bmp", ".gif", ".tif", ".tiff", ".webp", ".heic",
    ]
    .iter()
    .any(|e| p.ends_with(e))
}

/// Print lower than this (pixels) is read better at twice the size; larger print is not, and
/// handwriting gets much worse (91% -> 33% in docs/picture-translation.md).
pub const SMALL_PRINT: f32 = 20.0;

/// The height that small print is brought to: phones and screens differ in their pixels, the
/// reader wants letters of one size.
const GOOD_PRINT: f32 = 26.0;

/// How much smaller or larger a picture of this size is read: as it is, less over the
/// reader's limit; `print`: the height of its print, once it was read (0: nothing found).
/// Small print is enlarged as far as it needs, whatever the size of the picture.
pub fn reading_scale(w: u32, h: u32, limit: u32, print: Option<f32>) -> f64 {
    let fits = limit as f64 / w.max(h).max(1) as f64;
    match print {
        Some(p) if p <= 0.0 => 2.0f64.min(fits),
        Some(p) if p < SMALL_PRINT => ((GOOD_PRINT / p) as f64).min(4.0).min(fits),
        _ => 1.0f64.min(fits),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(t: &str, src: &str) -> Vec<String> {
        pieces(t, src, "ja").into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn japanese_lines() {
        let l = |t: &str, x: f32, y: f32, w: f32, h: f32| Boxed {
            text: t.into(),
            x,
            y,
            w,
            h,
        };
        // a sign that cannot begin a line; a bracket that cannot end one
        let t = [
            l("微熱のため入浴は中止", 10.0, 10.0, 200.0, 20.0),
            l("。", 10.0, 36.0, 6.0, 6.0),
            l("本人は「", 10.0, 62.0, 80.0, 20.0),
            l("寒い」と話す", 10.0, 88.0, 120.0, 20.0),
        ];
        assert_eq!(text_of(&t), "微熱のため入浴は中止。\n本人は「寒い」と話す");
        // the box of a 。 is low in its line
        let t = [
            l("入浴しました", 10.0, 10.0, 120.0, 20.0),
            l("。", 10.0, 52.0, 6.0, 6.0),
        ];
        assert_eq!(text_of(&t), "入浴しました。");
        let mut f = vec![
            l("びねつ", 10.0, 0.0, 40.0, 9.0),
            l("微熱のため中止", 10.0, 10.0, 140.0, 20.0),
            l("おふろ", 10.0, 40.0, 60.0, 20.0),
        ];
        without_furigana(&mut f);
        let f: Vec<&str> = f.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(f, ["微熱のため中止", "おふろ"]);
    }

    #[test]
    fn nepali_sentences() {
        assert_eq!(
            texts(
                "नमस्ते, म सीता हुँ। ज्वरो छैन।उहाँ आउनुभयो? डा. राम भोलि २.३० बजे आउनुहुन्छ. रु. ५०० छ",
                "ne"
            ),
            [
                "नमस्ते, म सीता हुँ।",
                "ज्वरो छैन।",
                "उहाँ आउनुभयो?",
                "डा. राम भोलि २.३० बजे आउनुहुन्छ.",
                "रु. ५०० छ"
            ]
        );
        assert_eq!(texts("१. औषधि खुवाउनुहोस्।", "ne"), ["१. औषधि खुवाउनुहोस्।"]);
        assert_eq!(
            texts("उहाँले \"म आउँछु। भोलि।\" भन्नुभयो। ठीक छ।", "ne"),
            ["उहाँले \"म आउँछु। भोलि।\" भन्नुभयो।", "ठीक छ।"]
        );
    }

    #[test]
    fn japanese_sentences() {
        assert_eq!(
            sentences("熱はありません。本当ですか！？「休みます。」と言いました。"),
            [
                "熱はありません。",
                "本当ですか！？",
                "「休みます。」と言いました。",
            ]
        );
        // to the model a few together, never over a line's end; Nepali one by one
        assert_eq!(
            texts("一。二。三。四。五。\r\n血圧", "ja"),
            ["一。二。三。四。", "五。", "血圧"]
        );
        assert_eq!(texts("Bà ngủ. Bà ăn.", "vi"), ["Bà ngủ. Bà ăn."]);
        let long = "あ".repeat(80) + "。";
        assert_eq!(texts(&long.repeat(2), "ja").len(), 2);
        // a bracket that never closes does not swallow the rest
        assert_eq!(sentences("「はい。次です。"), ["「はい。", "次です。"]);
        let long = "あいうえおかきくけ、".repeat(70);
        let p = texts(&long, "ja");
        assert!(p.iter().all(|t| t.chars().count() <= MAX_SENTENCE));
        assert_eq!(p.concat(), long);
    }

    #[test]
    fn job_keeps_the_lines() {
        let mut j = Job::new(
            "\nबिहान\nरक्तचाप: 140/90। ज्वरो छैन।\n---\n\n\n\nधन्यवाद।",
            "ne",
            "ja",
        );
        let mut n = 0;
        while let Some(t) = j.current() {
            n += 1;
            let tr = if t == "ज्वरो छैन।" {
                String::new()
            } else {
                format!("<{n}>")
            };
            j.done(&tr);
            if n == 2 {
                j.doubted("数字");
                assert_eq!(
                    j.note(false, false),
                    "── 翻訳中 3/5文 ──\n⚠ 数字を確認：<2>"
                );
                assert_eq!(
                    j.note(true, true),
                    "■ 中止：2/5文まで\n⚠ 数字を確認：रक्तचाप: 140/90।"
                );
            }
        }
        assert_eq!(j.note(false, false), "⚠ 数字を確認：<2>");
        assert_eq!(j.out, "<1>\n<2>〔訳せませんでした：ज्वरो छैन।〕\n---\n\n<4>");
        assert_eq!((j.total(), j.failed), (5, 1));
        assert_eq!(
            j.summary(),
            "完了 (5文) 訳せなかった文: 1 ⚠ 1文の訳を確認してください"
        );
        // both in the phrase book: each gets its own answer
        assert_eq!(pieces("はい。いいえ。", "ja", "ne").len(), 2);
        let mut j = Job::new("傘は青です。靴は赤です。", "ja", "ne");
        assert_eq!(j.note(false, true), "── 翻訳中 1/2文 ──");
        j.done("हो। होइन।");
        assert_eq!((j.out.as_str(), j.position()), ("हो। होइन।", 2));
        assert!(Job::new(" \r\n ", "ja", "ne").current().is_none());
        assert_eq!(Job::new("140/90", "ja", "ne").out, "140/90");
        // for the translated picture: by cell; what stays as it is or failed has none
        let mut j = Job::new("7:30\t起床。検温。\t\t田中\n\n入浴\n排泄", "ja", "ne");
        for t in ["उठ्ने। तापक्रम।", ""] {
            j.done(t);
        }
        let t = Some("उठ्ने। तापक्रम।".to_string());
        assert_eq!(j.cells(), [None, t, None, None, None]);

        // one cell again: a name is still a name, the doubt is about its cell
        let t = "時刻\t担当\n7:30\t橘\n一。二。\n三";
        assert_eq!(Job::of_cells(t, 3..4, "ja", "ne").current(), None);
        let mut j = Job::of_cells(t, 4..6, "ja", "ne");
        j.done("a b");
        j.doubted("数字");
        j.done("c");
        assert_eq!(j.cells(), [Some("a b".to_string()), Some("c".to_string())]);
        assert_eq!(j.doubts().collect::<Vec<_>>(), [(0, "数字")]);

        // names in a table stay, other words under the same heading do not
        let left = |t: &str| {
            let p = pieces(t, "ja", "").into_iter().filter(|p| !p.copy);
            p.map(|p| p.text).collect::<Vec<_>>().join("|")
        };
        assert_eq!(
            left("時刻\t内容\t担当\n7:30\t朝食後\t山田\n8:00\t検温\t夜勤者\n9:00\t入浴\t長谷川 花子様\n\t\t看護師"),
            "時刻|内容|担当|朝食後|検温|夜勤者|入浴|看護師"
        );
        assert_eq!(left("利用者\t体温\nグエン\t36.8\n橘\t37.2"), "利用者|体温");
        assert_eq!(
            left("氏名\t佐藤 太郎\n備考\t高橋病院へ"),
            "氏名|備考|高橋病院へ"
        );
        assert_eq!(left("昼食後\t田中\n担当\t未定"), "昼食後|担当|未定");
        // outside a table nothing is left out
        assert_eq!(left("担当\n山田"), "担当|山田");

        let mut j = Job::new("時刻\t内容\t担当\n7:30\t朝食後\t\n\t中止", "ja", "ne");
        for t in ["खाजापछि", "बन्द"] {
            j.done(t);
        }
        // the usual headings have their own translation, in a table only
        assert_eq!(j.out, "समय\tविवरण\tजिम्मेवार व्यक्ति\n7:30\tखाजापछि\n\tबन्द");
        assert_eq!(j.cells()[1].as_deref(), Some("विवरण"));
        assert_eq!(Job::new("内容", "ja", "ne").current(), Some("内容"));
        for l in HEADS.lines() {
            assert!(
                l.split('\t').filter(|c| !c.trim().is_empty()).count() == 3,
                "{l}"
            );
        }

        // a time with a misread zero is copied as it is, other cells are not
        let mut j = Job::new("10:圓\t入浴\n17:0口\t10:入浴\n円\t3回", "ja", "ne");
        for t in ["a", "b", "c", "d"] {
            j.done(t);
        }
        assert_eq!(j.out, "10:圓\ta\n17:0口\tb\nc\td");
        assert_eq!(crate::page::broken_numbers("10:圓"), ["10:圓"]);
    }

    #[test]
    fn marks_arrows_and_the_same_words_again() {
        let m = with_marks;
        assert_eq!(
            m("『甲A』と『乙B』", "'ka A' र 'kha B'"),
            "『ka A』 र 『kha B』"
        );
        assert_eq!(m("「はい」と言う", "\"हो\" भन्छ"), "「हो」 भन्छ");
        assert_eq!(m("【甲】に変更", "[[ka]] मा"), "【ka】 मा");
        assert_eq!(m("『甲』と【乙】", "[kha] र 'ka'"), "【kha】 र 『ka』");
        // one lost: nothing is guessed where they differ in kind
        assert_eq!(m("『甲』と「乙」", "'ka' र kha"), "'ka' र kha");
        assert_eq!(m("甲", "it's 'ka'"), "it's 'ka'");
        assert_eq!(m("「甲」", "it's Tom's"), "it's Tom's");

        let mut j = Job::new(
            "＜体の様子＞\n甲なし→【甲A】に変更\n体温36→37に",
            "ja",
            "ne",
        );
        assert_eq!(j.current(), Some("体の様子"));
        j.done("अवस्था");
        assert_eq!(j.current(), Some("甲なし"));
        j.done("ka छैन");
        assert_eq!(j.current(), Some("【甲A】に変更"));
        j.done("[ka A] मा");
        assert_eq!(j.current(), Some("体温36→37に"));
        j.done("x");
        assert_eq!(j.out, "＜अवस्था＞\nka छैन → 【ka A】 मा\nx");

        // the same sentence is asked for once, and doubted everywhere
        let mut j = Job::new("検温する。\n入浴\n検温する。\n検温する。", "ja", "ne");
        j.done("a");
        j.doubted("数字");
        assert_eq!(j.current(), Some("入浴"));
        j.done("b");
        assert_eq!((j.current(), j.out.as_str()), (None, "a\nb\na\na"));
        assert_eq!(j.doubts().map(|d| d.0).collect::<Vec<_>>(), [0, 2, 3]);

        let kept = |t: &str| Job::new(t, "ja", "ne").current().is_none();
        assert!(kept("見本ソフト Ver2.10.0045") && kept("004417 ﾐﾎﾝ ﾋﾟﾉｷｵ"));
        assert!(!kept("見本ソフト") && !kept("004417 入浴"));
    }

    fn b(text: &str, x: f32, y: f32, w: f32, h: f32) -> Boxed {
        Boxed {
            text: text.into(),
            x,
            y,
            w,
            h,
        }
    }

    #[test]
    fn words_and_lines_of_a_picture() {
        let l = line_of(&[
            b("血", 0., 0., 20., 20.),
            b("圧", 21., 0., 20., 20.),
            b("140", 50., 0., 30., 20.),
            b("/", 81., 0., 5., 20.),
            b("90", 87., 0., 20., 20.),
            b("OK", 120., 2., 20., 20.),
        ])
        .unwrap();
        assert_eq!(l.text, "血圧140/90 OK");
        assert_eq!((l.w, l.h), (140., 22.));
        assert!(line_of(&[]).is_none());

        let lines = [
            b("申し送り", 0., 0., 80., 20.),
            b("昼食後に薬を飲んでもらって", 0., 30., 400., 20.),
            b("ください。", 0., 60., 100., 20.),
            b("・水分は多めにお願いいたしま", 0., 90., 400., 20.),
            b("す", 0., 120., 20., 20.),
            b("・入浴は中止です", 0., 150., 200., 20.),
        ];
        assert_eq!(
            text_of(&lines),
            "申し送り\n昼食後に薬を飲んでもらってください。\n・水分は多めにお願いいたします\n・入浴は中止です"
        );
        assert!(has_japanese("薬") && !has_japanese("AB 12ー"));
    }

    #[test]
    fn direction_of_a_picture() {
        // read by Windows from the pictures of tests/pictures.py
        let best =
            |t: &[&str]| best_direction(&t.iter().map(|t| t.to_string()).collect::<Vec<_>>());
        let long = "本日の入浴は中止になりました。体調の悪い方は、早めに職員へお知らせください。";
        let down = "。準国崖畢当コ。準ユ9 0t乙判Ø白貊。Ⅵ昇〉9コ古、判Ⅵ⑦。角コ下申判YØ白";
        let side = "。ト都ミ焏リ。ト灸愈LØ田。コ和〉q〈呱リ呻|・こ距Ø。都リ習e(YØ田";
        assert!(reads_well(long) && !reads_well(down) && !reads_well(side));
        assert_eq!(best(&[down, side, long, ""]), 2);
        assert_eq!(best(&[long, down, "", side]), 0);
        let sign = "土足厳禁\n関係者以外立入禁止";
        assert_eq!(best(&["", sign, "", "下嶐Y督早当"]), 1);
        assert_eq!(best(&[sign, "", "下嶐Y督早当", ""]), 0);
        let kana = "こにすわってまってください\nトイレ";
        assert_eq!(
            best(&["「ロ一い蚪0ペ0ペ〈滝ワ", "Ⅵ昇〉ユc聿ユc 4準ココ", "", kana]),
            3
        );
        assert!(reads_well(
            "申し送り\n昼食後に薬を飲ませてください。\n血圧は140/90でした。"
        ));
        // nothing to choose by: as it is
        assert_eq!(best(&["", "", "", ""]), 0);
        assert_eq!(best(&["出口", "", "口田", ""]), 0);
        assert_eq!(best_direction(&[]), 0);

        let l = |t: &str, y: f32| b(t, 0., y, 400., 20.);
        assert_eq!(
            text_of(&[
                l("禁煙", 0.),
                l("飲食", 30.),
                l("ここで待ってください", 60.),
                l("トイレ", 90.)
            ]),
            "禁煙\n飲食\nここで待ってください\nトイレ"
        );
    }

    #[test]
    fn a_part_of_the_screen_becomes_a_picture() {
        // 4 x 3, every pixel with its own blue
        let px: Vec<u8> = (0..12u8).flat_map(|i| [i, 100, 200, 0]).collect();
        let d = part_dib(&px, (4, 3), [1, 1, 4, 3]);
        assert_eq!((d[4], d[8], d[14]), (3, 2, 24));
        // rows of 9 bytes stand on 12; the lower row first
        assert_eq!(d.len(), 40 + 2 * 12);
        assert_eq!(&d[40..49], &[9, 100, 200, 10, 100, 200, 11, 100, 200]);
        assert_eq!(&d[52..55], &[5, 100, 200]);
        let f = bmp_file(&d).unwrap();
        assert_eq!((&f[..2], f[10]), (&b"BM"[..], 54));
        // past the edge there is nothing
        assert_eq!(part_dib(&px, (4, 3), [2, 0, 9, 9])[4], 2);
        assert!(bmp_file(&part_dib(&px, (4, 3), [2, 2, 2, 2])).is_none());
    }

    #[test]
    fn clipboard_picture_becomes_a_bmp() {
        let dib = |bits: u16, comp: u32, used: u32, rest: usize| {
            let mut d = vec![0u8; 40 + rest];
            d[0] = 40;
            d[14..16].copy_from_slice(&bits.to_le_bytes());
            d[16..20].copy_from_slice(&comp.to_le_bytes());
            d[32..36].copy_from_slice(&used.to_le_bytes());
            d
        };
        let start = |d: Vec<u8>| {
            bmp_file(&d).map(|f| {
                assert_eq!(&f[..2], b"BM");
                assert_eq!(f.len(), d.len() + 14);
                u32::from_le_bytes(f[10..14].try_into().unwrap())
            })
        };
        assert_eq!(start(dib(32, 0, 0, 16)), Some(54));
        assert_eq!(start(dib(32, 3, 0, 28)), Some(66));
        assert_eq!(start(dib(8, 0, 0, 1100)), Some(54 + 1024));
        assert_eq!(start(dib(4, 0, 2, 100)), Some(54 + 8));
        assert_eq!(start(dib(32, 0, 0, 0)), None);
        assert_eq!(bmp_file(&[12, 0, 0, 0]), None);
        assert!(is_picture("C:\\a\\B.JPG") && !is_picture("a.txt"));
        assert_eq!(reading_scale(800, 600, 2600, None), 1.0);
        assert_eq!(reading_scale(4000, 3000, 2600, None), 0.65);
        assert_eq!(reading_scale(800, 600, 2600, Some(26.0)), 1.0);
        assert_eq!(reading_scale(800, 600, 2600, Some(13.0)), 2.0);
        assert_eq!(reading_scale(2000, 600, 2600, Some(13.0)), 1.3);
        assert_eq!(reading_scale(800, 600, 9000, Some(6.5)), 4.0);
        assert_eq!(reading_scale(800, 600, 9000, Some(2.0)), 4.0);
        assert!((reading_scale(800, 600, 9000, Some(18.0)) - 1.444).abs() < 0.01);
        assert_eq!(reading_scale(800, 600, 9000, Some(0.0)), 2.0);
    }

    #[test]
    fn a_choice_of_a_form() {
        let mut j = Job::new("□普通\n☑車いす", "ja", "ne");
        assert_eq!(j.current(), Some("車いす"));
        j.done("ह्वीलचियर");
        assert_eq!(j.out, "□सामान्य\n☑ह्वीलचियर");
        // its box is still in the picture
        let cells = [Some("सामान्य".to_string()), Some("ह्वीलचियर".to_string())];
        assert_eq!(j.cells(), cells);
    }
}
#[cfg(test)]
mod listed {
    use super::*;
    #[test]
    fn a_list_keeps_its_marks() {
        for (t, mark) in [
            ("・薬を飲みます", "・"),
            ("① 薬を飲みます", "① "),
            ("(1)薬を飲みます", "(1)"),
            ("12. 薬を飲みます", "12. "),
            ("○月から変わります", ""),
            ("1.5錠を飲みます", ""),
            ("3日出ていません", ""),
            ("①10時に薬を飲みます", "①"),
            ("1. 10時に薬を飲みます", "1. "),
            ("2)", ""),
            ("・", ""),
        ] {
            assert_eq!(list_mark(t), t.split_at(mark.len()), "{t}");
        }
        assert_eq!(
            pieces("・傘は青です。", "ja", "ne")[0].text,
            "・傘は青です。"
        );
        assert_eq!(pieces("①傘は青です。", "ja", "ne")[0].text, "傘は青です。");
        let mut p = Job::new("・痛いです。\n①痛いです。", "ja", "ne");
        assert_eq!(p.current(), Some("痛いです。"));
        p.done("दुख्छ।");
        assert_eq!(p.current(), None);
        let cells: Vec<_> = p.cells().into_iter().flatten().collect();
        assert_eq!(cells, ["・दुख्छ।", "①दुख्छ।"]);
    }
}
