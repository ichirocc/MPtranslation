//! Requests not to do something that the public model read as something else (this app only,
//! 110 sentences of care, 2026-12-27). Only what the model reads changes.
use super::requests::do_not_leave;
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// What has to come first, left out: ご飯を食べないで薬を飲まないで, 靴を脱がないで入らないで were read as two bans
/// ("do not eat, do not take the medicine") or as the opposite ("do not take off your shoes when you go in");
/// 食べる前に is read right (made-up sentences, 2026-12-30). With 、 after it or も in the second part
/// (ご飯を食べないで水も飲まないで) it is two bans, and so is 火を消さないで触らないで: only before leaving and sleeping it has to be out
fn first(ja: &str, uncalled: &str) -> String {
    static FIRST: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(声を(?:かけ|掛け)|(?:声かけ|声掛け|ノック|確認|消毒|連絡|報告|説明)を?[しせ]|(?:マスク|ガウン|エプロン)を(?:[しせ]|つけ|着け)|ベルトを(?:[しせ]|締め|しめ)",
            "|靴を脱が|(?:柵|サイドレール)を(?:上げ|あげ)|とろみを(?:つけ|付け)|とろみ剤を(?:入れ|いれ|つけ|混ぜ)|(?:ご飯|ごはん|食事|朝食|昼食|夕食|何か)を(?:食べ|とら|取ら)(?!(?:ないで|ずに)(?:お?水|お茶|飲み物|ジュース))",
            "|よく(?:噛ま|嚙ま|かま)|(?:噛ま|嚙ま|かま)(?=(?:ないで|ずに)(?:飲|のみ|食べ))|歯を(?:磨か|みがか)|(?:ロック|鍵|カギ|かぎ)を(?:[しせ]|かけ|掛け)|(?:電気|明かり|テレビ|火|ガス)を消さ(?=(?:ないで|ずに)[^、。！!？?も]{0,8}(?:寝|眠|ねない|離れ|はなれ|出|行|いか|帰|外出))",
            "|(?:私|わたし|職員|スタッフ|看護師|看護師さん|誰か|だれか|家族)(?:に言わ|を呼ば)|支え)",
            "(?:ないで|ずに)(?=[^、。！!？?も]{1,16}ないで(?:(?:ください|下さい)(?!ま)|[ね。！!]|$))"
        ))
    });
    // 断らずに持って行かないで: "do not refuse, do not take it"; 許可なく is read right
    static UNASKED: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(?:断ら|ことわら)(?:ないで|ずに)(?=[^、。！!？?も]{1,16}ないで(?:(?:ください|下さい)(?!ま)|[ね。！!]|$))")
    });
    // 水を飲まないで薬を飲まないで: "do not drink water, do not take the medicine"; 水なしで is read right
    static DRY: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(お?水|お茶|白湯)を飲ま(?:ないで|ずに)(?=お?薬[^、。！!？?も]{1,12}ないで(?:(?:ください|下さい)(?!ま)|[ね。！!]|$))")
    });
    // 声をかける前に is read as "before I call you", so another word stands for 声をかけずに
    let t = j::replace_all_with(&UNASKED, ja, |_| "許可なく".to_string());
    let t = j::replace_all_with(&DRY, &t, |c| format!("{}なしで", j::group(c, 1)));
    j::replace_all_with(&FIRST, &t, |c| match j::group(c, 1) {
        v if v.starts_with('声') => uncalled.to_string(),
        v => format!("{}前に", plain(v)),
    })
}

/// the verb before ないで, ずに: 食べ -> 食べる, 脱が -> 脱ぐ, し, せ -> する
fn plain(stem: &str) -> String {
    let last = stem.chars().last().unwrap_or_default();
    let head = &stem[..stem.len() - last.len_utf8()];
    let end = match last {
        'し' | 'せ' => "する",
        'わ' => "う",
        'か' => "く",
        'が' => "ぐ",
        'さ' => "す",
        'た' => "つ",
        'な' => "ぬ",
        'ば' => "ぶ",
        'ま' => "む",
        'ら' => "る",
        _ => return format!("{stem}る"),
    };
    format!("{head}{end}")
}

