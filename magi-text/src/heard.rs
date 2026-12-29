//! Care words that are heard as everyday words of the same or a near sound (介助 as 解除, 水様便 as 水曜便),
//! put right by the words beside them and by what was said before. It needs the text only, so it works with
//! every Japanese model.
//!
//! The same as the app's JaCareAsrFix and CareFrameFix (checked line by line: tools/parity.sh). The rules are
//! the app's tables, written to rules/ by tools/sync_rules.sh: change them in app/src/main/resources/jane first.
use crate::check::jregex::{self as j, p};
use crate::in_use::InUse;
use crate::rewrite::tables::lines;
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// How many earlier Japanese texts a rule may look at.
pub const EARLIER: usize = 3;

struct Rules {
    /// what must be in the text or in the earlier ones, what is replaced, by what
    context: Vec<(Regex, Regex, &'static str)>,
    /// the same, but only the text itself is looked at
    grooming: Vec<(Regex, Regex, &'static str)>,
}

/// The care words by the words beside them; the user can change this table in the settings.
pub(crate) static FIX: InUse<Vec<(Regex, String)>> =
    InUse::new(|| read_fix(include_str!("rules/asr_care_fix.tsv")));

pub(crate) fn read_fix(rows: &str) -> Vec<(Regex, String)> {
    lines(rows)
        .filter_map(|l| l.split_once('\t'))
        .filter(|(from, _)| !from.is_empty())
        .map(|(from, to)| (p(from), to.to_string()))
        .collect()
}

static RULES: LazyLock<Rules> = LazyLock::new(|| Rules {
    context: lines(include_str!("rules/asr_care_context.tsv"))
        .filter_map(|l| {
            let [when, from, to] = l.split('\t').collect::<Vec<_>>()[..] else {
                return None;
            };
            Some((p(when), p(from), to))
        })
        .collect(),
    grooming: lines(include_str!("rules/asr_context_fix.tsv"))
        .filter_map(|l| {
            let [_, when, from, to, ..] = l.split('\t').collect::<Vec<_>>()[..] else {
                return None;
            };
            Some((p(when), p(from), to))
        })
        .collect(),
});

/// The words of 「〜さんを ＿ に ＿ して」.
#[derive(Default)]
struct Slots {
    /// word -> how it is read
    place: HashMap<&'static str, &'static str>,
    act: HashMap<&'static str, &'static str>,
    /// readings of what is written there instead
    read: HashMap<&'static str, &'static str>,
    /// right where they stand
    valid: HashSet<&'static str>,
}

static SLOTS: LazyLock<Slots> = LazyLock::new(|| {
    let mut s = Slots::default();
    for l in lines(include_str!("rules/care_frame_words.tsv")) {
        let mut f = l.split('\t');
        let (kind, word) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
        let reading = f.next().unwrap_or("");
        match kind {
            _ if word.is_empty() => {}
            "place" => drop(s.place.insert(word, reading)),
            "act" => drop(s.act.insert(word, reading)),
            "read" => drop(s.read.insert(word, reading)),
            "valid" => drop(s.valid.insert(word)),
            _ => {}
        }
    }
    s
});

const PLACES: &str = "ベッド|ベット|ペット|車椅子|車いす|くるまいす|クルマイス|ストレッチャー";
const HELPERS: &str = "(?:[一二三四五1-5１-５](?:人|名)(?:介助)?で、?)";

/// 「〜さんをベッドから車椅子に移して」: moving a person between a bed and a wheelchair is 移乗.
static TRANSFER: LazyLock<Regex> = LazyLock::new(|| {
    p(&format!(
        "(さん|様|さま)([をがの]、?)({HELPERS}?(?:(?:{PLACES})から)?{HELPERS}?(?:{PLACES})に{HELPERS}?)(移し|移動し|移動|異常し|以上し|移乗し|移乗)(て|ます)"
    ))
});
static BED: LazyLock<Regex> = LazyLock::new(|| p("ベット|ペット"));
static CHAIR: LazyLock<Regex> = LazyLock::new(|| p("車いす|くるまいす|クルマイス"));
static FRAME: LazyLock<Regex> = LazyLock::new(|| {
    p(
        "(さん|様|さま)を(、?)([^、。をにへ]{1,6}?)([にへ])(お[^、。しす]{1,3}|[^、。しすおにへ]{1,3})(して|します|しました|しましょう)",
    )
});
/// 「(人)ありがとうございます」: subtitles' notes about a speaker or a sound.
static NOTE: LazyLock<Regex> = LazyLock::new(|| p("[(（][^()（）\\n]{1,10}[)）]"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| p("\\s{2,}"));

/// The text with its care words put right. `earlier`: the Japanese texts before it.
pub fn put_right<'a>(text: &str, earlier: impl IntoIterator<Item = &'a str>) -> String {
    let earlier: Vec<&str> = earlier.into_iter().collect();
    frames(&by_context(&by_words(text), &earlier.join("\n")))
}

/// JaCareAsrFix.fix: the text as a later one looks back on it, without what was decided by the texts before it.
pub fn remembered(text: &str) -> String {
    frames(&by_words(text))
}

/// JaCareAsrFix.fixRules: the words beside, without the phrase frames.
pub fn by_words(text: &str) -> String {
    let mut out = without_notes(text);
    for (from, to) in FIX.get().iter() {
        out = j::replace_java(from, &out, to, 0);
    }
    out
}

/// JaCareAsrFix.fixWithContext: the rules that need their context word in the text or in the earlier ones.
pub fn by_context(text: &str, earlier: &str) -> String {
    let mut out = text.to_string();
    for (when, from, to) in &RULES.context {
        // one string, so a row's "not when" part sees the earlier texts and this one together
        let seen = if earlier.is_empty() {
            out.clone()
        } else {
            format!("{earlier}\n{out}")
        };
        if j::is_match(when, &seen) {
            out = j::replace_java(from, &out, to, 0);
        }
    }
    out
}

fn without_notes(text: &str) -> String {
    if !text.contains(['(', '（']) {
        return text.to_string();
    }
    let out = j::replace_java(&NOTE, text, " ", 0);
    let out = j::replace_java(&SPACES, &out, " ", 0);
    let out = out.trim_matches(|c: char| c <= ' ');
    // a note alone stays: the caller judges it
    if out.chars().filter(|c| c.is_alphabetic()).count() >= 2 {
        out.to_string()
    } else {
        text.to_string()
    }
}

fn frames(text: &str) -> String {
    let moved = j::replace_all_with(&TRANSFER, text, |c| {
        let places = j::replace_java(&BED, j::group(c, 3), "ベッド", 0);
        let places = j::replace_java(&CHAIR, &places, "車椅子", 0);
        let g = |i| j::group(c, i);
        format!("{}{}{places}移乗し{}", g(1), g(2), g(5))
    });
    let mut out = j::replace_all_with(&FRAME, &moved, |c| {
        let g = |i| j::group(c, i);
        let place = near(g(3), &SLOTS.place).unwrap_or(g(3));
        let act = near(g(5), &SLOTS.act).unwrap_or(g(5));
        format!("{}を{}{place}{}{act}{}", g(1), g(2), g(4), g(6))
    });
    for (when, from, to) in &RULES.grooming {
        if j::is_match(when, &out) {
            out = j::replace_java(from, &out, to, 0);
        }
    }
    out
}

/// The one word of the slot whose reading is at most one kana away; None when `word` is right, its reading is
/// not known, or two words are as near.
fn near(word: &str, slot: &HashMap<&'static str, &'static str>) -> Option<&'static str> {
    if slot.contains_key(word) || SLOTS.valid.contains(word) {
        return None;
    }
    let hiragana = word.chars().all(|c| ('ぁ'..='ん').contains(&c));
    let read = match SLOTS.read.get(word) {
        Some(r) => r,
        None if hiragana => word,
        None => return None,
    };
    let mut by_distance: Vec<(usize, &str)> =
        slot.iter().map(|(w, r)| (distance(read, r), *w)).collect();
    by_distance.sort_unstable();
    match by_distance[..] {
        [(d, w), ref rest @ ..] if d <= 1 && rest.first().is_none_or(|n| n.0 > d) => Some(w),
        _ => None,
    }
}

/// How many characters have to be put in, left out or changed.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (k, y) in b.iter().enumerate() {
            let above = row[k + 1];
            row[k + 1] = (above.min(row[k]) + 1).min(corner + usize::from(x != *y));
            corner = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alone(text: &str) -> String {
        put_right(text, [])
    }

