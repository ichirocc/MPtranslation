//! jane.JaIdioms: subjectless Japanese set phrases the model translated with
//! the wrong person or word for word, rewritten into plain Japanese with the
//! subject stated (手が離せない -> "I cannot move my hand", お待たせしました ->
//! "sorry that YOU made me wait", 隣で見守っていますね -> "YOU are watching"),
//! and the Nepali side's small fixes: Hindi words of the speech recognition,
//! copied Japanese honorifics, the particle है for a Japanese ね.
use crate::check::jregex::{self as j, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

static FROM_TO: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        ("手が離せない(ので|から)", "私は他の仕事をしている$1"),
        ("手が離せません(ので|から)", "私は他の仕事をしています$1"),
        ("手が離せ(ない|ません)", "私は他の仕事中"),
        (
            "お待たせ(しました|いたしました|致しました|しております|しちゃった|して)(すみません|ごめんなさい|申し訳ありません)?",
            "待たせてごめんなさい",
        ),
        // 一時 = "for a while" (いっとき) is decided in KanjiNumber.ichijiPeriod, before numerals are converted
    ]
    .into_iter()
    .map(|(f, t)| (p(f), t))
    .collect()
});
// a watching/waiting statement with no subject in the sentence is the speaker's own; 見ています
// mostly not (外ばかり見ています), but ここで見ています and 見ていますね are
static SELF_WATCH: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:(?:見守って|そばにいて|ここにいて)(?:います|いる|ます)[ねよ]?|(?<=ここで|そばで|側で|傍で|隣で|となりで|横で|近くで|後ろで|うしろで|交代で|代わりに|かわりに|るまで|ここで、|そばで、|隣で、|るまで、)見て(?:います|いる|ます)[ねよ]?|(?<=^|[。、！!？?\\s]|ちゃんと|ずっと|しっかり)見て(?:います|いる|ます)[ねよ])(?=[。！!]?\\s*$)")
});
static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！!？?])"));
static HAS_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    p("[はが]|(?:私|わたし|あたし|僕|ぼく|俺|おれ|たち|さん|みんな|皆|先生|職員|スタッフ|家族|誰|だれ|[親母父子夫妻])も")
});
static NOT_SELF: LazyLock<Regex> =
    LazyLock::new(|| p("ください|下さい|ましょう|ませんか|[か？?][。]?$|て[ねよ]?[。！!]?$"));
// an object before 見て is something watched (テレビを見ています), not a person watched over
static WATCHED_OBJECT: LazyLock<Regex> = LazyLock::new(|| p("を(?:[^、。はが]{0,8})見て"));

/// JaIdioms.rewrite
pub fn rewrite(ja: &str) -> String {
    let mut t = ja.to_string();
    for (r, to) in FROM_TO.iter() {
        if j::is_match(r, &t) {
            t = j::replace_java(r, &t, to, 0);
        }
    }
    j::split(&t, &SENTENCE_END)
        .into_iter()
        .map(self_subject)
        .collect()
}

fn self_subject(s: &str) -> String {
    let Some(m) = SELF_WATCH.find(s).ok().flatten() else {
        return s.to_string();
    };
    if j::is_match(&HAS_SUBJECT, s)
        || j::is_match(&NOT_SELF, &s[m.start()..])
        || j::is_match(&WATCHED_OBJECT, s)
    {
        return s.to_string();
    }
    format!("{}私が{}", &s[..m.start()], &s[m.start()..])
}

// ---- sentence-final ね -> है (the model drops it; measured on Android 2026-11-28: +0.9 chrF++)
static JA_SENT: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！!？?])"));
static NE_SENT: LazyLock<Regex> = LazyLock::new(|| p("(?<=[।!?])\\s*"));
static JA_NE_PARTICLE: LazyLock<Regex> = LazyLock::new(|| p("(ね|よね|ねー)[。！!]?\\s*$"));
static NE_HAS_PARTICLE: LazyLock<Regex> = LazyLock::new(|| p("(है|नि|न)\\s*[।!]?\\s*$"));
static NE_QUESTION: LazyLock<Regex> = LazyLock::new(|| p("[?？]\\s*$"));
static NE_END: LazyLock<Regex> = LazyLock::new(|| p("\\s*([।!])?\\s*$"));

