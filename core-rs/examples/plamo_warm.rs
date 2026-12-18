//! Prefix warming check: `plamo_warm <model> [threads]`. Times a 3-turn
//! history prompt computed in one pass against the same tokens in passes of
//! 8..64 tokens, and checks that warming the history first (in passes, then
//! the rest with `prefill`) gives the logits of the whole prompt bit for bit.
use magi_core::plamo::Plamo;
use std::time::Instant;

const HIST: &[(&str, &str)] = &[
    (
        "歯医者に行くのが怖いです。",
        "मलाई दन्त चिकित्सककहाँ जान डर लाग्छ।",
    ),
    ("来週までに決めましょう。", "आगामी हप्तासम्ममा निर्धारण गरौँ।"),
    (
        "車椅子への移乗を手伝います。",
        "म ह्वीलचियरमा सार्न मद्दत गर्छु।",
    ),
];

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2);
    let mut p = Plamo::load(std::path::Path::new(&a[1]), 1536, threads).expect("load");
    let in_tag = "<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>";
    let out_tag = "<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ne<|plamo:msg|>";
    let mut pre = p
        .tok
        .tokenize("<|plamo:tag|>dataset<|plamo:msg|>translation", true, true);
    for (i, o) in HIST {
        pre.extend(p.tok.tokenize(in_tag, false, true));
        pre.extend(p.tok.tokenize(i, false, false));
        pre.extend(p.tok.tokenize(out_tag, false, true));
        pre.extend(p.tok.tokenize(o, false, false));
    }
    let mut full = pre.clone();
    full.extend(p.tok.tokenize(in_tag, false, true));
    full.extend(
        p.tok
            .tokenize("夜遅くに電話しないでください。", false, false),
    );
    full.extend(p.tok.tokenize(out_tag, false, true));
    println!(
        "history {} tokens, prompt {} tokens, {threads} threads",
        pre.len(),
        full.len()
    );
    // pass size vs time per token (history only, best of 3)
    for chunk in [8usize, 16, 24, 32, 64, pre.len()] {
        let mut best = f64::MAX;
        for _ in 0..3 {
            p.select(&format!("t{chunk}"));
            p.clear();
            let t = Instant::now();
            let ok = p
                .warm(&format!("t{chunk}"), &pre, chunk, &|| false)
                .expect("warm");
            assert!(ok);
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!(
            "passes of {chunk:>3}: {:.2} ms per token",
            best * 1e3 / pre.len() as f64
        );
    }
    // whole prompt at once
    p.clear();
    p.select("a");
    let t = Instant::now();
    p.prefill(&full).expect("prefill");
    let whole = t.elapsed();
    let want = p.last_logits().to_vec();
    // history warmed first, then only the new input
    p.clear();
    p.select("b");
    p.warm("b", &pre, 16, &|| false).expect("warm");
    let t = Instant::now();
    let reused = p.prefill(&full).expect("prefill");
    let rest = t.elapsed();
    let got = p.last_logits().to_vec();
    let same = want.len() == got.len()
        && want
            .iter()
            .zip(&got)
            .all(|(x, y)| x.to_bits() == y.to_bits());
    println!(
        "whole prompt {:.0} ms; after warming {:.0} ms ({reused} tokens reused); logits {}",
        whole.as_secs_f64() * 1e3,
        rest.as_secs_f64() * 1e3,
        if same { "identical" } else { "DIFFERENT" }
    );
    // a stop request ends warming in the middle of a pass (asked before each
    // pass and each of its 16 layers): the passes before it are kept, and the
    // cache entries the stopped pass wrote are written again before use
    for stop_at in [5usize, 17 + 6, 2 * 17 + 16] {
        p.clear();
        p.select("c");
        let n = std::cell::Cell::new(0);
        let stop = || {
            n.set(n.get() + 1);
            n.get() > stop_at
        };
        let done = p.warm("c", &pre, 16, &stop).expect("warm");
        let reused = p.prefill(&full).expect("prefill");
        let got = p.last_logits().to_vec();
        let same = want
            .iter()
            .zip(&got)
            .all(|(x, y)| x.to_bits() == y.to_bits());
        println!(
            "stopped warming after {stop_at} checks: finished {done}, {reused} tokens reused; logits {}",
            if same { "identical" } else { "DIFFERENT" }
        );
        assert!(same && !done && reused == stop_at / 17 * 16);
    }
}
