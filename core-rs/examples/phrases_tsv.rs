//! Keys, phrase-book answers and examples for each input line, to compare with the
//! Android app's PhraseBook / ExampleBank / ViPhrases:
//! `phrases_tsv <phrases.tsv> <ja-vi.tsv> <inputs.tsv> <out.tsv>`.
//! Input lines: `ja|ne TAB text`. Output: src, text, key, the answer (or -), up to
//! 3 examples at 0.3 (`source ⇒ translation`, joined by ‖), the Vietnamese answer
//! for Japanese (or -). The first line has the counts of the files read.
use magi_core::phrases::{key_ja, key_ne, PhraseBook, ViPhrases};
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("usage: phrases_tsv <phrases.tsv> <ja-vi.tsv> <inputs.tsv> <out.tsv>");
        std::process::exit(2);
    }
    let read = |p: &str| std::fs::read_to_string(p).expect("read");
    let (book, parsed) = PhraseBook::from_text(&read(&a[1]));
    let vi = ViPhrases::load(&read(&a[2]));
    let ex = book.examples();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[4]).expect("create"));
    writeln!(
        out,
        "#parsed\t{}\t{}\t{}\t{}\t{}\t{}",
        parsed.entries.len(),
        parsed.rejected,
        parsed.duplicates,
        book.len(),
        vi.len(),
        ex.len()
    )
    .expect("write");
    for line in read(&a[3]).split('\n') {
        let Some((src, text)) = line.split_once('\t') else {
            continue;
        };
        let ja = src == "ja";
        let key = if ja { key_ja(text) } else { key_ne(text) };
        let hit = if ja {
            book.lookup_ja_ne(text)
        } else {
            book.lookup_ne_ja(text)
        };
        let exs: Vec<String> = ex
            .similar(text, src, 3, 0.3, true)
            .into_iter()
            .map(|(s, t)| format!("{s} \u{21d2} {t}"))
            .collect();
        let v = if ja { vi.lookup_ja_vi(text) } else { None };
        let dash = |s: Option<&str>| s.unwrap_or("-").to_string();
        writeln!(
            out,
            "{src}\t{text}\t{key}\t{}\t{}\t{}",
            dash(hit.as_deref()),
            if exs.is_empty() {
                "-".to_string()
            } else {
                exs.join("\u{2016}")
            },
            dash(v.as_deref())
        )
        .expect("write");
    }
}
