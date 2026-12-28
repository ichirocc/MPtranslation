//! jane.JaAnswer: a short Japanese answer (はい, いいえ, 大丈夫です, 結構です,
//! いいです, ちょっと…) whose meaning depends on the question just asked,
//! written out in full so that the translation carries it:
//! - after a negative question, はい agrees with what was asked (まだ終わって
//!   いませんか？ -> はい = not finished yet) and いいえ contradicts it: both
//!   become the statement they mean;
//! - after an offer (手伝いましょうか？ 袋はいりますか？), 大丈夫です / 結構です /
//!   いいです decline: not needed;
//! - after a request for permission or a check (使ってもいいですか？) they agree;
//! - ちょっと… after a request declines it softly (ちょっと難しいです).
//!
//! Translated as is, 結構です to a bag offered came out as हुन्छ ("all right",
//! a yes) and はい to a negative question as a bare हो.
use super::last_sentence;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $f:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| j::$f(&$pat));
    };
}
const END: &str = "[。！？!?…・\\s]*$";
re!(
    YES,
    full,
    format!("^(はい|ええ|うん)(、|。)?(そうです)?{END}")
);
re!(
    NO,
    full,
    format!("^(いいえ|いえ|いや|ううん)(、|。)?(違います)?{END}")
);
re!(
    FINE,
    full,
    format!("^(大丈夫|結構|いい|平気)(です|だよ|よ|ですよ)?{END}")
);
re!(
    HESITATE,
    full,
    format!("^ちょっと(…|\\.\\.\\.|、|。)*{END}")
);

// the question just asked, by its ending (the last sentence)
re!(Q_END, p, "[？?]\\s*$|か[。\\s]*$");
// negative questions about a state: 終わっていませんか, 痛くないですか, ありませんか (not invitations: 行きませんか)
re!(NEG_Q, p, "(ていません|でいません|ていない|でいない|くない|ありません|がない|はない|もない)(ですか|か|の)?[？?]?\\s*$");
// "isn't it X?" seeks agreement
re!(
    NOT_NEG_Q,
    p,
    "(じゃない|ではない|ではありません|じゃありません)(ですか|か)?[？?]?\\s*$"
);
re!(OFFER, p, "(ましょうか|しようか|ようか|おうか|てあげようか|いりますか|要りますか|いる？|要る？|必要ですか|いかがですか|ほしいですか|欲しいですか)[？?]?\\s*$");
re!(PERMISSION, p, "(てもいい|でもいい|てもよろしい|でもよろしい|ていい|でいい|問題ない|問題ありません|大丈夫|よろしい|いい)(ですか|でしょうか|か)?[？?]\\s*$");
re!(REQUEST, p, "(てもらえますか|でもらえますか|てくれますか|でくれますか|ていただけますか|でいただけますか|できますか|られますか|てほしい|お願いできますか)[？?]?\\s*$");
re!(DECLINES, p, "は結構です(?=[。！!]|$)");
// 結構です、自分でできます / いいです、もうお腹がいっぱいです: declines, and says why. Not
// いいです、自分でやってください (go ahead), not praise (自分でできてすごいですね), a question,
// a condition (いっぱいなら).
re!(NO_NEED, p, "(?<=^|[。！!？?]\\s?|いえ、|いいえ、|いや、)(?:結構|けっこう|いい)です(?=[、。]\\s?(?![^。！!？?]*(?:[？?]|か(?:ね|な|しら)?(?:[。！!]|$)))(?:\
     (?:自分で|一人で|ひとりで|1人で)(?![^。！!？?]*(?:も(?:いい|よい|良い|大丈夫)|なら|たら|れば|[てで](?:もら|いただ|頂|くれ|くださ|下さ)))[^。！!？?]*(?:ます|できる)(?:から|ので)?(?=[。！!]|$)\
     |(?:もう)?(?:お腹|おなか)が?いっぱい(?=です|なの|なん|だ|で[、。]|[、。！!]|$)(?!だったら)|もう(?:食べ|飲め|入り)(?:られ)?ません(?!でした)))");
