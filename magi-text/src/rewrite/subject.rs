//! JaSubject: 私は, written in for the model where a Japanese speaker leaves himself out and the
//! model then says "you": the answer to a question about the listener (何を食べましたか？ 担々麺を
//! 食べました), and what one likes or has done before (大好きです). Not when somebody is named, nor when
//! the talk is about somebody else. The history keeps what was said.
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

struct Tables {
    somebody: Regex,
    someone_else: Regex,
    others: Regex,
    asked_about: Regex,
    lead: Regex,
    likes: Regex,
    likes_asked: Regex,
    once: Regex,
    care: Regex,
    does: Regex,
    not_mine: Regex,
    written: Regex,
    subject: Regex,
    softly: Regex,
    back: Regex,
    to_you: Regex,
    honorific: Regex,
    of_others: Regex,
    of_something: Regex,
    asks_back: Regex,
    round: Regex,
    sentence: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("JaSubject.{n}"));
    Tables {
        somebody: p("SOMEBODY"),
        someone_else: p("SOMEONE_ELSE"),
        others: p("OTHERS"),
        asked_about: p("ASKED_ABOUT"),
        lead: p("LEAD"),
        likes: p("LIKES"),
        likes_asked: p("LIKES_ASKED"),
        once: p("ONCE"),
        care: p("CARE"),
        does: p("DOES"),
        not_mine: p("NOT_MINE"),
        written: p("WRITTEN"),
        subject: p("SUBJECT"),
        softly: p("SOFTLY"),
        back: p("BACK"),
        to_you: p("TO_YOU"),
        honorific: p("HONORIFIC"),
        of_others: p("OF_OTHERS"),
        of_something: p("OF_SOMETHING"),
        asks_back: p("ASKS_BACK"),
        round: p("ROUND"),
        sentence: j::p("(?<=[。！!？?])"),
    }
});

/// "and you?", written after the translation of what `without_back` left.
pub const AND_YOU: &str = "तपाईं नि?";

/// `ja` for the model. `q`: the Japanese of the question the other speaker just asked;
/// `turns`: the conversation, oldest first (Japanese, Nepali), with that question last.
pub fn add(ja: &str, q: Option<&str>, turns: &[(&str, &str)]) -> String {
    let t = &*T;
    if ja.is_empty() || j::is_match(&t.somebody, ja) {
        return ja.to_string();
    }
    let before = match (q, turns.split_last()) {
        (None, _) => turns,
        (Some(_), None) => return ja.to_string(),
        (Some(_), Some((_, before))) => before,
    };
    // the last two turns spoke of somebody else
    let others = before[before.len().saturating_sub(2)..]
        .iter()
        .any(|(ja, _)| j::is_match(&t.others, ja));
    if let (Some(q), Some((asked, ne))) = (q, turns.last()) {
        // the question was not kept: whom it asked about is not known
        if *asked != q
            || j::is_match(&t.asked_about, q)
            || j::is_match(&t.of_others, ne)
            || (!j::is_match(&t.to_you, ne) && (others || !j::is_match(&t.honorific, ne)))
        {
            return ja.to_string();
        }
    } else if others {
        return ja.to_string();
    }
    let mut from = 0;
    for s in j::split(ja, &t.sentence) {
        let said = match q {
            Some(_) => j::replace(&t.softly, s, "ね", 1),
            None => s.to_string(),
        };
        if says(&said, q.is_some()) {
            let lead = |s: &str| t.lead.find(s).ok().flatten().map_or(0, |m| m.end());
            let mut at = lead(&said);
            // ABCは解散したけど、(私は)今でも好きです: the first part speaks of something else
            while let Some(m) = t.of_something.find(&said[at..]).ok().flatten() {
                let part = m.as_str();
                let comma = part.chars().next_back().map_or(0, char::len_utf8);
                if m.start() > 0 || says(&part[..part.len() - comma], q.is_some()) {
                    break;
                }
                at += m.end();
                at += lead(&said[at..]);
            }
            return format!(
                "{}{}私は{}{}",
                &ja[..from],
                &said[..at],
                &said[at..],
                &ja[from + s.len()..]
            );
        }
        from += s.len();
    }
    ja.to_string()
}

fn says(s: &str, asked: bool) -> bool {
    let t = &*T;
    if j::is_match(&t.not_mine, s) || j::is_match(&t.written, s) {
        return false;
    }
    j::is_match(if asked { &t.likes_asked } else { &t.likes }, s)
        || (j::is_match(&t.once, s) && !j::is_match(&t.care, s))
        || (asked && !j::is_match(&t.subject, s) && j::is_match(&t.does, s))
}

