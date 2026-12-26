//! Looks for other wordings of every line of a TSV file (src TAB dst TAB text), for measurements:
//! `alternatives_tsv <model> <in.tsv> [threads]`. Prints the translation, then each wording with
//! its Japanese, and the time.
use magi_core::translator::{Translator, Verdict};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut tr = Translator::load(&a[1], threads).expect("load");
    tr.sync_history(1);
    let check = |src: &str, sl: &str, out: &str, dl: &str| -> Verdict {
        let (score, issues) = magi_core::check::score(src, sl, out, dl);
        Verdict {
            score,
            issues: magi_core::check::hard_kinds(&issues),
        }
    };
    for line in std::fs::read_to_string(&a[2]).expect("read").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [src, dst, text] = f[..3] else { continue };
        tr.clear_history();
        let shown = tr.translate(text, src, dst, &|| true, Some(&check)).text;
        println!("{src}>{dst}\t{text}\t{shown}");
        let t0 = Instant::now();
        let r = tr.alternatives(text, src, dst, &shown, &|| true, &mut |c| {
            println!(
                "\t{}\t{}\t{:.1} s",
                c.text,
                c.back,
                t0.elapsed().as_secs_f32()
            );
        });
        println!("\t{r:?} in {:.1} s", t0.elapsed().as_secs_f32());
        // the search leaves no trace in the ordinary translation
        tr.clear_history();
        let again = tr.translate(text, src, dst, &|| true, Some(&check)).text;
        assert_eq!(again, shown);
    }
}
