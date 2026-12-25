//! Everyday, OJT, care-floor and seasonal reversal traps (jane.ir.Traps).
use super::jregex::{self as j, group, p};
use fancy_regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| p($pat));
    };
}
fn m(r: &Regex, s: &str) -> bool {
    j::is_match(r, s)
}

re!(
    JA_MORE,
    "もう少し|もうちょっと|あと少し|もう一度|もういちど"
);
re!(JA_DONE, "終わ|済|完了|しまい|ました");
re!(NE_DONE, "सकियो|सकिएको|सकिसक्यो|सकिसकेको");
re!(JA_LEND_REQ, "貸して(ください|下さい|もらえ|くれ|いただけ)");
re!(JA_BORROW, "借り(て|ます|たい|る|ても)");
re!(NE_TAKE_IMP, "सापटी\\s*लिनुहोस्");
re!(NE_GIVE_SELF, "सापटी\\s*दि(न्छु|न्छौं|एँ|एको छु)");
re!(JA_MEDICINE, "薬[^。]*飲");
re!(NE_DRINK_MEDICINE, "औषधि[^।]{0,15}पि(उ|औं|ए|इ|यो)");

pub fn adverb_reversed(ja: &str, ne: &str) -> bool {
    m(&JA_MORE, ja) && !m(&JA_DONE, ja) && m(&NE_DONE, ne)
}
pub fn direction_reversed(ja: &str, ne: &str) -> bool {
    if m(&JA_LEND_REQ, ja) {
        return m(&NE_TAKE_IMP, ne);
    }
    m(&JA_BORROW, ja) && m(&NE_GIVE_SELF, ne)
}
pub fn medicine_drink(ja: &str, ne: &str) -> bool {
    m(&JA_MEDICINE, ja) && m(&NE_DRINK_MEDICINE, ne)
}

re!(JA_ALONE, "一人で|ひとりで|自分で");
re!(JA_SELFWILL, "勝手|好き");
re!(NE_SELFWILL, "आफूखुसी|मनपरी");
re!(JA_USED_TO, "慣れ");
re!(JA_CARELESS, "油断|不注意|雑");
re!(NE_CARELESS, "लापरवाही|हेलचेक्र्याइँ");
re!(JA_ADVISED, "注意され|注意した|注意を受け|指導され");
re!(JA_ANGER, "怒|叱");
re!(NE_ANGER, "रिसा|रिस उठ|गाली");
re!(JA_WATCH_OVER, "見守");
re!(NE_WATCH_OVER, "निगरानी|रेखदेख|छेउ|नजिक|साथ|सहयोग|ध्यान|सुरक्षा");

pub fn guidance_reversed(ja: &str, ne: &str) -> bool {
    (m(&JA_ALONE, ja) && !m(&JA_SELFWILL, ja) && m(&NE_SELFWILL, ne))
        || (m(&JA_USED_TO, ja) && !m(&JA_CARELESS, ja) && m(&NE_CARELESS, ne))
        || (m(&JA_ADVISED, ja) && !m(&JA_ANGER, ja) && m(&NE_ANGER, ne))
}
pub fn watch_over_lost(ja: &str, ne: &str) -> bool {
    m(&JA_WATCH_OVER, ja) && !m(&NE_WATCH_OVER, ne)
}

re!(JA_ITCH, "かゆ|痒");
re!(JA_PAIN, "痛");
re!(NE_PAIN, "दुख");
re!(NE_ITCH, "चिला");
re!(JA_CAUSATIVE, "飲ませ|食べさせ");
re!(NE_SELF_EAT, "खानुहोस्|पिउनुहोस्");
re!(NE_CAUSATIVE, "खुवा|पिला|लगाउ");
re!(JA_BREAK, "休憩");
re!(JA_DAY_OFF, "休み|休暇|有給");
re!(NE_DAY_OFF, "बिदा");

// 目薬 / 点眼 (eye drops): the Nepali must say "eye" (आँखा) and not an
// oral-medicine verb (目薬を一つずつしてください -> आईडिप ... लिनुहोस्, read as swallowing)
re!(JA_EYE_DROPS, "目薬|点眼");
re!(NE_EYE, "आँखा|आंखा");
re!(NE_ORAL, "खानुहोस्|पिउनुहोस्|निल्नुहोस्|लिनुहोस्");

