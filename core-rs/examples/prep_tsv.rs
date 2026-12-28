//! Runs the input preparation (`magi_core::prep`) and the output finishing
//! (`magi_core::post`) over a TSV file and prints each line TAB the result, so
//! that a run can be diffed against the Android app's JaNormalizer / JaAnswer /
//! JaIdioms / JaNeTranslator / NePostEditor / NeWordFix / CareRegister on the
//! same lines.
//!
//!     prep_tsv <in.tsv> <out.tsv>
//!
//! Input lines: kind TAB argument(s). Kinds: `norm`, `modern`, `idioms`,
//! `declines`, `hindi`, `lasts`, `isq`, `nein` (text); `clarify` (question,
//! answer); `particles` (Japanese, Nepali); `model` (question or "", text).
//! Output finishing: `fja`, `strip`, `collapse`, `edit`, `p2d`, `wfix`, `delib`,
//! `note` (text); the retries (crate::retry): `jperson`, `rov`,
//! `watashi`, `fpp`, `maxtok`, `jarep`, `sentj`, `sentn` (text); `jsubj` (Japanese,
//! person); `contra` (person, Nepali); `tlost` (Nepali, Japanese); `dice` (a, b);
//! `dropj` / `dropn` (source, output); `loop` (text, source repeats); `copied`,
//! `rls` (input, output, then turns as source TAB translation); `fjane` (Japanese, Nepali source); `fne`, `half` (Nepali,
//! Japanese source); `care`, `neout` (Japanese source, Nepali).
//! Rules shared with the Android app (crate::rewrite): `phr` (Japanese), `spell`, `punct`, `nenum`,
//! `nereq` (Nepali), `viin` (Vietnamese), `count` (Japanese), `hint` (language from,
//! to, text; `own` with fixed_terms_own.tsv; its parts `fixed`, `names`, `words`), `neg` (Japanese, Nepali),
//! `keyja`, `usual`, `phrvi`, `back` (Japanese), `call`, `last`, `quote` (Nepali), `subj` (Japanese,
//! question or "", then turns as Japanese TAB Nepali); compared by MagiTranslator magi-text/tools/Parity.java.
//! Speech (crate::terms::heard): `heard` (Japanese, then the texts before it).
//! Lines are run on every core; the output keeps the input order.
use std::io::Write;

use magi_core::{neg_request, phrases, post, prep, retry, rewrite, terms::heard};

fn person(s: &str) -> Option<retry::Person> {
    match s {
        "ME" => Some(retry::Person::Me),
        "YOU" => Some(retry::Person::You),
        "NOT_ME" => Some(retry::Person::NotMe),
        _ => None,
    }
}

fn person_name(p: Option<retry::Person>) -> &'static str {
    match p {
        Some(retry::Person::Me) => "ME",
        Some(retry::Person::You) => "YOU",
        Some(retry::Person::NotMe) => "NOT_ME",
        None => "-",
    }
}

/// Conversation turns given as source TAB translation pairs from the fourth field on.
fn turns<'a>(c: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    c.get(3..)
        .unwrap_or(&[])
        .chunks_exact(2)
        .map(|p| (p[0], p[1]))
        .collect()
}

fn terms(t: Vec<magi_core::glossary::Term>) -> String {
    let t: Vec<String> = t
        .iter()
        .map(|t| format!("{}={}", t.source, t.target))
        .collect();
    t.join("|")
}

