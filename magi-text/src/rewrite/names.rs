//! PersonNames: people's names in Nepali and Vietnamese speech, given to the model as a hint
//! with さん. The model reads a name that is a word as well as the word (प्रकाशले फोन गर्नुभयो as "the
//! light called", Chị Nga nghỉ as "the Russian woman is off") and दिदी or दाइ after a name as a
//! relative. From Japanese the katakana name is given in its own letters.
use super::source_words;
use super::{stops, tables};
use crate::check::jregex as j;
use crate::glossary::Term;
use crate::in_use::InUse;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// person_names.tsv, which the user can change in the settings.
const NAMES: &str = include_str!("../rules/person_names.tsv");

/// What the user's names do not change.
struct Fixed {
    /// katakana names with さん, or after 名前は
    ja: Vec<Regex>,
    /// राम राम, जय गणेश: gods; गंगा नदी
    god: Regex,
}

static FIXED: LazyLock<Fixed> = LazyLock::new(|| Fixed {
    ja: tables::list("PersonNames.JA")
        .into_iter()
        .map(j::p)
        .collect(),
    god: tables::pattern("PersonNames.GOD"),
});

/// How names are said in one language.
struct Said {
    /// the pattern and what follows the Japanese name (さん, or nothing for one's own)
    rules: Vec<(Regex, &'static str)>,
    near: j::Near,
}

pub(crate) struct Tables {
    ne: Said,
    vi: Said,
    /// "neमिना" (given), "fश्रेष्ठ" (surname), "viNga" -> katakana
    pub(super) kana: HashMap<String, String>,
    /// the other way round, "neミナ", "nefシュレスタ", "viガ"; "" when two names sound the same
    pub(super) own: HashMap<String, String>,
}

pub(crate) static IN_USE: InUse<Tables> = InUse::new(|| read(NAMES));

/// The names of a table, in its order.
#[derive(Default)]
struct Names {
    ne: Vec<String>,
    /// the names that are no word as well
    sure: Vec<String>,
    family: Vec<String>,
    sure_family: Vec<String>,
    vi: Vec<String>,
    /// words that begin like a Vietnamese name (Quân đội = army)
    words: Vec<String>,
    kana: HashMap<String, String>,
    own: HashMap<String, String>,
}

impl Names {
    fn read(rows: &str) -> Names {
        let mut n = Names::default();
        for l in tables::lines(rows) {
            // an empty last column is no column
            let c: Vec<&str> = l.trim_end_matches('\t').split('\t').collect();
            let [kind, spelling, kana, ..] = c[..] else {
                continue;
            };
            let spelling = j::nfc(spelling);
            let spellings = spelling.split('|').map(str::to_string);
            if kind == "vi-word" {
                n.words.extend(spellings);
                continue;
            }
            let first = spelling.split('|').next().unwrap_or_default();
            let prefix = match kind {
                "ne-family" => "nef",
                "vi-family" => "vi",
                k => k,
            };
            let key = format!("{prefix}{}", kana.replace('ー', ""));
            let vietnamese = key.starts_with("vi");
            if c.get(3) != Some(&"heard") {
                let had = n.own.entry(key).or_insert_with(|| first.to_string());
                if vietnamese && had != first {
                    had.clear(); // フオン is Hương or Phương
                }
            }
            if kind == "vi-family" {
                continue;
            }
            let sure = c.len() < 4;
            for name in spellings {
                let key = if kind == "ne-family" { "f" } else { kind };
                n.kana.insert(format!("{key}{name}"), kana.to_string());
                let (all, sure_ones) = match kind {
                    "ne" => (&mut n.ne, Some(&mut n.sure)),
                    "vi" => (&mut n.vi, None),
                    "ne-family" => (&mut n.family, Some(&mut n.sure_family)),
                    _ => (&mut n.family, None),
                };
                if let Some(s) = sure_ones.filter(|_| sure) {
                    s.push(name.clone());
                }
                all.push(name);
            }
        }
        n
    }