// insulin is injected: never खुराउनु (to give by mouth; खुराक is the dose), and "eat" or
// "drink" only when the Japanese speaks of a meal or a medicine too (magi.493)
re!(JA_INSULIN, "インスリン|インシュリン");
re!(NE_BY_MOUTH, "खुरा(?!क)");
re!(JA_MEAL, "食|飲|ご飯|ごはん|おやつ|薬");
re!(
    NE_EATEN,
    "खुवा|पिला|(?<![\\u0900-\\u0963])(?:खान|खाए|खाने|पिउ|पिए|निल|सेवन)"
);
// right after the insulin and its amount it is wrong whatever else is spoken of (magi.495)
re!(
    NE_INSULIN_EATEN,
    "इन्सुलिन(?:\\s+(?:[0-9०-९]{1,3}|एकाइ|युनिट|पनि|अझै|त)){0,3}\\s+(?:सेवन|खुवा|पिला|खान(?!ा)|खाए|पिउ|पिए|निल)"
);

pub fn care_word_swapped(ja: &str, ne: &str) -> bool {
    (m(&JA_ITCH, ja) && !m(&JA_PAIN, ja) && m(&NE_PAIN, ne) && !m(&NE_ITCH, ne))
        || (m(&JA_CAUSATIVE, ja) && m(&NE_SELF_EAT, ne) && !m(&NE_CAUSATIVE, ne))
        || (m(&JA_EYE_DROPS, ja) && (!m(&NE_EYE, ne) || m(&NE_ORAL, ne)))
        || (m(&JA_BREAK, ja) && !m(&JA_DAY_OFF, ja) && m(&NE_DAY_OFF, ne))
        || (m(&JA_INSULIN, ja)
            && (m(&NE_BY_MOUTH, ne)
                || m(&NE_INSULIN_EATEN, ne)
                || !m(&JA_MEAL, ja) && m(&NE_EATEN, ne)))
}

re!(NE_CAN_OR_NOT, "सक्छु कि सक्दिनँ|सक्छु कि सक्दिन");
re!(
    JA_WHETHER,
    "かどうか|か不安|か心配|か分から|自信|務まるか|できるか"
);
pub fn alternative_lost(ne: &str, ja: &str) -> bool {
    m(&NE_CAN_OR_NOT, ne) && !m(&JA_WHETHER, ja)
}

re!(JA_HEATSTROKE, "熱中症");
re!(NE_FEVER, "ज्वरो");
re!(NE_HEAT, "हिट|गर्मी|लु ");
re!(JA_SWITCH_OFF, "(スイッチ|電源|暖房|ヒーター)[^。]*(切|消)");
re!(NE_TURN_ON, "चलाउनुहोस्|अन गर्नुहोस्");
re!(NE_TURN_OFF, "बन्द|अफ");
re!(JA_GETS_COLD, "冷える|冷えない|冷え込");
re!(NE_MAKE_COLD, "चिसो बनाउनुहोस्|चिसो पार्नुहोस्");

pub fn seasonal_reversed(ja: &str, ne: &str) -> bool {
    (m(&JA_HEATSTROKE, ja) && m(&NE_FEVER, ne) && !m(&NE_HEAT, ne))
        || (m(&JA_SWITCH_OFF, ja) && m(&NE_TURN_ON, ne) && !m(&NE_TURN_OFF, ne))
        || (m(&JA_GETS_COLD, ja) && m(&NE_MAKE_COLD, ne))
}

const SENSES: &[[&str; 4]] = &[
    [
        "下げる(熱・血圧)",
        "(熱|血圧|体温|熱さまし)[^。]{0,6}下げ",
        "लैजा|हटाउ",
        "घट|कम",
    ],
    [
        "下げる(食器)",
        "(食器|お皿|皿|お膳|トレー|下膳)[^。]{0,6}下げ|下膳",
        "घटाउ|कम गर",
        "लैजा|हटाउ|उठाउ|सफा",
    ],
    ["かける(声)", "声を?かけ|声かけ", "फोन", "बोला|कुरा|भन"],
    [
        "かける(布団)",
        "(布団|毛布|タオルケット|ひざ掛け|膝掛け)[^。]{0,4}かけ",
        "फोन|बोला",
        "ओढा|ढाक|राख",
    ],
    ["上がる(熱)", "熱が上が", "माथि", "बढ|आयो|आउ"],
    [
        "出る(便)",
        "(便|うんち|おしっこ|尿)が出",
        "बाहिर",
        "दिसा|पिसाब|मल|मूत्र",
    ],
];
static SENSE_P: LazyLock<Vec<[Regex; 3]>> =
    LazyLock::new(|| SENSES.iter().map(|s| [p(s[1]), p(s[2]), p(s[3])]).collect());

