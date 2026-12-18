//! Runs the translation checks over a TSV file and prints each line with the
//! issues found, in the format of `check/java_parity.tsv`, so a run can be
//! diffed against the Android app's TranslationValidator on the same lines.
//!
//!     check_tsv <in.tsv> <out.tsv>
//!
//! Input lines: direction (`ja-ne` or `ne-ja`) TAB source TAB translation;
//! `ja-ne+` lines add a fourth column of required terms separated by `|`,
//! and `term` lines (text TAB term) print whether the text has the term.
//! Lines are checked on every core; the output keeps the input order.
use std::io::Write;

use magi_core::check::{contains_term_loose, validate_ja_to_ne, validate_ne_to_ja};

fn check(line: &str) -> String {
    let c: Vec<&str> = line.split('\t').collect();
    if c.len() < 3 {
        return line.to_string();
    }
    if c[0] == "term" {
        return format!("{line}\t{}", contains_term_loose(c[1], c[2]));
    }
    let required: Vec<String> = match (c[0], c.get(3)) {
        ("ja-ne+", Some(r)) => r.split('|').map(str::to_string).collect(),
        _ => Vec::new(),
    };
    let v = if c[0].starts_with("ja-ne") {
        validate_ja_to_ne(c[1], c[2], &required)
    } else {
        validate_ne_to_ja(c[1], c[2])
    };
    let issues: String = v.iter().map(|i| format!("{i};")).collect();
    if c[0] == "ja-ne+" {
        format!("{line}\t{issues}")
    } else {
        format!("{}\t{}\t{}\t{}", c[0], c[1], c[2], issues)
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: check_tsv <in.tsv> <out.tsv>");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&a[1]).expect("read input");
    let lines: Vec<&str> = text.lines().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = lines.len().div_ceil(threads).max(1);
    let out: Vec<String> = std::thread::scope(|sc| {
        let parts: Vec<_> = lines
            .chunks(chunk)
            .map(|part| sc.spawn(move || part.iter().map(|l| check(l)).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|h| h.join().expect("checker thread"))
            .collect()
    });
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[2]).expect("create output"));
    for l in out {
        writeln!(f, "{l}").expect("write");
    }
}
