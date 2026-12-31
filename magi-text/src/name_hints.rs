//! Names a recognizer writes wrong, put right (フルッタさん as 古田さん, 糸さん as 伊藤さん), and the names and words it
//! is given to read first. The user registers names in the settings ("古田=フルタ/フルッタ、山田"); the family and place
//! names of Nagano are tables. Japanese only.
//!
//! The same as the app's NameHints (checked line by line: tools/parity.sh). The tables are the app's, written to
//! rules/ by tools/sync_rules.sh: change them in app/src/main/resources/jane first.
use crate::check::jregex::{self as j, p};
use crate::in_use::InUse;
use crate::rewrite::tables::lines;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// at most this many dictionary terms in the prompt
const MAX_PROMPT_TERMS: usize = 6;
const HONORIFICS: [&str; 8] = ["さん", "さま", "様", "くん", "君", "ちゃん", "先生", "氏"];

static BETWEEN_ENTRIES: LazyLock<Regex> = LazyLock::new(|| p(r"[,，、・\n\s]+"));
/// a katakana name with a long vowel or a small tsu too many (フルターさん)
static STRETCHED: LazyLock<Regex> = LazyLock::new(|| {
    p(
        r"(?<![\p{InKatakana}ー])([\p{InKatakana}ー]{3,8})(?=さん|さま|様(?![子々])|くん|君|ちゃん|先生|氏)",
    )
});

/// The names every phone has, and the words of care and of Nagano a recognizer may be reminded of.
#[derive(Default)]
pub(crate) struct Words {
    names: Vec<String>,
    care: Vec<String>,
    place: Vec<String>,
}

pub(crate) static WORDS: InUse<Words> =
    InUse::new(|| read_words(include_str!("rules/asr_hint_words.tsv")));

pub(crate) fn read_words(table: &str) -> Words {
    let mut words = Words::default();
    for [kind, word, _] in rows(table) {
        let list = match kind {
            "name" => &mut words.names,
            "care" => &mut words.care,
            "place" => &mut words.place,
            _ => continue,
        };
        add_new(list, j::trim(word));
    }
    words
}

/// Names by their reading.
pub(crate) struct Readings {
    written: Regex,
    kanji_of: HashMap<String, String>,
    /// longest first
    kanji: Vec<String>,
}

pub(crate) static SURNAMES: InUse<Readings> =
    InUse::new(|| read_surnames(include_str!("rules/name_kanji.tsv")));
pub(crate) static PLACES: InUse<Readings> =
    InUse::new(|| read_places(include_str!("rules/place_kanji.tsv")));

/// Before an honorific a reading is written with the spelling usual in Nagano. A hiragana reading of two letters is
/// too often the end of another word (おはらさん): katakana only. 様子 and 様々 are no honorific.
pub(crate) fn read_surnames(table: &str) -> Readings {
    Readings::new(table, 3, |readings| {
        let any = alternatives(readings.iter());
        format!(
            r"(?<![\p{{InKatakana}}ー])({any})(?=さん|さま|様(?![子々])|くん|君|ちゃん|先生|氏|主任)"
        )
    })
}

/// Katakana: a whole katakana word only. Hiragana: only before what may follow a place, as short readings are also
/// everyday words (ならいに).
pub(crate) fn read_places(table: &str) -> Readings {
    Readings::new(table, 4, |readings| {
        let is_katakana = |r: &&String| r.chars().next().is_some_and(|c| c >= 'ァ');
        let kata = alternatives(readings.iter().filter(is_katakana));
        let hira = alternatives(readings.iter().filter(|r| !is_katakana(r)));
        format!(
            r"(?<![\p{{InKatakana}}ー])({kata})(?![\p{{InKatakana}}ーっ])|(?<![\p{{InHiragana}}])(?<!時間|年)({hira})(?=の|に|で|へ|から|まで|は|が|を|と|市|町|村|駅|県|$)"
        )
    })
}

