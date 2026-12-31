//! Letters of one shape (ロ and 口, ー and 一, O and 0): no reader can tell them by looking, the
//! letters around them can. As Nagata did (COLING-ACL 1998): of the letters that look alike
//! the one that makes the more usual text, by the statistics of Japanese the core has.
//! ビ and ピ or 1 and 7 do look different: such a misreading is never put right here.
use fancy_regex::Regex;
use magi_core::terms::char_model::CharModel;
use std::sync::LazyLock;

static USUAL: LazyLock<Option<CharModel>> = LazyLock::new(magi_core::terms::usual_text);

/// The same shape in most fonts.
const SAME: &[&str] = &[
    "ロ口",
    "カ力",
    "タ夕",
    "ニ二",
    "ハ八",
    "エ工",
    "ト卜",
    "チ千",
    "ヘへ",
    "ベべ",
    "ペぺ",
    "ァア",
    "ィイ",
    "ゥウ",
    "ェエ",
    "ォオ",
    "ッツ",
    "ャヤ",
    "ュユ",
    "ョヨ",
    "っつ",
    "ゃや",
    "ゅゆ",
    "ょよ",
    "匂勾",
    "巳已",
    "裏里",
    "幹乾",
    "リり",
    "ー一-—",
    "0O",
];
/// So much more usual (natural logarithm) must a text be to count.
const CLEAR: f32 = 1.0;
/// Less than this and it is to be looked at.
const SURE: f32 = 5.0;

fn group(c: char) -> Option<&'static str> {
    SAME.iter().find(|g| g.contains(c)).copied()
}

/// Whether the letter may stand between these two at all: signs and numbers are not left to
/// the statistics.
fn may(c: char, before: Option<char>, after: Option<char>) -> bool {
    let is = |c: Option<char>, f: fn(char) -> bool| c.is_some_and(f);
    let digit = |c| is(c, |c| c.is_ascii_digit());
    let katakana = |c| is(c, |c| ('ァ'..='ヺ').contains(&c) || c == 'ー');
    match c {
        // 朝ー番 no, タオルー枚 no: only after a letter it can make longer
        'ー' => katakana(before) || is(before, |c| ('ぁ'..='ん').contains(&c)),
        '-' | '—' => false, // kept where it was read, never put in
        '0' => digit(before) || digit(after) || is(after, |c| c == '.'),
        'O' => !digit(before) && !is(after, |c| c == '.' || c == '0'),
        _ => true,
    }
}

/// The statistics of Japanese the core has, where they could be read.
pub fn usual() -> Option<&'static CharModel> {
    USUAL.as_ref()
}

/// The text with each such letter as its neighbours want it, and what of it is to be looked
/// at (0かO).
pub fn settle(t: &str) -> (String, Vec<String>) {
    // 一郎: nothing else stands before that letter as a stroke
    let t = &t.replace("-郎", "一郎").replace("ー郎", "一郎");
    let t = &words(t);
    let (t, mut look) = signs(&litres(&oxygen(t)));
    look.extend(bare_m(&t));
    match &*USUAL {
        Some(m) => {
            let (t, more) = settle_with(m, &t);
            look.extend(more);
            (t, look)
        }
        None => (t, look),
    }
}

/// Words of a record in a small pixel font, as they were read where no such word exists.
const NO_WORDS: &[(&str, &str)] = &[
    ("血庄", "血圧"),
    ("幅吐", "嘔吐"),
    ("誤燕", "誤嚥"),
    ("再人居", "再入居"),
    ("惠化", "悪化"),
    ("恵化", "悪化"),
    ("移秉", "移乗"),
    ("体干", "体幹"),
    ("少食後", "夕食後"),
    ("眠刻", "眠剤"),
    ("意議", "意識"),
    ("週院", "退院"),
    ("暖引", "吸引"),
];