fn names_somebody(ja: &str) -> bool {
    static SOMEBODY: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaSubject.SOMEBODY"));
    static A_PERSON: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(?:人|方|子|子ども|子供|孫|父|母|夫|妻|娘|兄|姉|弟|妹|患者|相手|みんな|さん|様|さま|くん|君|ちゃん|家族|者|誰|だれ|私|わたし|僕|俺)[にを]")
    });
    j::is_match(&A_PERSON, ja) || j::is_match(&SOMEBODY, ja)
}

/// 家族が来るまで帰らせないでください: "do not let me go home" (both models, 2026-12-30)
fn sent_home(ja: &str) -> String {
    static SENT_HOME: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(?<=^|[。、！!？?])((?:[^。、！!？?]{1,20}まで(?:は)?)?)([^。、！!？?]{0,10}?)",
            "(帰らせないで(?:ください|下さい|ね|[。！!]|$))"
        ))
    });
    j::replace_all_with(&SENT_HOME, ja, |c| {
        let (until, before, end) = (j::group(c, 1), j::group(c, 2), j::group(c, 3));
        let whom = if names_somebody(before) {
            ""
        } else {
            "利用者さんを"
        };
        format!("{until}{whom}{before}{end}")
    })
}

/// For Nepali
pub fn ne(ja: &str) -> String {
    // 柵を外して行かないで: "remove the rail and do not go"
    static LEFT_SO: LazyLock<Regex> =
        LazyLock::new(|| j::p("(外し|抜い|はずし|ぬい|下げ|下ろし)て(?:行|い)かないで"));
    // 手を洗わないで触らないで: "do not wash your hands, do not touch"
    static UNWASHED: LazyLock<Regex> =
        LazyLock::new(|| j::p("手を洗わ(?:ないで|ずに)(?=[^。、！!？?]{1,10}ないで)"));
    if !ja.contains("ないで") {
        return ja.to_string();
    }
    let t = j::replace_all_with(&LEFT_SO, &do_not_leave(ja), |c| {
        format!("{}たまま行かないで", j::group(c, 1))
    });
    let t = j::replace_all_with(&UNWASHED, &t, |_| "手を洗う前に".to_string());
    sent_home(&first(&t, "一言も言わずに"))
}

/// For Vietnamese
pub fn vi(ja: &str) -> String {
    // 水を飲ませないで: "do not give me water", ほかの人の薬を飲ませないで "do not let others take medicine"
    static MADE_TO: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(?<=^|[。、！!？?])([^。、！!？?]{0,20}?)",
            "(飲ませ|食べさせ|入浴させ|寝かせ|行かせ)(ないで(?:ください|下さい|ね|[。！!]|$))"
        ))
    });
    // 他の人に触らないで with gloves on: "do not let others touch you"
    static TOUCH: LazyLock<Regex> =
        LazyLock::new(|| j::p("((?:ほか|他)の(?:人|方|利用者さん))に触らないで"));
    if !ja.contains("ないで") {
        return ja.to_string();
    }
    let t = sent_home(&first(ja, "知らせずに"));
    let t = j::replace_all_with(&TOUCH, &t, |c| format!("{}に触れないで", j::group(c, 1)));
    j::replace_all_with(&MADE_TO, &t, |c| {
        let (before, verb, end) = (j::group(c, 1), j::group(c, 2), j::group(c, 3));
        let others = before.replace("ほかの人の", "").replace("他の人の", "");
        if names_somebody(&others) {
            return j::group(c, 0).to_string();
        }
        let to = if matches!(verb, "飲ませ" | "食べさせ") {
            "に"
        } else {
            "を"
        };
        format!("利用者さん{to}{before}{verb}{end}")
    })
}
