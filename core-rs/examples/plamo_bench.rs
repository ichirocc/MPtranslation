//! Speed and exactness check of the Rust PLaMo: `plamo_bench <model> [threads] [gen]`.
//! Runs prompts of growing length (no history .. long history), times the
//! prompt and the generation, and prints a hash of every logit produced, so a
//! change that should not alter results can be checked bit for bit.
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
    ("疲れたので今日は早く寝ます。", "थकित भएकोले आज चाँडै सुतिरहनेछु।"),
    ("夏は7時まで明るいです。", "गर्मीमा ७ बजेसम्म उज्यालो रहन्छ।"),
    (
        "日本はたくさんメダルを取りました。",
        "जापानले धेरै पदकहरू जित्यो।",
    ),
    ("この関係がずっと続きますように。", "यो सम्बन्ध सधैँ जारी रहोस्।"),
    ("夜遅くに電話しないでください。", "ढिलो राति फोन नगर्नुहोस्।"),
];

fn prompt(p: &Plamo, hist: &[(&str, &str)], text: &str) -> Vec<i32> {
    let in_tag = "<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>";
    let out_tag = "<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ne<|plamo:msg|>";
    let mut t = p
        .tok
        .tokenize("<|plamo:tag|>dataset<|plamo:msg|>translation", true, true);
    for (i, o) in hist {
        t.extend(p.tok.tokenize(in_tag, false, true));
        t.extend(p.tok.tokenize(i, false, false));
        t.extend(p.tok.tokenize(out_tag, false, true));
        t.extend(p.tok.tokenize(o, false, false));
    }
    t.extend(p.tok.tokenize(in_tag, false, true));
    t.extend(p.tok.tokenize(text, false, false));
    t.extend(p.tok.tokenize(out_tag, false, true));
    t
}