    #[test]
    fn every_rule_is_read() {
        let r = &*RULES;
        let rows = |t: &'static str| lines(t).count();
        assert_eq!(
            FIX.get().len(),
            rows(include_str!("rules/asr_care_fix.tsv"))
        );
        assert_eq!(
            r.context.len(),
            rows(include_str!("rules/asr_care_context.tsv"))
        );
        assert_eq!(
            r.grooming.len(),
            rows(include_str!("rules/asr_context_fix.tsv"))
        );
        for t in [
            include_str!("rules/asr_care_fix.tsv"),
            include_str!("rules/asr_care_context.tsv"),
        ] {
            for l in lines(t) {
                j::read(l.split('\t').next().unwrap()).unwrap_or_else(|e| panic!("{l}: {e}"));
            }
        }
        for l in lines(include_str!("rules/asr_care_context.tsv")) {
            j::read(l.split('\t').nth(1).unwrap()).unwrap_or_else(|e| panic!("{l}: {e}"));
        }
    }

    #[test]
    fn by_the_words_beside() {
        for (heard, right) in [
            ("ベッドに異常して", "ベッドに移乗して"),
            (
                "昨夜から水曜便が続いています。",
                "昨夜から水様便が続いています。",
            ),
            ("服飾は半分残しました。", "副食は半分残しました。"),
            ("麻痺るさんが来ました。", "まひるさんが来ました。"),
            (
                "苦しそうなので、両が位に戻しました。",
                "苦しそうなので、仰臥位に戻しました。",
            ),
            ("右側が位と左側が位", "右側臥位と左側臥位"),
            ("少しだけ腹が位位にします。", "少しだけ腹臥位にします。"),
            ("が位から座位へ起こします。", "臥位から座位へ起こします。"),
            ("フィットレストを上げて", "フットレストを上げて"),
            (
                "左足に外反麻痺 ?? があります。",
                "左足に外反母趾があります。",
            ),
            ("(人)ありがとうございます", "ありがとうございます"),
        ] {
            assert_eq!(alone(heard), right);
        }
        for right in [
            "以上です",
            "異常はありません",
            "服飾の学校に行きます。",
            "シャーベットを食べました。",
            "りんごの皮むきをします。",
            "解除してください",
            "右側が位置の目印です。",
            "あの人の方が位が高い。",
            "(拍手)",
        ] {
            assert_eq!(alone(right), right);
        }
    }

