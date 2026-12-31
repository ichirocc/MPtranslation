//! UI decisions that do not touch Win32: text direction, status labels.

/// Text direction for typed text. mode 0 = automatic, 1 = ja -> target, 2 = target -> ja.
pub fn resolve_text_pair(text: &str, mode: u8, target: &str) -> (String, String) {
    let t = target.to_string();
    match mode {
        1 => return ("ja".into(), t),
        2 => return (t, "ja".into()),
        _ => {}
    }
    let (mut ne, mut vi, mut ja, mut latin) = (0, 0, 0, 0);
    for c in text.chars() {
        let u = c as u32;
        if (0x0900..=0x097F).contains(&u) {
            ne += 1;
        } else if (0x3040..=0x30FF).contains(&u)
            || (0x3400..=0x4DBF).contains(&u)
            || (0x4E00..=0x9FFF).contains(&u)
            || (0xFF66..=0xFF9F).contains(&u)
            || u == 0x3005
        {
            ja += 1;
        } else if (0x0102..=0x01B0).contains(&u) || (0x1EA0..=0x1EF9).contains(&u) {
            vi += 1;
        } else if (0xC0..=0xFD).contains(&u) && u != 0xD7 && u != 0xF7 {
            latin += 1;
        }
    }
    let back = |l: &str| (l.to_string(), "ja".to_string());
    // Devanagari is Nepali, also while the partner's language is set to Vietnamese.
    if ne > 0 && ne >= ja {
        return back("ne");
    }
    if target == "vi" && vi > 0 && vi >= ja {
        return back("vi");
    }
    if ja == 0 {
        if vi > 0 && target == "vi" {
            return back("vi");
        }
        // Vietnamese often uses only Latin-1 accents (Tôi khát, Bác sĩ có...).
        if latin > 0 && target == "vi" {
            return back("vi");
        }
        if text.is_ascii() {
            if target == "vi" && has_hint(text, VI_HINTS) {
                return back("vi");
            }
            if target == "ne" && has_hint(text, NE_HINTS) {
                return back("ne");
            }
        }
    }
    ("ja".into(), t)
}

// Short ambiguous words ("met", "dau") that collide with English are left out.
const VI_HINTS: &[&str] = &[
    "xin chao",
    "cam on",
    "khong",
    "nguoi",
    "bac si",
    "co dau",
    "dau bung",
    "uong nuoc",
    "ve sinh",
    "ban co",
    "an com",
    "di ve sinh",
    "khat nuoc",
];
const NE_HINTS: &[&str] = &[
    "namaste",
    "dhanyabad",
    "kasto chha",
    "thik chha",
    "dukhyo",
    "dukhcha",
    "khana",
    "ausadhi",
    "bhok lagyo",
    "chiso",
    "tato",
];

/// The hint as a whole word (Regex \b...\b over ASCII text).
fn has_hint(text: &str, hints: &[&str]) -> bool {
    let lower = text.to_ascii_lowercase();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    hints.iter().any(|h| {
        lower.match_indices(h).any(|(i, _)| {
            let before = i == 0 || !word(lower.as_bytes()[i - 1]);
            let end = i + h.len();
            let after = end == lower.len() || !word(lower.as_bytes()[end]);
            before && after
        })
    })
}

/// In the place of a translation that says the opposite, for its reader (the phone's TakenBack).
pub fn taken_back(to: &str) -> &'static str {
    match to {
        "ne" => "यो अनुवाद गलत थियो। तलको अनुवाद हेर्नुहोस्।",
        "vi" => "Bản dịch này bị sai. Vui lòng xem bản dịch bên dưới.",
        _ => "この訳は間違いです。下の訳を見てください。",
    }
}

/// Under a phrase of the book that no native speaker has read yet.
pub const DRAFT: &str = "仮訳（母語話者は未確認）";

/// What a check doubts in the translation just made (否定・数字), None for any other status.
pub fn doubt_kinds(status: &str) -> Option<String> {
    Some(match status {
        "check_numbers" => "数字".into(),
        "check_language" => "言語".into(),
        "output_truncated" => "途中で切れた訳".into(),
        "phrase_draft" => "仮訳の定型文".into(),
        s if s.starts_with("check_meaning:") => {
            let l = check_label(s);
            let from = l.find('「').map_or(0, |i| i + '「'.len_utf8());
            // 「または」 is itself in brackets: up to the last one
            let to = l.rfind('」').unwrap_or(l.len());
            l[from..to].to_string()
        }
        _ => return None,
    })
}

/// "check_meaning:NEGATION_LOST,NUMBER_LOST" -> what the reader should look at.
pub fn check_label(status: &str) -> String {
    let kinds = status.strip_prefix("check_meaning:").unwrap_or("");
    let mut what: Vec<&str> = Vec::new();
    for k in kinds.split(',').filter(|k| !k.is_empty()) {
        let w = match k {
            "NEGATION_LOST" => "否定",
            "ANSWER_FLIPPED" => "はい・いいえ",
            "NUMBER_LOST" | "COUNTER_MISMATCH" => "数字",
            "QUESTION_WORD_LOST" | "WH_LOST" => "疑問詞",
            "CURRENCY_MISMATCH" => "通貨",
            "PLACE_MISSING" | "PLACE_ADDED" => "地名",
            "PAST_LOST" => "時制",
            "REQUEST_LOST" | "OBLIGATION_LOST" => "依頼・義務",
            "PERSON_REVERSED" => "誰がするか",
            "ANTONYM_SWAPPED" | "ADVERB_REVERSED" | "DIRECTION_REVERSED" | "GUIDANCE_REVERSED"
            | "SEASONAL_REVERSED" => "反対の語",
            "CARE_WORD_SWAPPED" => "介護の語",
            "ALTERNATIVE_LOST" => "「または」",
            "TERM_MISSING" => "用語",
            "EMPTY" | "REPETITION" | "UNTRANSLATED_SOURCE_SCRIPT" => "訳文の形",
            _ => "意味",
        };
        if !what.contains(&w) {
            what.push(w);
        }
    }
    if what.is_empty() {
        what.push("意味");
    }
    format!("⚠ 訳文の「{}」を確認してください", what.join("・"))
}