impl Readings {
    /// `min`: from this many kana on a reading is looked for in hiragana too; a row says otherwise with "hira", "kata"
    fn new(table: &str, min: usize, pattern: fn(&[String]) -> String) -> Readings {
        let (mut kanji_of, mut kanji, mut readings) = (HashMap::new(), Vec::new(), Vec::new());
        for [reading, name, how] in rows(table) {
            if reading.is_empty() || !reading.chars().all(is_katakana) || name.is_empty() {
                continue;
            }
            add_new(&mut kanji, name);
            let mut add = |reading: String| {
                kanji_of.insert(reading.clone(), name.to_string());
                readings.push(reading);
            };
            add(reading.to_string());
            let how = j::trim(how);
            if how == "hira" || (reading.chars().count() >= min && how != "kata") {
                add(reading.chars().map(hiragana_of).collect());
            }
        }
        longest_first(&mut kanji);
        longest_first(&mut readings);
        Readings {
            written: p(&pattern(&readings)),
            kanji_of,
            kanji,
        }
    }

    fn replace(&self, text: &str) -> String {
        j::replace_all_with(&self.written, text, |c| {
            let reading = c.get(1).or(c.get(2)).map_or("", |m| m.as_str());
            self.kanji_of[reading].clone()
        })
    }
}

/// Names written as other words, fixed without any setting (糸さん as 伊藤さん).
pub(crate) static FIX: InUse<Vec<(Regex, String)>> =
    InUse::new(|| read_fix(include_str!("rules/name_fix.tsv")));

pub(crate) fn read_fix(table: &str) -> Vec<(Regex, String)> {
    rows(table)
        .filter(|[from, ..]| !from.is_empty())
        .map(|[from, to, _]| (p(from), to.to_string()))
        .collect()
}

/// The setting as the recognizer reads it: the user's entries, then the built-in names not among them.
pub fn with_defaults(setting: &str) -> String {
    let entries = entries(setting);
    let given: Vec<&str> = entries.iter().map(|e| name(e)).collect();
    let mut out = j::trim(setting).to_string();
    for n in &WORDS.get().names {
        if given.contains(&n.as_str()) {
            continue;
        }
        if !out.is_empty() {
            out.push('、');
        }
        out.push_str(n);
    }
    out
}

/// The registered entries, each once: split at commas, 、, ・, line breaks and spaces.
pub fn entries(setting: &str) -> Vec<String> {
    let mut out = Vec::new();
    for e in j::split(setting, &BETWEEN_ENTRIES) {
        add_new(&mut out, j::trim(e));
    }
    out
}

/// The name of an entry: "古田=フルタ/フルッタ" is 古田.
pub fn name(entry: &str) -> &str {
    match entry.find('=').or_else(|| entry.find('＝')) {
        Some(at) => j::trim(&entry[..at]),
        None => entry,
    }
}

/// What the recognizer is told to have read: the registered names, and of the built-in words and the dictionary
/// `terms` those that the Japanese recognized last (`recent`) holds. Always there, they were written on noise.
pub fn prompt_text(setting: &str, recent: &str, terms: &[String]) -> Option<String> {
    let mut said = Vec::new();
    for e in entries(setting) {
        add_new(&mut said, name(&e));
    }
    let more = [builtin_words_in(recent), terms_in(recent, terms)].concat();
    more.iter().for_each(|w| add_new(&mut said, w));
    (!said.is_empty()).then(|| format!(" {}。", said.join("、")))
}

/// The dictionary terms that `recent` holds, longest first; not 松本 when 松本市 is already there.
pub fn terms_in(recent: &str, terms: &[String]) -> Vec<String> {
    let mut sorted = terms.to_vec();
    longest_first(&mut sorted);
    let mut out: Vec<String> = Vec::new();
    for t in sorted {
        if out.len() == MAX_PROMPT_TERMS {
            break;
        }
        if utf16_len(&t) >= 2 && recent.contains(&t) && !out.iter().any(|o| o.contains(&t)) {
            out.push(t);
        }
    }
    out
}

/// The built-in care and Nagano words that `recent` holds, in the order of the table.
pub fn builtin_words_in(recent: &str) -> Vec<String> {
    let words = WORDS.get();
    let all = words.care.iter().chain(&words.place);
    all.filter(|w| recent.contains(*w)).cloned().collect()
}

