//! The Rust side of tools/Parity.java: the same lines, the same output format, one entry point per kind.
//! `cargo run --release --example parity in.tsv out.tsv`; tools/parity.sh runs both sides and shows what differs.
use magi_text::glossary::{Glossary, Term};
use magi_text::name_hints;
use magi_text::phrases::{PhraseBook, ViPhrases};
use magi_text::rewrite::{bans, counting, hints, kana_devanagari, names, subject, surnames};
use magi_text::rewrite::{
    ja_input, ja_input_ne, ja_input_vi, ne_call, ne_input, ne_numbers, ne_said_numbers,
};
use magi_text::rewrite::{
    ne_punctuation, ne_quotes, ne_spelling, ne_without_last, vi_amounts, vi_input, vi_read, vi_said,
};
use std::sync::LazyLock;

/// a line that takes this long is told (on stderr): a sentence takes about 1 ms
const SLOW_MS: u128 = 100;

fn terms(t: &[Term]) -> String {
    let t: Vec<String> = t
        .iter()
        .map(|t| format!("{}={}", t.source, t.target))
        .collect();
    t.join("|")
}

/// in one order: the Java gives ja -> vi in the table's, the Rust in the sentence's
fn sorted(mut t: Vec<Term>) -> String {
    t.sort_by(|a, b| a.source.cmp(&b.source));
    terms(&t)
}

// read after the user's tables are in use
static GLOSSARY: LazyLock<Glossary> = LazyLock::new(|| {
    let mut g = Glossary::default();
    g.load_builtin();
    g
});
static VI_PHRASES: LazyLock<ViPhrases> = LazyLock::new(ViPhrases::builtin);

