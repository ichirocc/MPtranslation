//! The digits of a Nepali translation as it is shown (the Android app's jane.NeDigits, magi.544):
//! Arabic ones, १७:०० -> 17:00. The model and the phrase book write either kind; staff read times,
//! doses and phone numbers in the digits of the records and the devices around them. Only what is
//! shown, copied and saved: the model's own history keeps the digits it wrote.
use std::borrow::Cow;
use std::sync::LazyLock;

/// `MAGI_NE_DIGITS=0` turns it off.
static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("MAGI_NE_DIGITS").as_deref() != Ok("0"));

/// `text` in the language `lang` (a code) with each Nepali digit as the one of the same value;
/// nothing else is touched. Any other language is given back as it is.
pub fn shown<'a>(lang: &str, text: &'a str) -> Cow<'a, str> {
    let ne = |c: char| ('०'..='९').contains(&c);
    if lang != "ne" || !*ON || !text.contains(ne) {
        return Cow::Borrowed(text);
    }
    let arabic = |c: char| {
        let n = (c as u32).wrapping_sub('०' as u32);
        char::from_digit(n, 10).unwrap_or(c)
    };
    Cow::Owned(text.chars().map(arabic).collect())
}

#[cfg(test)]
mod tests {
    use super::shown;
    use crate::check::{hard_kinds, score};

    /// shown as wanted, and no number of the Japanese reported lost or changed by it
    #[test]
    fn the_numbers_stay() {
        for (ja, ne, want) in [
            (
                "17時に来てください。",
                "१७:०० बजे आउनुहोस्।",
                "17:00 बजे आउनुहोस्।",
            ),
            (
                "朝8時30分に測ります。",
                "बिहान ८:३० बजे नाप्छु।",
                "बिहान 8:30 बजे नाप्छु।",
            ),
            (
                "この薬を1回2錠、1日3回飲みます。",
                "यो औषधि एक पटकमा २ चक्की, दिनमा ३ पटक खाने हो।",
                "यो औषधि एक पटकमा 2 चक्की, दिनमा 3 पटक खाने हो।",
            ),
            (
                "0.5mgを1錠です。",
                "०.५ mg को १ चक्की हो।",
                "0.5 mg को 1 चक्की हो।",
            ),
            (
                "血圧は128の76です。",
                "रक्तचाप १२८/७६ छ।",
                "रक्तचाप 128/76 छ।",
            ),
            (
                "電話番号は090-0000-1234です。",
                "फोन नम्बर ०९०-००००-१२३४ हो।",
                "फोन नम्बर 090-0000-1234 हो।",
            ),
            ("10万5000円です。", "१,०५,००० येन हो।", "1,05,000 येन हो।"),
            ("人口は50万人です。", "जनसंख्या ५ लाख छ।", "जनसंख्या 5 लाख छ।"),
        ] {
            let got = shown("ne", ne);
            assert_eq!(got, want, "{ja}");
            let kinds = |t: &str| hard_kinds(&score(ja, "ja", t, "ne").1);
            assert_eq!(kinds(&got), kinds(ne), "{ja}");
        }
    }

    #[test]
    fn nothing_else_changes() {
        assert_eq!(shown("ne", "०१२३४५६७८९"), "0123456789");
        assert_eq!(shown("ne", "ॐ डा. राम। १॥"), "ॐ डा. राम। 1॥");
        assert_eq!(shown("ja", "१७時"), "१७時");
        let to_ne = crate::rewrite::counting::to_ne("一、二、三、十二。").unwrap();
        assert_eq!(shown("ne", &to_ne), "1, 2, 3, 12।");
    }
}
