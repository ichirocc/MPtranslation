//! PersonNames: Nepali and Vietnamese people's names as glossary hints with their Japanese
//! spelling (आशा दिदी = アシャさん), and the other way, katakana names in Japanese with their
//! own spelling (アシャさん = आशा). The model read names as ordinary words: आशा as "hope".
//! The names are in `rules/person_names.tsv` (the Android app's resource).
use super::tables;
use crate::check::jregex as j;
use crate::glossary::Term;
use fancy_regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::LazyLock;

const NAMES: &str = include_str!("../rules/person_names.tsv");
const LETTER: &str = r"[\u0900-\u0963\u0966-\u097F]";
const TITLE: &str = "(?:सर|म्याडम|म्याम|मिस|जी|ज्यू|दाइ|दाई|दाजु|भाइ|भाई|दिदी|दिदि|बहिनी|बहिनि)";
const CASE: &str = "(?:ले|लाई|को|का|की|सँग|संग|सित|कहाँ|बाट)?";
const POLITE: &str = "नु(?:हुन्छ|हुन्न|हुँदै|हुन्थ्यो|भयो|भएको|भएन)";
const VI_TITLE: &str = "(?:[Aa]nh|[Cc]hị|[Ee]m|[Cc]ô|[Cc]hú|[Bb]ác|[Ôô]ng|[Bb]à|[Cc]ậu|[Dd]ì)";
const VI_END: &str = r"(?!\p{L}| ?\p{Lu})";

struct Rule {
    p: Regex,
    /// さん, or nothing for the speaker's own name
    after: &'static str,
}

struct Names {
    /// "ne" + मिना -> ミナ, "f" + surname, "vi" + Vietnamese name
    kana: HashMap<String, String>,
    /// the other way round, without ー
    own: HashMap<String, String>,
    vietnamese: Vec<String>,
    ne: Vec<Rule>,
    vi: Vec<Rule>,
    god: Regex,
    ja: [Regex; 2],
}

/// Pattern.quote of each, the longest first
fn any(names: &[String]) -> String {
    let mut l: Vec<&String> = names.iter().collect();
    l.sort_by_key(|n| std::cmp::Reverse(n.encode_utf16().count()));
    l.iter().map(|n| j::quote(n)).collect::<Vec<_>>().join("|")
}

