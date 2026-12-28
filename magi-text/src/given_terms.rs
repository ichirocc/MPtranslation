//! The term lists the app has put together (jane/Glossary: its built-in lists and the user's files, by its own rules on
//! which entry wins), given whole by MagiTerms.java, and the terms of a text found in them as Glossary.termsJaNe,
//! termsNeJa and longestHints do.
use crate::glossary::{is_compound_suffix, numeral, spans_ja, spans_ne, Entry, Term};
use std::cmp::Reverse;
use std::sync::{Arc, PoisonError, RwLock};

struct List {
    /// which state of the app's glossary this is
    stamp: String,
    /// longest first
    entries: Vec<Entry>,
    /// entries[i] is in this row of the app's list
    rows: Vec<usize>,
    required: Vec<bool>,
}

/// Japanese for Nepali, Nepali for Japanese, Japanese for Vietnamese
static LISTS: [RwLock<Option<Arc<List>>>; 3] = [const { RwLock::new(None) }; 3];

fn slot(id: &str) -> Option<&'static RwLock<Option<Arc<List>>>> {
    let ids = ["given_ja_ne", "given_ne_ja", "given_ja_vi"];
    Some(&LISTS[ids.iter().position(|x| *x == id)?])
}

/// `text`: the stamp, then a line for each entry: source, target, "1" for one the translation must hold.
pub(crate) fn give(id: &str, text: Option<&str>) -> bool {
    let Some(slot) = slot(id) else { return false };
    let list = text.map(|t| Arc::new(read(t, id == "given_ne_ja")));
    *slot.write().unwrap_or_else(PoisonError::into_inner) = list;
    true
}

fn read(text: &str, stems: bool) -> List {
    let mut lines = text.split('\n');
    let stamp = lines.next().unwrap_or_default().to_string();
    let mut found: Vec<(usize, [&str; 3])> = lines
        .filter_map(|l| l.split('\t').collect::<Vec<_>>().try_into().ok())
        .enumerate()
        .collect();
    // the app counts UTF-16 units, the mark of a stem too
    found.sort_by_key(|(_, [source, ..])| Reverse(source.encode_utf16().count()));
    List {
        stamp,
        entries: found
            .iter()
            .map(|(_, [s, t, _])| Entry::new(s, t, stems))
            .collect(),
        rows: found.iter().map(|f| f.0).collect(),
        required: found.iter().map(|f| f.1[2] == "1").collect(),
    }
}

/// None: the list with this stamp is not here (any more).
pub(crate) fn find(id: &str, stamp: &str, text: &str, max: usize) -> Option<Vec<(Term, bool)>> {
    let list = slot(id)?
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .filter(|l| l.stamp == stamp)?;
    let cs: Vec<char> = text.chars().collect();
    let term = |i: usize| list.entries[i].term();
    let mut at: Vec<(usize, Term, bool)> = match id {
        "given_ne_ja" => spans_ne(&list.entries, &mut cs.clone())
            .into_iter()
            .map(|(p, end, i)| (p, list.entries[i].as_written(&cs[p..end]), list.required[i]))
            .collect(),
        "given_ja_vi" => {
            // all of them, in the order of the list
            let mut found = spans_ja(&list.entries, &cs, |_| false, |_| true);
            found.sort_by_key(|(_, i)| list.rows[*i]);
            return Some(found.into_iter().map(|(_, i)| (term(i), false)).collect());
        }
        _ => spans_ja(&list.entries, &cs, is_compound_suffix, |i| list.required[i])
            .into_iter()
            .map(|(p, i)| (p, term(i), list.required[i]))
            .collect(),
    };
    if id == "given_ja_ne" && !at.iter().any(|(_, t, _)| t.source.contains('錠')) {
        let counter = cs.windows(2).position(|w| numeral(w[0]) && w[1] == '錠');
        let tablets = || Term {
            source: "錠".into(),
            target: "गोली".into(),
        };
        at.extend(counter.map(|p| (p + 1, tablets(), false)));
    }
    // the required ones first, then the longest; given in the order of the text
    at.sort_by_key(|(_, _, required)| !required);
    at.truncate(max);
    at.sort_by_key(|(p, ..)| *p);
    Some(at.into_iter().map(|(_, t, r)| (t, r)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, stamp: &str, text: &str, max: usize) -> Option<Vec<String>> {
        let line =
            |(t, r): (Term, bool)| format!("{}={}{}", t.source, t.target, ["?", ""][r as usize]);
        Some(find(id, stamp, text, max)?.into_iter().map(line).collect())
    }

    // one test: the lists are one for the whole program
    #[test]
    fn the_lists_the_app_gives() {
        assert!(!give("given_ja_en", None));
        assert_eq!(found("given_ja_ne", "1", "目", 24), None);
        assert!(give(
            "given_ja_ne",
            Some("1\n目\tआँखा\t\n日本\tजापान\t1\n車椅子\tह्वीलचियर\t\n椅子\tकुर्सी\t\n額\tनिधार\t1")
        ));
        let ja = |text, max| found("given_ja_ne", "1", text, max).unwrap();
        assert_eq!(
            ja("車椅子で日本へ。", 24),
            ["車椅子=ह्वीलचियर?", "日本=जापान"]
        );
        assert_eq!(ja("車椅子で日本へ。", 1), ["日本=जापान"]);
        assert!(ja("日本語を目指す", 24).is_empty());
        assert_eq!(ja("増額と目", 24), ["額=निधार", "目=आँखा?"]);
        assert_eq!(ja("2錠と車椅子", 24), ["錠=गोली?", "車椅子=ह्वीलचियर?"]);
        assert_eq!(found("given_ja_ne", "2", "目", 24), None);

        assert!(give(
            "given_ne_ja",
            Some("7\nढाँट~\tうそをつく\t\nकाठमाडौँ\tカトマンズ\t1")
        ));
        assert_eq!(
            found("given_ne_ja", "7", "काठमाडौंमा ढाँट्छ", 24).unwrap(),
            ["काठमाडौँ=カトマンズ", "ढाँट्छ=うそをつく?"]
        );

        let vi = "x\n座位\ttư thế ngồi\t\n端座位\tngồi ở mép giường\t\n座位\tkhác\t";
        assert!(give("given_ja_vi", Some(vi)));
        assert_eq!(
            found("given_ja_vi", "x", "端座位から座位", 0).unwrap(),
            ["座位=tư thế ngồi?", "端座位=ngồi ở mép giường?"]
        );
        assert!(give("given_ja_vi", None));
        assert_eq!(found("given_ja_vi", "x", "座位", 0), None);
    }
}