// 自分でできるから大丈夫です: the same with the reason first. Only what the speaker does alone, at
// the start of a sentence: not 本人が自分でできるから, a question, nor 大丈夫ですか.
re!(MYSELF_SO, p, "(?<=^|[。！!？?]\\s?|いえ、|いいえ、|いや、)((?:自分|一人|ひとり|1人)で(?:でき|食べられ|歩け|着られ|起きられ|立て|行け))(?:る|ます)(?:から|ので)、?(?:大丈夫|結構|けっこう|いい)です(?=[。！!]|$)");
re!(Q_MARKS, p, "[？?。\\s]+$");
re!(Q_ENDING, p, "(ですか|でしょうか|か|の)$");
re!(STILL, p, "^まだ");
re!(PROGRESSIVE_NEG, p, "(て|で)いません$");
re!(PROGRESSIVE_NEG_PLAIN, p, "(て|で)いない$");

/// JaAnswer.declines: 〜は結構です at the end of a sentence declines that thing
/// (レジ袋は結構です = no bag, thank you); it came out as "plastic bags are
/// enough". Not それは結構ですね ("that's fine"), which ends in ね. 結構です with its
/// reason declines too; it came out as "not much" or "good".
pub fn declines(ja: &str) -> String {
    let ja = j::replace(&DECLINES, ja, "はいりません", 0);
    let ja = j::replace(&NO_NEED, &ja, "いりません", 0);
    j::replace_java(&MYSELF_SO, &ja, "いりません、$1ます", 0)
}

/// What `clarify` decided a short answer means after the question (JaAnswer.Kind).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Meant {
    /// not needed, after an offer
    Decline,
    /// go ahead, after a question for permission
    Consent,
}

const DECLINE_TEXT: &str = "大丈夫です、必要ありません。";
const CONSENT_TEXT: &str = "はい、問題ありません。";

/// JaAnswer.kindOf: read back from the text `clarify` wrote, which the later rewrites leave as
/// it is.
pub fn meant(ja: &str) -> Option<Meant> {
    match j::trim(ja) {
        DECLINE_TEXT => Some(Meant::Decline),
        CONSENT_TEXT => Some(Meant::Consent),
        _ => None,
    }
}

/// JaAnswer.clarify: the answer written out for the translation, or the
/// answer itself when the question does not decide it.
pub fn clarify(question: &str, answer: &str) -> String {
    let a = j::trim(answer);
    let q = last_sentence(question);
    if q.is_empty() || !j::is_match(&Q_END, q) {
        return answer.to_string();
    }
    let (yes, no, fine) = (
        j::is_match(&YES, a),
        j::is_match(&NO, a),
        j::is_match(&FINE, a),
    );
    if !yes && !no && !fine && !j::is_match(&HESITATE, a) {
        return answer.to_string();
    }
    let core = j::replace(&Q_ENDING, &j::replace(&Q_MARKS, q, "", 0), "", 0);
    if j::is_match(&NEG_Q, q) && !j::is_match(&NOT_NEG_Q, q) {
        if yes {
            return format!("はい、{}。", statement(&core));
        }
        if no {
            return format!("いいえ、{}。", positive(&core));
        }
    }
    if fine && j::is_match(&OFFER, q) {
        return DECLINE_TEXT.to_string();
    }
    if fine && j::is_match(&PERMISSION, q) {
        return CONSENT_TEXT.to_string();
    }
    if !yes && !no && !fine && j::is_match(&REQUEST, q) {
        return "ちょっと難しいです。".to_string();
    }
    answer.to_string()
}

/// まだ終わっていません / 痛くないです / お怪我はありません
fn statement(core: &str) -> String {
    if ["くない", "がない", "はない", "もない"]
        .iter()
        .any(|e| core.ends_with(e))
    {
        format!("{core}です")
    } else {
        core.to_string()
    }
}

/// The same statement made positive: 終わっています / 痛いです / お怪我はあります
fn positive(core: &str) -> String {
    let s = j::replace(&STILL, core, "もう", 1); // まだ終わっていません -> もう終わっています
    for r in [&*PROGRESSIVE_NEG, &*PROGRESSIVE_NEG_PLAIN] {
        if let Ok(Some(c)) = r.captures(s.as_str()) {
            let m = c.get(0).unwrap();
            return format!("{}{}います", &s[..m.start()], j::group(&c, 1));
        }
    }
    if let Some(b) = s.strip_suffix("くない") {
        return format!("{b}いです");
    }
    if let Some(b) = s.strip_suffix("くありません") {
        return format!("{b}いです"); // 痛くありません -> 痛いです
    }
    if let Some(b) = s.strip_suffix("ありません") {
        return format!("{b}あります");
    }
    if let Some(b) = s.strip_suffix("ない") {
        return format!("{b}あります");
    }
    s
}