fn run(line: &str) -> String {
    let c: Vec<&str> = line.split('\t').collect();
    let arg = |i: usize| c.get(i).copied().unwrap_or("");
    let r = match c[0] {
        "phr" => rewrite::ja_input(arg(1)),
        "nenum" => rewrite::ne_numbers(arg(1)),
        "spell" => rewrite::ne_spelling(arg(1)),
        "punct" => rewrite::ne_punctuation(arg(1)),
        "nereq" => rewrite::ne_input(arg(1)),
        "viin" => rewrite::vi_input(arg(1)),
        "count" => rewrite::counting::to_ne(arg(1)).unwrap_or("-".to_string()),
        "hint" => {
            let t = rewrite::hints::fixed(arg(1), arg(2), arg(3), Vec::new());
            let t = rewrite::names::add(arg(1), arg(2), arg(3), t);
            terms(rewrite::hints::everyday(arg(1), arg(2), arg(3), t))
        }
        "own" => {
            let t = rewrite::hints::fixed(arg(1), arg(2), arg(3), Vec::new());
            let t = rewrite::hints::own(arg(1), arg(2), arg(3), t);
            let t = rewrite::names::add(arg(1), arg(2), arg(3), t);
            terms(rewrite::hints::everyday(arg(1), arg(2), arg(3), t))
        }
        "names" => terms(rewrite::names::add(arg(1), arg(2), arg(3), Vec::new())),
        "fixed" => terms(rewrite::hints::fixed(arg(1), arg(2), arg(3), Vec::new())),
        "words" => terms(rewrite::hints::everyday(arg(1), arg(2), arg(3), Vec::new())),
        "neg" => neg_request::repair(arg(1), arg(2)).unwrap_or("-".to_string()),
        "tone" => magi_core::post::ja_tone::fit(arg(2), arg(1), arg(3)),
        "dialect" => magi_core::prep::standard(arg(1)),
        "day" => magi_core::check::units::without_added_day(arg(1), arg(2)),
        "keyja" => phrases::key_ja(arg(1)),
        "norm" => prep::normalize(arg(1)),
        "modern" => prep::modernize(arg(1)),
        "idioms" => prep::rewrite(arg(1)),
        "declines" => prep::declines(arg(1)),
        "clarify" => prep::clarify(arg(1), arg(2)),
        "hindi" => prep::hindi_to_ne(arg(1)),
        "particles" => prep::ne_particles(arg(1), arg(2)),
        "lasts" => prep::last_sentence(arg(1)).to_string(),
        "isq" => prep::is_question_ja(arg(1)).to_string(),
        "model" => {
            let norm = prep::normalize(arg(2));
            let q = Some(arg(1)).filter(|q| !q.is_empty());
            if norm.is_empty() {
                String::new()
            } else {
                prep::ja_model_input(&norm, q)
            }
        }
        "nein" => prep::ne_model_input(arg(1)),
        "fja" => post::finish_ja(arg(1)),
        "fjane" => post::finish_ja_from_ne(arg(1), arg(2)),
        "fne" => post::finish_ne(arg(1), arg(2)),
        "half" => post::half_hour(arg(1), arg(2)),
        "edit" => post::ne_edit(arg(1)),
        "p2d" => post::period_to_danda(arg(1)),
        "wfix" => post::ne_word_fix(arg(1)),
        "care" => post::care_fix(arg(1), arg(2)),
        "neout" => post::finish_ne_output(arg(1), arg(2)),
        "strip" => post::strip_list_marker(arg(1)).to_string(),
        "collapse" => post::collapse_ja(arg(1)),
        "delib" => prep::deliberative(arg(1)),
        "heard" => heard::put_right(arg(1), c.get(2..).unwrap_or(&[]).iter().copied()),
        "note" => magi_core::glossary::without_note(arg(1)),
        "jperson" => person_name(retry::ja_person(arg(1))).to_string(),
        "jsubj" => retry::with_subject(arg(1), person(arg(2))),
        "contra" => retry::contradicts(person(arg(1)), arg(2)).to_string(),
        "fpp" => retry::first_person_past_without_subject(arg(1)).to_string(),
        "tlost" => retry::tense_lost(arg(1), arg(2)).to_string(),
        "rov" => retry::request_or_volitional(arg(1)).to_string(),
        "watashi" => retry::strip_leading_watashi(arg(1)),
        "dice" => format!("{:.6}", retry::dice(arg(1), arg(2))),
        "copied" => match retry::copied_turn(arg(1), arg(2), &turns(&c)) {
            Some(i) => i.to_string(),
            None => "-".to_string(),
        },
        "rls" => retry::repeats_last_short(arg(1), arg(2), &turns(&c)).to_string(),
        "dropj" => retry::dropped_sentence(arg(1), arg(2), true).to_string(),
        "dropn" => retry::dropped_sentence(arg(1), arg(2), false).to_string(),
        "sentj" => retry::sentences(arg(1), true).join("\u{2016}"),
        "sentn" => retry::sentences(arg(1), false).join("\u{2016}"),
        "loop" => match retry::loop_cut(arg(1), arg(2).parse().unwrap_or(0)) {
            Some(i) => format!("[{}]", &arg(1)[..i]),
            None => "-".to_string(),
        },
        "maxtok" => retry::max_tokens(arg(1)).to_string(),
        "jarep" => magi_core::check::traps::ja_repeats(arg(1)).to_string(),
        "call" => {
            let (call, rest) = rewrite::ne_call(arg(1));
            format!("{call}|{rest}")
        }
        "last" => rewrite::ne_without_last(arg(1)),
        "quote" => rewrite::ne_quotes(arg(1)),
        "phrne" => rewrite::ja_input_ne(arg(1)),
        "withback" => rewrite::subject::with_back(arg(1)),
        "phrvi" => rewrite::ja_input_vi(arg(1)),
        "back" => rewrite::subject::without_back(arg(1)),
        "subj" => {
            let turns: Vec<(&str, &str)> = c[3..].chunks_exact(2).map(|p| (p[0], p[1])).collect();
            let q = Some(arg(2)).filter(|q| !q.is_empty());
            rewrite::subject::add(arg(1), q, &turns)
        }
        "usual" => phrases::phrase_key(arg(1)),
        _ => "?".to_string(),
    };
    format!("{line}\t{r}")
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: prep_tsv <in.tsv> <out.tsv>");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&a[1]).expect("read input");
    let lines: Vec<&str> = text.lines().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = lines.len().div_ceil(threads).max(1);
    let out: Vec<String> = std::thread::scope(|sc| {
        let parts: Vec<_> = lines
            .chunks(chunk)
            .map(|part| sc.spawn(move || part.iter().map(|l| run(l)).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|h| h.join().expect("prep thread"))
            .collect()
    });
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[2]).expect("create output"));
    for l in out {
        writeln!(f, "{l}").expect("write");
    }
}