/// The same by the words beside it: 業を飲む, 疾が切れません, 食欲な<、.
static BY_THE_NEXT: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        (
            "(?<![一-龥ァ-ヺー])[業果莱](?=[をはがも](?:飲|服用|内服|切れ|塗|処方|貼|効))",
            "薬",
        ),
        (
            "(?<![一-龥])[疾疲疫](?=[がをはも](?:切れ|絡|からみ|出|多|吸|詰))",
            "痰",
        ),
        ("(?m)(?:^|(?<=[。、\\s]))[-ー—](?=人で)", "一"),
        (
            "(?:(?<=[ぁ-ん])|(?<=[一-龥])(?=.(?:[ぁ-ん、。]|$)))[<＜《](?=[ぁ-ん一-龥、。]|$)(?![^\\n]*[>＞》])",
            "く",
        ),
    ]
    .into_iter()
    .map(|(p, to)| (Regex::new(p).unwrap(), to))
    .collect()
});

fn words(t: &str) -> String {
    let t = BY_THE_NEXT.iter().fold(t.to_string(), |t, (read, word)| {
        read.replace_all(&t, *word).into_owned()
    });
    NO_WORDS.iter().fold(t, |t, (read, word)| {
        // 布団を一体干した
        match *read == "体干" && (t.contains("体干し") || t.contains("体干す")) {
            true => t,
            false => t.replace(read, word),
        }
    })
}

fn japanese_letter(c: char) -> bool {
    ('ぁ'..='ヺ').contains(&c) || ('一'..='龥').contains(&c)
}

/// The old form of a kanji and the one written today, by turns. Where little stands around
/// it the reader takes the first for the second; it does so in every hand, so the first
/// says nothing about what was written.
const OLD: &str =
    "穰穣盜盗諫諌竈竃靜静殼殻鉤鈎顏顔裝装鰺鯵頸頚沒没髓髄潛潜搖揺燒焼髮髪豎竪專専釀醸屆届寬寛奧奥豬猪艷艶祿禄恆恒薰薫廚厨騷騒攜携陷陥圈圏篦箆敘叙蠅蝿舖舗釐厘晉晋壤壌悅悦綠緑橫横遙遥齡齢犧犠黑黒爭争雜雑樂楽縱縦曉暁默黙讓譲橢楕";

fn today(c: char) -> char {
    let mut all = OLD.chars();
    while let (Some(old), Some(new)) = (all.next(), all.next()) {
        if old == c {
            return new;
        }
    }
    c
}

/// × and X, 1 and l and I, by what stands beside them. The statistics know too little of these.
fn signs(t: &str) -> (String, Vec<String>) {
    let cs: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut look = Vec::new();
    for (i, &c) in cs.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| cs[i]);
        let after = cs.get(i + 1).copied();
        let two = i.checked_sub(2).map(|i| cs[i]);
        let point = |c: Option<char>| c.is_some_and(|c| ":./：／．".contains(c));
        let after_point = point(before) && two.is_some_and(|c| c.is_ascii_digit());
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let latin = |c: Option<char>| {
            c.is_some_and(|c| c.is_alphabetic() && !japanese_letter(c) || c == '_')
        };
        let japanese = |c: Option<char>| c.is_some_and(japanese_letter);
        let apart = |c: Option<char>| c.is_none_or(|c| "\t\n".contains(c));
        let new = match c {
            // X線, XL; 10mL×2
            '×' | 'x' | 'X' | '☓' | '✕' | '✖' if matches!(after, Some('L' | '線')) => {
                if c == 'x' {
                    'x'
                } else {
                    'X'
                }
            }
            '☓' | '✕' | '✖' => '×',
            '％' => '%',
            // 昼食×, 2錠×3回, a cell with nothing else; not Xさん
            'x' | 'X' if digit(after) && (digit(before) || japanese(before)) => '×',
            'x' | 'X' if japanese(before) && !latin(after) || apart(before) && apart(after) => '×',
            // Ⅰ度, Ⅰ型
            '/' | '|' | 'l' if matches!(after, Some('度' | '型')) && !digit(before) => 'Ⅰ',
            // 2l:00, l0mg, 36.i℃; 2l alone may be litres, i and j are no unit
            'l' | 'I' | 'i' | 'j' | '|'
                if (digit(before) || after_point) && (digit(after) || point(after))
                    || matches!(c, 'l' | '|')
                        && digit(after)
                        && !latin(before)
                        && !japanese(before)
                    || after_point && !latin(after)
                    || matches!(c, 'i' | 'j') && digit(before) && !latin(after) =>
            {
                '1'
            }
            // 500m1
            '1' | 'I' | '|'
                if matches!(before, Some('m' | 'd'))
                    && digit(two)
                    && !digit(after)
                    && !latin(after) =>
            {
                'l'
            }
            'レ' if cs[i + 1..].starts_with(&['サ', 'イ', 'ズ']) => 'L',
            '·' => '・',
            _ => today(c),
        };
        let doubt = match (c, new) {
            // two litres or twenty-one
            ('l' | 'I' | '|', 'l' | 'I' | '|') if digit(before) && !latin(after) => {
                Some(format!("{c}か1"))
            }
            (a, b) if a != b && matches!(b, '1' | 'l' | 'Ⅰ') => Some(format!("{b}か{a}")),
            _ => None,
        };
        look.extend(doubt);
        if c == '〓' {
            look.push("〓は読めない字".into());
        }
        out.push(new);
    }
    (out, look)
}

