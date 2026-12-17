//! Stage 1 Language IR (MagiCheck Ir.cs / jane.ir).
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Currency {
    Rupee,
    Yen,
    Dollar,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Modality {
    Obligation,
    Request,
    Conjecture,
    Permission,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tense {
    Past,
    NonPast,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Wh {
    TimeOclock,
    CountPerson,
    Price,
    Quantity,
    Who,
    Where,
    When,
    Why,
    How,
    Which,
}

/// Devanagari letters and signs, without the danda । ॥
pub const NE_CH: &str = "\\u0900-\\u0963\\u0966-\\u097F";

pub fn ne_l() -> String {
    format!("(?<![{NE_CH}])")
}
pub fn ne_r() -> String {
    format!("(?![{NE_CH}])")
}

/// Known place names: {Japanese, Nepali stems...}.
pub const PLACES: &[&[&str]] = &[
    &["ネパール", "नेपाल"],
    &["カトマンズ", "काठमाडौं", "काठमाडौँ"],
    &["ポカラ", "पोखरा"],
    &["日本", "जापान"],
    &["東京", "टोकियो", "तोक्यो"],
    &["大阪", "ओसाका"],
    &["インド", "भारत", "इन्डिया"],
    &["中国", "चीन"],
    &["アメリカ", "अमेरिका"],
    &["ネバダ", "नेभाडा"],
    &["シアトル", "सियाटल"],
    &["カタルーニャ", "क्याटालोनिया"],
    &["ルンビニ", "लुम्बिनी"],
    &["チトワン", "चितवन"],
    &["エベレスト", "सगरमाथा", "एभरेस्ट"],
];

/// Evidence found in one text.
#[derive(Default, Debug)]
pub struct LanguageIr {
    pub original: String,
    pub negated: bool,
    pub question: bool,
    /// stated question words with the matched surface, in rule order
    pub wh_words: Vec<(Wh, String)>,
    pub wh_cover: HashSet<Wh>,
    pub modalities: HashSet<Modality>,
    pub modality_cover: HashSet<Modality>,
    pub tense: Tense,
    pub numbers: Vec<String>,
    pub numbers_normalized: Vec<String>,
    pub currencies: HashSet<Currency>,
    pub places: Vec<&'static str>,
    pub places_as_place: Vec<&'static str>,
    pub degenerate_repeat: bool,
}
