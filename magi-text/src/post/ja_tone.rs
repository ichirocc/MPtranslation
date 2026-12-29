//! The tone of a Nepali or Vietnamese sentence carried into its Japanese, as MagiTranslator's
//! jane/JaTone.java (magi.495): the model answers almost everything in です / ます and often
//! drops what "है", "nhé" add. Works on the finished translation.
//!  * है, nhé, nhỉ, nha -> ね; नि, không ... đâu -> よ, only after a statement, a request or an
//!    invitation;
//!  * plain Japanese (飲んで, 飲む？) only where the source shows it is said to a close person
//!    (तिमी, खाऊ, tớ, cậu) and nothing in it is polite.
//!
//! A sentence whose ending is not in the tables stays as it is, and then so does the whole text.
//! What is said (numbers, who, a denial, a ban, a question) is never changed.

use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $java:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| j::p($java));
    };
}

re!(
    NE_POLITE,
    r"तपा[इई]|हजुर|यहाँलाई|कृपया|नुहो|नुहु|नुभ|नुस्|नुपर्ला|सर|म्याडम"
);
re!(
    NE_CLOSE,
    r"(?<![\u0900-\u0963\u0966-\u097F])(?:तिमी(?:ले|लाई|सँग)?|तिम्रो|तिम्रा|तँ|तैंले|तेरो|यार)(?![\u0900-\u0963\u0966-\u097F])|[\u0900-\u0963\u0966-\u097F](?:न्छौ|दैनौ|यौ|थ्यौ|नौ)(?![\u0900-\u0963\u0966-\u097F])|(?<![\u0900-\u0963\u0966-\u097F])न?(?:खाऊ|पिऊ|जाऊ|आऊ|देऊ|लेऊ|धोऊ|बनाऊ|लगाऊ|उठाऊ|छोडिदेऊ|गरिदेऊ|आइज|गइज)(?![\u0900-\u0963\u0966-\u097F])|(?<![\u0900-\u0963\u0966-\u097F])न?(?:बस|गर|हेर|भन|पर्ख|सुत|उठ|राख|खोल|सुन)\s+(?:है|न)(?![\u0900-\u0963\u0966-\u097F])|(?:छ|छैन|छु|छैनँ|[ेा]ँ|्यो)\s+के(?=\s*(?:[।!]|$))"
);
re!(NE_HAI, r"\sहै(?=[\s।!?,]*$)");
re!(NE_NI, r"\sनि(?=[\s।!]*$)");
re!(
    VI_POLITE,
    r"(?i)(?<![\p{L}\p{M}])(?:ạ|dạ|vâng|thưa|xin|mời|vui lòng|làm ơn|kính|quý|tôi|em|anh|chị|bác|ông|bà|cụ|cô|chú|cháu|con|ngài|sếp|bạn)(?![\p{L}\p{M}])"
);
re!(
    VI_CLOSE,
    r"(?i)(?<![\p{L}\p{M}])(?:tớ|cậu(?! (?:tôi|em|ấy|của|bé))|(?<!lông |chân |mí )mày|tao(?! (?:nhã|đàn))|ủa|trời ơi|ối|ui da|quá trời|quá đi|nè(?=\s*[.!?]*$)|hen(?=\s*[.!?]*$)|thật hả|hết hồn)(?![\p{L}\p{M}])"
);
re!(
    VI_NHE,
    r"(?i)(?<![\p{L}\p{M}])(?:nhé|nha|nhá|nghen|hen|nhỉ|ha)(?:\s+ạ)?(?=[\s.!?]*$)"
);
re!(
    VI_DAU,
    r"(?i)(?<![\p{L}\p{M}])(?:không|chưa|chẳng|chả)(?![\p{L}\p{M}])[^.!?,]*(?<![\p{L}\p{M}])đâu(?:\s+ạ)?(?=[\s.!]*$)"
);
re!(SRC_SENTENCE, r"(?<=[।!?…])\s*|(?<=[.])\s+");
re!(JA_SENTENCE, r"(?<=[。！？!?])");
re!(MARK, r"[。！!\s]*$");
re!(
    TAKES_NE,
    r"(?:です|ます|でした|ました|ください|ましょう|[うくぐすつぬぶむる]|[てで]|ないで|[えけせてねべめれ]よう|[おこごそとのぼもろ]う|[しいた]い|だ|った|んだ)$"
);
re!(
    NO_NE,
    r"(?:ない|ません)$|^(?:どうも|本当に)?ありがとうございま|(?:です|ます|た)(?:が|けど)$"
);
re!(
    TAKES_YO,
    r"(?:です|ます|でした|ました|ません|ませんでした|[うくぐすつぬぶむる]|い|だ|た)$"
);
re!(NO_YO, r"(?:ましょう|でしょう|だろう|さい|よう)$");
re!(SENTENCE, r"(?s)^(.*?)(よね|かね|[ねよか])?([。！？!?\s]*)$");
re!(POLITE_LEFT, r"です|ます|ました|ません|ございま|くださ");
re!(
    NOUN_I,
    r"(?:きれい|綺麗|嫌い|きらい|お願い|ぐらい|くらい|(?<![飲読休頼住噛組摘踏盗悩進楽囲畳挟てで])(?<![楽親悲惜苦]し)みたい|違い|手伝い|匂い|におい|いっぱい|せい|ためい|笑い|思い|使い|買い|払い|会い)$"
);
re!(
    ICHIDAN_I,
    r"(?:[見居着似煮]|起き|生き|でき|出来|飽き|尽き|過ぎ|すぎ|落ち|満ち|降り|下り|おり|借り|足り|懲り|浴び|伸び|延び|信じ|感じ|閉じ|通じ|生じ|禁じ|(?<!\p{IsHan})しみ|染み|[てで][いみ]|んい|[人名匹頭羽]い|(?<=[がはもにで])い)$"
);
re!(ICHIDAN_E, r"(?:[えけげせぜてでねへべめれ]|[出寝経得])$");
re!(
    GODAN_S,
    r"(?:(?<!\p{IsHan})[話出押消直治返貸探渡外倒回放指刺差示移写離通流残隠汚冷燃動起増減落戻壊試許乾沸癒]|見[直渡出逃回]|取消|引出|追越|仕返|(?:[起落]こ|落と|動か|乾か|沸か|冷や|増や|減ら|濡ら|鳴ら|散ら|済ま|飲ま|食べさ|暮ら|驚か|なく|無く|亡く|くら|ころが|転が|転ば|伸ば|飛ば|寝か|覚ま|冷ま|励ま|見つけ出|思い出|見下ろ|下ろ|降ろ|おろ|起こ|はな|かえ|わた|さが))し$"
);
re!(
    SURU,
    r"(?:[\p{IsHan}]{2}|[をにくもはがと]|[\p{IsKatakana}ー]|(?:お)?(?:世話|掃除|電話|食事|風呂|料理|話|びっくり|ゆっくり|ゆっくりと|はっきり|しっかり|ほっと|どきどき|ドキドキ|イライラ|そう|こう|どう|うんざり|がっかり))し$"
);
re!(KI, r"^(?:.*(?:[てにへ、]|んで))?き$");
re!(WENT, r"^(?:.*[てでにへ、])?い$");
re!(PASSIVE, r"^.*[らまかさたなばわがり]れ$");
re!(
    NOT_PASSIVE,
    r"^.*(?:[忘離流慣晴別暴現汚隠壊倒触折遅疲晒濡枯切][らまかさたなばわがり]?れ|べられ|けられ|てられ|こられ|来られ|見られ|起きられ|いられ|寝られ)$"
);
re!(HUMBLE, r"^.*お[^、。]{1,6}(?:に)?(?:なり|し)$");

