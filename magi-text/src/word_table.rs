//! The user's own word table (用語集), as MagiTranslator's jane/UserGlossary.java: one row per
//! word or short set phrase of the facility, read in every direction (ja -> ne, ja -> vi,
//! ne -> ja, vi -> ja). The file my_words.tsv is the Android app's:
//!   #!jane my-words
//!   japanese TAB reading in kana (may be empty) TAB nepali (may be empty) TAB vietnamese (may be empty)
//! A row found in the text is given to the model as a hint, and wins over every other hint for
//! the same words (`first`). A text that is nothing but a row is answered with its translation
//! as written, without the model (`whole`). `missing` counts the chosen words a finished
//! translation does not have; the screen then marks it. The rows are never logged.

use crate::check::jregex as j;
use crate::glossary::{with_flags, without_flags, without_note, Term};
use crate::rewrite::hints::nepali_word;
use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};

pub const FILE: &str = "my_words.tsv";
/// Rows whose Japanese the recognition favours, as on the phone.
pub const ASR_ROWS: usize = 100;
pub const MAX_CHARS: usize = 400;
const MAX_ROWS: usize = 50_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub ja: String,
    /// in kana, for the recognition (terms::my_words)
    pub reading: String,
    pub ne: String,
    pub vi: String,
}

impl Row {
    /// One line as a row, None when it is none: Japanese and at least one of reading, Nepali
    /// and Vietnamese, each in its own script.
    pub fn parse(line: &str) -> Option<Row> {
        if line.trim().is_empty() || line.trim_start_matches('\u{FEFF}').starts_with('#') {
            return None;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if !(2..=4).contains(&cells.len()) {
            return None;
        }
        let mut f: [String; 4] = Default::default();
        for (to, cell) in f.iter_mut().zip(cells) {
            let nfc = j::nfc(cell);
            let words = nfc.trim().split([' ', '\u{3000}']);
            *to = words
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if to.encode_utf16().count() > MAX_CHARS || to.chars().any(char::is_control) {
                return None;
            }
        }
        let [ja, reading, ne, vi] = f;
        let nepali = |s: &str| s.chars().any(|c| matches!(c, '\u{0900}'..='\u{097F}'));
        let kana = |c: char| matches!(c, '\u{3040}'..='\u{30FF}');
        // the rest: swapped columns
        let ok = !ja.is_empty()
            && !(reading.is_empty() && ne.is_empty() && vi.is_empty())
            && !nepali(&ja)
            && !nepali(&vi)
            && (ne.is_empty() || nepali(&ne))
            && !vi.contains(kana)
            && reading.chars().all(|c| c == ' ' || kana(c));
        ok.then_some(Row {
            ja,
            reading,
            ne,
            vi,
        })
    }

    fn of(&self, lang: &str) -> &str {
        match lang {
            "ja" => &self.ja,
            "ne" => &self.ne,
            "vi" => &self.vi,
            _ => "",
        }
    }
}

/// The app's table (UserGlossary.rows), given whole by MagiTerms.java, and its stamp there
static GIVEN: RwLock<Option<(String, Arc<WordTable>)>> = RwLock::new(None);

/// `text`: the stamp, then the rows as in the file.
pub(crate) fn give(id: &str, text: Option<&str>) -> bool {
    if id != "given_my_words" {
        return false;
    }
    let table = text.map(|t| {
        let (stamp, rows) = t.split_once('\n').unwrap_or((t, ""));
        (stamp.to_string(), Arc::new(WordTable::parse([rows])))
    });
    *GIVEN.write().unwrap_or_else(PoisonError::into_inner) = table;
    true
}

/// None: the table with this stamp is not here (any more).
pub(crate) fn given(stamp: &str) -> Option<Arc<WordTable>> {
    let now = GIVEN.read().unwrap_or_else(PoisonError::into_inner);
    now.as_ref().filter(|g| g.0 == stamp).map(|g| g.1.clone())
}

#[derive(Default, Clone)]
pub struct WordTable {
    rows: Vec<Row>,
}

impl WordTable {
    /// The rows of the texts together; lines that are no row are skipped, a second row for the
    /// same Japanese too.
    pub fn parse<'a>(texts: impl IntoIterator<Item = &'a str>) -> WordTable {
        let mut seen = HashSet::new();
        let rows = texts
            .into_iter()
            .flat_map(str::lines)
            .filter_map(Row::parse)
            .filter(|r| seen.insert(r.ja.clone()))
            .take(MAX_ROWS)
            .collect();
        WordTable { rows }
    }

