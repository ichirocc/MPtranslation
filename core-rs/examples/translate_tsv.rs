//! Translates every line of a TSV file on its own (no history; `talk`: one conversation), for A/B runs:
//! `translate_tsv <model> <in.tsv> <out.tsv> [threads] [plain] [noex] [nophrase] [rules=...]`.
//! Input lines: src TAB dst TAB text [TAB anything]. Output: the input line TAB
//! the translation TAB the hard issue kinds TAB milliseconds TAB how it was
//! made. `plain`: Japanese output without the polite form; `noex`: no phrase-book
//! examples in the prompt; `nophrase`: no sentence answered from a phrase book;
//! `back`: the translation put back into its first language, in a last column; `notone`: the tone is not carried over; `table=<my_words.tsv>`: with the user's word table; `lora=<adapter>`: with a LoRA adapter, as the app; `draft`: drafts on, ms of the
//! first one in an extra column; `limit=<ms>`: says when a translation takes longer; `rules=none` or `rules=ja,ne,vi,written,nenum,fixed,words,skip,names,subject,calls,quotes`:
//! only these rules of crate::rewrite.
use magi_core::translator::{Rules, Translator, Verdict};
use magi_core::word_table::WordTable;
use std::io::Write;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!(
            "usage: translate_tsv <model> <in.tsv> <out.tsv> [threads] [plain] [noex] [nophrase]"
        );
        std::process::exit(2);
    }
    let threads: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut tr = Translator::load(&a[1], threads).expect("load");
    let opt = |o: &str| a.iter().skip(5).any(|x| x == o);
    tr.set_polite(!opt("plain"));
    if let Some(l) = a.iter().skip(5).find_map(|x| x.strip_prefix("lora=")) {
        assert!(tr.load_lora(l), "lora");
    }
    if let Some(t) = a.iter().skip(5).find_map(|x| x.strip_prefix("table=")) {
        let text = std::fs::read_to_string(t).expect("read table");
        tr.set_word_table(WordTable::parse([text.as_str()]));
    }
    if let Some(ms) = a.iter().skip(5).find_map(|x| x.strip_prefix("limit=")) {
        tr.set_slow(Some(Box::new(|| eprintln!("slow"))));
        tr.set_time_limit(std::time::Duration::from_millis(ms.parse().expect("limit")));
    }
    tr.set_tone(!opt("notone"));
    tr.set_examples(!opt("noex"));
    tr.set_phrase_answers(!opt("nophrase"));
    if let Some(list) = a.iter().skip(5).find_map(|x| x.strip_prefix("rules=")) {
        let on = |r: &str| list.split(',').any(|x| x == r);
        tr.set_rules(Rules {
            ja_input: on("ja"),
            ne_input: on("ne"),
            vi_input: on("vi"),
            ne_written: on("written"),
            ne_numbers: on("nenum"),
            fixed_terms: on("fixed"),
            hint_words: on("words"),
            hint_skip: on("skip"),
            names: on("names"),
            subject: on("subject"),
            calls: on("calls"),
            quotes: on("quotes"),
            whole_examples: on("whole"),
            keep_requests: on("keep"),
        });
    }
    tr.sync_history(1);
    let check = |src: &str, sl: &str, out: &str, dl: &str| -> Verdict {
        let (score, issues) = magi_core::check::score(src, sl, out, dl);
        Verdict {
            score,
            issues: magi_core::check::hard_kinds(&issues),
        }
    };
    let text = std::fs::read_to_string(&a[2]).expect("read input");
    // `ids=<file>`: the tokens of each prompt with its answer, for the plamo_ids example
    let mut ids = a
        .iter()
        .skip(5)
        .find_map(|x| x.strip_prefix("ids="))
        .map(|p| std::fs::File::create(p).expect("create ids"));
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[3]).expect("create output"));
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() < 3 {
            continue;
        }
        if !opt("talk") {
            tr.clear_history();
        }
        let t = Instant::now();
        // `draft`: the translation in progress as the app gets it; the time of its
        // first draft goes into the last column
        let first = std::sync::Arc::new(std::sync::Mutex::new(None::<u128>));
        if opt("draft") {
            let f = first.clone();
            tr.set_draft(Some(Box::new(move |_: &str| {
                f.lock().unwrap().get_or_insert(t.elapsed().as_millis());
            })));
        }
        let r = tr.translate(c[2], c[0], c[1], &|| true, Some(&check));
        let ms = t.elapsed().as_millis();
        if let Some(f) = ids.as_mut() {
            let toks: Vec<String> = tr.last_tokens().iter().map(i32::to_string).collect();
            writeln!(f, "{}\t{}\t{}\t{}", c[0], c[1], c[2], toks.join(" ")).expect("write ids");
        }
        let back = opt("back").then(|| {
            let b = tr.back_translation(&r.text, c[1], c[0], &|| true);
            let b = b.ok().flatten().unwrap_or("(none)".into());
            format!("\t{}", b.replace('\n', " / "))
        });
        writeln!(
            out,
            "{line}\t{}\t{}\t{ms}\t{}{}{}",
            r.text.replace(['\t', '\n'], " "),
            r.issues,
            r.steps,
            first
                .lock()
                .unwrap()
                .map_or(String::new(), |d| format!("\t{d}")),
            back.unwrap_or_default()
        )
        .expect("write");
        out.flush().expect("flush");
    }
}
