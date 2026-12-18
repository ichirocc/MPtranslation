//! Runs the input preparation (`magi_core::prep`) and the output finishing
//! (`magi_core::post`) over a TSV file and prints each line TAB the result, so
//! that a run can be diffed against the Android app's JaNormalizer / JaAnswer /
//! JaIdioms / JaNeTranslator / NePostEditor / NeWordFix / CareRegister on the
//! same lines.
//!
//!     prep_tsv <in.tsv> <out.tsv>
//!
//! Input lines: kind TAB argument(s). Kinds: `norm`, `modern`, `idioms`,
//! `declines`, `hindi`, `last`, `isq`, `nein` (text); `clarify` (question,
//! answer); `particles` (Japanese, Nepali); `model` (question or "", text).
//! Output finishing: `fja`, `strip`, `collapse`, `edit`, `p2d`, `wfix`, `delib`,
//! `voc` (text); `fjane` (Japanese, Nepali source); `fne`, `half` (Nepali,
//! Japanese source); `care`, `neout` (Japanese source, Nepali).
//! Lines are run on every core; the output keeps the input order.
use std::io::Write;

use magi_core::{post, prep};

fn run(line: &str) -> String {
    let c: Vec<&str> = line.split('\t').collect();
    let arg = |i: usize| c.get(i).copied().unwrap_or("");
    let r = match c[0] {
        "norm" => prep::normalize(arg(1)),
        "modern" => prep::modernize(arg(1)),
        "idioms" => prep::rewrite(arg(1)),
        "declines" => prep::declines(arg(1)),
        "clarify" => prep::clarify(arg(1), arg(2)),
        "hindi" => prep::hindi_to_ne(arg(1)),
        "particles" => prep::ne_particles(arg(1), arg(2)),
        "last" => prep::last_sentence(arg(1)).to_string(),
        "isq" => prep::is_question_ja(arg(1)).to_string(),
        "model" => {
            let norm = prep::normalize(arg(2));
            let q = Some(arg(1)).filter(|q| !q.is_empty());
            if norm.is_empty() {
                String::new()
            } else {
                prep::ja_model_input(&norm, q)
            }
        }
        "nein" => prep::ne_model_input(arg(1)),
        "fja" => post::finish_ja(arg(1)),
        "fjane" => post::finish_ja_from_ne(arg(1), arg(2)),
        "fne" => post::finish_ne(arg(1), arg(2)),
        "half" => post::half_hour(arg(1), arg(2)),
        "edit" => post::ne_edit(arg(1)),
        "p2d" => post::period_to_danda(arg(1)),
        "wfix" => post::ne_word_fix(arg(1)),
        "care" => post::care_fix(arg(1), arg(2)),
        "neout" => post::finish_ne_output(arg(1), arg(2)),
        "strip" => post::strip_list_marker(arg(1)).to_string(),
        "collapse" => post::collapse_ja(arg(1)),
        "delib" => prep::deliberative(arg(1)),
        "voc" => match prep::ne_call(arg(1)) {
            Some((rest, call)) => format!("{rest}|{call}"),
            None => "-".to_string(),
        },
        _ => "?".to_string(),
    };
    format!("{line}\t{r}")
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: prep_tsv <in.tsv> <out.tsv>");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&a[1]).expect("read input");
    let lines: Vec<&str> = text.lines().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = lines.len().div_ceil(threads).max(1);
    let out: Vec<String> = std::thread::scope(|sc| {
        let parts: Vec<_> = lines
            .chunks(chunk)
            .map(|part| sc.spawn(move || part.iter().map(|l| run(l)).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|h| h.join().expect("prep thread"))
            .collect()
    });
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[2]).expect("create output"));
    for l in out {
        writeln!(f, "{l}").expect("write");
    }
}