    /// The Japanese of the first rows, for the recognition. A single letter is also inside
    /// other words there.
    pub fn japanese(&self) -> impl Iterator<Item = String> + '_ {
        let rows = self.rows.iter().take(ASR_ROWS);
        rows.map(|r| r.ja.clone())
            .filter(|w| w.chars().nth(1).is_some())
    }

    /// The rows with a reading, for the recognition: Japanese and kana a line, separated by a tab.
    pub fn readings(&self) -> String {
        let rows = self.rows.iter().filter(|r| !r.reading.is_empty());
        rows.map(|r| format!("{}\t{}\n", r.ja, r.reading.replace(' ', "")))
            .collect()
    }

    /// Rows found in the text, longest first; words inside a longer row are not found again.
    fn found(&self, src: &str, tgt: &str, text: &str) -> Vec<Term> {
        let pair = |r: &&Row| !r.of(src).is_empty() && !r.of(tgt).is_empty();
        let mut rows: Vec<&Row> = self.rows.iter().filter(pair).collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.of(src).encode_utf16().count()));
        let mut work: Vec<char> = if rows.is_empty() {
            Vec::new()
        } else {
            j::nfc(text).chars().collect()
        };
        let mut out = Vec::new();
        for r in rows {
            let at = places(src, &work, r.of(src));
            let Some(&(a, b)) = at.first() else { continue };
            out.push(Term {
                source: work[a..b].iter().collect(),
                target: r.of(tgt).to_string(),
            });
            for (a, b) in at {
                work[a..b].fill('\0');
            }
        }
        out
    }

    /// The hints with the user's rows of the text in front; hints for the same words, or part
    /// of them, are taken out.
    pub fn first(&self, src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
        let mut out = self.found(src, tgt, text);
        let mine = out.len();
        for t in terms {
            let same = |w: &Term| w.source.contains(&t.source) || t.source.contains(&w.source);
            if !out[..mine].iter().any(same) {
                out.push(t);
            }
        }
        out
    }

    /// `first` for terms of which the translation must hold some: the user's rows are hints, also one that is among them.
    pub(crate) fn before_given(
        &self,
        src: &str,
        tgt: &str,
        text: &str,
        given: Vec<(Term, bool)>,
    ) -> Vec<(Term, bool)> {
        let own = self.found(src, tgt, text).len();
        let mut out = self.first(src, tgt, text, without_flags(&given));
        let rest = out.split_off(own.min(out.len()));
        let mut out = with_flags(out, &[]);
        out.extend(with_flags(rest, &given));
        out
    }

    /// The chosen translation when the text is one row and nothing else; a question mark is a
    /// difference.
    pub fn whole(&self, src: &str, tgt: &str, text: &str) -> Option<&str> {
        if self.rows.is_empty() {
            return None;
        }
        let t = bare(text);
        let same =
            |r: &&Row| !r.of(src).is_empty() && !r.of(tgt).is_empty() && bare(r.of(src)) == t;
        self.rows.iter().find(same).map(|r| r.of(tgt))
    }

    /// Rows of the text whose chosen translation is not in the output: 0 = all there. Another
    /// form of the word counts as there (फेराउने -> फेराउनु, buổi họp gia đình -> họp gia đình):
    /// of Nepali words the beginning, of Vietnamese two thirds of the words.
    pub fn missing(&self, src: &str, tgt: &str, text: &str, output: &str) -> usize {
        let out = j::nfc(output).to_lowercase();
        // the model reads the words without their note
        let has = |t: &Term| has(tgt, &out, &without_note(&t.target).to_lowercase());
        let found = self.found(src, tgt, text);
        found.iter().filter(|t| !has(t)).count()
    }
}