/// JaSubject.onARound: a round in a care home finds the resident asleep or awake. 巡視のときは眠って
/// いました came out as "I was asleep" in Nepali and Vietnamese (public model, 2026-12-26). Not
/// 巡視のあと寝ました nor 巡視中に寝てしまいました, which the staff say of themselves.
pub fn on_a_round(ja: &str) -> String {
    j::replace_all_with(&T.round, ja, |c| {
        let (round, state) = (j::group(c, 1), j::group(c, 2));
        if j::is_match(&T.somebody, &format!("{round}{state}")) {
            return j::group(c, 0).to_string();
        }
        // 利用者さんは、見回りに行ったら was read as the resident going
        format!("{round}、利用者さんは{state}")
    })
}

/// The resident named where the model takes the speaker: `alone_may`, `found_down`, `watched`, `given_to`
pub fn who(ja: &str) -> String {
    given_to(&watched(&found_down(&alone_may(ja))))
}

/// Who is given the medicine, or a meal with the care it takes, is the resident: 食後に薬を飲ませてください came
/// out as "give me the medicine", 薬を飲んだか確認してください as "whether you took it" (public model, 2026-12-28).
/// Only in a sentence that names nobody; 水を飲ませてください may be the resident's own wish (JaSubject.givenTo).
pub fn given_to(ja: &str) -> String {
    let ja = &ordered(ja);
    static GIVEN: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.GIVEN"));
    static CARED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.CARED"));
    static RAISED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.RAISED"));
    static CHECKED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.CHECKED"));
    static ANIMAL: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ANIMAL"));
    let about = ["飲", "のんだ", "食べさせ", "あげて", "服用"];
    if !about.iter().any(|w| ja.contains(w)) {
        return ja.to_string();
    }
    let names_nobody = |s: &str| !j::is_match(&T.others, s) && !j::is_match(&ANIMAL, s);
    let given = j::replace_all_with(&GIVEN, ja, |c| {
        let (all, before) = (j::group(c, 0), j::group(c, 1));
        if !names_nobody(all) || !j::is_match(&CARED, all) {
            return all.to_string();
        }
        if j::is_match(&RAISED, before) {
            return j::replace_java(&RAISED, all, "利用者さんの$0", 1);
        }
        format!("{before}利用者さんに{}{}", j::group(c, 2), j::group(c, 3))
    });
    j::replace_all_with(&CHECKED, &given, |c| {
        let all = j::group(c, 0);
        let end = c.get(0).map_or(0, |m| m.end());
        if names_nobody(&given[..end]) {
            format!("利用者さんが{all}")
        } else {
            all.to_string()
        }
    })
}

/// Whose food or swallowing an order to the staff means: 薬を飲み込んだことを確認してください came out as "that you
/// have swallowed", 同じ目線で話しかけてください as "talk to me" (own sentences, both models, 2026-12-31). Only
/// where nobody is named (JaSubject.ordered).
fn ordered(ja: &str) -> String {
    static GA: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ORDER_GA"));
    static UNDERSTOOD: LazyLock<Regex> =
        LazyLock::new(|| tables::pattern("JaSubject.ORDER_UNDERSTOOD"));
    static NO: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ORDER_NO"));
    static TO: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ORDER_TO"));
    static OWN_WILL: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ORDER_SELF"));
    static ASKED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ORDER_ASKED"));
    static ANIMAL: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.ANIMAL"));
    if !ja.contains("ください") && !ja.contains("下さい") {
        return ja.to_string();
    }
    let rest = j::replace(&ASKED, ja, "", 0);
    if j::is_match(&T.others, &rest) || j::is_match(&ANIMAL, &rest) {
        return ja.to_string();
    }
    let t = j::replace_java(&GA, ja, "利用者さんが$0", 0);
    let t = j::replace_java(&UNDERSTOOD, &t, "利用者さんが$1を理解できたか", 0);
    let t = j::replace_java(&NO, &t, "利用者さんの$0", 0);
    let t = j::replace_java(&TO, &t, "利用者さんと$0", 0);
    j::replace_java(&OWN_WILL, &t, "利用者さん$0", 0)
}

/// Who may do something alone is the resident (this app only): 一人で立ち上がる可能性があります, as
/// `source_words` writes 〜かもしれません and 〜ないとは限りません, came out as "I can stand up alone" in
/// Nepali and as "I" in Vietnamese (public model, 2026-12-27). Only at the head of a sentence that
/// names nobody, and not of work or a journey home: the staff say that of themselves.
pub fn alone_may(ja: &str) -> String {
    static ALONE: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(?<=^|[。！!？?])((?:夜中|夜間|夜|朝|昼間|日中)?に?、?)",
            "((?:一|1|１)人で(?![^。、！!？?]{0,14}(?:夜勤|早番|遅番|日勤|当直|勤務|出勤|通勤|仕事|",
            "担当|対応|出張|帰国|帰省|引っ越))[^。、！!？?]{1,14}可能性があ(?:る|り))"
        ))
    });
    if !ja.contains("可能性があ") {
        return ja.to_string();
    }
    j::replace_all_with(&ALONE, ja, |c| {
        let (when, what) = (j::group(c, 1), j::group(c, 2));
        if j::is_match(&T.somebody, what) {
            return j::group(c, 0).to_string();
        }
        format!("{when}利用者さんが{what}")
    })
}

