//! Nepali Stage 1 analyzer (jane.ir.NeAnalyzer): word-level rules over NFC Devanagari.
use super::ir::*;
use super::jregex::{self as j, p};
use super::numbers;
use fancy_regex::Regex;
use std::sync::LazyLock;

static NEG_WORD: LazyLock<Regex> = LazyLock::new(|| {
    p("(छैन|छैनन्|छैनौं|छैनौ|होइन|होइनन्|हुँदैन|हुन्न|दैन|दैनन्|दैनौं|दैनौ|दिनँ|दिनौं|दिनौ|(?:[ँं]|[क-तन-ह]्)दिन|हुन्नँ|न्नँ)[ँं]?(?:थ्यो|थे|थिन्|थ्यौं)?$")
});
static NEG_NN: LazyLock<Regex> = LazyLock::new(|| p("[\\u093E-\\u094C\\u0901\\u0902]न्नँ?$"));
const NN_NOT_NEGATION: &[&str] = &[
    "भिन्न",
    "विभिन्न",
    "खिन्न",
    "छिन्न",
    "छिन्नभिन्न",
    "सुन्न",
    "किन्न",
    "बुन्न",
    "चिन्न",
    "थुन्न",
];
static TAG_QUESTION: LazyLock<Regex> =
    LazyLock::new(|| p("[,،]?\\s*(?:होइन|हैन)\\s*(?:र|त|नि)?\\s*[?？]"));
static CONFIRM_QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])त\\s+छैन\\s*(?:नि|र)?\\s*[?？]|(?:थिएन|छैन)\\s*र\\s*[?？]")
});
static ALTERNATIVE: LazyLock<Regex> = LazyLock::new(|| p("(\\S+)\\s+कि\\s+\\S+"));
static NEG_PAST: LazyLock<Regex> =
    LazyLock::new(|| p("(?:[एइ]न|ेन|िनँ|िनन्|िनौं|िनौ)(?:ँ|न्|ौं|ौँ|ौ)?(?:छ)?$"));
const NEG_PAST_NOT: &[&str] = &[
    "येन",
    "ट्रेन",
    "प्लेन",
    "ब्रेन",
    "स्पेन",
    "चेन",
    "लेन",
    "सेन",
    "मेन",
    "जेन",
    "डेन",
    "केन",
    "पेन",
    "टेन",
    "हेन",
    "क्रेन",
    "भेन",
    "चिकेन",
    "सुमिमासेन",
    "ब्योउइन",
    "ब्योइन",
    "किन्डरगार्टेन",
];
static NEG_PREFIX: LazyLock<Regex> = LazyLock::new(|| p("^न(?:[क-ह]|[अआइईउऊएऐओऔ])"));
const NOT_NEGATION: &[&str] = &[
    "नमस्ते",
    "नमस्कार",
    "नर्भस",
    "नली",
    "नयाँ",
    "नजिक",
    "नदी",
    "नक्सा",
    "नक्शा",
    "नम्बर",
    "नरम",
    "नर्स",
    "नवीकरण",
    "नवौँ",
    "नवौं",
    "नलको",
    "नलमा",
    "नलबाट",
    "नलका",
    "नलले",
    "नसाको",
    "नसामा",
    "नसाबाट",
    "नसाले",
    "नसालाई",
    "नसाह",
    "नसाका",
    "नसाकी",
    "नक्कली",
    "नतिजा",
    "नर्सरी",
    "नगरपालिका",
    "नगरमा",
    "नगरको",
    "नगरका",
    "नगरले",
    "नगरबाट",
    "नगरवासी",
    "नगद",
    "नमुना",
    "नम्र",
    "नजर",
    "नरक",
    "नमन",
    "नशा",
    "नकल",
    "नरिवल",
    "नवीन",
    "नवम्बर",
    "नब्बे",
    "नहर",
    "नवजात",
    "नक्सली",
    "नमक",
    "नवौं",
    "नरेन्द्र",
    "नरेश",
    "नवराज",
    "नकारात्मक",
    "नक्षत्र",
    "नक्कल",
    "नवशिशु",
    "नङ",
    "नलिहाड",
];
static WORD: LazyLock<Regex> = LazyLock::new(|| p("[\\u0900-\\u0963\\u0966-\\u097F]+"));
pub(super) static QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    p("(\\?|？|को हो|(?<![\\u0900-\\u0963\\u0966-\\u097F])(?:के|किन|कसरी|कस्तो|कस्ती|कस्ता|कुन|कुनचाहिँ|कुनचाहिं|कहाँ\\S*|कति(?!पय)\\S*|कहिले(?!काहीं|काहीँ|काहिँ|काहिं))(?![\\u0900-\\u0963\\u0966-\\u097F]))")
});