/// Where the word stands on its own.
fn places(src: &str, text: &[char], word: &str) -> Vec<(usize, usize)> {
    if src == "ne" {
        return places_ne(text, word);
    }
    let low = |c: &char| c.to_lowercase().next().unwrap_or(*c);
    let (hay, w): (Vec<char>, Vec<char>) = if src == "vi" {
        let w: Vec<char> = word.chars().collect();
        (text.iter().map(low).collect(), w.iter().map(low).collect())
    } else {
        (text.to_vec(), word.chars().collect())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + w.len() <= hay.len() {
        let end = i + w.len();
        if hay[i..end] != w[..] {
            i += 1;
            continue;
        }
        let before = i.checked_sub(1).map(|k| hay[k]);
        let after = hay.get(end).copied();
        // Java looks at one UTF-16 unit beside it: half of 𠮷 is no letter there
        let inside = if src == "vi" {
            [before, after]
                .iter()
                .flatten()
                .any(|c| c.len_utf16() == 1 && c.is_alphanumeric())
        } else {
            inside_word(&w, before, &hay[end..])
        };
        if !inside {
            out.push((i, end));
        }
        i = end;
    }
    out
}

fn places_ne(text: &[char], word: &str) -> Vec<(usize, usize)> {
    let fold = |c: char| if c == 'ँ' { 'ं' } else { c };
    // most rows are not in the text: only then a pattern
    let hay: String = text.iter().copied().map(fold).collect();
    let stem: String = word.trim_end_matches('~').chars().map(fold).collect();
    if !hay.contains(&stem) {
        return Vec::new();
    }
    let s: String = text.iter().collect();
    let chars = |b: usize| s[..b].chars().count();
    let re = j::p(&nepali_word(word));
    let at = re.find_iter(&s).flatten();
    at.map(|m| (chars(m.start()), chars(m.end()))).collect()
}

/// One kanji inside a compound (目 in 目標) and katakana inside a longer katakana word (レク in
/// レクサス) are other words.
fn inside_word(word: &[char], before: Option<char>, rest: &[char]) -> bool {
    let after = rest.first().copied();
    let kanji = |c: char| matches!(c, '\u{4E00}'..='\u{9FFF}');
    let katakana = |c: char| matches!(c, '\u{30A1}'..='\u{30FE}') && c != '・';
    let (first, last) = (word[0], word[word.len() - 1]);
    if word.len() == 1 && kanji(first) {
        return before.is_some_and(kanji) || after.is_some_and(kanji);
    }
    // a short word in hiragana only where a particle or nothing follows: はな is not in はなして, かゆ
    // not in かゆい, たん not in たんす
    let hiragana = |c: char| ('ぁ'..='ゖ').contains(&c);
    if word.len() <= 3 && word.iter().all(|&c| hiragana(c)) {
        return after.is_some_and(hiragana) && !particle(rest)
            || before.is_some_and(|c| {
                hiragana(c) && !"をがはのにでともへやおごなたるいくうんりねよだ".contains(c)
            });
    }
    katakana(first) && before.is_some_and(katakana) || katakana(last) && after.is_some_and(katakana)
}

fn particle(rest: &[char]) -> bool {
    match rest {
        ['を' | 'が' | 'は' | 'の' | 'に' | 'で' | 'と' | 'も' | 'へ' | 'や' | 'だ' | 'よ'
        | 'ね', ..] => true,
        ['か', 'ら', ..] | ['ま', 'で' | 'す' | 'し' | 'せ', ..] | ['な', 'ら', ..] => {
            true
        }
        ['さ', 'ん' | 'ま', ..] => true,
        ['か', n, ..] => !('ぁ'..='ゖ').contains(n),
        ['か'] => true,
        _ => false,
    }
}

fn bare(s: &str) -> String {
    let t = j::nfc(s);
    let t = t.trim_start_matches(char::is_whitespace);
    let end = |c: char| c.is_whitespace() || "。．.!！।、,".contains(c);
    t.trim_end_matches(end).to_lowercase().replace('?', "？")
}

fn has(tgt: &str, output: &str, word: &str) -> bool {
    if tgt == "ja" {
        return output.replace(' ', "").contains(&word.replace(' ', ""));
    }
    if output.contains(word) || tgt == "ne" && crate::check::contains_term_loose(output, word) {
        return true;
    }
    let apart = |c: char| c.is_ascii_punctuation() || c == '।';
    let padded = format!(" {} ", output.replace(apart, " "));
    let parts: Vec<&str> = word.split(' ').collect();
    let there = |p: &&&str| {
        if tgt == "vi" {
            return padded.contains(&format!(" {p} "));
        }
        let n = p.chars().count();
        let stem: String = p.chars().take(if n > 4 { n - 2 } else { n }).collect();
        padded.contains(&format!(" {stem}"))
    };
    let n = parts.iter().filter(there).count();
    if tgt == "vi" {
        n * 3 >= parts.len() * 2
    } else {
        n == parts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UserGlossaryTest.java's made-up rows
    const TABLE: &str = "#!jane my-words\n# my words\n\
        ひだまりの間\tひだまりのま\tहिदामारी कोठा\tphòng Hidamari\n\
        朝の会\tあさのかい\tबिहानको भेला\thọp sáng\n\
        会\t\tसभा\tcuộc họp\n\
        レク\t\tमनोरञ्जन कार्यक्रम\tgiờ giải trí\n\
        離床\tりしょう\tओछ्यानबाट उठाउने\trời giường\n\
        家族会\t\t\tbuổi họp gia đình\n\
        申し送りを始めます\t\tरिपोर्ट सुरु गर्छौं\tBắt đầu bàn giao ca\n\
        個浴\tこよく\n\
        朝の会\t\tअर्को\tkhác\n\
        बिहान\t\t朝\t\n昼\t\tnoon\t\n夜\tよる\t\tよる\nだけ\n\n";

    fn table() -> WordTable {
        WordTable::parse([TABLE])
    }

    /// UserGlossary.first writes the user's row as a hint, also when the glossary holds the same pair as a term to keep.
    #[test]
    fn own_row_is_a_hint_for_the_app_too() {
        assert!(give("given_my_words", Some(&format!("own-row\n{TABLE}"))));
        let fields = [
            "own-row",
            "ja",
            "ne",
            "レクです",
            "レク",
            "मनोरञ्जन कार्यक्रम",
            "1",
            "薬",
            "औषधि",
            "1",
        ];
        let out = crate::parity::run("my_first", &fields);
        assert_eq!(
            out.as_deref(),
            Some("レク\tमनोरञ्जन कार्यक्रम\t\n薬\tऔषधि\t1\n")
        );
    }

    fn hints(src: &str, tgt: &str, text: &str, others: &[(&str, &str)]) -> String {
        let term = |&(s, t): &(&str, &str)| Term {
            source: s.into(),
            target: t.into(),
        };
        let terms = others.iter().map(term).collect();
        let all = table().first(src, tgt, text, terms);
        all.iter()
            .map(|t| format!("{}={};", t.source, t.target))
            .collect()
    }

    #[test]
    fn rows_are_found_in_every_direction() {
        for (src, tgt, text, want) in [
            ("ja", "ne", "朝の会は10時からです。", "朝の会=बिहानको भेला;"),
            ("ja", "vi", "朝の会は10時からです。", "朝の会=họp sáng;"),
            ("ne", "ja", "बिहानको भेला कति बजे छ?", "बिहानको भेला=朝の会;"),
            ("ne", "ja", "बिहानको भेलामा आउनुहोस्।", "बिहानको भेला=朝の会;"),
            (
                "vi",
                "ja",
                "Họp sáng bắt đầu lúc mấy giờ ạ?",
                "Họp sáng=朝の会;",
            ),
            (
                "ja",
                "ne",
                "レクはひだまりの間でします。",
                "ひだまりの間=हिदामारी कोठा;レク=मनोरञ्जन कार्यक्रम;",
            ),
            ("ja", "ne", "家族会は日曜です。", ""),
            ("ja", "ne", "個浴の日です。", ""),
            ("ne", "vi", "बिहानको भेला", "बिहानको भेला=họp sáng;"),
            // other words
            ("ja", "ne", "レクサスで来ました。", ""),
            ("ja", "ne", "会社に電話します。", ""),
            ("ja", "ne", "会は中止です。", "会=सभा;"),
            ("vi", "ja", "Tôi thấy rời giường1.", ""),
            // as in Java, which sees half of 𠮷
            ("vi", "ja", "𠮷họp sáng.", "họp sáng=朝の会;"),
        ] {
            assert_eq!(hints(src, tgt, text, &[]), want, "{text}");
        }
        // over the other hints for the same words
        let others = [("離床", "अर्को"), ("離床し", "अर्को"), ("車椅子", "ह्वीलचेयर")];
        assert_eq!(
            hints("ja", "ne", "離床して車椅子に移ります。", &others),
            "離床=ओछ्यानबाट उठाउने;車椅子=ह्वीलचेयर;"
        );
    }

    #[test]
    fn a_text_that_is_a_row_has_its_translation() {
        let t = table();
        let whole = |s, d, text| t.whole(s, d, text);
        assert_eq!(
            whole("ja", "ne", "申し送りを始めます。"),
            Some("रिपोर्ट सुरु गर्छौं")
        );
        assert_eq!(
            whole("ja", "vi", "申し送りを始めます"),
            Some("Bắt đầu bàn giao ca")
        );
        assert_eq!(
            whole("vi", "ja", "bắt đầu bàn giao ca."),
            Some("申し送りを始めます")
        );
        for other in [
            "申し送りを始めますか？",
            "申し送りを始めます？",
            "申し送りを始めません。",
            "家族会",
        ] {
            assert_eq!(whole("ja", "ne", other), None, "{other}");
        }
    }

    #[test]
    fn a_chosen_word_that_is_not_there_is_counted() {
        for (src, tgt, text, out, n) in [
            ("ja", "ne", "朝の会は10時です。", "बिहानको भेला १० बजे छ।", 0),
            (
                "ja",
                "ne",
                "離床は必要ありません。",
                "ओछ्यानबाट उठाउनु पर्दैन।",
                0,
            ),
            (
                "ja",
                "vi",
                "家族会は必要ありません。",
                "Không cần họp gia đình.",
                0,
            ),
            ("ja", "vi", "家族会は必要ありません。", "Không cần đâu.", 1),
            (
                "ja",
                "ne",
                "レクと朝の会があります。",
                "मनोरञ्जन कार्यक्रम र बैठक छ।",
                1,
            ),
            ("vi", "ja", "Họp sáng bắt đầu.", "朝礼が始まります。", 1),
            ("ja", "ne", "お茶をください。", "चिया दिनुहोस्।", 0),
        ] {
            assert_eq!(table().missing(src, tgt, text, out), n, "{text}");
        }
    }

    /// The same sentences as UserGlossaryTest.java: a short kana word is not part of another word.
    #[test]
    fn short_kana_words_stand_alone() {
        let t = WordTable::parse([
            "#!jane my-words\nはな\t\tनाक\t\nかゆ\t\tजाउलो\t\nたん\t\tखकार\t\nはし\t\tचपस्टिक\t\n",
        ]);
        for (text, n) in [
            ("手をはなしてください。", 0),
            ("はなをかんでください。", 1),
            ("背中がかゆいです。", 0),
            ("お昼は、かゆです。", 1),
            ("たんすの上です。", 0),
            ("たんが出ます。", 1),
            ("おはなし、いいですか。", 0),
            ("廊下をはしらないで。", 0),
        ] {
            assert_eq!(t.first("ja", "ne", text, vec![]).len(), n, "{text}");
        }
    }

    #[test]
    fn the_first_rows_are_for_the_recognition() {
        let t = table();
        let ja: Vec<String> = t.japanese().collect();
        assert_eq!((t.rows.len(), ja.len()), (8, 7)); // not 会
        assert_eq!(ja[0], "ひだまりの間");
        assert!(t.readings().contains("個浴\tこよく\n"));
        assert!(!t.readings().contains("家族会"));
        // the first file counts
        let two = WordTable::parse(["\u{FEFF}#!jane my-words\nレク\t\tखेल\n", TABLE]);
        assert_eq!(two.whole("ja", "ne", "レク"), Some("खेल"));
        assert_eq!(two.rows.len(), 8);
        assert!(WordTable::default().whole("ja", "ne", "").is_none());
    }
}
