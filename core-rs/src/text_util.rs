//! Text helpers of the translation path: language-pair checks, phrasebook
//! question handling, care-wording fixes and output sanity checks.
//! Pure functions (no models, no threads).

/// Supported directions: ja <-> ne and ja <-> vi.
pub fn valid_pair(src: &str, dst: &str) -> bool {
    if src == "ja" {
        return dst == "ne" || dst == "vi";
    }
    (src == "ne" || src == "vi") && dst == "ja"
}

/// Keeps only well-formed UTF-8: stray continuation bytes, truncated or
/// overlong sequences, surrogates and code points above U+10FFFF are dropped,
/// wherever they occur (a sampled token can split a character at any point).
pub fn strip_invalid_utf8(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                // SAFETY-free: the prefix up to valid_up_to() is valid UTF-8.
                out.push_str(std::str::from_utf8(&rest[..good]).unwrap_or(""));
                let skip = e.error_len().unwrap_or(rest.len() - good).max(1);
                rest = &rest[(good + skip).min(rest.len())..];
            }
        }
    }
}

fn is_space_cp(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{3000}')
}

/// True when the text ends with a question mark (ASCII or full width),
/// ignoring trailing spaces. "ठिक छ?" asks, "ठिक छ" states.
pub fn ends_with_question(s: &str) -> bool {
    matches!(
        s.trim_end_matches(is_space_cp).chars().last(),
        Some('?') | Some('？')
    )
}

/// A phrasebook entry may answer a question-marked input only if the entry
/// itself is a question (Japanese keys ending in か: 大丈夫ですか).
pub fn phrase_key_is_question(key: &str, src: &str) -> bool {
    src == "ja" && key.ends_with('か')
}

/// Caregiving wording fixes on model output. Only whole, known forms are
/// rewritten, so inflected words are never cut and nothing is doubled.
pub fn sanitize_care_output(out: &str, dst: &str) -> String {
    let mut s = out.to_string();
    let fixes: &[(&str, &str)] = match dst {
        "ne" => &[
            // "आँखा मिलाउनु" (to match eyes) reads oddly; say "look into the eyes".
            ("आँखा मिलाउनुहोस्", "आँखामा हेर्नुहोस्"),
            ("आँखा मिलाएर", "आँखामा हेरेर"),
            ("आँखा मिलाउँदै", "आँखामा हेर्दै"),
            // "मान्छे" (guy) for the person being cared for -> "व्यक्ति" (person).
            ("हेरचाह पाउने मान्छे", "हेरचाह पाउने व्यक्ति"),
            ("सेवा पाउने मान्छे", "सेवा पाउने व्यक्ति"),
        ],
        "vi" => &[("người nhận chăm sóc", "người được chăm sóc")],
        _ => &[],
    };
    for (f, t) in fixes {
        if s.contains(f) {
            s = s.replace(f, t);
        }
    }
    s
}

/// Digit runs (ASCII, full width, Devanagari) as ASCII strings. Separators are read
/// as written: digits grouped (1,000 / 1.000 / Indian 1,00,000) make one number, one
/// point or comma before other than 3 digits is a decimal point (1.5, Vietnamese 37,2
/// -> 37.2), both kinds: the last is the decimal point (1,234.5 / 1.234,5), and other
/// runs are lists (1,2,3).
pub fn digit_runs(s: &str) -> Vec<String> {
    fn finish(cur: &mut String, runs: &mut Vec<String>) {
        while cur.ends_with(',') || cur.ends_with('.') {
            cur.pop();
        }
        if !cur.is_empty() {
            push_number(cur, runs);
        }
        cur.clear();
    }
    fn push_number(run: &str, runs: &mut Vec<String>) {
        let parts: Vec<&str> = run.split([',', '.']).collect();
        let seps: Vec<char> = run.chars().filter(|&c| c == ',' || c == '.').collect();
        let Some(&last) = seps.last() else {
            runs.push(run.to_string());
            return;
        };
        let (int, frac) = parts.split_at(parts.len() - 1);
        if seps.iter().any(|&c| c != last) {
            runs.push(format!("{}.{}", int.concat(), frac[0]));
        } else if frac[0].len() == 3 && int[1..].iter().all(|g| g.len() == 2 || g.len() == 3) {
            runs.push(parts.concat());
        } else if seps.len() == 1 {
            runs.push(format!("{}.{}", int[0], frac[0]));
        } else {
            runs.extend(parts.iter().map(|g| g.to_string()));
        }
    }
    let mut runs = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        let d = match c {
            '0'..='9' => Some(c as u32 - '0' as u32),
            '\u{FF10}'..='\u{FF19}' => Some(c as u32 - 0xFF10),
            '\u{0966}'..='\u{096F}' => Some(c as u32 - 0x0966),
            _ => None,
        };
        if let Some(d) = d {
            cur.push(char::from(b'0' + d as u8));
            continue;
        }
        // 1,000 and 1.5 stay one number (full-width separators too).
        let sep = match c {
            ',' | '\u{FF0C}' => Some(','),
            '.' | '\u{FF0E}' => Some('.'),
            _ => None,
        };
        if let (Some(sep), false) = (sep, cur.is_empty()) {
            cur.push(sep);
            continue;
        }
        if !cur.is_empty() {
            finish(&mut cur, &mut runs);
        }
    }
    finish(&mut cur, &mut runs);
    runs
}

