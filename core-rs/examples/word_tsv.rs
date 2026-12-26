//! Writes every line of a TSV file (src TAB dst TAB text TAB word TAB chosen) again with the
//! chosen word, for measurements: `word_tsv <model> <in.tsv> [threads]`. Prints the translation,
//! the new one, its Japanese and whether it seems to say the same.
use magi_core::translator::Translator;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut tr = Translator::load(&a[1], threads).expect("load");
    tr.sync_history(1);
    for line in std::fs::read_to_string(&a[2]).expect("read").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [src, dst, text, word, chosen] = f[..5] else {
            continue;
        };
        tr.clear_history();
        let shown = tr.translate(text, src, dst, &|| true, None).text;
        let t0 = Instant::now();
        let r = tr.with_word(text, src, dst, (word, chosen), &|| true);
        let s = t0.elapsed().as_secs_f32();
        println!("{text}\t{word}={chosen}\n\t{shown}");
        match r {
            Ok(Some((c, kept))) => println!("\t{}\t{}\t{kept} {s:.1} s", c.text, c.back),
            r => println!("\t{r:?} {s:.1} s"),
        }
    }
}
