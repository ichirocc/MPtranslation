//! Japanese Stage 1 analyzer (jane.ir.JaAnalyzer).
use super::ir::*;
use super::jregex::{self as j, p};
use super::numbers;
use fancy_regex::Regex;
use std::sync::LazyLock;

static NEG: LazyLock<Regex> = LazyLock::new(|| {
    p("(ない|なかった|なくて|ないで|ません|ませんでした|(?:では|じゃ)なく|(?<=[ぁ-ん一-龯])ず(?=[、。に]|$)|(?<=[さかがたばまらわな])ず(?=[一-龯そすこあ])|ぬ(?=[、。]|$))")
});
static NOT_NEGATION: LazyLock<Regex> = LazyLock::new(|| {
    p("((?:少|すく|危|あぶ|切|せつ|だらし|つまら|くだら|もったい|勿体|仕方が?|しかたが?|間違い|違い|半端|きた|おさ|はか|儚|ぎこち|情け|なさけ|頼り|たより|物足り|もの足り|ものたり|申し訳|申しわけ|そっけ|素っ気|あどけ|あっけ|呆気|味気|あじけ)な(?:い|く|かっ|さ|け)|汚い|幼い|ない形|必ず|死ぬ|欠かせ(?:ない|ません)|しか[^。！？、]{0,12}?(?:ない|ません|ず|なかっ)|なきゃなり(?:ません|ない)|(?:よく|いいんじゃ)ない(?=？|\\?|。?$)|欠かさ(?:ず|ない)|すみません|すいません|申し訳(あり|ござい)ません|かもしれ(ない|ません|なく|なかっ)|なければ(なら|なり|いけ)(ない|ません)|なくては(なら|なり|いけ)(ない|ません)|ないと(いけ|だめ|ダメ)(ない|ません|なく|なかっ)?|ませんか(?!ら)|(?:じゃ|では)ない(?:です|でしょう)?か(?!も)|ないか(?=[、]?[^。！？]{0,16}?(?:確認|見|観察|チェック|調べ|伸ばし|直し|点検|検査|測))|ないうちに|手が離せ(?:ない|ません)|変わり(?:は)?(?:ない|ありません)|(?<![一-龯])まず|はず|ずつ|ずっと|(?:し)?なきゃ(?:いけ|なら)(?:ない|ません)|ないかどうか|なくちゃ(?:いけ|なら|だめ|ダメ)(?:ない|ません)?|なくはない|ないわけには(?:いか|行か)(?:ない|ず|ん)|ないと(?=[ねな]?[。！]?$|ね)|なかったか(?=[、]?[^。！？]{0,16}?(?:どうか|確認|見|調べ|点検|チェック|測))|ないか(?=[、]?考え)|(?:いただけ|もらえ|くれ)ない(?:(?:でしょうか|ですか|か)(?=[?？。]|$)|(?=[?？]))|ない(?:ですか|でしょうか|の|かな|か)?(?=[?？])|とりあえず|相変わらず|何となく|なんとなく|間もなく|まもなく|遠慮なく|限りなく|(?:少|すく)なからず|ないがしろ)")
});
static CONFIRM_QUESTION: LazyLock<Regex> =
    LazyLock::new(|| p("(く|じゃ|では|でわ)ない(?:ですか|でしょうか|の|かな|よね|か)?(?=[?？])"));
static QUESTION: LazyLock<Regex> = LazyLock::new(|| p("(か[。？]?$|？|\\?)"));