/// Number words in a translation, as digits (from MagiTranslator's Numbers.java): Nepali
/// 1-20, the tens and 25, with a counter suffix (तीनवटा, दसजना); Vietnamese 1-10.
/// छ (6, also "is") and सत्र (17, also "session") are left out; एक before छिन/पटक/चोटि...
/// (a moment, once) and एक-एक (one by one) is not a count.
fn number_words(out: &str) -> Vec<String> {
    const NE: &[(&str, &str)] = &[
        ("एक", "1"),
        ("एक्लै", "1"),
        ("दुई", "2"),
        ("तीन", "3"),
        ("चार", "4"),
        ("पाँच", "5"),
        ("सात", "7"),
        ("आठ", "8"),
        ("नौ", "9"),
        ("दश", "10"),
        ("दस", "10"),
        ("एघार", "11"),
        ("बाह्र", "12"),
        ("तेह्र", "13"),
        ("चौध", "14"),
        ("पन्ध्र", "15"),
        ("सोह्र", "16"),
        ("अठार", "18"),
        ("उन्नाइस", "19"),
        ("बीस", "20"),
        ("पच्चीस", "25"),
        ("तीस", "30"),
        ("चालीस", "40"),
        ("पचास", "50"),
        ("साठी", "60"),
        ("सत्तरी", "70"),
        ("असी", "80"),
        ("नब्बे", "90"),
    ];
    const VI: &[(&str, &str)] = &[
        ("một", "1"),
        ("hai", "2"),
        ("ba", "3"),
        ("bốn", "4"),
        ("năm", "5"),
        ("sáu", "6"),
        ("bảy", "7"),
        ("tám", "8"),
        ("chín", "9"),
        ("mười", "10"),
    ];
    const NOT_COUNT_AFTER_EK: &[&str] = &[
        "छिन",
        "पटक",
        "चोटि",
        "चोटी",
        "गाँस",
        "किसिम",
        "प्रकार",
        "दम",
        "साथ",
    ];
    let lower = out.to_lowercase();
    let toks: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || ".,!?।、。！？\"'()".contains(c))
        .filter(|t| !t.is_empty())
        .collect();
    let mut nums = Vec::new();
    for (k, tok) in toks.iter().enumerate() {
        // एक-एक / एक-एकवटा: one by one, not a count
        if tok.contains('-') {
            continue;
        }
        let mut w = *tok;
        for suf in ["वटा", "ओटा", "जना"] {
            if let Some(stem) = w.strip_suffix(suf) {
                w = stem;
                break;
            }
        }
        if let Some(&(_, v)) = NE.iter().chain(VI).find(|(word, _)| *word == w) {
            if w == "एक"
                && toks
                    .get(k + 1)
                    .is_some_and(|n| NOT_COUNT_AFTER_EK.contains(n))
            {
                continue;
            }
            nums.push(v.to_string());
        }
    }
    nums
}

/// Every number written with digits in the source must appear in the output
/// (2錠 -> 2 चक्की, or as a number word: दुई चक्की). A translation that drops or changes
/// one is flagged. A lost 1 with no other number left in its place is accepted, as
/// MagiTranslator does: 1 is often said without the numeral (1日2回 -> दिनमा २ पटक, 1つ -> एउटा).
pub fn numbers_consistent(src: &str, out: &str) -> bool {
    let mut rest = digit_runs(out);
    rest.extend(number_words(out));
    let mut lost = Vec::new();
    for n in digit_runs(src) {
        match rest.iter().position(|m| *m == n) {
            Some(i) => {
                rest.remove(i);
            }
            None => lost.push(n),
        }
    }
    lost.is_empty() || (lost.iter().all(|n| n == "1") && rest.is_empty())
}