static N: LazyLock<Names> = LazyLock::new(|| {
    let (mut ne, mut sure, mut family, mut sure_family, mut vi, mut words) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut kana, mut own) = (HashMap::new(), HashMap::<String, String>::new());
    for line in NAMES.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let mut n = f.len();
        while n > 0 && f[n - 1].is_empty() {
            n -= 1;
        }
        if line.starts_with('#') || n < 3 {
            continue;
        }
        if f[0] == "vi-word" {
            words.extend(j::nfc(f[1]).split('|').map(str::to_string));
            continue;
        }
        let spelling = j::nfc(f[1]);
        let first = spelling.split('|').next().unwrap_or("").to_string();
        let kind = match f[0] {
            "ne-family" => "nef",
            "vi-family" => "vi",
            k => k,
        };
        let key = format!("{kind}{}", f[2].replace('ー', ""));
        match own.get(&key) {
            None => {
                own.insert(key, first.clone());
            }
            // フオン is Hương or Phương
            Some(had) if key.starts_with("vi") && *had != first => {
                own.insert(key, String::new());
            }
            _ => {}
        }
        if f[0] == "vi-family" {
            continue;
        }
        for name in spelling.split('|') {
            let k = if f[0] == "ne-family" { "f" } else { f[0] };
            kana.insert(format!("{k}{name}"), f[2].to_string());
            match f[0] {
                "ne" => ne.push(name.to_string()),
                "vi" => vi.push(name.to_string()),
                _ => family.push(name.to_string()),
            }
            if n < 4 && f[0] == "ne" {
                sure.push(name.to_string());
            }
            if n < 4 && f[0] == "ne-family" {
                sure_family.push(name.to_string());
            }
        }
    }
    let start = format!("(?<!{LETTER})");
    let end = format!("(?!{LETTER})");
    let first = format!(
        "(?:(?<=^|[।.!?,]\\s{{0,3}})|(?<={start}(?:आज|भोलि|हिजो|अहिले|बिहान|बेलुका|राति|भर्खर|र|अनि)\\s))"
    );
    let name = format!("(?<name>{})", any(&ne));
    let last = format!("(?<family>{})", any(&family));
    let none = "(?<family>(?!))?";
    let sure = any(&sure);
    let sure_family = any(&sure_family);
    let rule = |p: String, after: &'static str| Rule { p: j::p(&p), after };
    let ne_rules = vec![
        // मेरो नाम आशा हो: one's own name has no さん
        rule(format!("(?<={start}नाम\\s{{1,3}}(?:चाहिँ\\s)?){name}(?:\\s+{last})?(?=\\s+(?:हो|थियो|रहेछ|हुनुपर्छ){end})"), ""),
        rule(format!("(?<={start}म\\s){name}(?:\\s+{last})?(?=\\s+(?:हुँ|हूँ|बोल्दै|बोलेको))"), ""),
        // आशा दिदी, सुनिता श्रेष्ठ जी, थापा सर
        rule(format!("{start}{name}(?:\\s+{last})?\\s+{TITLE}(?={CASE}{end})"), "さん"),
        rule(format!("{start}(?<name>(?!))?{last}\\s+{TITLE}(?={CASE}{end})"), "さん"),
        // called, told, asked
        rule(format!("{start}{name}{none}(?=लाई\\s+(?:फोन|बोलाउ|भन्न|भनि|सोध|भेट|खबर))"), "さん"),
        // who said it, who came: with the honorific verb
        rule(format!("{first}{name}{none}(?=ले\\s[^।.!?]{{0,40}}(?:भन्|सोध्|बोलाउ|ल्याउ|लेख्|सिकाउ|खुवाउ|(?:फोन|काम|मद्दत|सफा)\\s+गर्|औषधि\\s+(?:खा|दि)|खाना\\s+(?:खा|पकाउ|दि)){POLITE})"), "さん"),
        rule(format!("{first}{name}{none}(?=\\s+(?:(?:आज|भोलि|हिजो|अहिले|पनि|कहाँ|कहिले|कति|बजे|बिदामा|बिरामी|घर|कोठामा|अब|यहाँ|त्यहाँ|फेरि)\\s+){{0,3}}(?:आउ|जा|बस्|सुत्|लड्|उठ्|हु|पुग्|आइपुग्|फर्क|निस्क){POLITE})"), "さん"),
        rule(format!("{start}{name}{none}(?=को\\s+(?:ड्युटी|डिउटी|पालो|फोन|सिफ्ट|बिदा|जन्मदिन|झोला){end})"), "さん"),
        // my friend Bikas, Dr. Asha: not साथी माया गर्छ (loves), छोरा बिना (without), छोरी जीवन (life)
        rule(format!("(?<={start}(?:साथी|छोरी|छोरा|श्रीमान|श्रीमती|बहिनी|भाइ|नर्स|डाक्टर)\\s)(?!(?:बिना|ज[ीि][वब]न|माया|प्रेम|मान|धन|राज|पूर्ण|विश्व){end}){name}(?:\\s+{last})?(?={CASE}{end}(?!\\s+(?:गर|लाग|देख|लेख|पढ|भयो|भए|हुन|छ)))"), ""),
        // names that are nothing else
        rule(format!("{start}(?<name>{sure})(?:\\s+{last})?(?={CASE}{end}[^।.!?]*नु(?:हुन्छ|हुन्न|हुँदै|भयो|भएको|भएन|होस्))"), "さん"),
        rule(format!("{start}(?<name>{sure})(?:\\s+{last})?(?={CASE}{end})"), ""),
        rule(format!("(?<={start}थर\\s)(?<name>(?!))?{last}(?=\\s+हो{end})"), ""),
        rule(format!("{start}(?<name>(?!))?(?<family>{sure_family})(?={CASE}{end}[^।.!?]*नु(?:हुन्छ|हुन्न|हुँदै|भयो|भएको|भएन|होस्))"), "さん"),
        rule(format!("{start}(?<name>(?!))?(?<family>{sure_family})(?={CASE}{end})"), ""),
    ];
    // chị Thanh Mai, not the first part of a word: Quân đội (army), Nam tước (baron)
    let all_vi = any(&vi);
    let vi_name = format!(
        "(?!(?:{})(?!\\p{{L}}))(?<name>{all_vi})(?: (?<family>{all_vi}))?",
        any(&words)
    );
    let vi_rules = vec![
        // not trẻ em Mỹ (American children), quyền anh (boxing), các anh Đức (the Germans)
        rule(format!("(?<!\\p{{L}}|[Đđ]àn |[Tt]rẻ |[Qq]uyền |[Tt]iếng )(?<!(?:[Cc]ác|[Mm]ấy|[Nn]hững|[Hh]ai|[Bb]a|[Nn]hiều|[Mm]ột|\\d) (?={VI_TITLE} (?:Đức|Mỹ|Nga|Thái|Việt|Anh|Hàn)))(?!Anh Quốc){VI_TITLE} {vi_name}{VI_END}"), "さん"),
        rule(format!("(?<!\\p{{L}})[Bb]ạn (?!Nga|Việt|Thái|Anh|Mỹ|Quốc|Trung){vi_name}{VI_END}"), "さん"),
        rule(format!("(?<!\\p{{L}})(?!Anh ){vi_name}(?= ơi(?!\\p{{L}}))"), "さん"),
        // em tên Nga, not một tên Mỹ (an American)
        rule(format!("(?<=(?:[Tt]ên|[Tt]ên là|[Tt]ên (?:em|cháu|tôi)(?: là)?) )(?<!(?<!(?:[Ee]m|[Tt]ôi|[Cc]háu|[Cc]on|[Cc]ô|[Cc]hú|[Cc]hị|[Aa]nh|[Bb]ác|[Ôô]ng|[Bb]à|[Bb]ạn|ấy|là|có) )[Tt]ên (?=Đức|Mỹ|Nga|Thái|Việt|Anh|Hàn)){vi_name}{VI_END}"), ""),
        // tôi là Nam, not Cha tôi là ... (my father is)
        rule(format!("(?<=(?:^|[.,!?] |[Dd]ạ,? |[Vv]âng,? |[Cc]hào (?:anh|chị|cô|chú|bác|ông|bà) )(?:[Tt]ôi|[Ee]m|[Cc]háu) là ){vi_name}{VI_END}"), ""),
    ];
    let katakana = "(?<name>[ァ-ヺー]{1,9})(?:[・ ](?<family>[ァ-ヺー]{1,9}))?";
    Names {
        kana,
        own,
        vietnamese: vi,
        ne: ne_rules,
        vi: vi_rules,
        god: tables::pattern("PersonNames.GOD"),
        ja: [
            j::p(&format!("(?<![ァ-ヺー・お]){katakana}(?=\\s?(?:さん|さま|様|くん|君|ちゃん|先生|先輩)|と(?:申し|いいます|言います))")),
            j::p(&format!("(?<=名前は|名は|私は|わたしは|僕は|担当の|職員の|スタッフの|介護士の|看護師の){katakana}(?=です|だ|。|$)")),
        ],
    }
});

