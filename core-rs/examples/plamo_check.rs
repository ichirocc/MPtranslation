//! Compares the Rust PLaMo with llama.cpp dumps: `tok <model> <file> <special>`
//! prints token ids per line; `gen <model> <file> [lora]` prints the top 5
//! logits of each token line and 60 greedy tokens, like the reference dumper.
use magi_core::plamo::Plamo;
use std::io::BufRead;

fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => o.push('\n'),
                Some('t') => o.push('\t'),
                Some(x) => o.push(x),
                None => {}
            }
        } else {
            o.push(c);
        }
    }
    o
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut p = Plamo::load(std::path::Path::new(&a[2]), 1536, 4).expect("load");
    let f = std::io::BufReader::new(std::fs::File::open(&a[3]).unwrap());
    if a[1] == "tok" {
        let special = a.get(4).map(|s| s == "1").unwrap_or(true);
        for line in f.lines() {
            let t = p.tok.tokenize(&unesc(&line.unwrap()), false, special);
            println!("{}", t.iter().map(|x| format!("{x} ")).collect::<String>());
        }
        return;
    }
    if let Some(l) = a.get(4) {
        p.set_lora(Some(std::path::Path::new(l))).expect("lora");
    }
    for line in f.lines() {
        let toks: Vec<i32> = line
            .unwrap()
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        p.clear();
        p.reset_sampler();
        let t0 = std::time::Instant::now();
        p.decode(&toks).unwrap();
        let pre = t0.elapsed();
        let lg = p.last_logits().to_vec();
        let mut idx: Vec<usize> = (0..lg.len()).collect();
        idx.sort_by(|&x, &y| lg[y].partial_cmp(&lg[x]).unwrap());
        for &i in &idx[..5] {
            print!("{i}:{:.4} ", lg[i]);
        }
        print!("| ");
        let t1 = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..60 {
            let t = p.sample();
            print!("{t} ");
            n += 1;
            if p.tok.is_eog(t) {
                break;
            }
            p.decode(&[t]).unwrap();
        }
        println!();
        eprintln!(
            "prompt {} tok {:?}, gen {} tok {:?}",
            toks.len(),
            pre,
            n,
            t1.elapsed()
        );
    }
}