    /// the lift: 吊り上げ and 吊り具 come out as fishing words (heard at work 12-27); fishing itself, prices and cramps stay
    #[test]
    fn lift_words() {
        for (heard, right) in [
            (
                "釣り上げたら、すぐに移動してください。",
                "吊り上げたら、すぐに移動してください。",
            ),
            ("体をつり上げます。", "体を吊り上げます。"),
            ("田中さんを釣り上げました。", "田中さんを吊り上げました。"),
            (
                "川上さんをつり上げたら、止めてください。",
                "川上さんを吊り上げたら、止めてください。",
            ),
            (
                "リフトからつり下げています。",
                "リフトから吊り下げています。",
            ),
            (
                "釣り具を体の下に入れてください。",
                "吊り具を体の下に入れてください。",
            ),
            (
                "リフトでつっているときは、そばにいてください。",
                "リフトで吊っているときは、そばにいてください。",
            ),
            (
                "釣り上げたら、足を見てください。昨日は魚を食べました。",
                "吊り上げたら、足を見てください。昨日は魚を食べました。",
            ),
            ("ネバル語に訳してください。", "ネパール語に訳してください。"),
        ] {
            assert_eq!(alone(heard), right);
        }
        for right in [
            "魚を釣り上げたら写真を撮ります。",
            "海で大きいのを釣り上げたら、写真を撮ります。",
            "昨日は大きいのを釣り上げましたよ。",
            "足がつっているので、もんでください。",
            "釣り具屋さんに行きました。",
            "休みの日は釣りに行きます。",
        ] {
            assert_eq!(alone(right), right);
        }
    }