/// set phrases, whole sentence or after a comma
const SET: [(&str, &str); 8] = [
    ("ありがとうございます", "ありがとう"),
    ("ありがとうございました", "ありがとう"),
    ("おはようございます", "おはよう"),
    ("すみません", "ごめん"),
    ("申し訳ありません", "ごめん"),
    ("大丈夫です", "大丈夫"),
    ("お願いします", "お願い"),
    ("そうです", "そう"),
];
const HONORED: [&str; 15] = [
    "いただき",
    "頂き",
    "ござい",
    "いらっしゃい",
    "おっしゃい",
    "くださり",
    "ください",
    "召し上がり",
    "なさい",
    "まいり",
    "参り",
    "伺い",
    "いたし",
    "致し",
    "おり",
];

const I: &str = "いきぎしちにびみり";
const U: &str = "うくぐすつぬぶむる";
const A: &str = "わかがさたなばまら";
const O: &str = "おこごそとのぼもろ";

/// The Japanese with the tone of the source (`lang`: ne or vi); the same text when there is
/// nothing to carry over.
pub fn fit(source: &str, lang: &str, ja: &str) -> String {
    let (polite, close, ne_word, yo_word): (&Regex, &Regex, &Regex, &Regex) = match lang {
        "ne" => (&NE_POLITE, &NE_CLOSE, &NE_HAI, &NE_NI),
        "vi" => (&VI_POLITE, &VI_CLOSE, &VI_NHE, &VI_DAU),
        _ => return ja.to_string(),
    };
    let src = j::nfc(source).replace('|', "।");
    let from = parts(&SRC_SENTENCE, &src);
    let mut to: Vec<String> = parts(&JA_SENTENCE, ja);
    if to.is_empty() {
        return ja.to_string();
    }
    if !j::is_match(polite, &src) && j::is_match(close, &src) {
        if let Some(all) = to.iter().map(|s| plain(s)).collect() {
            to = all;
        }
    }
    // the closing word belongs to its own sentence; when the model cut the text otherwise, only
    // the last one is sure
    let paired = from.len() == to.len();
    let last = to.len() - 1;
    for (i, t) in to.iter_mut().enumerate() {
        let s = match (paired, i == last) {
            (true, _) => from.get(i),
            (false, true) => from.last(),
            _ => None,
        };
        let Some(s) = s else { continue };
        if j::is_match(ne_word, s) {
            *t = closed(t, "ね");
        } else if j::is_match(yo_word, s) {
            *t = closed(t, "よ");
        }
    }
    to.concat()
}

