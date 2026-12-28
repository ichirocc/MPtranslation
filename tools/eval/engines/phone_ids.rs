//! core-rs/examples/plamo_ids.rs for the phone app's engine: the same input and output. It is copied
//! into MagiTranslator's rtranslator-native/examples by engine-compare.yml.
use rtranslator_native::plamo::engine::Engine;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a.get(3).map_or(4, |s| s.parse().unwrap());
    rtranslator_native::onnx::par::set_threads(threads);
    let mut e = Engine::open(&a[1], threads, 2048).expect("model");
    e.restrict_outputs(); // as the app's nativeLoad
    let msg = *e.tok.tokenize("<|plamo:msg|>").last().expect("the message token");
    for line in std::fs::read_to_string(&a[2]).expect("read input").lines() {
        let c: Vec<&str> = line.split('\t').collect();
        let ids: Vec<i32> = c[3].split(' ').map(|x| x.parse().expect("id")).collect();
        let end = ids.iter().rposition(|&t| t == msg).expect("a prompt") + 1;
        // slot 2 takes both directions and restricts Nepali by the prompt's own output tag
        e.forget(2);
        let out = e
            .complete_ids(2, ids[..end].to_vec(), 256, &["<|plamo:"], None, None)
            .expect("complete");
        let s = String::from_utf8_lossy(&out).replace(['\t', '\n'], " ");
        println!(
            "{}\t{}\t{}\t{}\t{end}\t{}\t{}\t{}",
            c[0], c[1], c[2], s.trim(), e.stats[3] / 1000, e.stats[2], e.stats[4] / 1000
        );
    }
}