fn word(alt: &str) -> Regex {
    p(&format!("(?<![{NE_CH}])(?:{alt})(?![{NE_CH}])"))
}

static WH: LazyLock<Vec<(Wh, Regex)>> = LazyLock::new(|| {
    let (l, r) = (ne_l(), ne_r());
    vec![
        (Wh::Quantity, p(&format!("{l}कति(?!पय|खेर|\\s*बेला)\\S*"))),
        (Wh::Why, p(&format!("{l}किन{r}"))),
        (
            Wh::Where,
            p(&format!("{l}कह[ाँां]{{2}}(?!\\s*हुनु[।!?]?$)\\S*")),
        ),
        (Wh::When, p(&format!("{l}कहिले(?!काहीं|काहीँ|काहिँ|काहिं){r}"))),
        (Wh::How, p(&format!("{l}कसरी{r}"))),
        (Wh::Who, p(&format!("{l}(?:कसले|कसलाई|कसको|कसका|कसकी){r}"))),
        (Wh::Which, p(&format!("{l}कुन{r}(?=[^।]*[?？])"))),
    ]
});
static WH_COVER: LazyLock<Vec<(Wh, Regex)>> = LazyLock::new(|| {
    vec![
        (Wh::TimeOclock, word("बजे\\S*|बज्यो|बेला\\S*")),
        (Wh::CountPerson, word("कति|कतिजना\\S*")),
        (Wh::Price, word("कति\\S*|मूल्य|दाम|पैसा")),
        (Wh::Who, word("को|कसले|कसको|कसलाई|कोसँग|कोही")),
        (Wh::Where, word("कहाँ\\S*|कता\\S*|कुन ठाउँ\\S*")),
        (Wh::When, word("कहिले\\S*|कुन दिन\\S*|कति बेला|कति बजे|कतिखेर\\S*|कुन बेला\\S*")),
        (Wh::Why, word("किन|कारण\\S*|कसरी")),
        (Wh::How, word("कसरी|के गर\\S*")),
        (Wh::Which, word("कुन\\S*|कुनचाहिँ|कुनचाहिं|कि\\s.+\\sकि|कति\\S*|कस्तो\\S*|कता\\S*|कहाँ\\S*|के|\\S+\\sकि\\s.+[?？]")),
    ]
});

static OBLIGATION: LazyLock<Regex> = LazyLock::new(|| {
    p("(पर्दो|न\\S+[िीइई]\\s+हुँदैन|पर्छ|पर्छन्|पर्ने|पर्यो|पर्‍यो|पर्थ्यो|पर्दछ|पर्नेछ|पर्नुहुन्छ|नुपर|चाहिन्छ|अनिवार्य)")
});
static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!("(नुहोस्|नुस्|नुहोला|होस्|देऊ|देउ|दिनु|कृपया|अनुरोध|सक्नुहुन्छ|नुहुन्छ\\s*(?:कि\\s*)?\\?|सक्छौ|दिन्छौ|दिन्छ्यौ|(?:(?<=[्उ])|(?<=खा|ला|दि|लि|हु|धु|रु|छु))नू(?=(?:[ \\t\\n\\u000B\\f\\r\\u00A0\\u3000]+(?:न|है|ल))?[ \\t\\n\\u000B\\f\\r\\u00A0\\u3000]*[।!]?[ \\t\\n\\u000B\\f\\r\\u00A0\\u3000]*\\z)|(?:पाउँछु|सक्छु)\\s*कि|मिल्छ\\s*\\?|(?:ौं|ौँ|औं|औँ)(?=\\s*(?:है|न|कि)?\\s*[।?!]?\\s*$)|(?<=[{NE_CH}])ऊ(?![{NE_CH}])|(?<=[{NE_CH}])ओ(?![{NE_CH}]))"))
});
static CONJECTURE: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "(होला|ला(?![{NE_CH}])|सक्छ|सक्छन्|जस्तो|जस्तै|लाग्छ|लाग्यो|ठान्छु|सायद|शायद|पक्का|हुनुपर्छ|होइन र)"
    ))
});
static PERMISSION: LazyLock<Regex> =
    LazyLock::new(|| p("(हुन्छ|सकिन्छ|सक्नुहुन्छ|सक्छ|ठीक|ठिक|अनुमति|पाइन्छ|पर्दैन|मिल्छ)"));
