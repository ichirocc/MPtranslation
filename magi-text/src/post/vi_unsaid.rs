//! ViUnsaidSubject.java: Japanese -> Vietnamese, the "tôi" the model put into a
//! symptom said without a subject (頭が少し痛いです -> Đầu tôi hơi đau) goes
//! (Đầu hơi đau). Only when the Japanese names nobody, asks nothing and speaks
//! of the body; nobody else (bác, bà) is put in.
use crate::check::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

static JA_SOMEBODY: LazyLock<Regex> = LazyLock::new(|| {
    p("私|わたし|わたくし|あたし|僕|ぼく|俺|おれ|自分|さん|様|さま|ちゃん|くん|君|先生|彼|父|母|夫|妻|息子|娘|主人|家族|利用者|患者|本人|あなた|お前|子ども|子供|皆|みんな|方[がはもに]|ください|下さい|ちょうだい|ましょう|て(?:ね|よ|ほしい)|もらえ|くれ(?:ます|る|ない)か|ませんか|(?<!く)[てで][。！!？?…]*$")
});
static JA_BODY: LazyLock<Regex> = LazyLock::new(|| {
    p("痛|いた[いくかけ]|(?<!お)かゆ|痒|しびれ|痺れ|苦し|だる|寒気|悪寒|めまい|目眩|吐|むくん|むくみ|(?<!頑)張って|もたれ|熱(?![心中])|咳|息が切れ|息切れ|気持ち悪|ふらつ|ふらふら|体重|下痢|便秘|かす[むみ]|イガイガ|ぼーっと|ぼうっと|震え|しんど|眠れな|寝られな|まだ(?:来|着い|届い|戻っ|帰っ)てい?(?:ません|ない)|食欲|転ん|転倒|[をに]打[ちっ]")
});
static VI_ME: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<!\\p{L})(?<![Nn]gười )(?: của tôi|tôi |Tôi )(?=(?:đã|đang|vẫn|cứ|lại|cũng|hơi|rất|thấy|cảm thấy|bị|có|không|chưa|bắt đầu|đau|ngứa|tê|mờ|lạnh|sưng|phù|chướng|nôn|ói|ho|sốt|giảm|tăng)(?!\\p{L}))|(?<=\\p{L}) của tôi(?!\\p{L})")
});
static SENTENCE_HEAD: LazyLock<Regex> = LazyLock::new(|| p("(^|[.!?…]\\s+)(\\p{Ll})"));

/// the Vietnamese without that "tôi"; as it was otherwise
pub fn drop(ja: &str, vi: &str) -> String {
    if !vi.contains("tôi") && !vi.contains("Tôi") {
        return vi.to_string();
    }
    if j::is_match(&JA_SOMEBODY, ja) || !j::is_match(&JA_BODY, ja) {
        return vi.to_string();
    }
    let t = j::replace(&VI_ME, vi, "", 0);
    let t = j::replace_all_with(&SENTENCE_HEAD, &t, |c| {
        format!("{}{}", j::group(c, 1), j::group(c, 2).to_uppercase())
    });
    if t.chars().all(|c| j::space(c) || ".,!?…".contains(c)) {
        vi.to_string()
    } else {
        t
    }
}
