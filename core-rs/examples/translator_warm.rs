//! Idle warming check on whole translations: `translator_warm <model> [threads]`.
//! Runs one scripted ja <-> ne conversation on two translators, one of them
//! warming its caches between translations (as the runtime's idle worker does),
//! prints each translation's time on both and checks that every translation is
//! the same text.
use magi_core::translator::{Translator, Verdict};
use std::time::Instant;

const TURNS: &[(&str, &str, &str)] = &[
    ("ja", "ne", "おはようございます。今日の体調はいかがですか。"),
    ("ne", "ja", "आज मलाई अलि टाउको दुखेको छ।"),
    ("ja", "ne", "熱を測りましょう。体温計を持ってきます。"),
    ("ne", "ja", "धन्यवाद, म यहाँ बसेर पर्खन्छु।"),
    (
        "ja",
        "ne",
        "37度2分です。少し高いので、水分をとってください。",
    ),
    ("ne", "ja", "हुन्छ, म पानी पिउँछु।"),
    ("ja", "ne", "昼ごはんの前に、もう一度測りましょう。"),
    ("ne", "ja", "खाना खानुअघि औषधि खानुपर्छ?"),
    ("ja", "ne", "いいえ、薬は食後に飲んでください。"),
    ("ne", "ja", "बुझेँ। खाना पछि औषधि खान्छु।"),
    ("ja", "ne", "車椅子でトイレまで行きましょうか。"),
    ("ne", "ja", "हजुर, कृपया मलाई मद्दत गर्नुहोस्।"),
    ("ja", "ne", "ゆっくり立ちますよ。手すりをつかんでください。"),
    ("ne", "ja", "अब मलाई अलि सन्चो भयो।"),
];

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2);
    let mut plain = Translator::load(&a[1], threads).expect("load");
    let mut warmed = Translator::load(&a[1], threads).expect("load");
    plain.sync_history(1);
    warmed.sync_history(1);
    let check = |src: &str, sl: &str, out: &str, dl: &str| -> Verdict {
        let (score, issues) = magi_core::check::score(src, sl, out, dl);
        Verdict {
            score,
            issues: magi_core::check::hard_kinds(&issues),
        }
    };
    let (mut tp, mut tw, mut tm) = (0.0, 0.0, 0.0);
    let mut same = true;
    for (i, (s, d, text)) in TURNS.iter().enumerate() {
        let t = Instant::now();
        let p = plain.translate(text, s, d, &|| true, Some(&check));
        let ms_p = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let w = warmed.translate(text, s, d, &|| true, Some(&check));
        let ms_w = t.elapsed().as_secs_f64() * 1e3;
        // idle time after the translation (not part of its latency)
        let t = Instant::now();
        let r = warmed.warm(1, &|| false);
        let ms_m = t.elapsed().as_secs_f64() * 1e3;
        assert!(r.finished);
        let eq = p.text == w.text && p.err == w.err && p.issues == w.issues;
        same &= eq;
        println!(
            "{i:2} {s}->{d}: {ms_p:6.0} ms without warming, {ms_w:6.0} ms warmed (idle work {ms_m:5.0} ms) {} | {}",
            if eq { "same" } else { "DIFFERENT" },
            w.text
        );
        if !eq {
            println!("   without warming: {}", p.text);
        }
        tp += ms_p;
        tw += ms_w;
        tm += ms_m;
    }
    println!(
        "total {tp:.0} ms without warming, {tw:.0} ms warmed (+{tm:.0} ms idle work); translations {}",
        if same { "identical" } else { "DIFFERENT" }
    );
    assert!(same);
}