static PAST: LazyLock<Regex> = LazyLock::new(|| {
    word("\\S*(?:थियो|थिए|थिइन्|थिएँ|थियौं|ेँ|ें|यौं|यौँ|थ्यो|यो|एको|एका|एकी|भयो|भएको|सक्यो|सके|इन्|इनँ|इनौं|(?<!द)िनँ|(?<!द)िनन्|(?<!द)िनौं|(?<!द)िनौँ|ए|एँ|एन|एनन्|ेन|ेनन्|ेको|ेका|ेकी|्यो|‍यो)")
});
// magi.519: "they / he did" ends in a bare े (तौलिया निचोरे, उनले काम गरे). Elsewhere े is many
// things (अहिले, को घरे), and गरे in the middle is "if / though", so only these verbs, and only
// as the last word of a sentence; भने (if, he said) is left out
static PLAIN_PAST: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\u{0900}-\u{0963}\u{0966}-\u{097F}])(?:गर|निचोर|उठ|बस|सुत|हिँड|हिंड|सुन|देख|राख|पुग|निस्क|फर्क|काट|बोल|सोध|खोल|फेर|फाल|पार|मार|पढ|लेख|खेल|हाल|निकाल|उठाल|टेक|समात|ओढ|पस|चढ|ओर्ल|झर|लड|भेट|किन|बेच|तिर|माग|सक|थाल|छोड|जोड|मिल|हाँस|डाक|पोख|खस|खसाल|बिर्स|सम्झ|बढार|पखाल|थुक|मर|हेर|कुर|घुम|दौड|रोक|पर्ख)े(?=[\\s\"'”’」]*(?:[।.!?！？।…]|$))")
});
const PAST_NOT: &[&str] = &["यो", "त्यो", "जो", "उनको", "दिनँ", "दिनौं", "दिनौँ"];

static RUPEE: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "रुपैयाँ|रुपैयां|रुपियाँ|रुपियां|{}(रु|रू)\\.?\\s*[0-9०-९]|NPR|Rs\\.?\\s*[0-9]",
        ne_l()
    ))
});
static YEN: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "{}(येन|जापानी येन)(?:को|का|की|मा|ले|लाई|सम्म|भन्दा|बाट|जति)?{}",
        ne_l(),
        ne_r()
    ))
});
static DOLLAR: LazyLock<Regex> = LazyLock::new(|| p(&format!("{}डलर", ne_l())));
static PLACE_P: LazyLock<Vec<(&'static str, Vec<Regex>)>> = LazyLock::new(|| {
    PLACES
        .iter()
        .map(|pl| {
            let rs = pl[1..]
                .iter()
                .map(|s| p(&format!("{}{}(?!ी)", ne_l(), j::quote(&j::canon(s)))))
                .collect();
            (pl[0], rs)
        })
        .collect()
});

static DOUBLE_NEG: LazyLock<Regex> = LazyLock::new(|| p("नभई(?:कन)?\\s+नहुने"));
static FREELY: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:स[ङं]कोच|सङ्कोच)\\s*नमानी(?:कन)?|नहिचकिचाई(?:कन)?|(?<!जबरजस्ती )नरोकी(?:कन)?")
});