fn parts(r: &Regex, text: &str) -> Vec<String> {
    let all = j::split(text, r).into_iter();
    all.filter(|s| !j::blank(s)).map(str::to_string).collect()
}

fn closed(s: &str, word: &str) -> String {
    let at = MARK.find(s).ok().flatten().map_or(s.len(), |m| m.start());
    let (body, mark) = s.split_at(at);
    let (takes, not): (&Regex, &Regex) = if word == "ね" {
        (&TAKES_NE, &NO_NE)
    } else {
        (&TAKES_YO, &NO_YO)
    };
    if j::is_match(takes, body) && !j::is_match(not, body) {
        format!("{body}{word}{mark}")
    } else {
        s.to_string()
    }
}

/// One Japanese sentence in plain form; the sentence itself when it is plain already; None when
/// its ending is not known.
fn plain(s: &str) -> Option<String> {
    let c = j::captures(&SENTENCE, s)?;
    let (body, end, mark) = (j::group(&c, 1), j::group(&c, 2), j::group(&c, 3));
    let asks = end.starts_with('か') || mark.contains(['？', '?']);
    if let Some(known) = set(body) {
        let (end, mark) = if asks { ("", "？") } else { (end, mark) };
        return Some(format!("{known}{end}{mark}"));
    }
    let p = core(body, asks).filter(|p| !j::is_match(&POLITE_LEFT, p))?;
    Some(if p == body {
        // nothing polite in it
        s.to_string()
    } else if asks && !(body.ends_with("ましょう") && end == "か") {
        if end == "かね" {
            return None;
        }
        format!("{p}？")
    } else {
        format!("{p}{end}{mark}")
    })
}

fn set(body: &str) -> Option<String> {
    for (polite, word) in SET {
        let Some(head) = body.strip_suffix(polite) else {
            continue;
        };
        if head.is_empty() || head.ends_with('、') || head == "どうも" || head == "本当に" {
            let head = if head == "どうも" { "" } else { head };
            return (!j::is_match(&POLITE_LEFT, head)).then(|| format!("{head}{word}"));
        }
    }
    None
}

