//! んー。 うーん。 ふーん。 alone, a sigh, a cleared throat (うっうん): no words, so nothing to translate
//! and no bubble (the Android app's PlamoTranslator.humOnly). うん, ううん, んーん (no), え?, えー
//! (how ええ is often heard) and はい answer: they are translated.
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

static HUM: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"^(?![\s\S]*[んン][ー〜～っ]*[んン])[\s、。…・]*(?:(?:[うふむ]?[ー〜～]+[んンー〜～]*|[んン]+[ー〜～っ]*[んン]*|は[ぁあー]+|ふ[ぅうー]+|(?:ううん)?うっうん|ううんうん)[\s、。…・]*)+$",
    )
});

pub fn only(heard: &str) -> bool {
    j::is_match(&HUM, heard)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_hum_is_no_answer() {
        for hum in "んー。 うーん。 ふーん。 うーん… ん。 んっ。 むー。 はぁ。 ふー。 ふぅ うっうん。 ううんうん。"
            .split(' ')
            .chain(["はあ。 はあ。", "んー、うーん。"])
        {
            assert!(super::only(hum), "{hum}");
        }
        for said in "うん。 ううん。 うんうん。 んーん。 はい。 え? ええ。 えー。 うーん、痛い。 うーん? ふんふん。 ふん。 は? はー?"
            .split(' ')
            .chain([""])
        {
            assert!(!super::only(said), "{said}");
        }
    }
}
