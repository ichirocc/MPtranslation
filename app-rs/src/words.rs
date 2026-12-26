//! The user's own words: small text files in %LOCALAPPDATA%\MagiTranslator\words, on this PC
//! only, in the formats magi_core reads (magi_load_words). The window (ui/words.rs) changes a
//! line at a time; comments and lines it does not know stay as they are.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub fn dir() -> PathBuf {
    crate::settings::app_data_dir().join("words")
}

/// One file.
pub struct List {
    pub file: &'static str,
    pub title: &'static str,
    /// what the boxes hold
    pub cells: &'static [&'static str],
    pub hint: &'static str,
}

pub const NAMES: usize = 0;
pub const HEARD: usize = 1;
const JA_NE: usize = 2;
const NE_JA: usize = 4;
const NE_PHRASES: usize = 5;
/// the word table of the Android app (magi_core::word_table)
pub const TABLE: usize = 7;
const TABLE_HEAD: &str = "#!jane my-words";

/// The word table is used (settings.rs keeps it).
pub static TABLE_ON: AtomicBool = AtomicBool::new(true);

pub const LISTS: [List; 8] = [
    List {
        file: "care_lexicon_ja.txt",
        title: "聞き取り：名前・よく使う言葉",
        cells: &["名前や言葉（例：古田）"],
        hint: "この言葉を、似た音の介護の用語に直しません。「聞き取った日本語を前後の話から直す」が入のときは、この言葉を選びやすくします。",
    },
    List {
        file: "asr_replace.tsv",
        title: "聞き取り：聞きまちがいを直す",
        cells: &["聞きまちがい（例：かみいな）", "正しい言葉（例：上伊那）"],
        hint: "聞き取った日本語にこの言葉が出たら、いつも置きかえます。ほかの文でも使う短い言葉は入れないでください。",
    },
    List {
        file: "glossary_ja_ne.tsv",
        title: "用語：日本語 → ネパール語",
        cells: &["日本語", "ネパール語"],
        hint: "文の中にこの日本語があるとき、この訳を使うように頼みます。",
    },
    List {
        file: "glossary_ja_vi.tsv",
        title: "用語：日本語 → ベトナム語",
        cells: &["日本語", "ベトナム語"],
        hint: "文の中にこの日本語があるとき、この訳を使うように頼みます。",
    },
    List {
        file: "glossary_ne_ja.tsv",
        title: "用語：ネパール語 → 日本語",
        cells: &["ネパール語", "日本語"],
        hint: "文の中にこのネパール語があるとき、この訳を使うように頼みます。",
    },
    List {
        file: "phrases.tsv",
        title: "決まった文：日本語とネパール語",
        cells: &["日本語の文", "ネパール語の文"],
        hint: "この文と同じ文は、いつもこの訳にします。逆の向きにも使います。",
    },
    List {
        file: "phrases_ja_vi.tsv",
        title: "決まった文：日本語 → ベトナム語",
        cells: &["日本語の文", "ベトナム語の文"],
        hint: "この文と同じ文は、いつもこの訳にします。",
    },
    List {
        file: magi_core::word_table::FILE,
        title: "用語集：どの向きでも使う",
        cells: &[
            "日本語（例：朝の会）",
            "読み（かな、空でよい）",
            "ネパール語（空でよい）",
            "ベトナム語（空でよい）",
        ],
        hint: "日本語とネパール語・ベトナム語の、どちらへ訳すときも使い、ほかの用語より優先します。文がこの言葉だけなら、いつもこの訳にします。",
    },
];

const MAX_CHARS: usize = 400;
/// as many as magi_core reads of the list
fn most(list: usize) -> usize {
    match list {
        NAMES => 2000,
        HEARD => 500,
        _ => 50_000,
    }
}

/// What the first line of the Android app's file for the same list says (UserDictionary.java
/// there); none for a list that app does not have.
fn mark(list: usize) -> Option<&'static str> {
    Some(match list {
        NAMES => "asr-priority",
        JA_NE => "ja-ne-terms",
        NE_JA => "ne-ja-terms",
        NE_PHRASES => "phrases",
        TABLE => "my-words",
        _ => return None,
    })
}