fn group<'a>(c: &Captures<'a, str>, name: &str) -> Option<&'a str> {
    c.name(name).map(|m| m.as_str())
}

/// Java's string concatenation of a value that may be null.
fn or_null(s: Option<&String>) -> String {
    s.map_or("null".to_string(), String::clone)
}

/// A filler of the same length in UTF-8 that no pattern takes for a letter or a space (the
/// Java code writes U+0000 over what was found).
fn blank(c: char) -> char {
    match c.len_utf8() {
        1 => '\0',
        2 => '\u{80}',
        3 => '\u{FFFF}',
        _ => '\u{10FFFF}',
    }
}

fn blank_range(work: &mut String, from: usize, to: usize) {
    let filled: String = work[from..to].chars().map(blank).collect();
    work.replace_range(from..to, &filled);
}

/// `terms` and the names of `text`.
pub fn add(src: &str, tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    if text.is_empty() {
        return terms;
    }
    if src == "ja" {
        return from_japanese(tgt, text, terms);
    }
    let rules = match src {
        "ne" => &N.ne,
        "vi" => &N.vi,
        _ => return terms,
    };
    let t = j::nfc(text);
    let mut work = t.clone();
    if src == "ne" {
        let found: Vec<(usize, usize)> = N
            .god
            .find_iter(&t)
            .flatten()
            .map(|m| (m.start(), m.end()))
            .collect();
        for (a, b) in found {
            blank_range(&mut work, a, b);
        }
    }
    let mut at: Vec<(usize, usize)> = Vec::new();
    let mut found: Vec<Term> = Vec::new();
    for r in rules {
        let mut from = 0;
        while let Some(m) = r.p.captures_from_pos(work.as_str(), from).ok().flatten() {
            let all = m.get(0).unwrap();
            let (start, end) = (all.start(), all.end());
            let name = group(&m, "name").map(str::to_string);
            let family = group(&m, "family").map(str::to_string);
            drop(m);
            let (name, family) = (name.as_deref(), family.as_deref());
            let mut kana: Option<String> = N
                .kana
                .get(&format!("{src}{}", name.unwrap_or("null")))
                .cloned();
            if let Some(f) = family {
                let fk = if src == "vi" { "vi" } else { "f" };
                kana = Some(match kana {
                    None => or_null(N.kana.get(&format!("f{f}"))),
                    Some(k) => format!("{k}・{}", or_null(N.kana.get(&format!("{fk}{f}")))),
                });
            }
            let said = &t[start..end];
            let own_name = name.or(family).unwrap_or("");
            // said twice, or a term already (कान्छी बहिनी=末の妹)
            let known = found.iter().any(|f| f.source == said)
                || terms.iter().any(|g| {
                    g.source.encode_utf16().count() > own_name.encode_utf16().count()
                        && g.source.contains(said)
                });
            if !known {
                at.push((start, found.len()));
                found.push(Term {
                    source: said.to_string(),
                    target: format!("{}{}", kana.unwrap_or_else(|| "null".to_string()), r.after),
                });
            }
            blank_range(&mut work, start, end);
            from = if end > from { end } else { end + 1 };
            if from > work.len() {
                break;
            }
        }
    }
    if found.is_empty() {
        return terms;
    }
    // सुनिता=スニタ inside सुनिता दिदी=スニタさん
    let mut out: Vec<Term> = terms
        .into_iter()
        .filter(|g| !found.iter().any(|f| f.source.contains(&g.source)))
        .collect();
    at.sort_by_key(|a| a.0);
    for (_, i) in at {
        out.push(found[i].clone());
    }
    out
}