static WH: LazyLock<Vec<(Wh, Regex)>> = LazyLock::new(|| {
    vec![
        (Wh::TimeOclock, p("何時(?![間代])")),
        (Wh::CountPerson, p("何人(?!分も(?![らっりどうちとつ]))")),
        (Wh::Price, p("いくら")),
        (Wh::Who, p("(?:誰|(?<!よ)だれ|どなた)(?![かも])")),
        (Wh::Where, p("どこ(?![かも])(?!の[^。？?]{0,8}でも)")),
        (Wh::When, p("いつ(?![かも])(?![^。？?]{0,10}ても)")),
        (
            Wh::Why,
            p("(?:なぜ|どうして(?!も|い|る)|なんで(?!す|しょう))"),
        ),
        (Wh::How, p("(?:どうやって|どのように|どうすれば)")),
        (
            Wh::Which,
            p("(?:どれ|(?<![なほ])どの(?!よう|くらい|ぐらい|位)|どちら|どっち)(?![かも])"),
        ),
    ]
});
static WH_COVER: LazyLock<Vec<(Wh, Regex)>> = LazyLock::new(|| {
    vec![
        (Wh::Quantity, p("いくら|幾ら|いくつ|幾つ|どれ(くらい|ぐらい|位)|どの(くらい|ぐらい|位)|何[人個歳回時日本枚台度分秒年月週円階番件杯匹冊着名]|なん(にん|こ|さい|かい|じ|にち|ぼん|まい|だい|ど|ぷん|ふん|ねん)|何(?:センチ|ミリ|割|か月|ヶ月|カ月|キロ|グラム|メートル|リットル)|どれだけ|量")),
        (Wh::Why, p("なぜ|何故|どうして|なんで|何で|理由")),
        (Wh::Where, p("どこ|何処|どちら|どっち")),
        (Wh::When, p("いつ|何時|何日|何曜|タイミング")),
        (Wh::How, p("どう|どのよう|どうやって|如何|何と|なんて|どんな|方[、。はをが]")),
        (Wh::Who, p("誰|だれ|どなた|どちら様|どの方")),
        (Wh::Which, p("どれ|(?<![なほ])どの|どちら|どっち|何|どこ|どう")),
    ]
});

// なきゃ / なくちゃ before a negative past in the same sentence is a condition (行かなきゃ会えなかった = had I not gone,
// I could not have met), not "must"; なきゃいけなかった stays "had to"
static OBLIGATION: LazyLock<Regex> = LazyLock::new(|| {
    p("(なければ(なら|なり|いけ)|なくては(なら|なり|いけ)|ないと(いけ|だめ|ダメ)|(?:なきゃ|なくちゃ)(?:(?=いけ|だめ|ダメ|なら|なり)|(?![^。！？!?]{0,24}なかった))|べき)")
});
static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    p("(ください|下さい|(?:て|(?<!どこ)で)(くれ(?:ませんか|ますか|る(?:[?？]|か(?!ら))|ない(?:[?？]|か(?!ら))|るかな|ないかな|[。！!？?]|$)|ちょうだい|もらえ(?:ませんか|ますか|る(?:[?？]|か(?!ら))|ない(?:[?？]|か(?!ら))|るかな|ないかな)|いただけ(?:ませんか|ますか|る(?:[?？]|か(?!ら))|ない(?:[?？]|か(?!ら))|るかな|ないかな))|(?<!よろしく)お願い(?!し(?:まし|てい|た)|する(?:か|の)|でき(?:ます|る)(?![か?？])))")
});
static CONJECTURE: LazyLock<Regex> =
    LazyLock::new(|| p("(でしょう(?!か)|だろう|かもしれ|と思い|と思う|みたい|らしい|はず)"));
static PERMISSION: LazyLock<Regex> =
    LazyLock::new(|| p("[てで]も(いい|良い|よい|大丈夫|かまわ|構わ)"));
static PAST_NOT: LazyLock<Regex> = LazyLock::new(|| {
    p("(?:ありがとう(?:ございました)?|お疲れ(?:さま|様)でした|ご苦労(?:さま|様)でした|申し訳(?:あり|ござい)ませんでした|すみませんでした|失礼(?:いた)?しました|かしこまりました|承知(?:いた)?しました|(?:わか|分か)り?ました|(?:わか|分か)った|やった|お邪魔しました|お待たせ(?:いた)?しました|ごちそう(?:さま|様)でした|お世話になりました)(?:よ|ね|よね)?[。！!？?]?$|^(?:ありがとう(?:ございました)?|お疲れ(?:さま|様)でした|ご苦労(?:さま|様)でした|申し訳(?:あり|ござい)ませんでした|すみませんでした|失礼(?:いた)?しました|かしこまりました|承知(?:いた)?しました|(?:わか|分か)り?ました|(?:わか|分か)った|やった|お邪魔しました|お待たせ(?:いた)?しました|ごちそう(?:さま|様)でした|お世話になりました)|(?:な|る|う|く|す|つ|ぬ|む|い)んだ(?:よ|ね|よね|けど)?[。！!？?]?$")
});
static PAST: LazyLock<Regex> = LazyLock::new(|| {
    p("(ました|でした|かった(です)?|[っんいきしちにびみりえけせてねべめれげ]た|[っん]だ)(よ|ね|よね|か)?[。！!？?]?$")
});
static RUPEE: LazyLock<Regex> = LazyLock::new(|| p("ルピー"));
static YEN: LazyLock<Regex> =
    LazyLock::new(|| p("[0-9０-９〇一二三四五六七八九十百千万億]\\s*円|円(?![滑満形熟周])"));
