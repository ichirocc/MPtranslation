//! The user's own list of mishearings and what to write instead (asr_replace.tsv: heard TAB
//! right), as the Android app's AsrReplacements: put into every recognised Japanese text after
//! the built-in fixes and before the translation.

const MIN_CHARS: usize = 2;
const MAX_PAIRS: usize = 500;

#[derive(Default, Clone, Debug)]
pub struct Replacements(Vec<(String, String)>);

impl Replacements {
    /// Lines of "heard TAB right"; # starts a comment. Of two lines with the same mishearing
    /// the first counts.
    pub fn parse(text: &str) -> Replacements {
        let mut out: Vec<(String, String)> = Vec::new();
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            if out.len() >= MAX_PAIRS {
                break;
            }
            let Some((from, to)) = line.split_once('\t') else {
                continue;
            };
            let to = to.split('\t').next().unwrap_or("").trim();
            let from = from.trim();
            let short = from.chars().count() < MIN_CHARS;
            if short || to.is_empty() || from == to || out.iter().any(|p| p.0 == from) {
                continue;
            }
            out.push((from.to_string(), to.to_string()));
        }
        // the longest first: 上伊那郡 before 上伊那
        out.sort_by_key(|p| std::cmp::Reverse(p.0.chars().count()));
        Replacements(out)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What was put in is not looked at again.
    pub fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            match self.0.iter().find(|p| rest.starts_with(p.0.as_str())) {
                Some((from, to)) => {
                    out.push_str(to);
                    rest = &rest[from.len()..];
                }
                None => {
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_the_android_app() {
        let r = Replacements::parse(
            "\u{FEFF}# 施設の言葉\nかみいな\t上伊那\r\nゆまにちゅーど\tユマニチュード\n異常\t移乗\nかみいなぐん\t上伊那郡\n",
        );
        assert_eq!(r.len(), 4);
        assert_eq!(r.apply("かみいなの施設です"), "上伊那の施設です");
        assert_eq!(r.apply("ゆまにちゅーどで介助"), "ユマニチュードで介助");
        assert_eq!(r.apply("かみいなぐんから"), "上伊那郡から");
        assert_eq!(r.apply("異常します。異常です"), "移乗します。移乗です");
        assert_eq!(r.apply(""), "");
        // what was put in is not replaced again
        let r = Replacements::parse("ああ\tいい\nいい\tうう\n");
        assert_eq!(r.apply("ああいい"), "いいうう");
    }

    #[test]
    fn lines_that_do_not_count() {
        let r =
            Replacements::parse("え\t絵\n同じ\t同じ\n一つだけ\n空\t\nふるた\t古田\nふるた\t吉田\n");
        assert_eq!(r.len(), 1);
        assert_eq!(r.apply("ふるたさん、え"), "古田さん、え");
        assert!(Replacements::parse("").is_empty());
    }
}
