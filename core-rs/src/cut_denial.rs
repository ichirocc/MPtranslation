//! A Japanese sentence cut inside its last word is written as the opposite: 「便が出ていません」 as
//! 「便が出ています。」 and 「せん。」 (the Android app's CutDenial). The parts of this app do not
//! overlap as the phone's do, so only what cannot begin a sentence counts as the rest of one:
//! 「食べます」 and 「食べません」 may be two people.

const MARKS: [char; 11] = ['。', '．', '.', '、', '，', ',', '！', '!', '？', '?', ' '];
const AFTER: [&str; 12] = [
    "でした",
    "でしょう",
    "か",
    "ね",
    "よ",
    "から",
    "ので",
    "が",
    "けど",
    "と",
    "し",
    "の",
];

/// The whole of `before` with its denial, when `next` is the rest of its last word.
pub fn joined(before: &str, next: &str) -> Option<String> {
    let said = before.trim_end_matches(MARKS).strip_suffix("ます")?;
    let rest = next.trim_start_matches(MARKS);
    let rest = rest.strip_prefix("ません").or(rest.strip_prefix("せん"))?;
    let ends = rest.is_empty() || rest.starts_with(MARKS);
    (ends || AFTER.iter().any(|a| rest.starts_with(a))).then(|| format!("{said}ません{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rest_of_a_word_is_put_back() {
        for (before, next, one) in [
            (
                "昨日から便が出ています。",
                "せん。",
                "昨日から便が出ていません。",
            ),
            ("水は飲みます", "ませんでした。", "水は飲みませんでした。"),
            ("痛みはあります。", "せんか？", "痛みはありませんか？"),
        ] {
            assert_eq!(joined(before, next).as_deref(), Some(one));
        }
        for (before, next) in [
            ("食べます。", "食べません。"),
            ("これから行きます。", "せんたくをします。"),
            ("食べました。", "せん。"),
        ] {
            assert_eq!(joined(before, next), None, "{before} {next}");
        }
    }
}