static DOLLAR: LazyLock<Regex> = LazyLock::new(|| p("(?<![ァ-ヶー])ドル"));
static DEMONYM: LazyLock<Regex> = LazyLock::new(|| {
    p("(ネパール|日本|インド|中国|アメリカ)(脳炎|語|人|料理|食|風|式|製|酒|茶|の方)|インドネシア")
});
/// 昨日本屋に行きました: yesterday + 本屋, no 日本 (今日本 can be 今 + 日本, so it is left alone)
static DAY_THEN_HON: LazyLock<Regex> = LazyLock::new(|| p("(?<=[昨明毎翌])日(?=本)"));
static KATAKANA_REPEAT: LazyLock<Regex> = LazyLock::new(|| {
    p("([\\u30A1-\\u30FAー]{3,})\\1|([\\u30A1-\\u30FAー]{2})\\2\\2|([\\u30A1-\\u30FA](?![ラリルレロカキクケコタチツテトサシスセソワンパピプペポッ])[\\u30A1-\\u30FAー])\\3")
});
pub static KATAKANA_LOOP: LazyLock<Regex> =
    LazyLock::new(|| p("([\\u30A1-\\u30FAー]{3,})\\1|([\\u30A1-\\u30FAー]{2})\\2\\2"));
static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| p("(?<=[。！!？?])"));

pub fn has_negation(ja: &str) -> bool {
    let t = j::nfkc(ja);
    // every word of NEG has one of these, and nothing is added below
    if !t.contains(['な', 'せ', 'ず', 'ぬ']) {
        return false;
    }
    let t = j::replace(&NOT_NEGATION, &t, "", 0);
    let t = j::replace_all_with(&CONFIRM_QUESTION, &t, |c| j::group(c, 1).to_string());
    j::is_match(&NEG, &t)
}

fn last_sentence(ja: &str) -> String {
    let t = j::trim(ja);
    for part in j::split(t, &SENTENCE_END).iter().rev() {
        if !j::trim(part).is_empty() {
            return j::trim(part).to_string();
        }
    }
    t.to_string()
}

pub fn analyze(raw: &str) -> LanguageIr {
    let ja = j::nfkc(raw);
    let mut ir = LanguageIr {
        original: raw.to_string(),
        ..Default::default()
    };
    for (c, r) in WH.iter() {
        if let Some(m) = j::find(r, &ja) {
            ir.wh_words.push((*c, m.to_string()));
        }
    }
    for (c, r) in WH_COVER.iter() {
        if j::is_match(r, &ja) {
            ir.wh_cover.insert(*c);
        }
    }
    for (m, r) in [
        (Modality::Obligation, &*OBLIGATION),
        (Modality::Request, &*REQUEST),
        (Modality::Conjecture, &*CONJECTURE),
        (Modality::Permission, &*PERMISSION),
    ] {
        if j::is_match(r, &ja) {
            ir.modalities.insert(m);
        }
    }
    let last = last_sentence(&ja);
    ir.tense = if j::is_match(&PAST, &last) && !j::is_match(&PAST_NOT, &last) {
        Tense::Past
    } else {
        Tense::NonPast
    };
    for (c, r) in [
        (Currency::Rupee, &*RUPEE),
        (Currency::Yen, &*YEN),
        (Currency::Dollar, &*DOLLAR),
    ] {
        if j::is_match(r, &ja) {
            ir.currencies.insert(c);
        }
    }
    let place_text = j::replace(&DAY_THEN_HON, &ja, "日、", 0);
    let as_place = j::replace(&DEMONYM, &place_text, "", 0);
    for p in PLACES {
        if place_text.contains(p[0]) && !ir.places.contains(&p[0]) {
            ir.places.push(p[0]);
        }
        if as_place.contains(p[0]) && !ir.places_as_place.contains(&p[0]) {
            ir.places_as_place.push(p[0]);
        }
    }
    ir.negated = has_negation(raw);
    ir.question = j::is_match(&QUESTION, j::trim(&ja));
    ir.numbers = numbers::of(raw);
    let digits = numbers::to_digits(raw);
    ir.numbers_normalized = match digits == raw {
        true => ir.numbers.clone(),
        false => numbers::of(&digits),
    };
    ir.degenerate_repeat = j::is_match(&KATAKANA_REPEAT, raw);
    ir
}
