//! Care and medical glossary for ja <-> ne, ported from MagiTranslator (jane/Glossary.java).
//! Terms found in the source are given to PLaMo 3 Translate as a PFML3 glossary block placed
//! right before the current input:
//!   <|plamo:tag|>glossary<|plamo:index|>SOURCE_TERM<|plamo:item|>TARGET_TERM ...
//! Matching follows the Java original:
//!  * Japanese: longest term first, a matched span is not reused, and a term followed by a
//!    derivational suffix (語人製産風式的) is skipped (日本語 is not 日本).
//!  * Nepali: a term starts a word and ends it or is followed by a case marker (काठमाडौंमा);
//!    ँ and ं are equal; a term ending in "~" is a verb stem and takes the whole word.
//!  * At most MAX_TERMS terms, returned in source order.
//!
//! Built-in lists are embedded from core/data; a facility can add or override terms with
//! glossary_ja_ne.tsv / glossary_ne_ja.tsv next to the models (same format).

use std::path::Path;

const BUILTIN_JA_NE: &str = include_str!("../../core/data/glossary_ja_ne.tsv");
const BUILTIN_NE_JA: &str = include_str!("../../core/data/glossary_ne_ja.tsv");

pub const MAX_TERMS: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    pub source: String,
    pub target: String,
}

#[derive(Clone, Debug)]
struct Entry {
    source: String,
    target: String,
    key: Vec<char>,
    stem: bool,
}

#[derive(Default, Clone)]
pub struct Glossary {
    ja_ne: Vec<Entry>,
    ne_ja: Vec<Entry>,
}

fn is_ne_letter(c: char) -> bool {
    let u = c as u32;
    (0x0900..=0x0963).contains(&u) || (0x0966..=0x097F).contains(&u)
}
fn is_ne_sign(c: char) -> bool {
    (0x093E..=0x094D).contains(&(c as u32))
}
fn is_compound_suffix(c: char) -> bool {
    "語人製産風式的".contains(c)
}
fn fold(c: char) -> char {
    if c == '\u{0901}' {
        '\u{0902}' // ँ == ं
    } else {
        c
    }
}

const CASE_MARKERS: &[&str] = &[
    "मा",
    "बाट",
    "को",
    "का",
    "की",
    "ले",
    "लाई",
    "संग",
    "तिर",
    "देखि",
    "सम्म",
    "हरू",
    "भन्दा",
    "मै",
];

/// A case marker at w[i..], not followed by a vowel sign/virama.
fn case_marker_at(w: &[char], i: usize) -> bool {
    CASE_MARKERS.iter().any(|m| {
        let m: Vec<char> = m.chars().collect();
        if i + m.len() > w.len() || w[i..i + m.len()] != m[..] {
            return false;
        }
        let e = i + m.len();
        !(e < w.len() && is_ne_sign(w[e]))
    })
}

fn find_from(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&p| hay[p..p + needle.len()] == *needle)
}

fn trim(s: &str) -> &str {
    let t = s.trim_matches([' ', '\t', '\r', '\n']);
    t.strip_prefix('\u{FEFF}').unwrap_or(t)
}

impl Glossary {
    pub fn load_builtin(&mut self) {
        self.ja_ne.clear();
        self.ne_ja.clear();
        parse(BUILTIN_JA_NE, &mut self.ja_ne);
        parse(BUILTIN_NE_JA, &mut self.ne_ja);
        self.sort_all();
    }

    /// Adds the facility's lists; an entry with the same source replaces the built-in one.
    /// Missing files are fine. Returns the number of entries read.
    pub fn load_user(&mut self, dir: &Path) -> usize {
        let mut n = 0;
        for (name, into) in [
            ("glossary_ja_ne.tsv", &mut self.ja_ne),
            ("glossary_ne_ja.tsv", &mut self.ne_ja),
        ] {
            if let Ok(bytes) = std::fs::read(dir.join(name)) {
                n += parse(&String::from_utf8_lossy(&bytes), into);
            }
        }
        self.sort_all();
        n
    }