/// A file from the Android app.
#[derive(Debug)]
pub enum Shared {
    Words(Incoming),
    /// what a model has learned (LoRA, .gguf)
    Learned,
}

/// Its words; only how many are shown, never logged.
#[derive(Debug)]
pub struct Incoming {
    pub list: usize,
    lines: Vec<String>,
    /// lines that cannot be used
    refused: usize,
    /// lines that say the same again
    repeated: usize,
}

/// What became of the words of a file.
#[derive(Debug, PartialEq)]
pub struct Merged {
    pub added: usize,
    pub replaced: usize,
    /// there with other words, and left so
    pub kept: usize,
    pub refused: usize,
    pub repeated: usize,
}

impl Merged {
    pub fn say(&self) -> String {
        let mut t = format!("{}件足しました", self.added);
        for (n, what) in [
            (self.replaced, "置きかえ"),
            (self.kept, "今のまま"),
            (self.repeated, "重複"),
            (self.refused, "入れられない行"),
        ] {
            if n > 0 {
                t += &format!("、{what} {n}件");
            }
        }
        t
    }
}

/// The error is a line for the user.
pub fn read_shared(path: &Path) -> Result<Shared, String> {
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    let bad = |e: io::Error| {
        crate::settings::log(&format!("shared file not read: {e}"));
        "ファイルを読めませんでした".to_string()
    };
    let mut f = fs::File::open(path).map_err(bad)?;
    let mut bytes = Vec::new();
    f.by_ref().take(4).read_to_end(&mut bytes).map_err(bad)?;
    if bytes == b"GGUF" {
        return Ok(Shared::Learned);
    }
    f.take(MAX_BYTES).read_to_end(&mut bytes).map_err(bad)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("ファイルが大きすぎます（8 MBまで）".into());
    }
    let text = String::from_utf8(bytes).unwrap_or_default();
    let mut lines = text.trim_start_matches('\u{FEFF}').lines();
    let first = lines.next().unwrap_or("").trim();
    let kind = first.strip_prefix("#!jane ").map(str::trim);
    let Some(list) = (0..LISTS.len()).find(|&l| kind.is_some() && mark(l) == kind) else {
        return Err(
            "スマホ版の辞書ファイル（1行目が「#!jane」）か、学習データではありません".into(),
        );
    };
    let mut new = Incoming {
        list,
        lines: Vec::new(),
        refused: 0,
        repeated: 0,
    };
    let mut seen = HashSet::new();
    for l in lines.filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        match shared_line(list, l) {
            None => new.refused += 1,
            Some(l) if seen.insert(key(&l)) => new.lines.push(l),
            Some(_) => new.repeated += 1,
        }
    }
    Ok(Shared::Words(new))
}

/// A line of the Android app's file as it stands in ours.
fn shared_line(list: usize, line: &str) -> Option<String> {
    let c: Vec<&str> = line.split('\t').collect();
    if list == TABLE {
        let r = magi_core::word_table::Row::parse(line)?;
        let cells = [r.ja, r.reading, r.ne, r.vi];
        return usable(list, &cells).is_ok().then(|| cells.join("\t"));
    }
    let left = tidy(c[0]);
    if LISTS[list].cells.len() == 1 {
        // what follows a tab is a note
        let cells = [left];
        return usable(list, &cells).is_ok().then(|| cells.concat());
    }
    let right = tidy(c.get(1)?);
    let cells = [left, right];
    usable(list, &cells).ok()?;
    let [left, right] = cells;
    match c.get(2).map_or("", |f| f.trim()) {
        _ if c.len() > 3 => None,
        "" => Some(format!("{left}\t{right}")),
        way @ ("ja>ne" | "ja>ne=" | "ne>ja") if list == NE_PHRASES => {
            Some(format!("{left}\t{right}\t{way}"))
        }
        _ => None,
    }
}

/// Two lines with the same key say how to translate the same words. A line for Nepali to
/// Japanese only goes by its Nepali: its Japanese may stand in another line too.
fn key(line: &str) -> (bool, String) {
    let c: Vec<&str> = line.split('\t').map(str::trim).collect();
    let back = c.get(2) == Some(&"ne>ja");
    (back, c[usize::from(back)].to_string())
}

