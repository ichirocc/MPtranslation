//! The user's own words: small text files in %LOCALAPPDATA%\MagiTranslator\words, on this PC
//! only, in the formats magi_core reads (magi_load_words). The window (ui/words.rs) changes a
//! line at a time; comments and lines it does not know stay as they are.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    crate::settings::app_data_dir().join("words")
}

/// One file.
pub struct List {
    pub file: &'static str,
    pub title: &'static str,
    /// what the two boxes hold; one box without the second
    pub left: &'static str,
    pub right: Option<&'static str>,
    pub hint: &'static str,
}

pub const NAMES: usize = 0;
pub const HEARD: usize = 1;
const NE_JA: usize = 4;
const NE_PHRASES: usize = 5;

pub const LISTS: [List; 7] = [
    List {
        file: "care_lexicon_ja.txt",
        title: "聞き取り：名前・よく使う言葉",
        left: "名前や言葉（例：古田）",
        right: None,
        hint: "この言葉を、似た音の介護の用語に直しません。「聞き取った日本語を前後の話から直す」が入のときは、この言葉を選びやすくします。",
    },
    List {
        file: "asr_replace.tsv",
        title: "聞き取り：聞きまちがいを直す",
        left: "聞きまちがい（例：かみいな）",
        right: Some("正しい言葉（例：上伊那）"),
        hint: "聞き取った日本語にこの言葉が出たら、いつも置きかえます。ほかの文でも使う短い言葉は入れないでください。",
    },
    List {
        file: "glossary_ja_ne.tsv",
        title: "用語：日本語 → ネパール語",
        left: "日本語",
        right: Some("ネパール語"),
        hint: "文の中にこの日本語があるとき、この訳を使うように頼みます。",
    },
    List {
        file: "glossary_ja_vi.tsv",
        title: "用語：日本語 → ベトナム語",
        left: "日本語",
        right: Some("ベトナム語"),
        hint: "文の中にこの日本語があるとき、この訳を使うように頼みます。",
    },
    List {
        file: "glossary_ne_ja.tsv",
        title: "用語：ネパール語 → 日本語",
        left: "ネパール語",
        right: Some("日本語"),
        hint: "文の中にこのネパール語があるとき、この訳を使うように頼みます。",
    },
    List {
        file: "phrases.tsv",
        title: "決まった文：日本語とネパール語",
        left: "日本語の文",
        right: Some("ネパール語の文"),
        hint: "この文と同じ文は、いつもこの訳にします。逆の向きにも使います。",
    },
    List {
        file: "phrases_ja_vi.tsv",
        title: "決まった文：日本語 → ベトナム語",
        left: "日本語の文",
        right: Some("ベトナム語の文"),
        hint: "この文と同じ文は、いつもこの訳にします。",
    },
];

const MAX_CHARS: usize = 400;
/// as many as magi_core reads of the shortest list that has a limit
fn most(list: usize) -> usize {
    match list {
        HEARD => 500,
        _ => 2000,
    }
}

/// One file as it is, line by line.
pub struct Book {
    list: usize,
    path: PathBuf,
    lines: Vec<String>,
}

/// One word or sentence: the line it stands in, and its two sides.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub line: usize,
    pub left: String,
    pub right: String,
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
        Ok(Book {
            list,
            path,
            lines: text.lines().map(str::to_string).collect(),
        })
    }

    pub fn rows(&self) -> Vec<Row> {
        let two = LISTS[self.list].right.is_some();
        let row = |(line, l): (usize, &String)| {
            if l.trim().is_empty() || l.starts_with('#') {
                return None;
            }
            let mut p = l.split('\t');
            let left = p.next()?.trim().to_string();
            let right = p.next().unwrap_or("").trim().to_string();
            (!left.is_empty() && !(two && right.is_empty())).then_some(Row { line, left, right })
        };
        self.lines.iter().enumerate().filter_map(row).collect()
    }

    /// Puts the words into the line `at`, or a new one; returns its line. The error is a line
    /// for the user, and nothing was changed then.
    pub fn put(&mut self, at: Option<usize>, left: &str, right: &str) -> Result<usize, String> {
        let (left, right) = (tidy(left), tidy(right));
        self.check(at, &left, &right)?;
        let mut line = left;
        if LISTS[self.list].right.is_some() {
            line = format!("{line}\t{right}");
            // what else stands in the line (ja>ne) stays
            let old = at.and_then(|i| self.lines.get(i));
            if let Some(more) = old.and_then(|l| l.splitn(3, '\t').nth(2)) {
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

    fn check(&self, at: Option<usize>, left: &str, right: &str) -> Result<(), String> {
        let l = &LISTS[self.list];
        let name = |t: &'static str| t.split('（').next().unwrap_or(t);
        if left.is_empty() {
            return Err(format!("「{}」を入れてください", name(l.left)));
        }
        if let Some(r) = l.right.filter(|_| right.is_empty()) {
            return Err(format!("「{}」を入れてください", name(r)));
        }
        if left.chars().count() > MAX_CHARS || right.chars().count() > MAX_CHARS {
            return Err(format!("長すぎます（{MAX_CHARS}文字まで）"));
        }
        if left.starts_with('#') || left.contains("<|") || right.contains("<|") {
            return Err("「#」で始まる言葉と「<|」は使えません".into());
        }
        // one letter is also inside other words (錠 in 施錠)
        if self.list < NE_PHRASES && left.chars().count() < 2 {
            return Err("1文字だけの言葉は、ほかの言葉の中にも出るので入れられません".into());
        }
        if self.list == HEARD && left == right {
            return Err("左と右が同じです".into());
        }
        let nepali = |t: &str| t.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c));
        let sides = match self.list {
            NE_JA => nepali(left) && !nepali(right),
            2 | NE_PHRASES => !nepali(left) && nepali(right),
            _ => true,
        };
        if !sides {
            return Err(
                "ネパール語はネパール語の文字で、日本語と逆にならないように入れてください".into(),
            );
        }
        let rows = self.rows();
        if rows.iter().any(|r| r.left == left && Some(r.line) != at) {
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
        assert_eq!(b.put(None, " かみいな ", "上伊那\t"), Ok(0));
        assert_eq!(b.put(None, "ふるた", "古田"), Ok(1));
        assert!(b.put(None, "ふるた", "吉田").is_err());
        assert_eq!(b.put(Some(1), "ふるた", "吉田"), Ok(1));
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
        b.put(Some(rows[0].line), "おはようございます", "शुभ प्रभात")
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

    #[test]
    fn what_cannot_be_used_is_refused() {
        let d = folder("bad");
        let no = |list: usize, l: &str, r: &str| {
            let mut b = Book::open(&d, list).unwrap();
            assert!(b.put(None, l, r).is_err(), "{l} {r}");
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
        b.put(None, "古田", "x").unwrap();
        let text = fs::read_to_string(d.join("care_lexicon_ja.txt")).unwrap();
        assert_eq!(text, "古田\n");
        let _ = fs::remove_dir_all(&d);
    }
}