/// Who was found on the floor is the resident (this app only): 廊下で倒れていました came out as "I was
/// lying in the corridor" (public model, 2026-12-27). Only with a place at the head of a sentence
/// that names nobody; 台風で倒れていました tells a cause and stays.
pub fn found_down(ja: &str) -> String {
    static FOUND: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(?<=^|[。！!？?])((?:(?:今朝|昨夜|昨日|夜中|夜間|夜|朝|昼|夕方|さっき|先ほど)に?、?)?)",
            "([^。、！!？?はがもを]{0,8}(?:前|横|そば|脇|隣|近く|廊下|床|部屋|居室|トイレ|お手洗い|浴室|",
            "お?風呂場?|脱衣所|洗面所|玄関|食堂|ホール|階段|の下)[にで]",
            "(?:座り込んで|倒れて|転んで|転倒して|うずくまって)(?:いました|いた|おられました|おられた|います(?!か)|いて(?=、))",
            "|[^。、！!？?はがもを]{1,10}(?<!熱|風邪|かぜ|風|雪|雨|地震|台風|病気|症|炎|過労|貧血|疲れ|疲労|暑さ|寒さ|めまい|事故|夢|仕事|ショック|痛み?|痛|ストレス|寝不足|睡眠不足|低血糖|低血圧|高血圧|発作|酒|インフルエンザ|コロナ|ノロ|せい|それ|これ)[にで](?:(?:倒れて|うずくまって|座り込んで)(?:いました|いた|おられました|おられた|います(?!か)|いて(?=、))|(?:転んで|転倒して)(?:います(?!か)|いて(?=、))))"
        ))
    });
    if !ja.contains("んでい") && !ja.contains("てい") && !ja.contains("おられ") {
        return ja.to_string();
    }
    j::replace_all_with(&FOUND, ja, |c| {
        let (when, what) = (j::group(c, 1), j::group(c, 2));
        if j::is_match(&T.somebody, what) {
            return j::group(c, 0).to_string();
        }
        format!("{when}利用者さんが{what}")
    })
}

/// What staff watch in a resident (this app only): 薬を飲むのを嫌がっています came out as "I do not
/// like taking medicine", お茶でむせていました as "I was choking" (public model, 2026-12-27). Only at
/// the head of a sentence that names nobody (JaSubject.watched).
pub fn watched(ja: &str) -> String {
    static WATCHED: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.WATCHED"));
    j::replace_all_with(&WATCHED, ja, |c| {
        let (when, what) = (j::group(c, 1), j::group(c, 2));
        let start = c.get(0).map_or(0, |m| m.start());
        // 祖父のことです。危篤です: the one named before is meant, not the resident
        if j::is_match(&T.somebody, what) || j::is_match(&T.others, &ja[..start]) {
            return j::group(c, 0).to_string();
        }
        format!("{when}利用者さんが{what}")
    })
}

/// Who takes the medicine is the resident: 血をさらさらにする薬を飲んでいるので、ぶつけないように and
/// ワーファリンを飲んでいるので、納豆は食べられません came out as "I take" in Nepali (fix_1, 2026-12-28).
/// Only at the head of a sentence that names nobody (JaSubject.takesMedicine).
pub fn takes_medicine(ja: &str) -> String {
    static TAKES: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.TAKES"));
    if !ja.contains('を')
        || !(ja.contains("飲んで") || ja.contains("のんで") || ja.contains("服用"))
    {
        return ja.to_string();
    }
    // 風邪薬を飲んでいるので、眠いです / お酒は飲めません / 運転できません: staff about themselves
    static OWN: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.OWN"));
    j::replace_all_with(&TAKES, ja, |c| {
        let what = j::group(c, 1);
        let end = c.get(0).map_or(ja.len(), |m| m.end());
        if j::is_match(&T.somebody, what)
            || j::is_match(&OWN, what)
            || j::is_match(&OWN, &ja[end..])
        {
            j::group(c, 0).to_string()
        } else {
            format!("利用者さんは{what}")
        }
    })
}

/// `ja` without the question back at its end (元気です。あなたは？), which the model read as
/// "where are you?": it translates the rest, and `AND_YOU` is written after its answer.
pub fn without_back(ja: &str) -> String {
    j::replace(&T.back, ja, "", 1)
}

/// The Nepali answer to such a sentence with `AND_YOU` after it, once.
pub fn with_back(ne: &str) -> String {
    if ne.is_empty() || j::is_match(&T.asks_back, ne) {
        ne.to_string()
    } else {
        format!("{ne} {AND_YOU}")
    }
}

/// Whether the sentence of `ja` around the index `at` names somebody other than the speaker
/// as the one who acts.
pub fn someone_else(ja: &str, at: usize) -> bool {
    let mut from = 0;
    for s in j::split(ja, &T.sentence) {
        if at < from + s.len() {
            return j::is_match(&T.someone_else, s);
        }
        from += s.len();
    }
    false
}