/// The output is written in the script of the target language.
pub fn script_matches(out: &str, dst: &str) -> bool {
    let (mut ja, mut ne, mut latin) = (0, 0, 0);
    for c in out.chars() {
        let u = c as u32;
        if (0x3040..=0x30FF).contains(&u)
            || (0x4E00..=0x9FFF).contains(&u)
            || (0x3400..=0x4DBF).contains(&u)
        {
            ja += 1;
        } else if (0x0900..=0x097F).contains(&u) {
            ne += 1;
        } else if c.is_ascii_alphabetic()
            || (0x00C0..=0x024F).contains(&u)
            || (0x1EA0..=0x1EF9).contains(&u)
        {
            latin += 1;
        }
    }
    match dst {
        "ja" => ja > 0,
        "ne" => ne > 0 && ja == 0,
        "vi" => latin > 0 && ne == 0 && ja == 0,
        _ => true,
    }
}

/// User text is tokenized without special-token parsing, so markup in it
/// cannot change the prompt; newlines are flattened to keep one segment.
pub fn sanitize_prompt_input(s: &str) -> String {
    s.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

/// Lowercases ASCII and the accented Vietnamese capitals (phrasebook keys).
pub fn lowercase_vietnamese(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                c.to_ascii_lowercase()
            } else if is_vi_upper(c) {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn is_vi_upper(c: char) -> bool {
    "ÀÁÂÃÈÉÊÌÍÒÓÔÕÙÚÝĂĐĨŨƠƯẠẢẤẦẨẪẬẮẰẲẴẶẸẺẼẾỀỂỄỆỈỊỌỎỐỒỔỖỘỚỜỞỠỢỤỦỨỪỬỮỰỲỴỶỸ".contains(c)
}

/// Phrasebook key: outer spaces and final punctuation (ASCII, full width,
/// Japanese and Devanagari) removed; Vietnamese also lowercased.
pub fn normalize_key(s: &str, lowercase_vi: bool) -> String {
    let t = s.trim_start_matches([' ', '\t', '\n', '\r', '\u{3000}']);
    let t = t.trim_end_matches([
        ' ', ',', '.', '?', '!', '\n', '\r', '\u{3000}', '、', '。', '？', '！', '।',
    ]);
    if lowercase_vi {
        lowercase_vietnamese(t)
    } else {
        t.to_string()
    }
}

/// One sentence recognised twice or more (「お薬を飲みましょう。お薬を飲みましょう。」) is
/// given once (MagiTranslator's RepeatCollapse, used there for every recognizer). The
/// repeated unit is at least 6 characters, so 「はいはい」 or 「ゆっくりゆっくり」 stay as said.
pub fn collapse_repeat(text: &str) -> String {
    const SEP: &str = "。．.、,！？!? \t\n\u{3000}";
    const END: &str = "。．.！？!?";
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    if n < 12 {
        return text.to_string();
    }
    for l in 6..=n / 2 {
        let unit = &c[..l];
        let mut pos = l;
        let mut reps = 0;
        loop {
            let mut p = pos;
            while p < n && SEP.contains(c[p]) {
                p += 1;
            }
            if p + l <= n && c[p..p + l] == *unit {
                pos = p + l;
                reps += 1;
            } else {
                break;
            }
        }
        let tail_ok = pos == n || (pos + 1 == n && END.contains(c[pos]));
        if reps > 0 && tail_ok {
            let u: String = unit.iter().collect::<String>().trim().to_string();
            let last = c[n - 1];
            return if END.contains(last) && !u.ends_with(last) {
                format!("{u}{last}")
            } else {
                u
            };
        }
    }
    text.to_string()
}

/// Phrases Whisper writes for noise or silence: video outros it learned from
/// subtitles ("subscribe to the channel", "thanks for watching"). Nobody says
/// them to a caregiver, so text containing one is dropped.
const WHISPER_HALLUCINATIONS: &[&str] = &[
    "subscribe",
    "đăng ký kênh",
    "theo dõi và hẹn gặp lại",
    "cảm ơn các bạn đã theo dõi",
    "cám ơn các bạn đã theo dõi",
    "đã đón xem",
    "hẹn gặp lại các bạn",
    "ghiền mì gõ",
    "la la school",
    "thanks for watching",
    "thank you for watching",
    "ご視聴ありがとうございました",
    "チャンネル登録",
    "सब्सक्राइब",
];

/// Whole texts Whisper writes on noise (MagiTranslator device logs: 「Cảm ơn các bạn.」 12 times
/// on TV sound, 「Ấn Độ.」 20+ times on wind at night). Kept when they are part of a longer text.
const WHISPER_HALLUCINATION_TEXTS: &[&str] = &[
    "cảm ơn các bạn",
    "cám ơn các bạn",
    "cảm ơn các bạn rất nhiều",
    "cám ơn các bạn rất nhiều",
    "ấn độ",
    "ấn đại",
    "ấn động",
    "ấn độ phạm",
    "ấn độ pháp",
    "ấn đại pháp",
    "ấn độ phật",
];

pub fn is_whisper_hallucination(text: &str) -> bool {
    let t = text.to_lowercase();
    if WHISPER_HALLUCINATIONS.iter().any(|p| t.contains(p)) {
        return true;
    }
    // Thanks to an audience for watching a video or channel.
    if (t.contains("cảm ơn") || t.contains("cám ơn"))
        && t.contains(" đã ")
        && (t.contains("video") || t.contains("kênh"))
    {
        return true;
    }
    let whole = t
        .trim_matches(|c: char| c.is_whitespace() || ".,!?。、！？".contains(c))
        .replace(", ", " ");
    WHISPER_HALLUCINATION_TEXTS.contains(&whole.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_collapse() {
        assert_eq!(
            collapse_repeat("お薬を飲みましょう。お薬を飲みましょう。"),
            "お薬を飲みましょう。"
        );
        assert_eq!(
            collapse_repeat("体位変換をします 体位変換をします 体位変換をします"),
            "体位変換をします"
        );
        assert_eq!(
            collapse_repeat("Tôi đau bụng. Tôi đau bụng."),
            "Tôi đau bụng."
        );
        assert_eq!(collapse_repeat("ゆっくりゆっくり"), "ゆっくりゆっくり");
        assert_eq!(collapse_repeat("こんにちは"), "こんにちは");
        let s = "お薬を飲みましょう。お水も飲みましょう。";
        assert_eq!(collapse_repeat(s), s);
    }

    #[test]
    fn whisper_hallucinations() {
        assert!(is_whisper_hallucination(
            "Hãy subscribe cho kênh Ghiền Mì Gõ Để không bỏ lỡ những video hấp dẫn"
        ));
        assert!(is_whisper_hallucination(
            "Cảm ơn các bạn đã theo dõi và hẹn gặp lại."
        ));
        assert!(is_whisper_hallucination("Thanks for watching!"));
        assert!(!is_whisper_hallucination("Tôi muốn đi vệ sinh."));
        assert!(!is_whisper_hallucination("Cảm ơn bạn."));
        assert!(is_whisper_hallucination("Cảm ơn các bạn."));
        assert!(is_whisper_hallucination(
            "Cảm ơn các bạn đã đón tìm về video này."
        ));
        assert!(is_whisper_hallucination("Ấn Độ."));
        assert!(is_whisper_hallucination("Ấn Độ, Phạm"));
        assert!(is_whisper_hallucination("Hẹn gặp lại các bạn!"));
        assert!(!is_whisper_hallucination("Cảm ơn các bạn đã giúp tôi."));
        assert!(!is_whisper_hallucination("Tôi muốn đi Ấn Độ."));
        assert!(!is_whisper_hallucination("मलाई टाउको दुख्छ।"));
    }

    #[test]
    fn pairs() {
        assert!(
            valid_pair("ja", "ne")
                && valid_pair("ja", "vi")
                && valid_pair("ne", "ja")
                && valid_pair("vi", "ja")
        );
        assert!(
            !valid_pair("ne", "vi")
                && !valid_pair("ja", "ja")
                && !valid_pair("en", "ja")
                && !valid_pair("ja", "")
        );
    }

    #[test]
    fn questions() {
        assert!(ends_with_question("ठिक छ?"));
        assert!(ends_with_question("không? "));
        assert!(ends_with_question("はい？"));
        assert!(!ends_with_question("ठिक छ।"));
        assert!(phrase_key_is_question("大丈夫ですか", "ja"));
        assert!(!phrase_key_is_question("はい", "ja"));
        assert!(!phrase_key_is_question("ठिक छ", "ne"));
    }

    #[test]
    fn care_wording() {
        assert_eq!(
            sanitize_care_output("आँखा मिलाउनुहोस्।", "ne"),
            "आँखामा हेर्नुहोस्।"
        );
        assert_eq!(
            sanitize_care_output("आँखा मिलाएर बोल्नुहोस्।", "ne"),
            "आँखामा हेरेर बोल्नुहोस्।"
        );
        assert_eq!(sanitize_care_output("आँखा मिलाउने", "ne"), "आँखा मिलाउने");
        assert_eq!(
            sanitize_care_output("हेरचाह पाउने मान्छे", "ne"),
            "हेरचाह पाउने व्यक्ति"
        );
        assert_eq!(sanitize_care_output("तलब पाउने मान्छे", "ne"), "तलब पाउने मान्छे");
        assert_eq!(
            sanitize_care_output("người nhận chăm sóc", "vi"),
            "người được chăm sóc"
        );
    }

    #[test]
    fn numbers() {
        assert!(numbers_consistent("2錠飲んでください", "२ चक्की खानुहोस्।"));
        assert!(numbers_consistent("3時半です", "It is 3:30"));
        assert!(numbers_consistent("1,000円", "1000 yên"));
        // separators as each language writes them
        assert!(numbers_consistent("37.2度です。", "37,2 độ."));
        assert!(numbers_consistent("1000円", "1.000 yên"));
        assert!(numbers_consistent("100000円", "१,००,००० येन"));
        assert!(numbers_consistent("12,345.6", "12.345,6"));
        assert!(numbers_consistent("37.2度", "३७.२ डिग्री"));
        assert!(!numbers_consistent("37.2度です。", "37 độ 2 phút."));
        assert_eq!(digit_runs("1,2,3と1.5"), vec!["1", "2", "3", "1.5"]);
        assert_eq!(digit_runs("１，０００円と0,5"), vec!["1000", "0.5"]);
        assert!(!numbers_consistent("2錠飲んでください", "3 चक्की खानुहोस्।"));
        assert!(!numbers_consistent("10時に来ます", "म आउँछु।"));
        assert!(numbers_consistent("こんにちは", "नमस्ते।"));
        assert!(numbers_consistent("2錠飲んでください", "दुई चक्की खानुहोस्।"));
        assert!(numbers_consistent("3人います", "तीनजना हुनुहुन्छ।"));
        assert!(numbers_consistent("2回です", "Hai lần ạ."));
        assert!(numbers_consistent(
            "1日2回、1錠ずつ飲んでください",
            "दिनमा २ पटक, एक-एकवटा खाइदिनुहोस्"
        ));
        assert!(numbers_consistent("1つください", "एउटा दिनुहोस्।"));
        assert!(!numbers_consistent("1錠飲んでください", "२ वटा खानुहोस्।"));
        assert!(!numbers_consistent("3錠飲んでください", "एक छिन पर्खनुहोस्।"));
    }

    #[test]
    fn scripts() {
        assert!(script_matches("お水です。", "ja"));
        assert!(!script_matches("पानी हो।", "ja"));
        assert!(script_matches("पानी हो।", "ne"));
        assert!(!script_matches("Nước.", "ne"));
        assert!(script_matches("Uống nước nhé.", "vi"));
        assert!(!script_matches("お水", "vi"));
    }

    #[test]
    fn invalid_utf8() {
        assert_eq!(strip_invalid_utf8(b"\x8d\x84\xc3\xbc\xe3\x82\x92"), "üを");
        assert_eq!(strip_invalid_utf8(b"\xe3\x81\x82\xe3\x81"), "あ");
        assert_eq!(strip_invalid_utf8(b"a\xc0\xafb"), "ab");
        assert_eq!(strip_invalid_utf8(b"\xed\xa0\x80x"), "x");
        assert_eq!(strip_invalid_utf8("😀".as_bytes()), "😀");
        assert_eq!(strip_invalid_utf8("नम".as_bytes()), "नम");
    }

    #[test]
    fn keys() {
        assert_eq!(normalize_key("　ありがとう。 ", false), "ありがとう");
        assert_eq!(normalize_key("ठिक छ?", false), "ठिक छ");
        assert_eq!(normalize_key("Cảm Ơn!", true), "cảm ơn");
        assert_eq!(normalize_key("XIN CHÀO.", true), "xin chào");
        assert_eq!(sanitize_prompt_input("a\r\nb\nc\rd"), "a b c d");
    }
}