fn own(tgt: &str, kana: &str) -> Option<&'static String> {
    let k = kana.replace('ー', "");
    N.own
        .get(&format!("{tgt}{k}"))
        .or_else(|| N.own.get(&format!("{tgt}f{k}")))
}

fn from_japanese(tgt: &str, text: &str, terms: Vec<Term>) -> Vec<Term> {
    let mut out = terms;
    for p in &N.ja {
        let found: Vec<(String, String, Option<String>)> = p
            .captures_iter(text)
            .flatten()
            .map(|m| {
                (
                    m.get(0).unwrap().as_str().to_string(),
                    group(&m, "name").unwrap_or("").to_string(),
                    group(&m, "family").map(str::to_string),
                )
            })
            .collect();
        for (said, name, family) in found {
            let Some(given) = own(tgt, &name) else {
                continue;
            };
            let last = match &family {
                None => Some(String::new()),
                Some(f) => N
                    .own
                    .get(&format!("{tgt}f{}", f.replace('ー', "")))
                    .cloned(),
            };
            let Some(last) = last else { continue };
            if given.is_empty() {
                continue;
            }
            let own = j::trim(&format!("{given} {last}")).to_string();
            // the dictionary's own spelling of the name comes first
            let known = out.iter().any(|g| {
                g.source.contains(&said) || (said.contains(&g.source) && !own.contains(&g.target))
            });
            if known {
                continue;
            }
            out.retain(|g| !said.contains(&g.source));
            out.push(Term {
                source: said,
                target: own,
            });
        }
    }
    out
}

/// The Japanese spelling of a Nepali given name, surname or both, or None.
pub fn kana(ne: &str) -> Option<String> {
    let w: Vec<&str> = j::split(ne, &WHITE);
    let w: Vec<&str> = if w.is_empty() { vec![""] } else { w };
    let given = N.kana.get(&format!("ne{}", w[0]));
    let last = N.kana.get(&format!("f{}", w[w.len() - 1]));
    match (w.len(), given, last) {
        (1, Some(g), _) => Some(g.clone()),
        (1, None, l) => l.cloned(),
        (2, Some(g), Some(l)) => Some(format!("{g}・{l}")),
        _ => None,
    }
}

static WHITE: LazyLock<Regex> = LazyLock::new(|| j::p(r"\s+"));

/// The Vietnamese given names, as they are written (with a capital).
pub fn vietnamese() -> &'static [String] {
    &N.vietnamese
}