    /// words misheard in a quiet place (the phone app's PR 289), and everyday sentences with the same words
    #[test]
    fn quiet_place_words() {
        for (heard, right) in [
            ("側底全体を床につけます。", "足底全体を床につけます。"),
            (
                "測定が床についているか確認します。",
                "足底が床についているか確認します。",
            ),
            (
                "食事、携帯を確認してください。",
                "食事形態を確認してください。",
            ),
            (
                "この携帯は、食べられますか。",
                "この形態は、食べられますか。",
            ),
            ("水分の携帯も見てください。", "水分の形態も見てください。"),
            (
                "食事の携帯を変えてください。",
                "食事の形態を変えてください。",
            ),
            ("特用の申し込みをします。", "特養の申し込みをします。"),
            ("徳洋で働いています。", "特養で働いています。"),
            ("老犬から戻りました。", "老健から戻りました。"),
            (
                "老犬は家へ帰る支援もします。",
                "老健は家へ帰る支援もします。",
            ),
            ("接触状況を記録します。", "摂食状況を記録します。"),
            ("接触嚥下の訓練をします。", "摂食嚥下の訓練をします。"),
            (
                "ブレーキの機器を確認してください。",
                "ブレーキの効きを確認してください。",
            ),
            ("洗場前に写真を撮ります。", "洗浄前に写真を撮ります。"),
            ("口腔内の残さを取ります。", "口腔内の残渣を取ります。"),
            ("鼻骨が赤くなっています。", "尾骨が赤くなっています。"),
            ("移植の動きがあります。", "異食の動きがあります。"),
            (
                "足を開いて、支持規定面を広げます。",
                "足を開いて、支持基底面を広げます。",
            ),
            ("頭部指示の位置を直します。", "頭部支持の位置を直します。"),
            ("左向きに対抗するね。", "左向きに体交するね。"),
            ("臥位に対抗するね。", "臥位に体交するね。"),
            ("多施設から移ってきました。", "他施設から移ってきました。"),
            ("多触手で支えます。", "多職種で支えます。"),
            ("手洗いと臥位は大事です。", "手洗いとうがいは大事です。"),
            ("歯磨き当がいをします。", "歯磨きとうがいをします。"),
            (
                "以上先を近くに置いてください。",
                "移乗先を近くに置いてください。",
            ),
            ("以上、二人でやろう。", "移乗、二人でやろう。"),
            (
                "次は以上の前に、ブレーキです。",
                "次は移乗の前に、ブレーキです。",
            ),
        ] {
            assert_eq!(alone(heard), right);
        }
        for same in [
            "前向きに対抗します。",
            "右に対抗馬がいます。",
            "濃厚接触状況を確認します。",
            "体温の測定をしっかりしてください。",
            "血圧の測定が終わりました。",
            "老犬に餌をあげました。",
            "老犬の散歩に行きます。",
            "この携帯は新しいです。",
            "携帯は持ち込みできません。",
            "携帯はきざみタバコと同じ所です。",
            "角膜移植の動きを説明します。",
            "腎臓移植の行為は病院でします。",
            "鼻骨の骨折です。",
            "鼻骨が折れています。",
            "この機器の使い方を教えてください。",
            "薬の機械を確認します。",
            "以上です。",
            "見守り以上の介助です。",
            "これ以上前に出ないでください。",
            "38度以上前にありました。",
            "次は異常がないか見ます。",
            "多施設共同研究に参加します。",
            "生殖機能の検査です。",
            "廊下と部屋の段差に注意してください。",
            "口の中に段差があります。",
            "戦場カメラマンです。",
            "彼は対抗するね。",
            "特用品を買いました。",
            "手洗い、臥位の順に説明します。",
            "外出のときは、水分の携帯を忘れないでください。",
            "水分の携帯をお願いします。",
            "食事、携帯は禁止です。",
            "おばあちゃん、ご飯を残さはったよ。",
        ] {
            assert_eq!(alone(same), same);
        }
    }

