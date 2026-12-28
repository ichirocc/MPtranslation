//! The Japanese speech model writes Latin letters in small letters only (its list of characters has no capitals): an
//! abbreviation the user said (BPSD) came out as bpsd. A word in Latin letters that the user wrote with a capital in
//! the word table is written back their way, where the text has it in small letters as a word of its own. As the
//! phone app's LatinCase.java (magi.588).
use std::collections::HashMap;

#[derive(Default)]
pub struct LatinCase(HashMap<String, String>);

fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Ends of the words in Latin letters and digits, with - . & inside: (from, to) in bytes.
fn words(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let is = |i: usize| i < b.len() && alnum(b[i] as char);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !is(i) {
            i += 1;
            continue;
        }
        let from = i;
        loop {
            while is(i) {
                i += 1;
            }
            if i < b.len() && matches!(b[i], b'-' | b'.' | b'&') && is(i + 1) {
                i += 1;
            } else {
                break;
            }
        }
        out.push((from, i));
    }
    out
}

impl LatinCase {
    /// The words written with a capital, by their small letters; the first one counts.
    pub fn new(list: impl IntoIterator<Item = String>) -> LatinCase {
        let mut m = HashMap::new();
        for w in list {
            let t = w.trim();
            let whole = words(t) == [(0, t.len())];
            if t.len() < 2 || !whole || !t.bytes().any(|c| c.is_ascii_uppercase()) {
                continue;
            }
            m.entry(t.to_ascii_lowercase())
                .or_insert_with(|| t.to_string());
        }
        LatinCase(m)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The text with the user's words in their letters.
    pub fn restore(&self, text: &str) -> String {
        if self.0.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for (from, to) in words(text) {
            let w = &text[from..to];
            // a word with a capital already is left as it is, as is one that is part of a longer one
            if w.bytes().any(|c| c.is_ascii_uppercase()) {
                continue;
            }
            if let Some(mine) = self.0.get(w) {
                out.push_str(&text[last..from]);
                out.push_str(mine);
                last = to;
            }
        }
        out.push_str(&text[last..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(w: &[&str]) -> LatinCase {
        LatinCase::new(w.iter().map(|s| s.to_string()))
    }

    #[test]
    fn the_users_capitals_come_back_for_whole_words_only() {
        let l = of(&["BPSD", "ADL", "SpO2", "T-cane", "さくら棟", "abc", "X"]);
        assert_eq!(
            l.restore("bpsdが強いです。adlは自立。"),
            "BPSDが強いです。ADLは自立。"
        );
        assert_eq!(l.restore("spo2は 96 です"), "SpO2は 96 です");
        assert_eq!(l.restore("t-caneを使います"), "T-caneを使います");
        // part of a longer word, a word that already has a capital, an everyday word
        assert_eq!(l.restore("adls badl Adl"), "adls badl Adl");
        assert_eq!(l.restore("abc x と table"), "abc x と table");
        assert!(of(&["abc", "さくら"]).is_empty());
        assert_eq!(of(&[]).restore("adl"), "adl");
    }

    #[test]
    fn the_first_spelling_counts() {
        assert_eq!(of(&["ADL", "Adl"]).restore("adl"), "ADL");
    }
}