fn loan_ending(w: &str) -> bool {
    w.ends_with("ाइन") || w.ends_with("ामेन") || w.ends_with("ासेन") || w == "किनौँ" || w == "किनौं"
}

pub fn has_negation(ne: &str) -> bool {
    let t = j::replace(&TAG_QUESTION, &j::nfc(ne), "", 0);
    let t = j::replace(&CONFIRM_QUESTION, &t, "", 0);
    let t = ALTERNATIVE.replace_all(&t, "$1").replace("काम नलाग्ने", "");
    let t = j::replace(&DOUBLE_NEG, &t, "", 0);
    let t = j::replace(&FREELY, &t, "", 0);
    for m in WORD.find_iter(&t).flatten() {
        let w = m.as_str();
        if w == "दिन" {
            continue;
        }
        if w.starts_with('न') && w.ends_with("न्जेल") {
            continue;
        }
        let len = w.chars().count();
        if j::is_match(&NEG_WORD, w) {
            return true;
        }
        if len >= 3 && j::is_match(&NEG_PAST, w) && !NEG_PAST_NOT.contains(&w) && !loan_ending(w) {
            return true;
        }
        if j::is_match(&NEG_NN, w) && !NN_NOT_NEGATION.contains(&w) {
            return true;
        }
        if len >= 4
            && w.starts_with('न')
            && (w.ends_with("ईकन") || w.ends_with("इकन") || w.ends_with("ीकन"))
        {
            return true;
        }
        // नसा, a vein; not नसाट्नुहोस् (do not mix up), नसार्नुहोस्
        if len >= 3
            && j::is_match(&NEG_PREFIX, w)
            && w != "नसा"
            && !NOT_NEGATION.iter().any(|x| w.starts_with(x))
        {
            return true;
        }
    }
    false
}

fn has_past(nfc: &str) -> bool {
    PAST.find_iter(nfc)
        .flatten()
        .any(|m| !PAST_NOT.contains(&m.as_str()))
        || j::is_match(&PLAIN_PAST, nfc)
}

pub fn analyze(raw: &str) -> LanguageIr {
    let ne = j::nfc(raw);
    let mut ir = LanguageIr {
        original: raw.to_string(),
        ..Default::default()
    };
    for (c, r) in WH.iter() {
        if let Some(m) = j::find(r, &ne) {
            ir.wh_words.push((*c, m.to_string()));
        }
    }
    for (c, r) in WH_COVER.iter() {
        if j::is_match(r, &ne) {
            ir.wh_cover.insert(*c);
        }
    }
    for (m, r) in [
        (Modality::Obligation, &*OBLIGATION),
        (Modality::Request, &*REQUEST),
        (Modality::Conjecture, &*CONJECTURE),
        (Modality::Permission, &*PERMISSION),
    ] {
        // the commonest words of a request first: the whole pattern is slow
        let asked = m == Modality::Request && ["नुहोस्", "दिनु"].iter().any(|w| ne.contains(w));
        if asked || j::is_match(r, &ne) {
            ir.modality_cover.insert(m);
        }
    }
    for (c, r) in [
        (Currency::Rupee, &*RUPEE),
        (Currency::Yen, &*YEN),
        (Currency::Dollar, &*DOLLAR),
    ] {
        if j::is_match(r, &ne) {
            ir.currencies.insert(c);
        }
    }
    let canon = j::canon(raw);
    for (ja, rs) in PLACE_P.iter() {
        if rs.iter().any(|r| j::is_match(r, &canon)) && !ir.places.contains(ja) {
            ir.places.push(ja);
        }
    }
    ir.negated = has_negation(raw);
    ir.question = j::is_match(&QUESTION, raw);
    ir.tense = if has_past(&ne) {
        Tense::Past
    } else {
        Tense::Unknown
    };
    ir.numbers = numbers::of(raw);
    ir.numbers_normalized = ir.numbers.clone();
    ir
}