    #[test]
    fn dictionary_words() {
        for (heard, right) in [
            ("服床確認をしてください。", "復唱確認をしてください。"),
            (
                "四天王を使って歩いています。",
                "四点杖を使って歩いています。",
            ),
            ("四点づえを渡してください。", "四点杖を渡してください。"),
            (
                "朝からけったんが続いています。",
                "朝から血痰が続いています。",
            ),
            (
                "かっ血したので、看護師を呼びました。",
                "喀血したので、看護師を呼びました。",
            ),
            ("傷が化のうしています。", "傷が化膿しています。"),
            (
                "歩くと動きと息切れがあります。",
                "歩くと動悸と息切れがあります。",
            ),
            ("動きがすると言っています。", "動悸がすると言っています。"),
            (
                "今日も演歌、体操をしましょう。",
                "今日も嚥下体操をしましょう。",
            ),
            ("食会に入ってください。", "食介に入ってください。"),
            ("服食を半分残しました。", "副食を半分残しました。"),
            ("赤ちゃんの頭位を測ります。", "赤ちゃんの頭囲を測ります。"),
            ("夜は尿気を使っています。", "夜は尿器を使っています。"),
            (
                "床頭第二眼鏡を置いてください。",
                "床頭台に眼鏡を置いてください。",
            ),
            ("在宅散歩を始めました。", "在宅酸素を始めました。"),
            ("すいとうは人に移ります。", "水痘は人に移ります。"),
            ("マシンの予防接種をしました。", "麻疹の予防接種をしました。"),
            ("今後栄養で育てています。", "混合栄養で育てています。"),
            (
                "早めにほうれん草をお願いします。",
                "早めに報連相をお願いします。",
            ),
            (
                "今日の補正は、清拭にします。",
                "今日の保清は、清拭にします。",
            ),
            (
                "調剤で、靴下をはいてもらいます。",
                "長座位で、靴下をはいてもらいます。",
            ),
        ] {
            assert_eq!(alone(heard), right);
        }
        for right in [
            "ほうれん草をお願いします。",
            "ほうれん草が足りません。",
            "水筒とすいとんを持ってきました。",
            "四天王の像を見ました。",
            "試食会を楽しみにしています。",
            "昼食会に入ってください。",
            "演歌を歌いましょう。",
            "体の動き、息切れを見てください。",
            "動きや息切れを見てください。",
            "変な動きがすると言っています。",
            "マシンの使い方を教えてください。",
            "今後の栄養について話します。",
            "補正は明日します。",
            "錠剤で出してください。",
            "散歩に行きましょう。",
            "端座位にします。",
            "服装確認をしてください。",
        ] {
            assert_eq!(alone(right), right);
        }
    }

    #[test]
    fn by_what_was_said_before() {
        let before = "一人では立ち上がれません。";
        assert_eq!(
            put_right("解除お願いします。", [before]),
            "介助お願いします。"
        );
        assert_eq!(
            put_right("解除お願いします。", [before, "アラームが鳴っています。"]),
            "解除お願いします。"
        );
        assert_eq!(remembered("解除お願いします。"), "解除お願いします。");
    }

    #[test]
    fn frames_of_moving_a_person() {
        assert_eq!(
            alone("田中さんをベットから車いすに移します"),
            "田中さんをベッドから車椅子に移乗します"
        );
        assert_eq!(
            alone("田中さんを教室にお連れして"),
            "田中さんを居室にお連れして"
        );
        assert_eq!(alone("荷物をベッドに移して"), "荷物をベッドに移して");
    }
}