/// 137 m し, 34 m 」, 107mⅠ: what a small l beside an m is read as; 137ml. (500m1 is left to
/// `signs`, which marks it.)
fn litres(t: &str) -> String {
    let cs: Vec<char> = t.chars().collect();
    let past = |mut i: usize| {
        while cs.get(i) == Some(&' ') {
            i += 1;
        }
        i
    };
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        out.push(cs[i]);
        i += 1;
        if !cs[i - 1].is_ascii_digit() {
            continue;
        }
        let m = past(i);
        let l = past(m + 1);
        let next = cs.get(past(l + 1)).copied();
        // 5m しか, 3m 1本, 1m 13
        let more =
            |c: char| c.is_alphanumeric() && !japanese_letter(c) || "本枚個つ人回".contains(c);
        let ends = match cs.get(l) {
            Some('1' | 'I' | 'Ⅰ' | '|' | 'l') => !next.is_some_and(more),
            Some('し' | '」') => !next.is_none_or(|c| "かまたてなょゃゅん".contains(c)),
            _ => false,
        };
        if cs.get(m) == Some(&'m') && ends {
            out.push('m');
            let one = matches!(cs[l], '1' | 'I' | '|');
            out.push(if one { cs[l] } else { 'l' });
            i = l + 1;
        }
    }
    out
}

/// 180m where something is drunk, dripped or measured as urine: the small l of ml can vanish
/// without a trace, and 180 metres would then be translated. Nothing is changed (the letter is
/// not there to be seen); the line is only to be looked at. Not where the line speaks of a way.
fn bare_m(t: &str) -> Option<String> {
    const LIQUID: [&str; 16] = [
        "飲",
        "水",
        "茶",
        "尿",
        "点滴",
        "輸液",
        "摂取",
        "牛乳",
        "ジュース",
        "スープ",
        "汁",
        "注入",
        "経管",
        "吸引",
        "補液",
        "量",
    ];
    const WAY: [&str; 9] = [
        "歩",
        "距離",
        "長さ",
        "高さ",
        "幅",
        "走",
        "離",
        "メートル",
        "先",
    ];
    for line in t.split('\n') {
        if !LIQUID.iter().any(|w| line.contains(w)) || WAY.iter().any(|w| line.contains(w)) {
            continue;
        }
        let cs: Vec<char> = line.chars().collect();
        for i in 1..cs.len() {
            if cs[i] != 'm' {
                continue;
            }
            let mut b = i;
            while b > 0 && cs[b - 1] == ' ' {
                b -= 1;
            }
            let after = cs.get(i + 1).copied();
            let goes_on = after
                .is_some_and(|c| c.is_ascii_alphanumeric() || "²³㎡ⅠℓLl".contains(c) || c == '/');
            if b > 0 && cs[b - 1].is_ascii_digit() && !goes_on {
                return Some("mかml".into());
            }
        }
    }
    None
}

