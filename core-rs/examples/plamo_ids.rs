//! Continues prompts given as token ids, each from an empty cache, as the app's sampler does
//! (tools/eval/engines: the same prompts go to the phone app's engine).
//! `plamo_ids <model> <in.tsv> [threads]`: lines "src, dst, sentence, token ids" (translate_tsv's
//! `ids=`; what follows the prompt is cut off). Prints "src, dst, sentence, text, prompt tokens,
//! prompt ms, tokens written, ms".
use magi_core::plamo::Plamo;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut p = Plamo::load(std::path::Path::new(&a[1]), 2048, threads).expect("load");
    // a prompt ends with the last <|plamo:msg|>
    let msg = p.tok.tokenize("<|plamo:msg|>", false, true);
    let msg = *msg.last().expect("the message token");
    let text = std::fs::read_to_string(&a[2]).expect("read input");
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        let ids: Vec<i32> = c[3].split(' ').map(|x| x.parse().expect("id")).collect();
        let end = ids.iter().rposition(|&t| t == msg).expect("a prompt") + 1;
        p.clear();
        p.reset_sampler();
        p.set_vocab(Some(c[1]));
        let t0 = Instant::now();
        p.prefill(&ids[..end]).expect("prefill");
        let read = t0.elapsed().as_millis();
        let t1 = Instant::now();
        let mut out: Vec<u8> = Vec::new();
        let mut n = 0;
        p.generate(256, &|| true, &mut |tk, t| {
            if tk.is_eog(t) || tk.piece(t, true).starts_with(b"<|plamo:") {
                return false;
            }
            out.extend(tk.piece(t, false));
            n += 1;
            true
        })
        .expect("generate");
        let s = String::from_utf8_lossy(&out).replace(['\t', '\n'], " ");
        let ms = t1.elapsed().as_millis();
        println!(
            "{}\t{}\t{}\t{}\t{end}\t{read}\t{n}\t{ms}",
            c[0],
            c[1],
            c[2],
            s.trim()
        );
    }
}