/// The names that need no setting: places, the table of mishearings, family names before an honorific.
pub fn builtin_fix(text: &str) -> String {
    let surnames = SURNAMES.get();
    let mut out = PLACES.get().replace(text);
    for (from, to) in FIX.get().iter() {
        out = j::replace_java(from, &out, to, 0);
    }
    // both look for a name before an honorific: most sentences have none
    if HONORIFICS.iter().any(|h| out.contains(h)) || out.contains("主任") {
        out = surnames.replace(&out);
        out = j::replace_all_with(&STRETCHED, &out, |c| {
            let heard = j::group(c, 1);
            let reading = stretchless(heard);
            let known = (reading.chars().count() >= 3 && reading != heard)
                .then(|| surnames.kanji_of.get(&reading))
                .flatten();
            known.map_or(heard, String::as_str).to_string()
        });
    }
    san_ne(&out, &surnames.kanji)
}

/// 中島産年を is 中島さんね、: 産年 is no word after a name.
fn san_ne(text: &str, names: &[String]) -> String {
    let names: Vec<String> = names
        .iter()
        .filter(|n| !n.is_empty())
        .map(|n| j::quote(n))
        .collect();
    if names.is_empty() || !text.contains('産') {
        return text.to_string();
    }
    let wrong = p(&format!(
        "({})産(?:年|ね)(?:を(?=お)|[、,，])?",
        names.join("|")
    ));
    j::replace_java(&wrong, text, "$1さんね、", 0)
}

/// What was recognized, with the built-in names and those of `setting` put right. The forms the user listed after "="
/// are written as the name, the longer ones first.
pub fn fix(text: &str, setting: &str) -> String {
    let text = builtin_fix(text);
    let entries = entries(setting);
    let mut names: Vec<String> = entries.iter().map(|e| name(e).to_string()).collect();
    longest_first(&mut names);
    let text = san_ne(&text, &names);
    let forms = heard_forms(&entries);
    if forms.is_empty() {
        return text;
    }
    let text: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < text.len() {
        match forms_at(&text, at, &forms) {
            Some((name, len)) => {
                out.push_str(name);
                at += len;
            }
            None => {
                out.push(text[at]);
                at += 1;
            }
        }
    }
    out
}

/// A form the user listed, and what is written for it.
struct Form {
    heard: Vec<char>,
    name: String,
    /// without voicing; empty for a form that is not kana of three letters or more
    unvoiced: String,
    /// the same without long vowels and small tsu
    stretchless: String,
}

fn heard_forms(entries: &[String]) -> Vec<Form> {
    let mut forms = Vec::new();
    for entry in entries {
        let name = name(entry);
        if name.is_empty() || name.len() == entry.len() {
            continue;
        }
        let after = j::trim(&entry[entry.find(name).unwrap_or(0) + name.len()..]);
        let heard = after.strip_prefix(['=', '＝']).unwrap_or(after);
        for form in heard.split(['/', '／']).map(j::trim) {
            if form.is_empty() || form == name {
                continue;
            }
            // 大月=お薬さん: the form is an everyday word, so it is given with its honorific, which stays
            let honorific = HONORIFICS.iter().find(|h| form.ends_with(**h));
            let honorific = honorific.filter(|h| !name.ends_with(**h)).unwrap_or(&"");
            let kana = form.chars().count() >= 3 && form.chars().all(is_kana);
            let sound = if kana { form } else { "" };
            forms.push(Form {
                heard: form.chars().collect(),
                name: format!("{name}{honorific}"),
                unvoiced: unvoiced(sound),
                stretchless: unvoiced(&stretchless(sound)),
            });
        }
    }
    forms.sort_by_key(|f| std::cmp::Reverse(f.heard.iter().map(|c| c.len_utf16()).sum::<usize>()));
    forms
}

