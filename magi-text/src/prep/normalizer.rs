//! jane.JaNormalizer: Japanese input (often speech recognition output) cleaned
//! before translation.
use crate::check::jregex::{self as j, p};
use crate::check::numbers;
use fancy_regex::Regex;
use std::sync::LazyLock;

// Spoken fillers. Only removed when followed by a pause mark, so "あの人" is kept.
// うん (= yes) and なんか (= something / somehow) carry meaning and are never removed.
static FILLERS: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:^|(?<=[、。！？\\s]))(?:えーっと|ええっと|えっと|えーと|ええと|えー|あのー|あのう|あの|そのー|まあ|うーん|んー)[、,\\s]+")
});
static LONG_MARKS: LazyLock<Regex> = LazyLock::new(|| p("[ー〜~]{2,}"));
// a wave dash after kana is a drawn-out sound (あ〜, え〜, そうですね〜), written ー; the model copied it as
// "~" into the Nepali (आ~, उ~न्न) and did not see えー as the filler it is
static WAVE_AFTER_KANA: LazyLock<Regex> = LazyLock::new(|| p("(?<=[ぁ-んァ-ヶー])[〜~]"));
// speech recognition writes ?? for a stretch it could not read (南 ?? 村); the model copied it into the
// translation (दक्षिण??). Only a free-standing run (space or start before it), so えっ？？本当 stays
static UNREAD: LazyLock<Regex> = LazyLock::new(|| p("(?:^|\\s+)[?？]{2,}(?=\\s|[、。]|$)"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| p("[\\s\\u3000]+"));
static ONLY_PUNCT: LazyLock<Regex> = LazyLock::new(|| p("[、。！？,.\\s]"));

/// The ?? of an unread stretch dropped: the way to Vietnamese does not normalize.
pub fn drop_unread(text: &str) -> String {
    j::trim(&j::replace(&UNREAD, text, "", 0)).to_string()
}

/// JaNormalizer.normalize. "" when only fillers or marks are left: there is
/// nothing to translate (the filler itself must not reach the model).
pub fn normalize(text: &str) -> String {
    let t = j::nfkc(text);
    // NFKC turns "！？" into ASCII; the Japanese marks are restored first so that the filler rule
    // (which looks behind for 、。！？) and the sentence split both see them
    let t = t.replace('!', "！").replace('?', "？");
    let t = j::replace(&WAVE_AFTER_KANA, &t, "ー", 0);
    let t = j::replace(&UNREAD, &t, "", 0);
    let t = j::replace(&FILLERS, &t, "", 0);
    let t = j::replace(&LONG_MARKS, &t, "ー", 0);
    let t = j::replace(&SPACES, &t, " ", 0);
    let t = numbers::to_digits(&super::amounts::to_digits(j::trim(&t)));
    if j::replace(&ONLY_PUNCT, &t, "", 0).is_empty() {
        String::new()
    } else {
        t
    }
}

static DIALECT: LazyLock<crate::rewrite::Rules> =
    LazyLock::new(|| crate::rewrite::rules("ja-dialect"));

/// ShinshuDialect.toStandard: Shinshu words and the commonest Kansai endings in standard
/// Japanese (飲むで was read as "drink it", 立たへん as "I cannot stand").
pub fn standard(ja: &str) -> String {
    apply(&DIALECT, ja)
}

/// Older and literary forms, Shinshu dialect, slang, onomatopoeia, hiragana care words and
/// spoken contractions, each with its one modern reading.
static MODERN: LazyLock<crate::rewrite::Rules> =
    LazyLock::new(|| crate::rewrite::rules("ja-modern"));

/// JaNormalizer.modernize: older, literary, dialect and slang forms in today's
/// Japanese, for the text the model reads (お出でだ was read as "came", ガン見 as
/// cancer). Only forms with one modern reading.
pub fn modernize(ja: &str) -> String {
    apply(&MODERN, ja)
}

fn apply(rules: &crate::rewrite::Rules, ja: &str) -> String {
    rules.fold(ja, |r, t, to| j::replace_java(r, t, to, 0))
}