/// SpO2 98%, however its letters were spaced and its O was read: SpO 298% would be a wrong
/// number.
fn oxygen(t: &str) -> String {
    let cs: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        // the end of S p O 2 from here on, spaces between them or not
        let mut at = i;
        let whole = ["Ss", "Pp", "Oo0", "2"].iter().all(|one| {
            while at > i && cs.get(at) == Some(&' ') {
                at += 1;
            }
            at += 1;
            cs.get(at - 1).is_some_and(|c| one.contains(*c))
        });
        if !whole {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        out += "SpO2";
        while cs.get(at) == Some(&' ') {
            at += 1;
        }
        if cs.get(at).is_some_and(|c| !"\t\n、。)）:：".contains(*c)) {
            out.push(' ');
        }
        i = at;
    }
    out
}

fn settle_with(usual: &CharModel, t: &str) -> (String, Vec<String>) {
    let was: Vec<char> = t.chars().collect();
    let mut cs = was.clone();
    let fixed = |i: usize| {
        let (before, after) = (i.checked_sub(1).map(|i| was[i]), was.get(i + 1).copied());
        let is = |c: Option<char>, f: fn(char) -> bool| c.is_some_and(f);
        match was[i] {
            // a list, a pause; not 数字-1回
            '-' | '—' => !is(before, char::is_alphanumeric) || !is(after, char::is_alphanumeric),
            // a number stays one: 0 錠, 0として; not 0型, 0K
            '0' => {
                !is(after, |c| c == '型' || c.is_ascii_alphabetic())
                    || is(before, |c| c.is_ascii_digit())
            }
            'O' => {
                !is(before, |c| c.is_ascii_digit())
                    && (is(before, |c| c.is_ascii_alphabetic())
                        || is(after, |c| c.is_ascii_alphabetic()))
            }
            // meals eaten: 朝8昼5夕10
            '夕' => is(after, |c| c.is_ascii_digit()),
            // 上がったりズボンを触ったり
            'り' => is(before, |c| matches!(c, 'た' | 'だ')),
            // 二セット, 八パック; 千さん
            '二' | '八' | '千' => {
                let rest: String = was[i + 1..].iter().take(4).collect();
                let unit = [
                    "セット",
                    "パック",
                    "カップ",
                    "コップ",
                    "ボトル",
                    "ページ",
                    "リットル",
                    "ミリ",
                    "グラム",
                    "キロ",
                    "メートル",
                    "さん",
                    "様",
                ];
                unit.iter().any(|u| rest.starts_with(u))
            }
            // よいしょっと is in no running text the model learned from
            'ょ' => was[..i].ends_with(&['よ', 'い', 'し']),
            _ => false,
        }
    };
    let places: Vec<usize> = (0..cs.len())
        .filter(|&i| group(cs[i]).is_some() && !fixed(i))
        .collect();
    let mut gains = vec![f32::MAX; cs.len()];
    // the clearest first: it helps with the next one. Two that touch also together (夕力 タカ)
    for _ in 0..2 * places.len() {
        let near = |i: usize, by: i32| -> Option<char> {
            let mut i = i as i32 + by;
            while let Some(&c) = usize::try_from(i).ok().and_then(|i| cs.get(i)) {
                if !c.is_whitespace() {
                    return Some(c);
                }
                i += by;
            }
            None
        };
        let sentence = usual.sentence(&cs);
        let mut best: Option<(f32, usize, Vec<char>)> = None;
        let mut offer = |i: usize, put: Vec<char>| {
            let gain = sentence.with(i, i + put.len(), &put);
            // ョ and ヨ, べ and ベ: the reader sees the size and mostly has it right
            let kana = |c: &char| ('ぁ'..='ヺ').contains(c);
            let seen = |k: usize| kana(&cs[i + k]) && kana(&put[k]) && !"へヘリり".contains(put[k]);
            // nor out of a word: ログ, ガリー
            let kata = |k: usize| cs.get(k).is_some_and(|c| ('ァ'..='ー').contains(c));
            let word = |k: usize| kata(i + k) && (i + k > 0 && kata(i + k - 1) || kata(i + k + 1));
            let least = if (0..put.len()).any(|k| cs[i + k] != put[k] && (seen(k) || word(k))) {
                SURE
            } else {
                CLEAR
            };
            if gain > best.as_ref().map_or(least, |b| b.0.max(least)) {
                best = Some((gain, i, put));
            }
        };
        for &i in &places {
            for a in group(cs[i]).unwrap_or("").chars() {
                if a != cs[i] && may(a, near(i, -1), near(i, 1)) {
                    offer(i, vec![a]);
                }
                let Some(next) = cs.get(i + 1).and_then(|&c| group(c)) else {
                    continue;
                };
                for b in next.chars().filter(|&b| a != cs[i] && b != cs[i + 1]) {
                    if may(a, near(i, -1), Some(b)) && may(b, Some(a), near(i + 1, 1)) {
                        offer(i, vec![a, b]);
                    }
                }
            }
        }
        let Some((gain, i, put)) = best else { break };
        for (k, c) in put.into_iter().enumerate() {
            cs[i + k] = c;
            gains[i + k] = gains[i + k].min(gain);
        }
    }
    let mut look = Vec::new();
    for i in (0..cs.len()).filter(|&i| cs[i] != was[i]) {
        // a number is changed: always
        if gains[i] < SURE || cs[i] == '0' || was[i] == '0' {
            let doubt = format!("{}か{}", cs[i], was[i]);
            if !look.contains(&doubt) {
                look.push(doubt);
            }
        }
    }
    (cs.into_iter().collect(), look)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_the_letters_around() {
        for (read, want) in [
            ("ロ腔ケア", "口腔ケア"),
            ("血庄(高/低)：120/70", "血圧(高/低)：120/70"),
            ("夜間に幅吐あり、誤燕に注意", "夜間に嘔吐あり、誤嚥に注意"),
            ("タ食後に薬を飲む", "夕食後に薬を飲む"),
            ("右手にカが入らない", "右手に力が入らない"),
            ("力ーテンを閉める", "カーテンを閉める"),
            ("ベッドから車椅子ヘ移乗", "ベッドから車椅子へ移乗"),
            ("トイレは二回", "トイレは二回"),
            ("コ一ヒ一を飲む", "コーヒーを飲む"),
            ("0型の輸血", "O型の輸血"),
            ("夕オルで体を拭く", "タオルで体を拭く"),
            ("昼一番に連絡", "昼一番に連絡"),
            ("O.5mg", "0.5mg"),
            ("1Omgを1錠", "10mgを1錠"),
            ("SpO2 97%", "SpO2 97%"),
            ("体温36.5 SpO 298%、脈60", "体温36.5 SpO2 98%、脈60"),
            ("Sp0297%", "SpO2 97%"),
            ("昼食X、夕食〇", "昼食×、夕食〇"),
            ("2錠x3回、10mL×2", "2錠×3回、10mL×2"),
            (
                "×線、Xさん、LサイズとXLサイズ",
                "X線、Xさん、LサイズとXLサイズ",
            ),
            ("入浴\tX", "入浴\t×"),
            ("/度の褥瘡、1/2量", "Ⅰ度の褥瘡、1/2量"),
            ("2l:00に500ml", "21:00に500ml"),
            ("MRI、ICU、IVH", "MRI、ICU、IVH"),
            ("体温36.i℃、l0mg", "体温36.1℃、10mg"),
            ("500m1を2回、m1の表", "500mlを2回、m1の表"),
            ("137 m し飲む、34 m 」のむ", "137ml飲む、34mlのむ"),
            ("81 m 1飲む、107 mⅠ飲む", "81ml飲む、107ml飲む"),
            (
                "長さ5 mしか、3 m 1本、2 m しました",
                "長さ5 mしか、3 m 1本、2 m しました",
            ),
            ("96％から89%に", "96%から89%に"),
            ("顏を洗い髮をとかす、靜か", "顔を洗い髪をとかす、静か"),
            (
                "ブドゥ糖、キッチン、シャワー",
                "ブドウ糖、キッチン、シャワー",
            ),
            ("5%ブドゥ糖500ml", "5%ブドウ糖500ml"),
            ("1.1d1、レサイズ", "1.1dl、Lサイズ"),
            ("Wi-Fi、jr、mL、dl", "Wi-Fi、jr、mL、dl"),
            ("BMI 21.1、a.jp/info", "BMI 21.1、a.jp/info"),
            ("Sp02\t97%", "SpO2\t97%"),
            ("八十二歳、女性", "八十二歳、女性"),
            ("山口さん、千葉さん", "山口さん、千葉さん"),
            ("夕カシさんと力石さん", "タカシさんと力石さん"),
        ] {
            assert_eq!(settle(read).0, want);
        }
        assert_eq!(settle("酸素2l").1, ["lか1"]);
        assert!(settle("酸素2L、500ml").1.is_empty());
        // the l of ml gone without a trace: to be looked at where something is drunk or measured
        for doubt in [
            "お茶を180m飲みました",
            "尿量 350 m",
            "水分 200m、とろみあり",
            "点滴500m 1本",
        ] {
            assert_eq!(settle(doubt).1, ["mかml"], "{doubt}");
        }
        for sure in [
            "お茶を180ml飲みました",
            "廊下を30m歩きました",
            "お茶を飲んでから50m歩いた",
            "幅2mの廊下",
            "水分 200mL",
            "尿 5mg/dl",
            "水の深さ1m20cm",
            "体重は50kgです。水を飲む",
        ] {
            assert!(!settle(sure).1.iter().any(|l| l == "mかml"), "{sure}");
        }
    }

    /// Text of the app itself with every such letter read as another one of its shape.
    #[test]
    fn a_letter_by_the_word_after_it() {
        for (read, right) in [
            ("夕食後の業は飲まれず。", "夕食後の薬は飲まれず。"),
            ("果が切れて痛みが出た。", "薬が切れて痛みが出た。"),
            ("疾が切れません。", "痰が切れません。"),
            ("-人で歩かせない。", "一人で歩かせない。"),
            ("食欲な<、半分残す。", "食欲なく、半分残す。"),
            (
                "効果が切れて、作業は終わり。",
                "効果が切れて、作業は終わり。",
            ),
            ("脈拍<60、体温<37", "脈拍<60、体温<37"),
            ("担当<山田>へ", "担当<山田>へ"),
        ] {
            assert_eq!(words(read), right);
        }
    }

    #[test]
    fn right_ones_that_were_changed() {
        for t in [
            "食事は朝8昼5夕10、水1200でした。",
            "声がかすれたりゼロゼロしたら、すぐ報告を。",
            "二セットも比べています。",
            "千さんは80歳です。",
        ] {
            assert_eq!(settle(t), (t.to_string(), vec![]));
        }
    }

    /// Right sentences (a line each, in the file $MAGI_RIGHT) that would be changed or marked.
    #[test]
    #[ignore]
    fn right_text_stays() {
        let t = std::fs::read_to_string(std::env::var("MAGI_RIGHT").unwrap()).unwrap();
        for l in t.lines() {
            let (a, look) = settle(l);
            let (b, lost) = crate::negation::restore(&a, false);
            if b != l || !look.is_empty() || !lost.is_empty() {
                println!("RIGHT {l}\t{b}\t{look:?}\t{lost:?}");
            }
        }
    }

    #[test]
    fn restores_what_was_mixed_up() {
        let all = include_str!("../../magi-text/src/phrases/builtin.tsv");
        let (mut n, mut right) = (0, 0);
        for l in all.lines().filter(|l| !l.starts_with('#')) {
            let ja = |t: &&str| t.contains(|c| ('ぁ'..='ん').contains(&c));
            let Some(t) = l.split('\t').find(ja) else {
                continue;
            };
            assert_eq!(settle(t).0, t); // what is right stays
            let cs: Vec<char> = t.chars().collect();
            for i in 0..cs.len() {
                for c in group(cs[i]).unwrap_or("").chars().filter(|&c| c != cs[i]) {
                    let mut m = cs.clone();
                    m[i] = c;
                    n += 1;
                    right += (settle(&m.iter().collect::<String>()).0 == t) as u32;
                }
            }
        }
        assert!(n > 500 && 100 * right >= 95 * n, "{right} of {n}");
    }
}