    pub fn len(&self) -> usize {
        self.ja_ne.len() + self.ne_ja.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn terms_ja_ne(&self, ja: &str) -> Vec<Term> {
        let mut out = Vec::new();
        let mut at = Vec::new();
        if ja.is_empty() || self.ja_ne.is_empty() {
            return out;
        }
        let mut work: Vec<char> = ja.chars().collect();
        for e in &self.ja_ne {
            let k = &e.key;
            let mut found = false;
            let mut pos = 0;
            while let Some(p) = find_from(&work, k, pos) {
                let end = p + k.len();
                if end < work.len() && is_compound_suffix(work[end]) {
                    pos = p + 1;
                    continue;
                }
                if !found {
                    at.push((p, out.len()));
                    out.push(Term {
                        source: e.source.clone(),
                        target: e.target.clone(),
                    });
                    found = true;
                }
                work[p..end].iter_mut().for_each(|c| *c = '\0');
                pos = end;
            }
        }
        limit(out, at)
    }

    pub fn terms_ne_ja(&self, ne: &str) -> Vec<Term> {
        let mut out = Vec::new();
        let mut at = Vec::new();
        if ne.is_empty() || self.ne_ja.is_empty() {
            return out;
        }
        let orig: Vec<char> = ne.chars().collect();
        let mut work: Vec<char> = orig.iter().map(|&c| fold(c)).collect();
        for e in &self.ne_ja {
            let k = &e.key;
            let mut found = false;
            let mut pos = 0;
            while let Some(p) = find_from(&work, k, pos) {
                if p > 0 && is_ne_letter(work[p - 1]) {
                    pos = p + 1;
                    continue;
                }
                let mut end = p + k.len();
                if e.stem {
                    while end < work.len() && is_ne_letter(work[end]) {
                        end += 1;
                    }
                } else if end < work.len() && is_ne_letter(work[end]) && !case_marker_at(&work, end)
                {
                    pos = p + 1;
                    continue;
                }
                if !found {
                    // a stem gives the word as written (सर्कियो), like the Java original
                    let source = if e.stem {
                        orig[p..end].iter().collect()
                    } else {
                        e.source.clone()
                    };
                    at.push((p, out.len()));
                    out.push(Term {
                        source,
                        target: e.target.clone(),
                    });
                    found = true;
                }
                work[p..end].iter_mut().for_each(|c| *c = '\0');
                pos = end;
            }
        }
        limit(out, at)
    }

    fn sort_all(&mut self) {
        // Stable sort: longest keys first, file order among equals.
        self.ja_ne.sort_by_key(|t| std::cmp::Reverse(t.key.len()));
        self.ne_ja.sort_by_key(|t| std::cmp::Reverse(t.key.len()));
    }
}

fn parse(text: &str, into: &mut Vec<Entry>) -> usize {
    let mut n = 0;
    for line in text.lines() {
        let l = trim(line);
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let Some((src, rest)) = l.split_once('\t') else {
            continue;
        };
        let src = trim(src);
        let tgt = trim(rest.split('\t').next().unwrap_or(""));
        if src.is_empty() || tgt.is_empty() || src.contains("<|") || tgt.contains("<|") {
            continue;
        }
        let stem = src.len() > 1 && src.ends_with('~');
        let source = if stem { &src[..src.len() - 1] } else { src }.to_string();
        let key: Vec<char> = source.chars().map(fold).collect();
        let e = Entry {
            source,
            target: tgt.to_string(),
            key,
            stem,
        };
        match into.iter_mut().find(|x| x.key == e.key && x.stem == e.stem) {
            Some(x) => *x = e,
            None => into.push(e),
        }
        n += 1;
    }
    n
}

fn limit(found: Vec<Term>, mut at: Vec<(usize, usize)>) -> Vec<Term> {
    at.truncate(MAX_TERMS); // longest terms were found first
    at.sort();
    at.into_iter().map(|(_, i)| found[i].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(v: &[Term], s: &str, t: &str) -> bool {
        v.iter().any(|x| x.source == s && x.target == t)
    }

    #[test]
    fn glossary() {
        let mut g = Glossary::default();
        g.load_builtin();
        assert!(g.len() > 250);
        let t = g.terms_ja_ne("車椅子への移乗を手伝います。");
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].source, "車椅子");
        assert_eq!(t[1].source, "移乗");
        assert!(has(&g.terms_ja_ne("おむつを替えます"), "おむつ", "डायपर"));
        assert!(g.terms_ja_ne("今日はいい天気です。").is_empty());
        assert!(g.terms_ja_ne("").is_empty());

        assert!(has(&g.terms_ne_ja("उहाँलाई बेडसोर छ।"), "बेडसोर", "褥瘡"));
        assert!(has(
            &g.terms_ne_ja("बेडसोरमा मलम लगाउनुहोस्।"),
            "बेडसोर",
            "褥瘡"
        ));
        assert!(!has(&g.terms_ne_ja("अबेडसोर"), "बेडसोर", "褥瘡"));
        assert!(!has(&g.terms_ne_ja("बेडसोरी"), "बेडसोर", "褥瘡"));
        assert!(has(
            &g.terms_ne_ja("हजुरआमा पानी पिउँदा सर्कियो।"),
            "सर्कियो",
            "むせる"
        ));
        assert!(has(&g.terms_ne_ja("उहाँ सर्किनुभयो।"), "सर्किनुभयो", "むせる"));
        assert!(g.terms_ne_ja("आज मौसम राम्रो छ।").is_empty());

        let many = "車椅子、おむつ、移乗、".repeat(40);
        assert!(g.terms_ja_ne(&many).len() <= MAX_TERMS);

        let dir = std::env::temp_dir().join(format!("magi_gloss_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("glossary_ja_ne.tsv"),
            "\u{FEFF}# facility\n車椅子\tव्हीलचेयर\nナースコール\tनर्स कल\n悪い\t<|plamo:tag|>\n",
        )
        .unwrap();
        assert_eq!(g.load_user(&dir), 2);
        assert!(has(&g.terms_ja_ne("車椅子を押します"), "車椅子", "व्हीलचेयर"));
        assert!(has(
            &g.terms_ja_ne("ナースコールを押してください"),
            "ナースコール",
            "नर्स कल"
        ));
        assert!(g.terms_ja_ne("悪いです").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
