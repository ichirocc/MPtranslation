//! The input preparation on whole translations: `translator_prep <model> [threads]`.
//! Runs one scripted ja <-> ne conversation and prints, for each turn, what was
//! said, what the model read (the short answer written out from the question
//! just asked, dialect and slang in today's Japanese, Hindi words in Nepali, a
//! call at the start taken off), the finished translation and how it was made
//! (with or without the conversation, the retries of crate::retry).
use magi_core::translator::{Translator, Verdict};
use std::time::Instant;

const TURNS: &[(&str, &str, &str)] = &[
    ("ne", "ja", "तपाईंलाई दुखेको छैन?"),
    ("ja", "ne", "はい。"),
    ("ne", "ja", "म तपाईंलाई मद्दत गरूँ?"),
    ("ja", "ne", "大丈夫です。"),
    ("ja", "ne", "えーと、"),
    ("ja", "ne", "ゴミぶちゃっといてね。"),
    ("ja", "ne", "お待たせしました。"),
    ("ne", "ja", "मैं ठीक हूँ।"),
    ("ja", "ne", "段差があるので、足元に気をつけてね。"),
    ("ja", "ne", "今、手が離せないので、少し待ってください。"),
    ("ne", "ja", "के यो प्रयोग गर्न सकिन्छ?"),
    ("ja", "ne", "いいです。"),
    ("ja", "ne", "あー、今日はえらいわ。"),
    // the output finishing and the Nepali call (crate::post, rewrite::ne_call, prep::deliberative)
    ("ne", "ja", "दिदी, यो कहाँ राख्ने?"),
    ("ne", "ja", "ए बाबु, खाना खायौ?"),
    ("ne", "ja", "के हेर्ने?"),
    ("ja", "ne", "10時半にお風呂に入りましょう。"),
    ("ja", "ne", "目を合わせて話してくださいね。"),
    ("ja", "ne", "ケアを受ける人を大切にしてください。"),
    // the retries (crate::retry): the person the ending fixes, a first person past, a
    // dropped sentence, an earlier turn given back, a phrase the Japanese repeats
    ("ja", "ne", "お薬を飲んでいただけますか？"),
    ("ja", "ne", "明日伺います。"),
    ("ne", "ja", "ब्रेक लगाउन बिर्सें।"),
    ("ne", "ja", "दिसा जाँच तालिकामा लेखें।"),
    (
        "ja",
        "ne",
        "ありがとうございました。今日はとても楽しかったです。",
    ),
    ("ne", "ja", "खैला"),
    (
        "ja",
        "ne",
        "はい、走る、走る、走る、走る、走る。がんばって走ります。",
    ),
    // crate::rewrite: the speaker left out of an answer, "and you?", the person spoken to,
    // a person's name, somebody's own words
    ("ne", "ja", "तपाईंले हिजो के खानुभयो?"),
    ("ja", "ne", "担々麺を食べました。"),
    ("ja", "ne", "元気です。あなたは？"),
    ("ja", "ne", "こんばんは、よろしくお願いします。"),
    ("ne", "ja", "दिदी म घर जान्छु"),
    ("ne", "ja", "दिदी!"),
    ("ne", "ja", "प्रकाशले फोन गर्नुभयो"),
    ("ne", "ja", "तानाका सान म घर जान्छु भन्नुहुन्छ"),
    ("ne", "ja", "अक्सिजन सकियो छिटो ल्याउनुहोस्"),
];

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut tr = Translator::load(&a[1], threads).expect("load");
    tr.sync_history(1);
    let check = |src: &str, sl: &str, out: &str, dl: &str| -> Verdict {
        let (score, issues) = magi_core::check::score(src, sl, out, dl);
        Verdict {
            score,
            issues: magi_core::check::hard_kinds(&issues),
        }
    };
    for (s, d, text) in TURNS {
        let t = Instant::now();
        let r = tr.translate(text, s, d, &|| true, Some(&check));
        let ms = t.elapsed().as_secs_f64() * 1e3;
        println!("{s}->{d}  said: {text}");
        if r.input != *text {
            println!("        read: {}", r.input);
        }
        println!(
            "        out:  {}   [{ms:.0} ms, {}{}{}]",
            if r.text.is_empty() {
                "(nothing)"
            } else {
                &r.text
            },
            r.steps,
            r.err.status().map(|e| format!(", {e}")).unwrap_or_default(),
            if r.issues.is_empty() {
                String::new()
            } else {
                format!(", {}", r.issues)
            }
        );
    }
}