/// One line: a line break and a tab of the output written as \\n and \\t (Parity.java's `escaped`)
fn escaped(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn answer(c: &[&str]) -> Option<String> {
    // the app's MagiText kinds, through the entry rtranslator-native calls
    if let Some(kind) = c[0].strip_prefix("app:") {
        return Some(
            magi_text::parity::run(kind, &c[1..]).map_or("?".to_string(), |s| escaped(&s)),
        );
    }
    Some(match c[0] {
        "phr" => ja_input(c[1]),
        "spell" => ne_spelling(c[1]),
        "punct" => ne_punctuation(c[1]),
        "nenum" => ne_numbers(c[1]),
        "nesaid" => ne_said_numbers(c[1]),
        "nereq" => ne_input(c[1]),
        "viin" => vi_input(c[1]),
        "viam" => vi_amounts(c[1]),
        "visaid" => vi_said(c[1]),
        "viread" => vi_read(c[1]),
        "call" => {
            let (call, rest) = ne_call(c[1]);
            format!("{call}|{rest}")
        }
        "last" => ne_without_last(c[1]),
        "quote" => ne_quotes(c[1]),
        "phrne" => subject::who(&bans::ne(&ja_input_ne(c[1]))),
        "phrvi" => subject::who(&bans::vi(&ja_input_vi(c[1]))),
        "withback" => subject::with_back(c[1]),
        "back" => subject::without_back(c[1]),
        "usual" => magi_text::phrases::phrase_key(c[1]),
        "near" => magi_text::phrases::near_key(c[1]),
        "count" => counting::to_ne(c[1]).unwrap_or("-".to_string()),
        "neg" => magi_text::neg_request::repair(c[1], c[2]).unwrap_or("-".to_string()),
        "heard" => magi_text::heard::remembered(c[1]),
        "names" => {
            let terms: Vec<String> = c[3].split('/').map(str::to_string).collect();
            let fixed = name_hints::fix(c[1], &name_hints::with_defaults(c[2]));
            let prompt = name_hints::prompt_text(c[2], c[1], &terms);
            format!("{fixed}|{}", prompt.unwrap_or("null".to_string()))
        }
        "context" => magi_text::heard::by_context(c[1], c[2]),
        "declines" => magi_text::prep::declines(c[1]).to_string(),
        "own" => {
            let t = hints::all_fixed(c[1], c[2], c[3], vec![]);
            let t = names::add(c[1], c[2], c[3], t);
            let t = hints::everyday(c[1], c[2], c[3], t);
            // FixedTerms.add ends with the user's own words
            let (_, rows) = MY_WORDS.split_once('\n').expect("the stamp");
            let mine = magi_text::word_table::WordTable::parse([rows]);
            terms(&mine.first(c[1], c[2], c[3], t))
        }
        "surname" => {
            let kana = surnames::to_katakana(c[1], |_| false);
            format!("{kana}|{}", terms(&surnames::add(c[1], vec![])))
        }
        "kana" => kana_devanagari::transliterate(c[1]).unwrap_or("-".to_string()),
        "terms" => sorted(match c[1] {
            "ne" => GLOSSARY.terms_ne_ja(c[3]),
            _ if c[2] == "vi" => GLOSSARY.terms_ja_vi(c[3]),
            _ => GLOSSARY.terms_ja_ne(c[3]),
        }),
        "book" => {
            let book = PhraseBook::builtin();
            let book = book.fallback().expect("the app's phrases");
            match c[1] {
                "ne" => book.lookup_ne_ja(c[3]),
                _ if c[2] == "vi" => VI_PHRASES.lookup_ja_vi(c[3]),
                _ => book.lookup_ja_ne(c[3]),
            }
            .unwrap_or("-".to_string())
        }
        _ => return None,
    })
}

const TABLES: [&str; 15] = [
    "name_kanji",
    "place_kanji",
    "name_fix",
    "asr_hint_words",
    "surnames",
    "given_names",
    "asr_care_fix",
    "hint_words",
    "person_names",
    "terms_builtin_ja_ne",
    "terms_builtin_ne_ja",
    "terms_builtin_ja_vi",
    "terms_extra_ne_ja",
    "phrases_builtin",
    "phrases_ja_vi",
];

/// The user's own words for the my_ kinds: the stamp, then made-up rows, the same as MY_WORDS of Parity.java.
const MY_WORDS: &str = "t
申し送り\tもうしおくり\tहस्तान्तरण\tbàn giao
レク\tれく\tमनोरञ्जन\tgiải trí
目\tめ\tआँखा\tmắt
おはよう\t\tशुभ प्रभात\tchào buổi sáng
家族会議\tかぞくかいぎ\tपरिवार बैठक\tbuổi họp gia đình
";

fn main() {
    let a: Vec<String> = std::env::args().collect();
    assert!(magi_text::use_table("given_my_words", Some(MY_WORDS)));
    // the dictionaries as the user changed them, written by Parity.java
    for id in TABLES {
        if let Some(dir) = a.get(3) {
            let text = std::fs::read_to_string(format!("{dir}/{id}.tsv")).expect("the dictionary");
            assert!(magi_text::use_table(id, Some(&text)));
        }
    }
    let text = std::fs::read_to_string(&a[1]).expect("the lines");
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    // small blocks, taken as a worker is free: the long lines stand together
    let blocks: Vec<&[&str]> = lines.chunks(256).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<std::sync::OnceLock<String>> = blocks.iter().map(|_| Default::default()).collect();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some(block) = {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    blocks.get(i).map(|b| (i, b))
                } {
                    let (i, block) = block;
                    let answered = block.iter().map(|l| {
                        let c: Vec<&str> = l.split('\t').collect();
                        let start = std::time::Instant::now();
                        let line = format!("{l}\t{}\n", answer(&c).unwrap_or("?".to_string()));
                        let ms = start.elapsed().as_millis();
                        if ms >= SLOW_MS {
                            eprintln!("{ms} ms\t{l}");
                        }
                        line
                    });
                    out[i].set(answered.collect()).expect("one worker a block");
                }
            });
        }
    });
    let out: Vec<&str> = out
        .iter()
        .map(|b| b.get().expect("a block").as_str())
        .collect();
    std::fs::write(&a[2], out.concat()).expect("the answers");
}