    /// The parts of the patterns (source_words.tsv, written from PersonNames.load) that hold the names.
    fn parts(&self) -> [String; 6] {
        let any = |names: &[String]| {
            let mut names: Vec<&String> = names.iter().collect();
            names.sort_by_key(|n| std::cmp::Reverse(n.encode_utf16().count()));
            let names: Vec<String> = names.iter().map(|n| format!("\\Q{n}\\E")).collect();
            names.join("|")
        };
        [
            format!("(?<name>{})", any(&self.ne)),
            format!("(?<name>{})", any(&self.sure)),
            format!("(?<family>{})", any(&self.family)),
            format!("(?<family>{})", any(&self.sure_family)),
            format!(
                "(?!(?:{})(?!\\p{{L}}))(?<name>{})",
                any(&self.words),
                any(&self.vi)
            ),
            format!("(?<family>{})", any(&self.vi)),
        ]
    }
}

pub(crate) fn read(rows: &str) -> Tables {
    /// the names the patterns were written with
    static WRITTEN: LazyLock<[String; 6]> = LazyLock::new(|| Names::read(NAMES).parts());
    let names = Names::read(rows);
    let parts = names.parts();
    let rules = |lang: &str| {
        let written = |pattern: &str| {
            let parts = WRITTEN.iter().zip(&parts);
            parts.fold(pattern.to_string(), |p, (from, to)| p.replace(from, to))
        };
        let rows: Vec<(String, &str)> = source_words::rows(lang)
            .map(|(pattern, after)| (written(pattern), after))
            .collect();
        Said {
            near: j::Near::new(rows.iter().map(|r| r.0.as_str())),
            rules: rows.iter().map(|(p, after)| (j::p(p), *after)).collect(),
        }
    };
    Tables {
        ne: rules("ne-person"),
        vi: rules("vi-person"),
        kana: names.kana,
        own: names.own,
    }
}

impl Tables {
    fn kana(&self, prefix: &str, name: &str) -> Option<&str> {
        self.kana
            .get(&format!("{prefix}{name}"))
            .map(String::as_str)
    }
}

/// `terms` and the names of `text`.
pub fn add(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let names = IN_USE.get();
    let said = match src {
        "ja" => return from_japanese(&names, tgt, text, terms),
        "ne" => &names.ne,
        "vi" => &names.vi,
        _ => return terms,
    };
    let t = j::nfc(text);
    let chars: Vec<char> = t.chars().collect();
    // what is read already is blanked, one mark for one letter
    let mut work = chars.clone();
    if src == "ne" {
        let mut byte = 0;
        let mut at = 0;
        for m in FIXED.god.find_iter(&t).flatten() {
            at += t[byte..m.start()].chars().count();
            let end = at + m.as_str().chars().count();
            work[at..end].fill('\0');
            (byte, at) = (m.end(), end);
        }
    }
    let mut found: Vec<(usize, Term)> = Vec::new();
    let few = |n: &usize, work: &[char]| {
        let new = n.is_multiple_of(j::TOGETHER);
        !new || said
            .near
            .may(n / j::TOGETHER, &work.iter().collect::<String>())
    };
    let mut n = 0;
    while let Some((r, after)) = said.rules.get(n) {
        if !few(&n, &work) {
            n += j::TOGETHER;
            continue;
        }
        n += 1;
        let mut read: String = work.iter().collect();
        let mut from = 0;
        while let Some(c) = r.captures_from_pos(read.as_str(), from).ok().flatten() {
            let Some(m) = c.get(0) else { break };
            let (name, family) = (j::named(&c, "name"), j::named(&c, "family"));
            let get = |prefix: &str, n: &str| names.kana(prefix, n);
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

fn from_japanese(names: &Tables, tgt: &str, text: &str, mut out: Vec<Term>) -> Vec<Term> {
    let own = |key: String| names.own.get(&key).map(String::as_str);
    for r in &FIXED.ja {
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
    let names = IN_USE.get();
    let get = |prefix: &str, n: &str| names.kana(prefix, n);
    match stops::words(ne)[..] {
        [w] => get("ne", w).or_else(|| get("f", w)).map(str::to_string),
        [a, b] => Some(format!("{}・{}", get("ne", a)?, get("f", b)?)),
        _ => None,
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    /// the names read here are those the Java wrote into tables.tsv and into the patterns
    #[test]
    fn the_builtin_table_is_read_as_the_java_reads_it() {
        let n = Names::read(NAMES);
        let java = |name: &str| -> HashMap<String, String> {
            let of = |s: &str| s.to_string();
            tables::pairs(name)
                .into_iter()
                .map(|(k, v)| (of(k), of(v)))
                .collect()
        };
        assert_eq!(n.kana, java("PersonNames.KANA"));
        assert_eq!(n.own, java("PersonNames.OWN"));
        let patterns: Vec<&str> = ["ne-person", "vi-person"]
            .iter()
            .flat_map(|l| source_words::rows(l))
            .map(|(p, _)| p)
            .collect();
        for part in n.parts() {
            assert!(patterns.iter().any(|p| p.contains(&part)), "{part}");
        }
    }

    #[test]
    fn a_name_added_and_a_name_removed() {
        let rows: String = NAMES
            .lines()
            .filter(|l| !l.starts_with("ne\tराम\t"))
            .map(|l| format!("{l}\n"))
            .chain(["ne\tझम्कना\tジャムカナ\n".to_string()])
            .collect();
        let (was, now) = (read(NAMES), read(&rows));
        let reads = |t: &Tables, s: &str| t.ne.rules.iter().any(|(r, _)| j::is_match(r, s));
        assert!(reads(&was, "राम दाइलाई बोलाउनुहोस्।") && !reads(&now, "राम दाइलाई बोलाउनुहोस्।"));
        assert!(!reads(&was, "झम्कना दिदी आउनुभयो।") && reads(&now, "झम्कना दिदी आउनुभयो।"));
        assert_eq!(now.kana("ne", "झम्कना"), Some("ジャムカナ"));
    }
}