fn fnv(h: &mut u64, v: &[f32]) {
    for x in v {
        for b in x.to_bits().to_le_bytes() {
            *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
    let n_gen: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(40);
    let t0 = Instant::now();
    let mut p = Plamo::load(std::path::Path::new(&a[1]), 1536, threads).expect("load");
    eprintln!("load {:?}", t0.elapsed());
    // MAGI_LORA=<adapter.gguf>: the same run with a LoRA adapter, as the app loads it
    if let Some(l) = std::env::var_os("MAGI_LORA") {
        p.set_lora(Some(std::path::Path::new(&l))).expect("lora");
    }
    // MAGI_VOCAB=ne|ja: candidate tokens limited to that language's script, as a translation into it
    if let Ok(l) = std::env::var("MAGI_VOCAB") {
        p.set_vocab(Some(&l));
        eprintln!("vocab {l}: {:?} rows", p.vocab_rows());
    }
    let cases: Vec<(String, Vec<i32>)> = [0usize, 1, 3, 8]
        .iter()
        .map(|&n| {
            let mut h: Vec<(&str, &str)> = HIST[..n].to_vec();
            if n == 8 {
                h.extend_from_slice(HIST); // a long prompt, for attention cost
            }
            (
                format!("hist{}", h.len()),
                prompt(&p, &h, "2錠飲んでください"),
            )
        })
        .collect();
    let mut total = 0u64;
    let (mut pre_all, mut gen_all) = (0f64, 0f64);
    for (name, toks) in &cases {
        p.clear();
        p.reset_sampler();
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let t1 = Instant::now();
        p.decode(toks).expect("decode");
        let pre = t1.elapsed().as_secs_f64();
        fnv(&mut h, p.last_logits());
        let t2 = Instant::now();
        let mut out = Vec::new();
        for _ in 0..n_gen {
            let t = p.sample();
            out.push(t);
            if p.tok.is_eog(t) {
                break;
            }
            p.decode(&[t]).expect("decode");
            fnv(&mut h, p.last_logits());
        }
        let gen = t2.elapsed().as_secs_f64();
        let text: Vec<u8> = out.iter().flat_map(|&t| p.tok.piece(t, false)).collect();
        println!(
            "{name}\tprompt {} tok {:.0} ms ({:.2} ms/tok)\tgen {} tok {:.0} ms ({:.1} ms/tok)\thash {h:016x}\t{}",
            toks.len(),
            pre * 1e3,
            pre * 1e3 / toks.len() as f64,
            out.len(),
            gen * 1e3,
            gen * 1e3 / out.len().max(1) as f64,
            String::from_utf8_lossy(&text)
        );
        total ^= h;
        pre_all += pre;
        gen_all += gen;
    }
    println!(
        "total prompt {:.0} ms, gen {:.0} ms, hash {total:016x}",
        pre_all * 1e3,
        gen_all * 1e3
    );
    // Generation with drafts checked in one pass: the same tokens as one token
    // per pass, drafts on or off.
    let mut gen_plain = 0f64;
    let mut gen_draft = 0f64;
    let (mut n_plain, mut n_draft) = (0usize, 0usize);
    for (name, toks) in &cases {
        let mut want = Vec::new();
        p.clear();
        p.reset_sampler();
        p.decode(toks).expect("decode");
        for _ in 0..n_gen {
            let t = p.sample();
            want.push(t);
            if p.tok.is_eog(t) {
                break;
            }
            p.decode(&[t]).expect("decode");
        }
        for on in [false, true] {
            p.clear();
            p.reset_sampler();
            p.drafts = Some(on);
            p.decode(toks).expect("decode");
            let t1 = Instant::now();
            let mut got = Vec::new();
            p.generate(n_gen, &|| true, &mut |tk, t| {
                got.push(t);
                !tk.is_eog(t)
            })
            .expect("generate");
            let el = t1.elapsed().as_secs_f64();
            let st = p.draft_stats;
            if on {
                gen_draft += el;
                n_draft += got.len();
            } else {
                gen_plain += el;
                n_plain += got.len();
            }
            println!(
                "{name}\tdrafts {}\t{} tok {:.1} ms/tok\tpasses {} drafted {} kept {}\t{}",
                if on { "on " } else { "off" },
                got.len(),
                el * 1e3 / got.len().max(1) as f64,
                st.passes,
                st.drafted,
                st.accepted,
                if got == want {
                    "same tokens"
                } else {
                    "DIFFERENT TOKENS"
                }
            );
        }
        p.drafts = None;
    }
    println!(
        "generation: drafts off {:.1} ms/tok, on {:.1} ms/tok",
        gen_plain * 1e3 / n_plain.max(1) as f64,
        gen_draft * 1e3 / n_draft.max(1) as f64
    );
    // Rows of one pass must be the logits of one token per pass, bit for bit.
    let toks = &cases[2].1;
    let (head, tail) = toks.split_at(toks.len() - 5);
    p.clear();
    p.decode(head).expect("decode");
    p.decode_rows(tail, tail.len()).expect("decode");
    let batch: Vec<u64> = (0..tail.len())
        .map(|i| {
            let mut h = 0u64;
            fnv(&mut h, p.logits_row(i));
            h
        })
        .collect();
    p.clear();
    p.decode(head).expect("decode");
    let single: Vec<u64> = tail
        .iter()
        .map(|&t| {
            p.decode(&[t]).expect("decode");
            let mut h = 0u64;
            fnv(&mut h, p.last_logits());
            h
        })
        .collect();
    println!(
        "rows of one pass vs one token per pass: {}",
        if batch == single {
            "identical"
        } else {
            "DIFFERENT"
        }
    );
    // A cached prefix must give the same logits as a fresh run.
    let fresh = |p: &mut Plamo, toks: &[i32]| {
        p.clear();
        p.decode(toks).expect("decode");
        let mut h = 0u64;
        fnv(&mut h, p.last_logits());
        h
    };
    let (short, long) = (&cases[1].1, &cases[2].1);
    let want = fresh(&mut p, long);
    p.clear();
    p.select("bench");
    p.prefill(short).expect("prefill");
    p.decode(&[short[0]]).expect("decode"); // a generated token the next prompt lacks
    let reused = p.prefill(long).expect("prefill");
    let mut got = 0u64;
    fnv(&mut got, p.last_logits());
    println!(
        "prefix reuse: {reused} of {} tokens reused, logits {}",
        long.len(),
        if got == want {
            "identical"
        } else {
            "DIFFERENT"
        }
    );
}