fn core(s: &str, asks: bool) -> Option<String> {
    let cut = |tail: &str| s.strip_suffix(tail);
    if cut("でください").or(cut("てください")).is_some() {
        return cut("ください").map(str::to_string);
    }
    if let Some(h) = cut("をください") {
        return Some(format!("{h}をちょうだい"));
    }
    if let Some(h) = cut("なければなりません").or(cut("なければいけません")) {
        return Some(format!("{h}ないといけない"));
    }
    if let Some(h) = cut("てはいけません") {
        return Some(format!("{h}ちゃだめ"));
    }
    if let Some(h) = cut("ませんでした") {
        return with(h, "なかった", A);
    }
    if let Some(h) = cut("ませんか").or(cut("ません")) {
        if let Some(h) = h.strip_suffix("ではあり").or(h.strip_suffix("じゃあり")) {
            return Some(format!("{h}じゃない"));
        }
        return with(h, "ない", A);
    }
    if let Some(h) = cut("ましょう") {
        return volitional(h);
    }
    if let Some(h) = cut("ました") {
        return past(h);
    }
    if let Some(h) = cut("ます") {
        return with(h, "る", U);
    }
    if let Some(h) = cut("でしょう") {
        return (!asks).then(|| format!("{h}だろう"));
    }
    if let Some(h) = cut("でした") {
        return (!h.is_empty() && !h.ends_with('ん')).then(|| format!("{h}だった"));
    }
    if let Some(h) = cut("んです").or(cut("のです").filter(|h| !h.ends_with('も'))) {
        return Some(format!("{h}{}", if asks { "の" } else { "んだ" }));
    }
    if let Some(h) = cut("です") {
        if h.is_empty()
            || h.ends_with("結構")
            || h.ends_with("から")
            || asks && h.ends_with("じゃない")
        {
            return None;
        }
        let adjective = h.ends_with('い') && !j::is_match(&NOUN_I, h) || h.ends_with("かった");
        let da = if adjective || asks { "" } else { "だ" };
        return Some(format!("{h}{da}"));
    }
    Some(s.to_string())
}

/// The stem before ます + る / ない / なかった: ichidan as it is, godan with its last sound moved
/// to `row`.
fn with(stem: &str, tail: &str, row: &str) -> Option<String> {
    let dict = tail == "る";
    // すみません inside a sentence
    if stem.is_empty() || honored(stem) || stem.ends_with("すみ") && !dict {
        return None;
    }
    if stem.ends_with('来') || j::is_match(&KI, stem) {
        let Some(h) = stem.strip_suffix('き') else {
            return Some(format!("{stem}{tail}"));
        };
        return Some(format!("{h}{}{tail}", if dict { "く" } else { "こ" }));
    }
    let tail_after_godan = if dict { "" } else { tail };
    if let Some(h) = stem.strip_suffix('し') {
        if j::is_match(&GODAN_S, stem) {
            return moved(stem, row).map(|g| g + tail_after_godan);
        }
        return suru(stem).then(|| {
            if dict {
                format!("{h}する")
            } else {
                format!("{stem}{tail}")
            }
        });
    }
    if let Some(h) = stem.strip_suffix("あり").filter(|_| !dict) {
        if !stem.ends_with("であり") {
            return Some(format!("{h}{tail}")); // ありません -> ない
        }
    }
    if ichidan(stem) {
        return Some(format!("{stem}{tail}"));
    }
    moved(stem, row).map(|g| g + tail_after_godan)
}

fn ichidan(stem: &str) -> bool {
    j::is_match(&ICHIDAN_E, stem) || j::is_match(&ICHIDAN_I, stem)
}

fn suru(stem: &str) -> bool {
    stem == "し" || j::is_match(&SURU, stem)
}

/// 飲まれます, お持ちします
fn honored(stem: &str) -> bool {
    HONORED.iter().any(|h| stem.ends_with(h))
        || j::is_match(&PASSIVE, stem) && !j::is_match(&NOT_PASSIVE, stem)
        || j::is_match(&HUMBLE, stem)
}

fn moved(stem: &str, row: &str) -> Option<String> {
    let last = stem.chars().next_back()?;
    let h = &stem[..stem.len() - last.len_utf8()];
    let k = I.chars().position(|c| c == last)?;
    (!h.is_empty()).then(|| format!("{h}{}", row.chars().nth(k).unwrap_or(last)))
}

fn volitional(stem: &str) -> Option<String> {
    if stem.is_empty() || honored(stem) {
        return None;
    }
    let godan_s = j::is_match(&GODAN_S, stem);
    if stem.ends_with('し') && !godan_s {
        return suru(stem).then(|| format!("{stem}よう"));
    }
    if stem.ends_with('来') || !stem.ends_with('し') && ichidan(stem) {
        return Some(format!("{stem}よう"));
    }
    moved(stem, O).map(|g| g + "う")
}