/// The name of the form that stands at `at`, and how many characters are taken for it.
fn forms_at<'a>(text: &[char], at: usize, forms: &'a [Form]) -> Option<(&'a str, usize)> {
    for f in forms {
        let end = at + f.heard.len();
        if text[at..].starts_with(&f.heard)
            && whole_word(text, at, end)
            && !everyday_kana(text, end, f)
        {
            return Some((&f.name, f.heard.len()));
        }
    }
    // kana of three letters or more with another voicing (いどう for イトウ), only before an honorific: がどう is no
    // name in 自分がどうしたいか
    let name_like = |len: usize| {
        let end = at + len;
        let kana = text.get(at..end)?;
        (kana.iter().all(|&c| is_kana(c)) && honorific_at(text, end) && whole_word(text, at, end))
            .then(|| kana.iter().collect::<String>())
    };
    for f in forms.iter().filter(|f| !f.unvoiced.is_empty()) {
        let len = f.heard.len();
        if name_like(len).is_some_and(|s| unvoiced(&s) == f.unvoiced) {
            return Some((&f.name, len));
        }
    }
    // a long vowel or a small tsu more or less (フルター for フルタ); a form of such marks only has no sound left
    for f in forms.iter().filter(|f| f.stretchless.chars().count() >= 2) {
        let len = f.heard.len();
        for len in (len - 1).max(2)..=len + 2 {
            if name_like(len).is_some_and(|s| unvoiced(&stretchless(&s)) == f.stretchless) {
                return Some((&f.name, len));
            }
        }
    }
    None
}

/// Whether the kana form of a name in kanji, ending at `to`, may be an everyday word: of two letters (ゴミ for 五味),
/// or in hiragana the beginning of a longer word (はな in はなして). Not before an honorific.
fn everyday_kana(text: &[char], to: usize, f: &Form) -> bool {
    const PARTICLES: [&str; 14] = [
        "に", "は", "を", "が", "の", "で", "へ", "と", "から", "まで", "も", "や", "って", "だ",
    ];
    let ideograph = |c: char| matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '々');
    if !f.heard.iter().all(|&c| is_kana(c))
        || !f.name.chars().all(ideograph)
        || honorific_at(text, to)
    {
        return false;
    }
    let rest: String = text[to..].iter().take(2).collect();
    let goes_on = rest.starts_with(|c| is_hiragana(c) || c == 'ー')
        && !PARTICLES.iter().any(|p| rest.starts_with(p));
    f.heard.len() <= 2 || f.heard.last().is_some_and(|&c| is_hiragana(c)) && goes_on
}

fn honorific_at(text: &[char], at: usize) -> bool {
    HONORIFICS.iter().any(|h| {
        h.chars()
            .eq(text[at..].iter().copied().take(h.chars().count()))
    })
}

/// Not inside a longer katakana word (フルタ in フルタイム) and, in hiragana, not after more hiragana.
fn whole_word(text: &[char], from: usize, to: usize) -> bool {
    let (first, last) = (text[from], text[to - 1]);
    let before = from.checked_sub(1).map_or(' ', |i| text[i]);
    let after = text.get(to).copied().unwrap_or(' ');
    !(is_katakana(first) && is_katakana(before)
        || is_katakana(last) && is_katakana(after)
        || is_hiragana(first) && is_hiragana(before))
}

/// The rows of a table with their first three columns; the third may be missing.
fn rows(table: &str) -> impl Iterator<Item = [&str; 3]> {
    lines(table).filter_map(|l| {
        let mut c = l.split('\t');
        Some([c.next()?, c.next()?, c.next().unwrap_or("")])
    })
}

fn add_new(list: &mut Vec<String>, word: &str) {
    if !word.is_empty() && !list.iter().any(|w| w == word) {
        list.push(word.to_string());
    }
}

/// As alternatives of a pattern; none left (the user removed them all): a character no text has.
fn alternatives<'a>(readings: impl Iterator<Item = &'a String>) -> String {
    let all: Vec<&str> = readings.map(String::as_str).collect();
    if all.is_empty() {
        "\u{FFFF}".to_string()
    } else {
        all.join("|")
    }
}

fn longest_first(words: &mut [String]) {
    words.sort_by_key(|w| std::cmp::Reverse(utf16_len(w)));
}

/// the length as Java counts it
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// フルター as フルタ, ふるった as ふるた
fn stretchless(s: &str) -> String {
    s.replace(['ー', 'ッ', 'っ'], "")
}