/// The parts of a line that count.
fn parts(line: &str) -> Vec<&str> {
    let mut c: Vec<&str> = line.split('\t').map(str::trim).collect();
    while c.last() == Some(&"") {
        c.pop();
    }
    c
}

/// One file as it is, line by line.
pub struct Book {
    list: usize,
    path: PathBuf,
    lines: Vec<String>,
}

/// One word or sentence: the line it stands in, and what is in its boxes.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub line: usize,
    pub cells: Vec<String>,
}

impl Row {
    /// Its two sides in the list.
    pub fn sides(&self) -> (String, String) {
        let some =
            |c: &[String]| -> Vec<String> { c.iter().filter(|c| !c.is_empty()).cloned().collect() };
        match &self.cells[..] {
            [ja, reading, both @ ..] if !both.is_empty() => {
                let left = if reading.is_empty() {
                    ja.clone()
                } else {
                    format!("{ja}（{reading}）")
                };
                (left, some(both).join(" ・ "))
            }
            c => (c[0].clone(), some(&c[1..]).concat()),
        }
    }
}

impl Book {
    /// A missing file is an empty list; one that cannot be read is an error (it must not be
    /// written over).
    pub fn open(dir: &Path, list: usize) -> io::Result<Book> {
        let path = dir.join(LISTS[list].file);
        let text = match fs::read(&path) {
            Ok(b) => String::from_utf8(b).map_err(io::Error::other)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let text = text.trim_start_matches('\u{FEFF}');
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        if list == TABLE && lines.is_empty() {
            // the phone reads the file itself, too
            lines.push(TABLE_HEAD.into());
        }
        Ok(Book { list, path, lines })
    }

    pub fn rows(&self) -> Vec<Row> {
        let n = LISTS[self.list].cells.len();
        let row = |(line, l): (usize, &String)| {
            if l.trim().is_empty() || l.starts_with('#') {
                return None;
            }
            let p = l.split('\t').map(|c| c.trim().to_string());
            let mut cells: Vec<String> = p.take(n).collect();
            cells.resize(n, String::new());
            let good = if self.list == TABLE {
                magi_core::word_table::Row::parse(l).is_some()
            } else {
                cells.iter().all(|c| !c.is_empty())
            };
            good.then_some(Row { line, cells })
        };
        self.lines.iter().enumerate().filter_map(row).collect()
    }

    /// Puts the words into the line `at`, or a new one; returns its line. The error is a line
    /// for the user, and nothing was changed then.
    pub fn put(&mut self, at: Option<usize>, cells: &[&str]) -> Result<usize, String> {
        let n = LISTS[self.list].cells.len();
        let cells: Vec<String> = cells.iter().take(n).map(|c| tidy(c)).collect();
        self.check(at, &cells)?;
        let mut line = cells.join("\t");
        if n > 1 {
            // what else stands in the line (ja>ne) stays
            let old = at.and_then(|i| self.lines.get(i));
            if let Some(more) = old.and_then(|l| l.splitn(n + 1, '\t').nth(n)) {
                line = format!("{line}\t{more}");
            }
        }
        let before = self.lines.clone();
        let i = match at.filter(|&i| i < self.lines.len()) {
            Some(i) => {
                self.lines[i] = line;
                i
            }
            None => {
                self.lines.push(line);
                self.lines.len() - 1
            }
        };
        self.save(before)?;
        Ok(i)
    }

    pub fn remove(&mut self, at: usize) -> Result<(), String> {
        let before = self.lines.clone();
        if at < self.lines.len() {
            self.lines.remove(at);
        }
        self.save(before)
    }

    /// Where a word of `new` stands already, with something else beside it.
    pub fn clashes(&self, new: &Incoming) -> usize {
        let at = self.keys();
        let other = |l: &&String| {
            at.get(&key(l))
                .is_some_and(|&i| parts(&self.lines[i]) != parts(l))
        };
        new.lines.iter().filter(other).count()
    }

    fn keys(&self) -> HashMap<(bool, String), usize> {
        let rows = self.rows();
        // the first one counts, as in magi_core
        let rows = rows.iter().rev();
        rows.map(|r| (key(&self.lines[r.line]), r.line)).collect()
    }

    /// Adds the words of a file. Where a word stands already, `replace` says which one stays.
    pub fn merge(&mut self, new: &Incoming, replace: bool) -> Result<Merged, String> {
        let before = self.lines.clone();
        let at = self.keys();
        let mut room = most(self.list).saturating_sub(self.rows().len());
        let mut m = Merged {
            added: 0,
            replaced: 0,
            kept: 0,
            refused: new.refused,
            repeated: new.repeated,
        };
        for l in &new.lines {
            match at.get(&key(l)) {
                Some(&i) if parts(&self.lines[i]) == parts(l) => m.repeated += 1,
                Some(&i) if replace => {
                    self.lines[i] = l.clone();
                    m.replaced += 1;
                }
                Some(_) => m.kept += 1,
                None if room == 0 => m.refused += 1,
                None => {
                    self.lines.push(l.clone());
                    room -= 1;
                    m.added += 1;
                }
            }
        }
        if m.added + m.replaced > 0 {
            self.save(before)?;
        }
        Ok(m)
    }

    /// Whether the Android app has this list too.
    pub fn can_share(&self) -> bool {
        mark(self.list).is_some()
    }

    /// The list as the Android app reads it.
    pub fn shared(&self) -> Option<String> {
        let mut t = format!("#!jane {}\n", mark(self.list)?);
        for r in self.rows() {
            t += &r.cells.join("\t");
            if self.list == NE_PHRASES {
                match parts(&self.lines[r.line]).get(2) {
                    // versions before magi.453 do not know "ja>ne="
                    Some(&("ja>ne" | "ja>ne=")) => t += "\tja>ne",
                    Some(&"ne>ja") => t += "\tne>ja",
                    _ => {}
                }
            }
            t.push('\n');
        }
        Some(t)
    }

    fn check(&self, at: Option<usize>, cells: &[String]) -> Result<(), String> {
        usable(self.list, cells)?;
        let rows = self.rows();
        if rows
            .iter()
            .any(|r| r.cells[0] == cells[0] && Some(r.line) != at)
        {
            return Err("同じ言葉がもうあります。一覧で選んで直してください".into());
        }
        if at.is_none() && rows.len() >= most(self.list) {
            return Err(format!("{}件までです", most(self.list)));
        }
        Ok(())
    }
    /// Written to a temporary file and moved over the old one; on an error the list goes back
    /// to `before`.
    fn save(&mut self, before: Vec<String>) -> Result<(), String> {
        let r = (|| {
            if let Some(d) = self.path.parent() {
                fs::create_dir_all(d)?;
            }
            let tmp = self.path.with_extension("tmp");
            let mut text = self.lines.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            fs::write(&tmp, text)?;
            fs::rename(&tmp, &self.path)
        })();
        r.map_err(|e: io::Error| {
            self.lines = before;
            // no words in the log, only what went wrong
            crate::settings::log(&format!("{} not written: {e}", LISTS[self.list].file));
            "保存できませんでした".to_string()
        })
    }
}

/// Whether the engine can use these words; the error is a line for the user.
fn usable(list: usize, cells: &[String]) -> Result<(), String> {
    let left = cells[0].as_str();
    let right = cells.get(1).map_or("", String::as_str);
    let l = &LISTS[list];
    let name = |t: &'static str| t.split('（').next().unwrap_or(t);
    if left.is_empty() {
        return Err(format!("「{}」を入れてください", name(l.cells[0])));
    }
    if list != TABLE && l.cells.len() > 1 && right.is_empty() {
        return Err(format!("「{}」を入れてください", name(l.cells[1])));
    }
    if cells.iter().any(|c| c.chars().count() > MAX_CHARS) {
        return Err(format!("長すぎます（{MAX_CHARS}文字まで）"));
    }
    if left.starts_with('#') || cells.iter().any(|c| c.contains("<|")) {
        return Err("「#」で始まる言葉と「<|」は使えません".into());
    }
    if list == TABLE {
        if cells[1..].iter().all(String::is_empty) {
            return Err("読み、ネパール語、ベトナム語のどれかを入れてください".into());
        }
        // the engine's own reading of a line
        return match magi_core::word_table::Row::parse(&cells.join("\t")) {
            Some(_) => Ok(()),
            None => Err(table_fault(cells).into()),
        };
    }
    // one letter is also inside other words (錠 in 施錠)
    if list < NE_PHRASES && left.chars().count() < 2 {
        return Err("1文字だけの言葉は、ほかの言葉の中にも出るので入れられません".into());
    }
    if list == HEARD && left == right {
        return Err("左と右が同じです".into());
    }
    let nepali = |t: &str| t.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c));
    let sides = match list {
        NE_JA => nepali(left) && !nepali(right),
        JA_NE | NE_PHRASES => !nepali(left) && nepali(right),
        _ => true,
    };
    if !sides {
        return Err(
            "ネパール語はネパール語の文字で、日本語と逆にならないように入れてください".into(),
        );
    }
    Ok(())
}

