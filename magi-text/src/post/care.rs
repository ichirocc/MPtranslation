//! jane.CareRegister: the care-training register for ja -> ne. The model's
//! literal choices that the owner's NG/OK table marks wrong for people and care
//! work are rewritten into the OK wording. A rule applies only when the
//! Japanese has the expression it is about (目を合わせ for आँखा मिलाउ-, 現場 for
//! अभ्यास ...), so the same Nepali word elsewhere is left alone.
use crate::check::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

struct Rule {
    ja: Regex,
    ja_unless: Option<Regex>,
    ne: Regex,
    replacement: &'static str,
}

const NE: &str = r"\u0900-\u0963\u0966-\u097F";
// a message given (not a mail sent): up to three words between सन्देश and the verb
const MESSAGE: &str = r"(सन्देश(?:[\u0900-\u0963\u0966-\u097F]*)(?:\s+[^\s।]+){0,3}?\s+)";
const MAIL: &str = "メール|LINE|ライン|送信|手紙|ファックス|FAX";

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rule = |ja: &str, unless: Option<&str>, ne: String, replacement: &'static str| Rule {
        ja: p(ja),
        ja_unless: unless.map(p),
        ne: p(&ne),
        replacement,
    };
    let message = |verb: &str| format!("{MESSAGE}{verb}");
    vec![
        // 3: तकनीक (machine / engineering word) -> तरिका, case endings kept (तकनीकको -> तरिकाको);
        // not तकनीकी (technical): a vowel sign after it made तरिकाी
        rule(
            "接し方|関わり方",
            None,
            r"व्यवहार(?:को)?\s+तकनीक़?(?![\u093C-\u094D])".into(),
            "व्यवहार गर्ने तरिका",
        ),
        rule(
            "テクニック|技術|技法|接し方",
            None,
            format!(r"(?<![{NE}])तकनीक़?(?![\u093C-\u094D])"),
            "तरिका",
        ),
        // 4: आँखा मिलाउनु (literal) -> आँखा जुधाउनु, any form (मिलाएर, मिलाउने, मिलाइ...)
        rule(
            "目を合わせ|アイコンタクト",
            None,
            r"आँखा(\s+)मिला(?=[उएइ])".into(),
            "आँखा$1जुधा",
        ),
        // 5: कार्यहरू हराए(पछि|मा) ("the tasks got lost") -> क्षमताहरू कमजोर हुँदै गए...
        rule(
            "機能が(失われ|なくな|低下)",
            None,
            r"कार्य(हरू|हरु)?\s+हराए".into(),
            "क्षमताहरू कमजोर हुँदै गए",
        ),
        // 6: एउटै मानिस (one and the same person) -> समान मानिस
        rule("同じ人間", None, r"एउटै\s+मानिस".into(), "समान मानिस"),
        // 6: सन्देश ... पठाउ- (mail / send) -> दि-: पठाउँदै -> दिँदै, पठाउँछ -> दिन्छ, पठाउनु(होस्) /
        // पठाउने -> दिनु(होस्) / दिने, पठाए(र) -> दिए(र), पठाइ- -> दिइ-; any other form (पठाउँला) stays
        // rather than become no word (पठाउनुहोस् had become दिउनुहोस्, पठाउँछु दिँछु)
        rule("メッセージ", Some(MAIL), message("पठाउँद"), "$1दिँद"),
        rule("メッセージ", Some(MAIL), message("पठाउँ(छ|थ)"), "$1दिन्$2"),
        rule("メッセージ", Some(MAIL), message("पठाउन"), "$1दिन"),
        rule("メッセージ", Some(MAIL), message("पठा(ए|इ)"), "$1दि$2"),
        // 7: अनिच्छुक (office language) -> नमान्नु, the infinitive and the -ने / -मा forms as words
        // (अनिच्छुक हुनुहुन्छ had become नमान्नुहुन्छ)
        rule("嫌が", None, format!(r"अनिच्छुक\s+हुनु(?![{NE}])"), "नमान्नु"),
        rule("嫌が", None, format!(r"अनिच्छुक\s+हुने(?![{NE}])"), "नमान्ने"),
        rule("嫌が", None, format!(r"अनिच्छुक\s+भएमा(?![{NE}])"), "नमानेमा"),
        // 8: हात हटाएर टाढा गर्- (word for word) -> हात पन्छाउ-
        rule(
            "払いのけ|払い除け|はらいのけ",
            None,
            r"हात\s+हटाएर\s+टाढा\s+गर्नु".into(),
            "हात पन्छाउनु",
        ),
        rule(
            "払いのけ|払い除け|はらいのけ",
            None,
            r"हात\s+हटाएर\s+टाढा\s+गर्ने".into(),
            "हात पन्छाउने",
        ),
        rule(
            "払いのけ|払い除け|はらいのけ",
            None,
            r"हात\s+हटाएर\s+टाढा\s+गरे".into(),
            "हात पन्छाए",
        ),
        rule(
            "払いのけ|払い除け|はらいのけ",
            None,
            r"हात\s+हटाएर\s+टाढा\s+गर्छ".into(),
            "हात पन्छाउँछ",
        ),
        // 9: अन्यायपूर्ण (against law / morals) -> अकारण
        rule("理不尽", None, "अन्यायपूर्ण".into(), "अकारण"),
        // 10: लुगा उताराए- (a wrong causative) -> लुगा फुकालिदिए-
        rule("脱が", None, r"लुगा\s+उताराए".into(), "लुगा फुकालिदिए"),
        // 11: समाधान गर्ने तरिका ("way of solving") for 関わり方 -> व्यवहार गर्ने तरिका
        rule(
            "関わり方|かかわり方|接し方",
            Some("解決"),
            r"समाधान\s+गर्ने\s+तरिका".into(),
            "व्यवहार गर्ने तरिका",
        ),
        // 12: मानसिक सिद्धान्त -> मानसिक सोच; अभ्यास (practice / drill) for 現場 -> कार्यस्थल
        rule("精神論", None, r"मानसिक\s+सिद्धान्त".into(), "मानसिक सोच"),
        rule(
            "現場",
            Some("練習|実習|訓練|演習|研修"),
            format!(r"(?<![{NE}])अभ्यास(?=(को|का|की|मा|मै|बाट)?(?![{NE}]))"),
            "कार्यस्थल",
        ),
        // 杖 without its glossary hint came out as the male organ or a word like it (both models, 2026-12-31);
        // the word also means gender: not where the Japanese speaks of that or of the body part
        rule(
            "(?<!松葉)杖|(?<![ぁ-ん])つえ|ステッキ",
            Some("性|陰|男|女|泌尿|尿道|カテーテル|導尿|ペニス|おちん|亀頭|包皮|睾丸|股|松葉"),
            format!(
                r"(?<![{NE}])लि(?:ङ्|ं)ग(?:डोरी|्रा|्रो|ा|ो)?(?=(?:ले|लाई|को|का|की|मा|बाट|सँग|हरू|हरु|सहित)*(?![{NE}]))"
            ),
            "लौरो",
        ),
        // 2: पाउने मान्छे (colloquial) -> हेरचाह पाउने व्यक्ति, the one wording of the table (सेवा पाउने
        // मान्छे too: it had become सेवा हेरचाह पाउने व्यक्ति)
        rule(
            "(ケア|介護|介助|支援)を受ける(人|方)",
            None,
            format!(r"((?<![{NE}])(?:हेरचाह|सेवा)\s+)?पाउने\s+मान्छे"),
            "हेरचाह पाउने व्यक्ति",
        ),
        // 1: a person kept "available" like a thing (को रूपमा उपलब्ध राख-) -> respected
        rule(
            "人間として|人として|存在",
            None,
            format!(r"मानिस(['’]?)(\s*)को\s+रूपमा\s+उपलब्ध\s+राख्(नु|न|ने)(?![{NE}])"),
            "व्यक्ति$1$2को रूपमा सम्मान गर्$3",
        ),
    ]
});

/// CareRegister.fix: the Nepali with every rule applied whose Japanese condition holds.
pub fn care_fix(ja: &str, ne: &str) -> String {
    let mut out = ne.to_string();
    if ne.is_empty() {
        return out;
    }
    for r in RULES.iter() {
        if !j::is_match(&r.ja, ja) || r.ja_unless.as_ref().is_some_and(|u| j::is_match(u, ja)) {
            continue;
        }
        if j::is_match(&r.ne, &out) {
            out = j::replace_java(&r.ne, &out, r.replacement, 0);
        }
    }
    out
}