/// In hiragana, without the marks of voicing: イドウ as いとう.
fn unvoiced(s: &str) -> String {
    s.chars()
        .map(|c| hiragana_of(c).nfd().next().unwrap_or(c))
        .collect()
}

fn hiragana_of(c: char) -> char {
    match c {
        'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

fn is_katakana(c: char) -> bool {
    matches!(c, 'ァ'..='ヺ' | 'ー')
}

fn is_hiragana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ')
}

fn is_kana(c: char) -> bool {
    is_katakana(c) || is_hiragana(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NameHintsTest.java: what was heard, the setting, what is written.
    #[test]
    fn names_are_put_right() {
        for (heard, setting, want) in [
            (
                "フルッタさん、こんにちは",
                "古田=フルタ/フルッタ/フルーター/ウルタ、山田さん",
                "古田さん、こんにちは",
            ),
            (
                "フルーターさんとウルタさん",
                "古田=フルタ/フルッタ/フルーター/ウルタ、山田さん",
                "古田さんと古田さん",
            ),
            (
                "フルーツ",
                "古田=フルタ/フルッタ/フルーター/ウルタ、山田さん",
                "フルーツ",
            ),
            ("フルターさんも車椅子", "古田=フルタ", "古田さんも車椅子"),
            ("フルーツさん", "古田=フルタ", "フルーツさん"),
            ("フルター", "古田=フルタ", "フルター"),
            (
                "いどうさんに会いたいです",
                "伊藤=イトウ,鈴木=スズキ",
                "伊藤さんに会いたいです",
            ),
            ("ススキさん", "伊藤=イトウ,鈴木=スズキ", "鈴木さん"),
            ("自分がどうしたいか", "加藤=カトウ", "自分がどうしたいか"),
            ("可能かどうか", "加藤=カトウ", "可能かどうか"),
            ("イドウする", "伊藤=イト", "イドウする"),
            ("フルタ", "山田", "フルタ"),
            ("フルタ", "古田＝フルタ", "古田"),
            (
                "フルタイムでフルタさん",
                "古田=フルタ",
                "フルタイムで古田さん",
            ),
            (
                "かふるたい、ふるたさん",
                "古田=ふるた",
                "かふるたい、古田さん",
            ),
            ("糸さん、こんにちは", "", "伊藤さん、こんにちは"),
            ("糸様と糸先生", "", "伊藤様と伊藤先生"),
            ("毛糸さん", "", "毛糸さん"),
            ("糸を通す", "", "糸を通す"),
            ("コバヤシさんとももせさん", "", "小林さんと百瀬さん"),
            (
                "さやさや横に動いていきますよ",
                "",
                "征矢さん横に動いていきますよ",
            ),
            ("風がさやさやと", "", "風がさやさやと"),
            (
                "はい、そりゃさんお待たせしました。そりゃしげ子様",
                "",
                "はい、征矢さんお待たせしました。征矢しげ子様",
            ),
            (
                "そりゃそうだ。そりゃお客様も",
                "",
                "そりゃそうだ。そりゃお客様も",
            ),
            (
                "はい、お薬さんもお薬",
                "大月=お薬さん",
                "はい、大月さんもお薬",
            ),
            (
                "中島産年をお待たせしました",
                "",
                "中島さんね、お待たせしました",
            ),
            ("古川産ね、はい", "古川", "古川さんね、はい"),
            ("北海道産のお米", "", "北海道産のお米"),
            ("長野産年", "", "長野産年"),
            ("フルタさんとおおつきさん", "", "古田さんと大槻さん"),
            ("オブセからコモロへ", "", "小布施から小諸へ"),
            ("せなかの", "", "せなかの"),
            ("ウエダシとチノへ", "", "上田市と茅野へ"),
            ("うえだから", "", "うえだから"),
            ("ハラダさんとハラさん", "", "原田さんと原さん"),
            ("おはらさん", "", "おはらさん"),
            ("くるみざわさん", "", "胡桃沢さん"),
            ("もろずみ先生", "", "両角先生"),
            ("ナカムラタさん", "", "ナカムラタさん"),
            ("タパさん", "", "タパさん"),
            ("コバヤシ", "", "コバヤシ"),
            ("アズミノに行く", "", "安曇野に行く"),
            ("しおじり駅", "", "塩尻駅"),
            ("ミナミミノワ村", "", "南箕輪村"),
            ("マツモトキヨシ", "", "マツモトキヨシ"),
            ("コウミ町に行きます", "", "小海町に行きます"),
            ("タカギムラの役場", "", "喬木村の役場"),
            ("ミナミアイキ村", "", "南相木村"),
            ("タテシナマチとタテシナ", "", "立科町と蓼科"),
        ] {
            assert_eq!(fix(heard, setting), want, "{heard} with {setting}");
        }
    }

    #[test]
    fn the_builtin_names_need_no_setting() {
        for (heard, want) in [
            ("オビナタさん、かみじょうさん", "大日方さん、上條さん"),
            ("落ち着かない様子です", "落ち着かない様子です"),
            ("ホリが深い", "ホリが深い"),
            ("オカダさんとモチヅキさん", "岡田さんと望月さん"),
            ("はせがわさま", "長谷川さま"),
            ("ながいさんぽ", "ながいさんぽ"),
            ("ナガイさん", "永井さん"),
            ("オオシマさんとカミジョウ主任", "大島さんと上條主任"),
            ("チバに行く", "チバに行く"),
            ("フルターさんをベッドから", "古田さんをベッドから"),
            ("フルッタさん", "古田さん"),
            ("フルーツさん", "フルーツさん"),
            ("モーリさん", "モーリさん"),
            ("フルタイムさん", "フルタイムさん"),
        ] {
            assert_eq!(builtin_fix(heard), want, "{heard}");
        }
    }

    #[test]
    fn the_setting_is_read() {
        assert_eq!(
            entries("古田さん、山田さん, 古田さん\n佐藤"),
            ["古田さん", "山田さん", "佐藤"]
        );
        assert!(entries(" 、 ").is_empty());
        assert_eq!(with_defaults(""), "ビクラム");
        assert_eq!(
            with_defaults("古田=フルタ、大島"),
            "古田=フルタ、大島、ビクラム"
        );
    }

    #[test]
    fn the_prompt_holds_names_and_what_was_said_lately() {
        let prompt = |setting, recent| prompt_text(setting, recent, &[]);
        assert_eq!(prompt("", "こんにちは"), None);
        assert_eq!(
            prompt("古田=フルタ/ウルタ、山田さん", "").as_deref(),
            Some(" 古田、山田さん。")
        );
        assert_eq!(
            prompt("古田さん", "松本の褥瘡を見て、移乗します").as_deref(),
            Some(" 古田さん、移乗、褥瘡、松本。")
        );
        let terms = ["ユマニチュード", "松本", "松本市", "x"].map(str::to_string);
        assert_eq!(terms_in("松本市から来ました x", &terms), ["松本市"]);
        assert_eq!(
            prompt_text("古田さん", "ユマニチュードで介助します", &terms).as_deref(),
            Some(" 古田さん、ユマニチュード。")
        );
    }

    #[test]
    fn a_table_the_user_emptied_changes_nothing() {
        assert_eq!(read_surnames("").replace("タナカさん"), "タナカさん");
        assert_eq!(read_places("# none").replace("マツモトへ"), "マツモトへ");
        assert_eq!(
            read_surnames("テストダ\t試田$1").replace("テストダさんとてすとださん"),
            "試田$1さんと試田$1さん"
        );
    }

    #[test]
    fn everyday_kana_needs_an_honorific() {
        assert_eq!(
            fix("ゴミを拾う、ゴミさん", "五味=ゴミ"),
            "ゴミを拾う、五味さん"
        );
        assert_eq!(fix("はなして、はなさん", "花=はな"), "はなして、花さん");
        assert_eq!(
            fix("さくらい、さくらが、さくらさん", "桜=さくら"),
            "さくらい、桜が、桜さん"
        );
        assert_eq!(
            builtin_fix("サクっと、時間たつのが、サクへ"),
            "サクっと、時間たつのが、佐久へ"
        );
        assert_eq!(fix("アイを使う", "AI=アイ"), "AIを使う");
    }
}
