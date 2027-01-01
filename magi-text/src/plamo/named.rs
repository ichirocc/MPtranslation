//! NamedPhrase: a sentence of the phrase book said with somebody's name: 田中さん、手を洗ってください is a line of the
//! book after a call, and 田中さんの部屋の温度を確認してください is one with the name for 利用者さん. Only for a name
//! whose reading is known.
use crate::check::jregex as j;
use crate::glossary::Term;
use fancy_regex::Regex;
use std::sync::LazyLock;

const NAME: &str = r"([\u4E00-\u9FFF々]{1,8}|[ァ-ヺー・]{1,19})(?:さん|さま|様)";
static ANY: LazyLock<Regex> =
    LazyLock::new(|| j::p(&format!(r"(?<![\u4E00-\u9FFF々ァ-ヺー・]){NAME}")));
static CALL: LazyLock<Regex> = LazyLock::new(|| j::p(&format!(r"^{NAME}[、。！!\s]+(\S.*)$")));
/// Asked of the one called, or a greeting: 田中さん、お風呂に入りました tells about 田中さん.
static SAID_TO: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:(?:ください|下さい|ましょう|お願いします|ございます|ございました|(?:です|ます|ません|でした|ました|でしょう)か)(?:ね|よ|よね)?|[てで](?:ね|よ)ー?|[?？]|^(?:おはよう|こんにちは|こんばんは|ありがとう|お疲れ(?:様|さま)(?:です|でした)?|お?待たせしました|お?やすみなさい|すみません|ごめんなさい|もしもし|頑張って|お大事に))[。！!?？\s]*$",
    )
});
/// ほかの田中さん, 近くの: the line is about others.
static OTHERS: LazyLock<Regex> =
    LazyLock::new(|| j::p(r"(?:ほか|他|別|近く|周り|周囲|次|前|個々|全員|すべて|全て)の$"));
const RESIDENT: &str = "सेवाग्राही";

pub(super) fn may(ja: &str) -> bool {
    j::is_match(&ANY, ja)
}

/// `names`: the names of `ja` with their Nepali spelling; `terms`: all its hints (the user's own spelling of a name goes
/// to the model).
pub(super) fn ne(
    ja: &str,
    lookup: impl Fn(&str) -> Option<String>,
    names: &[Term],
    terms: &[(Term, bool)],
) -> Option<String> {
    let mut found = ANY.captures_iter(ja).flatten();
    let (any, more) = (found.next()?, found.next());
    let whole = any.get(0)?;
    let ne = spelled(j::group(&any, 1), names, terms)?;
    if more.is_some() {
        return None;
    }
    if let Some(call) = j::captures(&CALL, ja) {
        let rest = j::group(&call, 2);
        let mut said = rest
            .split_inclusive(['。', '！', '？', '!', '?'])
            .map(j::trim);
        if said.any(|s| !s.is_empty() && !j::is_match(&SAID_TO, s)) {
            return None;
        }
        return Some(format!("{ne}-सान, {}", lookup(rest)?));
    }
    let (before, after) = (&ja[..whole.start()], &ja[whole.end()..]);
    let others = j::is_match(&OTHERS, before);
    if others || after.starts_with("ごと") || after.starts_with("が変わる") || ja.contains("利用者")
    {
        return None;
    }
    let line = lookup(&format!("{before}利用者さん{after}"))?;
    let (head, tail) = line.split_once(RESIDENT)?;
    (!tail.contains(RESIDENT)).then(|| format!("{head}{ne}जी{tail}"))
}

fn spelled<'a>(name: &str, names: &'a [Term], terms: &[(Term, bool)]) -> Option<&'a str> {
    let ne = names.iter().rfind(|t| t.source == name)?.target.as_str();
    let other = terms
        .iter()
        .any(|(t, _)| t.source.contains(name) && t.target != ne);
    (!other).then_some(ne)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_a_name() {
        let term = |s: &str, t: &str| Term {
            source: s.into(),
            target: t.into(),
        };
        let names = [term("田中", "तानाका"), term("佐藤", "सातो")];
        let book = |s: &str| {
            let ne = match s.trim_end_matches('。') {
                "手を洗ってください" => "हात धुनुहोस्",
                "お風呂に入りました" => "नुहाएँ",
                "利用者さんの部屋を見てください" => "सेवाग्राहीको कोठा हेर्नुहोस्",
                "ほかの利用者さんの部屋を見てください" => {
                    "अरू सेवाग्राहीको कोठा हेर्नुहोस्"
                }
                _ => return None,
            };
            Some(ne.to_string())
        };
        let ask = |s: &str, own: &[(Term, bool)]| ne(s, book, &names, own);
        for (ja, want) in [
            (
                "田中さん、手を洗ってください。",
                Some("तानाका-सान, हात धुनुहोस्"),
            ),
            (
                "田中さんの部屋を見てください",
                Some("तानाकाजीको कोठा हेर्नुहोस्"),
            ),
            ("田中さん、お風呂に入りました", None),
            ("ほかの田中さんの部屋を見てください", None),
            ("看護師さん、手を洗ってください", None),
            ("田中さんと佐藤さん、手を洗ってください", None),
        ] {
            assert_eq!(ask(ja, &[]).as_deref(), want, "{ja}");
        }
        // the user's own spelling of the name
        let own = [(term("田中", "टनाका"), true)];
        assert_eq!(ask("田中さん、手を洗ってください", &own), None);
    }
}