/// Status line for a core status, or None for statuses that only go to the log.
pub fn status_label(st: &str, last_latency: &str) -> String {
    match st {
        "listening" if last_latency.is_empty() => "待機・録音中".into(),
        "listening" => format!("録音中 (前回 {last_latency})"),
        "recognizing" => "音声認識中...".into(),
        "translating" => "翻訳中...".into(),
        "queue_drop" => "混雑のため、古い声を聞き取れませんでした".into(),
        "input_too_long" => "入力が長すぎます".into(),
        "decode_error" => "推論エラーが発生しました".into(),
        "ja_refine_auto_off" => "文脈校正を一時停止（処理が遅いため）".into(),
        "asr_model_gone" => "聞き取りのモデルを読み直せません（ファイルを確かめてください）".into(),
        "mic_disconnected" => "マイクが切断されました".into(),
        "output_truncated" => "⚠ 訳文が長すぎて途中で切れました".into(),
        "translation_empty" => "翻訳結果が空でした（言い換えてください）".into(),
        "phrase_draft" => DRAFT.into(),
        "check_numbers" => "⚠ 訳文の数字と単位を確認してください".into(),
        "check_language" => "⚠ 訳文が目的の言語ではありません".into(),
        "idle" if last_latency.is_empty() => "待機中".into(),
        "idle" => format!("待機中 ({last_latency})"),
        s if s.starts_with("check_meaning:") => check_label(s),
        s => s.to_string(),
    }
}

/// The bubble of a pasted picture while its text is read.
pub const READING: &str = "文字を読み取り中...";

/// Bubble text that is not a translation (not copied).
pub fn is_placeholder(t: &str) -> bool {
    t == "認識中..."
        || t == "翻訳中..."
        || t == "(スキップ)"
        || t == "(中止)"
        || ["ne", "vi", ""].iter().any(|l| t == taken_back(l))
        || t == READING
}

/// The settings on one line, after a short number that is the same only for the same settings.
pub fn set_up(all: &[(&str, String)]) -> String {
    use sha2::{Digest, Sha256};
    let line: Vec<String> = all.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let line = line.join(" ");
    let h = Sha256::digest(line.as_bytes());
    format!("{:02x}{:02x}{:02x}{:02x} {line}", h[0], h[1], h[2], h[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_settings_have_another_number() {
        let of = |on: bool| set_up(&[("commit", "abc".into()), ("tone", on.to_string())]);
        assert!(of(true).ends_with(" commit=abc tone=true"));
        assert_eq!(of(true), of(true));
        assert_ne!(of(true)[..8], of(false)[..8]);
    }

    #[test]
    fn pairs() {
        let p = |t: &str, m: u8, g: &str| resolve_text_pair(t, m, g);
        assert_eq!(p("お薬です", 0, "ne"), ("ja".into(), "ne".into()));
        assert_eq!(p("औषधि", 0, "ne"), ("ne".into(), "ja".into()));
        assert_eq!(p("औषधि", 0, "vi"), ("ne".into(), "ja".into()));
        assert_eq!(p("Tôi khát", 0, "vi"), ("vi".into(), "ja".into()));
        assert_eq!(p("xin chao ban", 0, "vi"), ("vi".into(), "ja".into()));
        assert_eq!(p("chaos", 0, "ne"), ("ja".into(), "ne".into()));
        assert_eq!(p("namaste!", 0, "ne"), ("ne".into(), "ja".into()));
        assert_eq!(p("औषधि", 1, "ne"), ("ja".into(), "ne".into()));
        assert_eq!(p("x", 2, "vi"), ("vi".into(), "ja".into()));
    }

    #[test]
    fn labels() {
        assert_eq!(
            check_label("check_meaning:NEGATION_LOST,NUMBER_LOST,WH_LOST,QUESTION_WORD_LOST"),
            "⚠ 訳文の「否定・数字・疑問詞」を確認してください"
        );
        assert_eq!(
            check_label("check_meaning:DIRECTION_REVERSED,ANTONYM_SWAPPED,CARE_WORD_SWAPPED"),
            "⚠ 訳文の「反対の語・介護の語」を確認してください"
        );
        assert_eq!(
            check_label("check_meaning:"),
            "⚠ 訳文の「意味」を確認してください"
        );
        assert_eq!(
            doubt_kinds("check_meaning:NEGATION_LOST,ALTERNATIVE_LOST").unwrap(),
            "否定・「または」"
        );
        assert_eq!(doubt_kinds("check_numbers").unwrap(), "数字");
        assert_eq!(doubt_kinds("idle"), None);
        assert_eq!(status_label("idle", "120ms"), "待機中 (120ms)");
    }
}