/// Which box of the table keeps the engine from reading the line.
fn table_fault(cells: &[String]) -> &'static str {
    let nepali = |c: char| ('\u{0900}'..='\u{097F}').contains(&c);
    let kana = |c: char| ('\u{3040}'..='\u{30FF}').contains(&c);
    let of = |i: usize| cells.get(i).map_or("", String::as_str);
    if of(0).contains(nepali) {
        "「日本語」にネパール語の文字が入っています"
    } else if !of(1).chars().all(|c| c == ' ' || kana(c)) {
        "「読み」は、ひらがなかカタカナで入れてください"
    } else if !of(2).is_empty() && !of(2).contains(nepali) {
        "「ネパール語」は、ネパール語の文字で入れてください"
    } else if of(3).contains(nepali) || of(3).contains(kana) {
        "「ベトナム語」に、ほかの言葉の文字が入っています"
    } else {
        "使えない文字が入っています"
    }
}

/// One line without tabs.
fn tidy(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How many words there are in all lists.
pub fn count(dir: &Path) -> usize {
    let of = |i| Book::open(dir, i).map_or(0, |b| b.rows().len());
    (0..LISTS.len()).map(of).sum()
}

/// Deletes the lists; the names of those that are still there.
pub fn delete_all(dir: &Path) -> Vec<&'static str> {
    let gone = |f: &str| {
        let p = dir.join(f);
        let _ = fs::remove_file(p.with_extension("tmp"));
        fs::remove_file(&p).is_ok() || !p.exists()
    };
    let left = LISTS.iter().map(|l| l.file).filter(|f| !gone(f)).collect();
    let _ = fs::remove_dir(dir); // only when nothing else is in it
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("magi_words_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn words_are_added_changed_and_removed() {
        let d = folder("edit");
        let mut b = Book::open(&d, HEARD).unwrap();
        assert!(b.rows().is_empty());
        assert_eq!(b.put(None, &[" かみいな ", "上伊那\t"]), Ok(0));
        assert_eq!(b.put(None, &["ふるた", "古田"]), Ok(1));
        assert!(b.put(None, &["ふるた", "吉田"]).is_err());
        assert_eq!(b.put(Some(1), &["ふるた", "吉田"]), Ok(1));
        b.remove(0).unwrap();
        let text = fs::read_to_string(d.join("asr_replace.tsv")).unwrap();
        assert_eq!(text, "ふるた\t吉田\n");
        // the engine reads what was written
        let r = magi_core::replace::Replacements::parse(&text);
        assert_eq!(r.apply("ふるたさん"), "吉田さん");
        assert_eq!(count(&d), 1);
        assert!(delete_all(&d).is_empty() && !d.exists());
    }

    #[test]
    fn what_was_there_by_hand_stays() {
        let d = folder("hand");
        fs::create_dir_all(&d).unwrap();
        let p = d.join("phrases.tsv");
        fs::write(
            &p,
            "\u{FEFF}#!jane phrases\r\nおはよう\tशुभ प्रभात\tja>ne\r\nx\r\n",
        )
        .unwrap();
        let mut b = Book::open(&d, NE_PHRASES).unwrap();
        let rows = b.rows();
        assert_eq!(rows.len(), 1);
        b.put(Some(rows[0].line), &["おはようございます", "शुभ प्रभात"])
            .unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert_eq!(
            text,
            "#!jane phrases\nおはようございます\tशुभ प्रभात\tja>ne\nx\n"
        );
        // not text: an error, and the file is left alone
        fs::write(&p, [0xFF, 0xFE, 0x42]).unwrap();
        assert!(Book::open(&d, NE_PHRASES).is_err());
        fs::write(d.join("other.txt"), "x").unwrap();
        assert!(delete_all(&d).is_empty() && d.join("other.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }

    fn words_of(d: &Path, name: &str, text: &str) -> Result<Incoming, String> {
        fs::create_dir_all(d).unwrap();
        let p = d.join(name);
        fs::write(&p, text).unwrap();
        match read_shared(&p)? {
            Shared::Words(w) => Ok(w),
            Shared::Learned => panic!("words"),
        }
    }

    #[test]
    fn a_file_of_the_android_app_is_added() {
        let d = folder("shared");
        let text = "\u{FEFF}#!jane ja-ne-terms\r\n# note\r\n車椅子\tह्वीलचेयर\r\n申し送り\tजिम्मा\r\n\
                    車椅子\tकुर्सी\r\nह्वीलचेयर\t車椅子\r\n錠\tगोली\r\n入浴\tनुहाउने\tx\r\n入浴\r\n\r\n";
        let new = words_of(&d, "a.tsv", text).unwrap();
        assert_eq!((new.list, new.lines.len()), (JA_NE, 2));
        assert_eq!((new.refused, new.repeated), (4, 1));
        let mut b = Book::open(&d, JA_NE).unwrap();
        b.put(None, &["申し送り", "जिम्मा हस्तान्तरण"]).unwrap();
        assert_eq!(b.clashes(&new), 1);
        let m = b.merge(&new, false).unwrap();
        assert_eq!((m.added, m.replaced, m.kept), (1, 0, 1));
        assert_eq!(b.rows()[0].cells[1], "जिम्मा हस्तान्तरण");
        let m = b.merge(&new, true).unwrap();
        assert_eq!((m.added, m.replaced, m.repeated), (0, 1, 2));
        assert_eq!(
            m.say(),
            "0件足しました、置きかえ 1件、重複 2件、入れられない行 4件"
        );
        assert_eq!(b.clashes(&new), 0);
        // written, and the same again when it comes back
        let mut b = Book::open(&d, JA_NE).unwrap();
        let out = b.shared().unwrap();
        assert_eq!(
            out,
            "#!jane ja-ne-terms\n申し送り\tजिम्मा\n車椅子\tह्वीलचेयर\n"
        );
        let back = words_of(&d, "b.tsv", &out).unwrap();
        let m = b.merge(&back, true).unwrap();
        assert_eq!((m.added, m.replaced, m.repeated), (0, 0, 2));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn sentences_for_one_direction_stay_so() {
        let d = folder("ways");
        let text = "#!jane phrases\nおはよう\tशुभ प्रभात\nおはよう\tनमस्ते\tne>ja\n\
                    水です\tपानी हो\tja>ne=\nはい\tहो\tja>vi\n";
        let new = words_of(&d, "a.tsv", text).unwrap();
        assert_eq!((new.lines.len(), new.refused, new.repeated), (3, 1, 0));
        let mut b = Book::open(&d, NE_PHRASES).unwrap();
        assert_eq!(b.merge(&new, false).unwrap().added, 3);
        let kept = fs::read_to_string(d.join("phrases.tsv")).unwrap();
        assert!(kept.ends_with("水です\tपानी हो\tja>ne=\n"));
        assert!(b.shared().unwrap().ends_with("水です\tपानी हो\tja>ne\n"));
        let names = words_of(&d, "n.txt", "#!jane asr-priority\n古田\t利用者\n古田\n").unwrap();
        assert_eq!((names.list, names.repeated), (NAMES, 1));
        assert_eq!(names.lines, ["古田"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_word_table_is_the_phones() {
        let d = folder("table");
        for (cells, box_name) in [
            (["औषधि", "", "औषधि", ""], "日本語"),
            (["清拭", "清拭", "", ""], "読み"),
            (["清拭", "", "seisiki", ""], "ネパール語"),
            (["清拭", "", "", "せいしき"], "ベトナム語"),
        ] {
            let e = usable(TABLE, &cells.map(String::from)).unwrap_err();
            assert!(e.starts_with(&format!("「{box_name}」")), "{e}");
        }
        let mut b = Book::open(&d, TABLE).unwrap();
        assert!(b.rows().is_empty());
        b.put(None, &["朝の会", "あさのかい", "बिहानको भेला", "họp sáng"])
            .unwrap();
        b.put(None, &["会", "", "", "cuộc họp"]).unwrap();
        for bad in [
            ["昼", "", "", ""],
            ["昼", "ひる", "noon", ""],
            ["昼", "昼", "", ""],
            ["会", "かい", "", ""],
            ["", "ひる", "", ""],
        ] {
            assert!(b.put(None, &bad).is_err(), "{bad:?}");
        }
        let text = fs::read_to_string(d.join("my_words.tsv")).unwrap();
        assert_eq!(
            text,
            "#!jane my-words\n朝の会\tあさのかい\tबिहानको भेला\thọp sáng\n会\t\t\tcuộc họp\n"
        );
        assert_eq!(b.shared().unwrap(), text);
        let rows = b.rows();
        let side = |i: usize| rows[i].sides();
        assert_eq!(
            side(0),
            (
                "朝の会（あさのかい）".into(),
                "बिहानको भेला ・ họp sáng".into()
            )
        );
        assert_eq!(side(1), ("会".into(), "cuộc họp".into()));
        // the engine reads what was written
        let t = magi_core::word_table::WordTable::parse([text.as_str()]);
        assert_eq!(t.whole("vi", "ja", "Cuộc họp."), Some("会"));
        // and a file of the phone goes in
        let new = words_of(
            &d,
            "a.tsv",
            "#!jane my-words\n会\t\tसभा\tcuộc họp\n昼\tひる\nx\n",
        )
        .unwrap();
        assert_eq!((new.list, new.lines.len(), new.refused), (TABLE, 2, 1));
        assert_eq!(b.clashes(&new), 1);
        let m = b.merge(&new, true).unwrap();
        assert_eq!((m.added, m.replaced), (1, 1));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn other_files_are_not_taken() {
        let d = folder("other");
        for text in ["", "車椅子\tह्वीलचेयर\n", "#!jane other\n", "#!jane \n"]
        {
            assert!(words_of(&d, "a.tsv", text).is_err(), "{text}");
        }
        fs::write(d.join("a.gguf"), b"GGUF\x03\0\0\0").unwrap();
        assert!(matches!(
            read_shared(&d.join("a.gguf")),
            Ok(Shared::Learned)
        ));
        assert!(read_shared(&d.join("none")).is_err());
        for (list, there) in [(HEARD, false), (3, false), (NE_JA, true), (6, false)] {
            let b = Book::open(&d, list).unwrap();
            assert_eq!(b.can_share() && b.shared().is_some(), there);
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn what_cannot_be_used_is_refused() {
        let d = folder("bad");
        let no = |list: usize, l: &str, r: &str| {
            let mut b = Book::open(&d, list).unwrap();
            assert!(b.put(None, &[l, r]).is_err(), "{l} {r}");
        };
        no(NAMES, "", "");
        no(NAMES, "田", "");
        no(HEARD, "異常", "");
        no(HEARD, "異常", "異常");
        no(2, "錠", "गोली");
        no(2, "車椅子", "wheelchair");
        no(NE_JA, "車椅子", "ह्वीलचेयर");
        no(NE_PHRASES, "नमस्ते", "こんにちは");
        no(3, "#車椅子", "xe lăn");
        no(3, "車椅子", "<|plamo:tag|>");
        no(3, &"あ".repeat(401), "x");
        assert!(!d.exists());
        let mut b = Book::open(&d, NAMES).unwrap();
        b.put(None, &["古田", "x"]).unwrap();
        let text = fs::read_to_string(d.join("care_lexicon_ja.txt")).unwrap();
        assert_eq!(text, "古田\n");
        let _ = fs::remove_dir_all(&d);
    }
}