/// The sense label when the Nepali carries only the wrong sense.
pub fn word_sense(ja: &str, ne: &str) -> Option<&'static str> {
    SENSES
        .iter()
        .zip(SENSE_P.iter())
        .find(|(_, r)| m(&r[0], ja) && m(&r[1], ne) && !m(&r[2], ne))
        .map(|(s, _)| s[0])
}

const ANTONYMS: &[[&str; 5]] = &[
    ["昨日/明日", "昨日|きのう", "हिजो", "明日|あした", "भोलि"],
    ["右/左", "右", "दायाँ|दाहिने", "左", "बायाँ|देब्रे"],
    ["朝/夜", "朝", "बिहान", "夜|晩|夕方", "बेलुका|राति|साँझ"],
    [
        "熱/冷",
        "熱い|暑い|あつい",
        "तातो|गर्मी",
        "冷たい|寒い|つめたい|さむい",
        "चिसो|जाडो",
    ],
];
static ANTONYM_P: LazyLock<Vec<[Regex; 4]>> = LazyLock::new(|| {
    ANTONYMS
        .iter()
        .map(|a| [p(a[1]), p(a[2]), p(a[3]), p(a[4])])
        .collect()
});

/// src_is_ja true for ja -> ne; the pair label when swapped.
pub fn antonym_swapped(src: &str, hyp: &str, src_is_ja: bool) -> Option<&'static str> {
    for (a, r) in ANTONYMS.iter().zip(ANTONYM_P.iter()) {
        let [ja1, ne1, ja2, ne2] = r;
        let sides: [[&Regex; 4]; 2] = if src_is_ja {
            [[ja1, ne1, ja2, ne2], [ja2, ne2, ja1, ne1]]
        } else {
            [[ne1, ja1, ne2, ja2], [ne2, ja2, ne1, ja1]]
        };
        for sd in sides {
            if m(sd[0], src) && !m(sd[2], src) && m(sd[3], hyp) && !m(sd[1], hyp) {
                return Some(a[0]);
            }
        }
    }
    None
}

const COUNTERS: &[[&str; 3]] = &[
    ["PERSON", "人|名", "जना"],
    ["TIMES", "回|度", "पटक|चोटि|पल्ट"],
    ["DAY", "日|日間", "दिन|गते"],
    ["HOUR", "時間", "घण्टा"],
    ["MINUTE", "分", "मिनेट"],
    ["YEN", "円", "येन"],
    ["KG", "キロ|kg", "किलो|केजी"],
    ["TIME_OCLOCK", "時", "बजे|बज्यो"],
    ["AGE", "歳|才", "वर्ष|बर्ष|उमेर"],
    ["MONTH", "月|ヶ月|か月", "महिना|महिने|मार्च|अप्रिल|जनवरी"],
];
re!(
    JA_COUNTER,
    "([0-9０-９]+)\\s*(人|名|回|度|日間|日|時間|時|分|円|キロ|kg|歳|才|ヶ月|か月|月)"
);
re!(NE_COUNTER, "([0-9]+)\\s*(\\S+)");
re!(LEADING_ZEROS, "^0+(?=.)");
static COUNTER_P: LazyLock<Vec<(Regex, Regex)>> = LazyLock::new(|| {
    COUNTERS
        .iter()
        .map(|c| {
            (
                p(&format!("\\A(?:{})\\z", c[1])),
                p(&format!("^(?:{})", c[2])),
            )
        })
        .collect()
});

