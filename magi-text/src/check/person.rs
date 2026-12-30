//! Speaker/listener reversal checks (jane.ir.Person).
use super::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

static JA_SELF: LazyLock<Regex> = LazyLock::new(|| {
    p("(します|いたします|致します|てきます|でてきます|ていきます|ておきます|てあげます|てみます|てまいります|まいります|伺います|[いきしちにびみりぎ]ます)(ね|よ|ね。|よ。)?[。！!]?$")
});
static JA_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    p("(ください|下さい|お願い|ませんか|ましょう|でしょう|か[。？?]?$|？|\\?|[^私僕]が[^、]*ます[。！]?$|さんは|様は|方は|者は|ご家族は|看護師[がは]|先生[がは]|医師[がは]|失礼します)")
});
static JA_STRONG: LazyLock<Regex> = LazyLock::new(|| {
    p("(私|僕|わたし|わたくし|自分)[がはも]|ますね[。！]?$|(てきます|でてきます|てまいります|てきますね)[。！]?$")
});
static NE_IMPERATIVE_END: LazyLock<Regex> = LazyLock::new(|| p("(नुहोस्|नुहोला|नुस्)[!।\\s]*$"));
static NE_FIRST: LazyLock<Regex> =
    LazyLock::new(|| p("(छु|छौं|छौँ|एँ|यौं|औं|औँ|उँला|ौंला|ुँला|थें|थिएँ)(?![\\u0900-\\u0963\\u0966-\\u097F])"));
static JA_SPLIT: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！!？?])"));
static NE_SPLIT: LazyLock<Regex> = LazyLock::new(|| p("(?<=[।!?])\\s*"));
static NE_THIRD_HONORIFIC_SUBJECT: LazyLock<Regex> =
    LazyLock::new(|| p("(ज्यू|जी|ज्यु|आमाजु|बुबाजु|उहाँ)(ले)?\\s"));
static NE_HONORIFIC_VERB: LazyLock<Regex> = LazyLock::new(|| p("नुभयो|नुहुन्छ|नुभएको"));
static NE_FIRST_PRONOUN: LazyLock<Regex> =
    LazyLock::new(|| p("(^|[\\s,।])(म|मैले|मलाई|मेरो|हामी|हामीले)(?=[\\s,।])"));
static JA_FIRST_PRONOUN: LazyLock<Regex> = LazyLock::new(|| p("私|僕|わたし"));
static NE_DID: LazyLock<Regex> =
    LazyLock::new(|| p("नु(?:भयो|भएछ|भएन|भएको\\s+(?:छ|छैन|थियो|थिएन))\\s*[।.!]?\\s*$"));
static JA_REQUEST_END: LazyLock<Regex> =
    LazyLock::new(|| p("[てで](?:ください|下さい)(?:ね|よ)?[。！!\\s]*$"));

fn last(s: &str, r: &Regex) -> String {
    let t = j::trim(s);
    for part in j::split(t, r).iter().rev() {
        if !j::blank(part) {
            return j::trim(part).to_string();
        }
    }
    t.to_string()
}

/// The Japanese text's last sentence clearly states the speaker's own action.
pub fn ja_states_own_action(ja: &str) -> bool {
    let l = last(ja, &JA_SPLIT);
    j::is_match(&JA_SELF, &l) && !j::is_match(&JA_BLOCK, &l) && j::is_match(&JA_STRONG, &l)
}

/// The Nepali text's last sentence only tells the listener to act.
pub fn ne_only_listener_imperative(ne: &str) -> bool {
    let l = last(ne, &NE_SPLIT);
    j::is_match(&NE_IMPERATIVE_END, &l) && !j::is_match(&NE_FIRST, &l)
}

/// A resident's action reported as the speaker's.
pub fn ne_third_person_as_first(ne: &str, ja: &str) -> bool {
    j::is_match(&NE_THIRD_HONORIFIC_SUBJECT, ne)
        && j::is_match(&NE_HONORIFIC_VERB, ne)
        && !j::is_match(&NE_FIRST_PRONOUN, ne)
        && j::is_match(&JA_FIRST_PRONOUN, ja)
}

/// What somebody did, told as a request (औषधि नखाईकन सुत्नुभयो -> 薬を飲まずに寝てください).
pub fn ne_told_as_request(ne: &str, ja: &str) -> bool {
    j::is_match(&JA_REQUEST_END, &last(ja, &JA_SPLIT)) && j::is_match(&NE_DID, &last(ne, &NE_SPLIT))
}