// Nepali speech recognition sometimes writes Hindi (अपने ... हैं): the unambiguous Hindi forms in Nepali
static HI_NE: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])नहीं(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "छैन",
        ),
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])हैं(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "छन्",
        ),
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])है(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "छ",
        ),
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])अपने(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "आफ्नो",
        ),
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])क्या(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "के",
        ),
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])मैं(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "म",
        ),
        (
            "(?<![\\u0900-\\u0963\\u0966-\\u097F])हूँ(?![\\u0900-\\u0963\\u0966-\\u097F])",
            "छु",
        ),
    ]
    .into_iter()
    .map(|(f, t)| (p(f), t))
    .collect()
});
// ...unless the है is the Nepali sentence particle after a verb (गर्छु है): only when no Nepali copula is present
static NE_COPULA: LazyLock<Regex> =
    LazyLock::new(|| p("(छ|छन्|छु|छौं|छौ|हो|होइन|थियो)(?![\\u0900-\\u0963\\u0966-\\u097F])"));
static HI_STRONG: LazyLock<Regex> = LazyLock::new(|| {
    p("(?<![\\u0900-\\u0963\\u0966-\\u097F])(हैं|नहीं|अपने|क्या|मैं|हूँ)(?![\\u0900-\\u0963\\u0966-\\u097F])")
});

/// JaIdioms.hindiToNe
pub fn hindi_to_ne(ne: &str) -> String {
    if j::is_match(&NE_COPULA, ne) || !j::is_match(&HI_STRONG, ne) {
        return ne.to_string();
    }
    let mut t = ne.to_string();
    for (r, to) in HI_NE.iter() {
        t = j::replace(r, &t, to, 0);
    }
    t
}

// Japanese honorifics copied as sounds (मिकावा-सानले): Nepali uses जी. Only a whole word ending -सान/-सामा/-सेन्सेई,
// bare or with a case ending (-सानले, -सानलाई ...); पेड्रो-सान्चेज (Sánchez) is a name, not an honorific
static NE_HONORIFIC: LazyLock<Regex> = LazyLock::new(|| {
    p("-(सान|सामा|सेन्सेई)(?=(?:ले|लाई|को|का|की|सँग|बाट|मा|हरू|हरु)?(?![\\u0900-\\u0963\\u0966-\\u097F]))")
});
static JA_HONORIFIC: LazyLock<Regex> = LazyLock::new(|| p("さん|さま|様|先生|せんせい"));

/// JaIdioms.neHonorific: copied Japanese honorifics rewritten, only when the
/// Japanese text has one.
pub fn ne_honorific(ja: &str, ne: &str) -> String {
    if !j::is_match(&JA_HONORIFIC, ja) {
        return ne.to_string();
    }
    j::replace(&NE_HONORIFIC, ne, "जी", 0)
}

/// JaIdioms.neParticles: है where a Japanese sentence ends in ね and its
/// Nepali sentence has no particle; only when both sides have the same number
/// of sentences, otherwise the text is returned unchanged (honorifics apart).
pub fn ne_particles(ja: &str, ne: &str) -> String {
    let ne = ne_honorific(ja, ne);
    if ne.is_empty() {
        return ne;
    }
    let js = non_empty(j::split(j::trim(ja), &JA_SENT));
    let ns = non_empty(j::split(j::trim(&ne), &NE_SENT));
    if js.len() != ns.len() || js.is_empty() {
        return ne;
    }
    let mut out = String::with_capacity(ne.len() + 8);
    let mut changed = false;
    for (jsent, nsent) in js.iter().zip(&ns) {
        let mut n = nsent.to_string();
        if j::is_match(&JA_NE_PARTICLE, jsent)
            && !j::is_match(&NE_HAS_PARTICLE, &n)
            && !j::is_match(&NE_QUESTION, &n)
        {
            if let Ok(Some(c)) = NE_END.captures(nsent) {
                let start = c.get(0).unwrap().start();
                let mark = c.get(1).map_or("।", |m| m.as_str());
                n = format!("{} है{mark}", &nsent[..start]);
                changed = true;
            }
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&n);
    }
    if changed {
        out
    } else {
        ne
    }
}

fn non_empty(parts: Vec<&str>) -> Vec<&str> {
    parts
        .into_iter()
        .map(j::trim)
        .filter(|p| !p.is_empty())
        .collect()
}