fn units(t: &str, ja: bool) -> BTreeMap<String, HashSet<&'static str>> {
    let mut out: BTreeMap<String, HashSet<&'static str>> = BTreeMap::new();
    let r = if ja { &*JA_COUNTER } else { &*NE_COUNTER };
    for c in r.captures_iter(t).flatten() {
        let d: String = group(&c, 1)
            .chars()
            .map(|ch| {
                if ('０'..='９').contains(&ch) {
                    char::from(b'0' + (ch as u32 - '０' as u32) as u8)
                } else {
                    ch
                }
            })
            .collect();
        let n = j::replace(&LEADING_ZEROS, &d, "", 1);
        let unit = group(&c, 2);
        for (i, (jr, nr)) in COUNTER_P.iter().enumerate() {
            if m(if ja { jr } else { nr }, unit) {
                out.entry(n.clone()).or_default().insert(COUNTERS[i][0]);
            }
        }
    }
    out
}

/// "3" when 3人 became ३ पटक etc. ja_digits is the kanji-to-digits form of the source.
pub fn counter_mismatch(ja_digits: &str, ne: &str) -> Option<String> {
    let t: String = ne
        .chars()
        .map(|c| {
            if ('०'..='९').contains(&c) {
                char::from(b'0' + (c as u32 - 0x966) as u8)
            } else {
                c
            }
        })
        .collect();
    let (a, b) = (units(ja_digits, true), units(&t, false));
    // BTreeMap: keys in ordinal order, as MagiCheck sorts them.
    a.iter()
        .find(|(k, sa)| b.get(*k).is_some_and(|sb| sa.is_disjoint(sb)))
        .map(|(k, _)| k.clone())
}

re!(NE_LOOP_SPLIT, "[\\s।॥,.!?;:\"“”()…\\-]+");

/// The same 1-4 word group three times in a row, at least 4 letters long.
pub fn ne_loop(ne: &str) -> Option<String> {
    let w: Vec<&str> = j::split(ne, &NE_LOOP_SPLIT)
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect();
    for n in 1..=4 {
        let mut i = 0;
        while i + 3 * n <= w.len() {
            let g = &w[i..i + n];
            if g.concat().encode_utf16().count() >= 4
                && w[i + n..i + 2 * n] == *g
                && w[i + 2 * n..i + 3 * n] == *g
            {
                return Some(g.join(" "));
            }
            i += 1;
        }
    }
    None
}

/// `ne_loop` unless the Japanese says the phrase as often: 洗いづらい、洗いづらい、
/// 洗いづらい -> the same Nepali three times is the translation, not a loop;
/// more times in the Nepali than in the Japanese stays a loop.
pub fn ne_loop_beyond(ja: &str, ne: &str) -> Option<String> {
    let lp = ne_loop(ne)?;
    (ne_runs(ne, &lp) > ja_repeats(ja)).then_some(lp)
}

/// How many times in a row the words of `group` (from `ne_loop`) stand in the
/// Nepali, at most.
fn ne_runs(ne: &str, group: &str) -> usize {
    let w: Vec<&str> = j::split(ne, &NE_LOOP_SPLIT)
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect();
    let g: Vec<&str> = group.split(' ').collect();
    let n = g.len();
    let mut best = 0;
    let mut i = 0;
    while i + n <= w.len() {
        let mut k = 0;
        while i + (k + 1) * n <= w.len() && w[i + k * n..i + (k + 1) * n] == *g {
            k += 1;
        }
        best = best.max(k);
        i += 1;
    }
    best
}

re!(JA_GAP, "[\\s、。,.!?！？・…ー〜~「」『』]*");

/// The most times one phrase (2+ characters) is said in a row in the Japanese,
/// punctuation between them allowed; 1 = none. Counted in UTF-16 units, as Java does.
pub fn ja_repeats(ja: &str) -> usize {
    let t: Vec<u16> = j::replace(&JA_GAP, ja, "", 0).encode_utf16().collect();
    let mut best = 1;
    let mut len = 2;
    while len * 2 <= t.len() {
        let mut i = 0;
        while i + 2 * len <= t.len() {
            let g = &t[i..i + len];
            let mut k = 1;
            while t[i + k * len..].starts_with(g) {
                k += 1;
            }
            // the last copy cut short by one character (触らないよ twice, then 触らない) counts
            if k >= 2 && len > 2 && t[i + k * len..].starts_with(&g[..len - 1]) {
                k += 1;
            }
            best = best.max(k);
            i += 1;
        }
        len += 1;
    }
    best
}
