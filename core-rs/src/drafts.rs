//! The lines of the built-in phrase book whose translation is still a draft (falls, restraint and
//! rights, end of life: no native speaker has read them): the screen says so under the
//! translation. They stand between two comments of the table, which its reader passes over
//! (the Android app's jane.DraftPhrases).
use std::collections::HashSet;
use std::sync::LazyLock;

const TABLE: &str = include_str!("../../magi-text/src/phrases/builtin.tsv");

static DRAFTS: LazyLock<HashSet<String>> = LazyLock::new(|| lines(TABLE));

fn lines(table: &str) -> HashSet<String> {
    let mut inside = false;
    let mut found = HashSet::new();
    for l in table.lines() {
        if l.starts_with("#[draft") {
            inside = true;
        } else if l.starts_with("#draft]") {
            inside = false;
        } else if inside && !l.starts_with('#') {
            let to = l.split('\t').nth(1).map(key).unwrap_or_default();
            if !to.is_empty() {
                found.insert(to);
            }
        }
    }
    found
}

/// Whether a translation as it is shown is one of them, or several sentences with one of them.
pub fn is_draft(shown: &str) -> bool {
    let has = |s: &str| DRAFTS.contains(&key(s));
    has(shown) || shown.split(['।', '?', '!', '\n']).any(has)
}

fn key(ne: &str) -> String {
    ne.chars()
        .filter(|c| !c.is_whitespace() && !"।.?!|".contains(*c))
        .map(|c| match c {
            '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lines_nobody_has_read() {
        let table =
            "甲\tपहिले हेर्नुहोस्\tja>ne\n#[draft x\n乙\tलडेपछि ३ पटक हेर्नुहोस्\tja>ne\n#draft]\n丙\tअन्त\n";
        assert_eq!(lines(table).len(), 1);
        assert_eq!(DRAFTS.len(), 84);
        let book = crate::phrases::PhraseBook::builtin();
        let inside = TABLE.split("#[draft").nth(1).unwrap();
        let ja = inside.lines().nth(1).unwrap().split('\t').next().unwrap();
        let ne = book.lookup_ja_ne(ja).unwrap();
        assert!(is_draft(&ne) && is_draft(&format!("धन्यवाद। {ne}")));
        assert!(!is_draft("धन्यवाद।"));
    }
}