fn past(stem: &str) -> Option<String> {
    if stem.is_empty() || honored(stem) {
        return None;
    }
    let ta = || Some(format!("{stem}た"));
    if stem.ends_with('来') {
        return ta();
    }
    if stem.ends_with('し') {
        return ta().filter(|_| j::is_match(&GODAN_S, stem) || suru(stem));
    }
    // 来ました written in kana
    if j::is_match(&KI, stem) || ichidan(stem) {
        return ta();
    }
    let last = stem.chars().next_back()?;
    let h = &stem[..stem.len() - last.len_utf8()];
    if h.is_empty() {
        return None;
    }
    let end = match last {
        'き' if h.ends_with('行') || j::is_match(&WENT, h) => "った",
        'き' => "いた",
        'ぎ' => "いだ",
        'に' | 'び' | 'み' => "んだ",
        'い' | 'ち' | 'り' => "った",
        _ => return None,
    };
    Some(format!("{h}{end}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // JaToneTest.java

    #[test]
    fn the_tone_is_carried_over() {
        for (lang, source, ja, want) in [
            (
                "ne",
                "भात खानुहोस् है।",
                "ご飯を食べてください。",
                "ご飯を食べてくださいね。",
            ),
            (
                "ne",
                "म भोलि आउँदिनँ नि।",
                "明日は来ません。",
                "明日は来ませんよ。",
            ),
            (
                "ne",
                "म पानी खान्छु है।",
                "水を飲みますね。",
                "水を飲みますね。",
            ),
            (
                "ne",
                "आज जाडो छ है?",
                "今日は寒いですか？",
                "今日は寒いですか？",
            ),
            (
                "vi",
                "Uống nước nhé.",
                "お水を飲んでください。",
                "お水を飲んでくださいね。",
            ),
            (
                "vi",
                "Tôi không uống đâu.",
                "飲みません。",
                "飲みませんよ。",
            ),
            (
                "vi",
                "Nhà vệ sinh ở đâu",
                "トイレはどこですか。",
                "トイレはどこですか。",
            ),
            (
                "vi",
                "Cảm ơn em nhiều nha.",
                "ありがとうございました。",
                "ありがとうございました。",
            ),
            (
                "vi",
                "Bác nằm xuống nhé. Tôi đo huyết áp.",
                "横になってください。血圧を測ります。",
                "横になってくださいね。血圧を測ります。",
            ),
            (
                "vi",
                "Uống nước.",
                "水を飲んでください。",
                "水を飲んでください。",
            ),
            (
                "ne",
                "तिमी दुई चक्की औषधि खाऊ है।",
                "お薬を2錠飲んでください。",
                "お薬を2錠飲んでね。",
            ),
            ("ne", "औषधि खायौ?", "薬は飲みましたか。", "薬は飲んだ？"),
            (
                "ne",
                "औषधि खानुभयो?",
                "薬は飲みましたか。",
                "薬は飲みましたか。",
            ),
            (
                "ne",
                "पानी नखाऊ।",
                "水を飲まないでください。",
                "水を飲まないで。",
            ),
            (
                "ne",
                "हजुर, तिमी भन्नुहोस् है।",
                "教えてください。",
                "教えてくださいね。",
            ),
            (
                "vi",
                "Tớ không đau đâu.",
                "痛くありません。",
                "痛くないよ。",
            ),
            (
                "vi",
                "Cậu ăn cơm chưa?",
                "ご飯はもう食べましたか。",
                "ご飯はもう食べた？",
            ),
            (
                "vi",
                "Bác uống nước chưa?",
                "お水は飲みましたか。",
                "お水は飲みましたか。",
            ),
            (
                "vi",
                "Chân mày bị rách.",
                "眉が切れました。",
                "眉が切れました。",
            ),
            (
                "vi",
                "Cậu ngồi đi. Bà đến.",
                "座ってください。おばあさんがいらっしゃいます。",
                "座ってください。おばあさんがいらっしゃいます。",
            ),
        ] {
            assert_eq!(fit(source, lang, ja), want, "{source}");
        }
    }

    #[test]
    fn plain_forms() {
        for (polite, want) in [
            ("食事ができません。", "食事ができない。"),
            ("今日は来ませんでした。", "今日は来なかった。"),
            ("ここに来ますか。", "ここに来る？"),
            ("人がたくさんいます。", "人がたくさんいる。"),
            ("電話します。", "電話する。"),
            ("少し話しましょう。", "少し話そう。"),
            ("手伝いましょうか。", "手伝おうか。"),
            ("着てみます。", "着てみる。"),
            ("トイレに行きました。", "トイレに行った。"),
            ("それは私のではありません。", "それは私のじゃない。"),
            ("血圧は120です。", "血圧は120だ。"),
            ("足が痛いです。", "足が痛い。"),
            ("部屋がきれいです。", "部屋がきれいだ。"),
            ("水が飲みたいです。", "水が飲みたい。"),
            ("手が冷たいです。", "手が冷たい。"),
            ("行ってみたいです。", "行ってみたい。"),
            ("一緒に楽しみたいです。", "一緒に楽しみたい。"),
            ("家に帰りたいです。", "家に帰りたい。"),
            ("風邪みたいです。", "風邪みたいだ。"),
            ("起きてください！", "起きて！"),
            ("薬を飲まなければなりません。", "薬を飲まないといけない。"),
            ("もう寝た。", "もう寝た。"),
            ("召し上がりますか。", "null"),
            ("お薬は飲まれましたか。", "null"),
            ("寒いですが、出かけます。", "null"),
        ] {
            assert_eq!(plain(polite).as_deref().unwrap_or("null"), want);
        }
    }

    #[test]
    fn endings_the_model_misread() {
        use crate::prep::standard;
        use crate::rewrite::source_words;
        for (way, text, want) in [
            ("ne", "पानी खाऊ है।", "पानी खानुहोस् है।"),
            ("ne", "पानी खाऊ कि?", "पानी खाऊ कि?"),
            ("ne", "पानी खान मन छ के।", "पानी खान मन छ।"),
            ("ne", "यो के हो?", "यो के हो?"),
            ("ne", "थकाइले मरेँ।", "म धेरै थाकेँ।"),
            ("ne", "मेरो बुबा रोगले मरे।", "मेरो बुबा रोगले मरे।"),
            ("vi", "Mình uống nước đi.", "Chúng ta uống nước đi."),
            ("vi", "Mình ăn được không?", "Mình ăn được không?"),
            ("vi", "Hết hồn luôn!", "Giật cả mình!"),
            ("vi", "Trời ơi, đau quá đi.", "Trời ơi, đau quá."),
            ("toStandard", "水を飲むで。", "水を飲むよ。"),
            (
                "toStandard",
                "それ、触ったらあかんよ。",
                "それ、触ったらだめだよ。",
            ),
            (
                "toStandard",
                "お金、ここに置いとかんといてね。",
                "お金、ここに置いとかないでね。",
            ),
            (
                "toStandard",
                "そんなこと言わんといて。",
                "そんなこと言わないで。",
            ),
            ("toStandard", "心配せんといて。", "心配しないで。"),
            ("toStandard", "もう来んといて。", "もう来ないで。"),
            (
                "toStandard",
                "足、痛いがやって。",
                "足、痛いと言っています。",
            ),
            ("toStandard", "これ、ほかしといて。", "これ、捨てといて。"),
            (
                "toStandard",
                "なんぼ言っても聞かへんねん。",
                "なんぼ言っても聞いてくれないんです。",
            ),
            (
                "toStandard",
                "えらかったら言ってね。",
                "つらかったら言ってね。",
            ),
            (
                "toStandard",
                "えらそうに言わないで。",
                "えらそうに言わないで。",
            ),
            ("toStandard", "薬は飲まへんで。", "薬は飲まないよ。"),
            (
                "toStandard",
                "昨日は眠れへんかった。",
                "昨日は眠れなかった。",
            ),
            ("toStandard", "今日は来えへん。", "今日は来ないよ。"),
            ("toStandard", "薬を飲ませへんで。", "薬を飲ませないよ。"),
            (
                "toStandard",
                "昨日は食べさせへんかった。",
                "昨日は食べさせなかった。",
            ),
            (
                "toStandard",
                "一人では行かせへん。",
                "一人では行かせないよ。",
            ),
            ("toStandard", "うまく話せへん。", "うまく話せないよ。"),
            ("toStandard", "心配せえへんで。", "心配しないよ。"),
            ("toStandard", "今日は入浴せえへん。", "今日は入浴しない。"),
            ("ne", "होसै गयो।", "होसै गयो।"),
            ("ne", "सातो गयो।", "म त झस्किएँ।"),
            ("toStandard", "痛くないで。", "痛くないよ。"),
            ("toStandard", "水を飲まないで。", "水を飲まないで。"),
            ("toStandard", "ゆっくり食べてや。", "ゆっくり食べてね。"),
            ("toStandard", "走ったらあかんで。", "走ったらだめだよ。"),
            ("toStandard", "車で。", "車で。"),
            ("toStandard", "二つで。", "二つで。"),
            ("toStandard", "部屋で。", "部屋で。"),
            ("toStandard", "大変。", "大変。"),
        ] {
            let got = match way {
                "ne" => source_words::ne(text),
                "vi" => source_words::vi(text),
                _ => standard(text),
            };
            assert_eq!(got, want);
        }
    }
}
