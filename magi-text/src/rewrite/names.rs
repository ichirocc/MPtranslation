//! PersonNames: people's names in Nepali and Vietnamese speech, given to the model as a hint
//! with さん. The model reads a name that is a word as well as the word (प्रकाशले फोन गर्नुभयो as "the
//! light called", Chị Nga nghỉ as "the Russian woman is off") and दिदी or दाइ after a name as a
//! relative. From Japanese the katakana name is given in its own letters.
use super::source_words;
use super::{stops, tables};
use crate::check::jregex as j;
use crate::glossary::Term;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

struct Tables {
    /// the pattern and what follows the Japanese name (さん, or nothing for one's own)
    ne: Vec<(Regex, &'static str)>,
    vi: Vec<(Regex, &'static str)>,
    /// katakana names with さん, or after 名前は
    ja: Vec<Regex>,
    /// राम राम, जय गणेश: gods; गंगा नदी
    god: Regex,
    /// "neमिना" (given), "fश्रेष्ठ" (surname), "viNga" -> katakana
    kana: HashMap<&'static str, &'static str>,
    /// the other way round, "neミナ", "nefシュレスタ", "viガ"; "" when two names sound the same
    own: HashMap<&'static str, &'static str>,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let rules = |lang: &str| source_words::rules(lang).into_iter().collect();
    Tables {
        ne: rules("ne-person"),
        vi: rules("vi-person"),
        ja: tables::list("PersonNames.JA")
            .into_iter()
            .map(j::p)
            .collect(),
        god: tables::pattern("PersonNames.GOD"),
        kana: tables::map("PersonNames.KANA"),
        own: tables::map("PersonNames.OWN"),
    }
});

/// `terms` and the names of `text`.
pub fn add(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let rules = match src {
        "ja" => return from_japanese(tgt, text, terms),
        "ne" => &T.ne,
        "vi" => &T.vi,
        _ => return terms,
    };
    let t = j::nfc(text);
    let chars: Vec<char> = t.chars().collect();
    // what is read already is blanked, one mark for one letter
    let mut work = chars.clone();
    if src == "ne" {
        let mut byte = 0;
        let mut at = 0;
        for m in T.god.find_iter(&t).flatten() {
            at += t[byte..m.start()].chars().count();
            let end = at + m.as_str().chars().count();
            work[at..end].fill('\0');
            (byte, at) = (m.end(), end);
        }
    }
    let mut found: Vec<(usize, Term)> = Vec::new();
    for (r, after) in rules {
        let mut read: String = work.iter().collect();
        let mut from = 0;
        while let Some(c) = r.captures_from_pos(read.as_str(), from).ok().flatten() {
            let Some(m) = c.get(0) else { break };
            let (name, family) = (j::named(&c, "name"), j::named(&c, "family"));
            let get = |prefix: &str, n: &str| T.kana.get(format!("{prefix}{n}").as_str()).copied();
            let mut kana = name.and_then(|n| get(src, n)).map(str::to_string);
            if let Some(f) = family {
                let family = |prefix: &str| get(prefix, f).unwrap_or_default().to_string();
                kana = Some(match kana {
                    None => family("f"),
                    Some(k) => format!("{k}・{}", family(if src == "vi" { "vi" } else { "f" })),
                });
            }
            let start = read[..m.start()].chars().count();
            let end = start + m.as_str().chars().count();
            let said: String = chars[start..end].iter().collect();
            let len = name.or(family).unwrap_or("").chars().count();
            // said twice, or a term already (कान्छी बहिनी=末の妹)
            let known = found.iter().any(|(_, f)| f.source == said)
                || terms
                    .iter()
                    .any(|g| g.source.chars().count() > len && g.source.contains(&said));
            if !known {
                let target = format!("{}{after}", kana.unwrap_or_default());
                found.push((
                    start,
                    Term {
                        source: said,
                        target,
                    },
                ));
            }
            if end == start {
                break;
            }
            work[start..end].fill('\0');
            // the text up to `end` has other lengths in bytes now
            let next = work[..end].iter().map(|c| c.len_utf8()).sum();
            drop(c);
            read = work.iter().collect();
            from = next;
        }
    }
    if found.is_empty() {
        return terms;
    }
    // सुनिता=スニタ inside सुनिता दिदी=スニタさん
    let mut out: Vec<Term> = terms
        .into_iter()
        .filter(|g| !found.iter().any(|(_, f)| f.source.contains(&g.source)))
        .collect();
    found.sort_by_key(|f| f.0);
    out.extend(found.into_iter().map(|f| f.1));
    out
}

fn from_japanese(tgt: &str, text: &str, mut out: Vec<Term>) -> Vec<Term> {
    let own = |key: String| T.own.get(key.as_str()).copied();
    for r in &T.ja {
        for c in r.captures_iter(text).flatten() {
            let bare = |s: &str| s.replace('ー', "");
            let k = bare(j::named(&c, "name").unwrap_or(""));
            let given = own(format!("{tgt}{k}")).or_else(|| own(format!("{tgt}f{k}")));
            let last = match j::named(&c, "family") {
                None => Some(""),
                Some(f) => own(format!("{tgt}f{}", bare(f))),
            };
            let (Some(given), Some(last)) = (given.filter(|g| !g.is_empty()), last) else {
                continue;
            };
            let said = j::group(&c, 0);
            let name = j::trim(&format!("{given} {last}")).to_string();
            // the dictionary's own spelling of the name comes first
            if out.iter().any(|g| {
                g.source.contains(said) || (said.contains(&g.source) && !name.contains(&g.target))
            }) {
                continue;
            }
            out.retain(|g| !said.contains(&g.source));
            out.push(Term {
                source: said.to_string(),
                target: name,
            });
        }
    }
    out
}

/// The Japanese spelling of a Nepali given name, surname or both.
pub fn kana(ne: &str) -> Option<String> {
    let get = |prefix: &str, n: &str| T.kana.get(format!("{prefix}{n}").as_str()).copied();
    match stops::words(ne)[..] {
        [w] => get("ne", w).or_else(|| get("f", w)).map(str::to_string),
        [a, b] => Some(format!("{}・{}", get("ne", a)?, get("f", b)?)),
        _ => None,
    }
}
