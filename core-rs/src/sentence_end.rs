//! Whether a text heard so far is a whole sentence already, so that the recording may be closed
//! after a short silence instead of the usual one: jane/SentenceEnd.java of the Android app.
//! Japanese says "not", "please do not" and "?" at the end: a sentence cut before it would be
//! translated the other way round. So only the endings of core/data/sentence_end.tsv (the app's
//! file) count, and everything else, also what nobody can tell (飲んで, 痛いので, a name, a
//! number, はい), is "not over". A full stop written by the recognition is not looked at: it
//! writes one after half a sentence too.

use crate::check::jregex as j;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Default)]
struct Table {
    end: Vec<String>,
    open: Vec<String>,
    whole: Vec<String>,
    pairs: Vec<(String, String)>,
}

static TABLES: LazyLock<HashMap<&str, Table>> = LazyLock::new(|| {
    let mut out: HashMap<&str, Table> = HashMap::new();
    let lines = include_str!("../../core/data/sentence_end.tsv").lines();
    for line in lines.filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        let &[lang, kind, text] = &f[..] else {
            continue;
        };
        let (t, x) = (out.entry(lang).or_default(), j::nfc(text.trim()));
        match kind {
            "end" => t.end.push(x),
            "open" => t.open.push(x),
            "whole" => t.whole.push(x),
            _ => t
                .pairs
                .extend(x.split_once(" … ").map(|(a, b)| (a.into(), b.into()))),
        }
    }
    out
});

/// Marks and spaces that may stand at the end of a text and say nothing about it.
const MARKS: &str = " 　、。，．,.！？!?।…・\"'」』)）";

/// Words before a final không / chưa that make it "not (yet)" and no question: vẫn chưa, cũng không.
const VI_DENIAL: [&str; 6] = ["không", "chưa", "vẫn", "cũng", "nhưng", "chẳng"];

/// `lang`: "ja", "ne" or "vi"; any other language: false.
pub fn complete(text: &str, lang: &str) -> bool {
    let Some(table) = TABLES.get(lang) else {
        return false;
    };
    let t = j::nfc(text).to_lowercase();
    let words: Vec<&str> = t
        .trim_end_matches(|c| MARKS.contains(c))
        .split_ascii_whitespace()
        .collect();
    let t = words.join(if lang == "ja" { "" } else { " " });
    if t.is_empty() {
        return false;
    }
    if table.whole.contains(&t) {
        return true;
    }
    if table.open.contains(&t) {
        return false;
    }
    let (end, open) = (
        longest(&t, &table.end, lang),
        longest(&t, &table.open, lang),
    );
    if open >= end && open > 0 {
        return false;
    }
    end > 0 || question(&t, &table.pairs)
}

/// The length of the longest ending of `list` that `t` has with something said before it; 0: none.
fn longest(t: &str, list: &[String], lang: &str) -> usize {
    let fits = |e: &String| {
        let (x, part) = match e.strip_prefix('-') {
            Some(x) => (x, true),
            None => (e.as_str(), lang == "ja"),
        };
        let before = t.strip_suffix(x)?;
        let ok = !before.is_empty() && (part || before.ends_with(' '));
        ok.then_some(x.len())
    };
    list.iter().filter_map(fits).max().unwrap_or(0)
}

/// Vietnamese "có … không", "đã … chưa": a question once its last word is said, unless that word denies.
fn question(t: &str, pairs: &[(String, String)]) -> bool {
    pairs.iter().any(|(first, last)| {
        let Some(before) = t.strip_suffix(last.as_str()) else {
            return false;
        };
        let words: Vec<&str> = before.split(' ').filter(|w| !w.is_empty()).collect();
        let said = before.ends_with(' ') && words.last().is_some_and(|w| w != first);
        said && words.contains(&first.as_str()) && !words.iter().any(|w| VI_DENIAL.contains(w))
    })
}

#[cfg(test)]
mod tests {
    use super::complete;

    /// Over at its end (with and without a mark), at none of its pauses ("/"), even when the
    /// recognition writes a full stop there.
    fn sentence(lang: &str, marked: &str) {
        let parts: Vec<&str> = marked.split('/').collect();
        let between = if lang == "ja" { "" } else { " " };
        for n in 1..=parts.len() {
            let (t, over) = (parts[..n].join(between), n == parts.len());
            assert_eq!(complete(&t, lang), over, "{t}");
            if lang == "ja" {
                assert_eq!(complete(&format!("{t}。"), lang), over, "{t}。");
                assert_eq!(complete(&format!("{t}、"), lang), over, "{t}、");
            }
        }
    }

    fn open(lang: &str, texts: &[&str]) {
        for t in texts {
            assert!(!complete(t, lang), "{t}");
        }
    }

    // the sentences of SentenceEndTest.java

    #[test]
    fn japanese() {
        for s in [
            "この薬は/食前に/飲んで/はいけません",
            "右足には/体重を/かけないでください",
            "まだ/起き上がら/ないでくださいね",
            "今日は/お風呂に/入りません",
            "ひとりで/トイレに/行かないでください",
            "昨日の夜は/あまり/眠れませんでした",
            "熱は/ありませんか",
            "ご飯は/もう/食べましたか",
            "痛いところは/ないですか",
            "先生には/まだ/話していません",
            "田中さんは/薬を/飲んでいませんでした",
            "点滴の管を/引っぱらないでください",
            "明日は/来られないと/思います",
            "水分は/一日に/1500ミリまでです",
            "血圧は/140の/90でした",
            "佐藤さんを/車椅子に/移してください",
            "窓を/閉めても/いいですか",
            "食堂まで/一緒に/行きましょう",
            "痛いので/少し/休みたいです",
            "足が/痛いんですけど/湿布を/もらえますか",
            "ご家族が/来たら/教えてください",
            "食べ終わって/から/歯を/磨きましょうね",
            "それは/私の/眼鏡ですよ",
            "もう/飲んだよ",
            "今日は/行かないよ",
            "そこを/触らないでね",
            "起きても/いいのかな",
            "ナースコールを/押してくださいね",
            "手すりに/つかまってくださいよ",
            "足元が/ぬれていますね",
        ] {
            sentence("ja", s);
        }
        open(
            "ja",
            &[
                "",
                "。",
                "はい",
                "ええと",
                "えっと、",
                "うん",
                "あの",
                "飲みますけど",
                "痛いですが",
                "熱があるので",
                "食べて",
                "起きたら",
                "田中さん",
                "ロキソニン",
                "ロキソニン。",
                "120",
                "38度5分",
                "食後の薬",
                "今日のお昼",
                "行った",
                "昨日食べた",
                "飲まない",
                "大丈夫",
                "それは",
                "そうですね",
                "えーとですね",
                "昨日はですね",
                "すみません",
                "すみません。",
                "ますます",
                "静かな",
                "です",
                "ますか",
                "飲みますから",
                "飲みますし",
                "お茶とか",
            ],
        );
        for t in [
            "おはよう",
            "ありがとう。",
            "こんにちは！",
            " 飲んで ください ",
        ] {
            assert!(complete(t, "ja"), "{t}");
        }
        assert!(!complete("飲んでください", "en"));
    }

    #[test]
    fn nepali_and_vietnamese() {
        for s in [
            "यो औषधि/खाना अघि/नखानुहोस्।",
            "एक्लै/नउठ्नुहोस्",
            "तपाईंलाई/कहाँ/दुख्नुहुन्छ?",
            "बुवा/हिजो राति/लड्नुभयो",
            "पानी/धेरै/पिउनुपर्छ",
            "बिस्तारै/हिँड्नुहोस् है",
            "उहाँले/खाना/खानुभएन",
        ] {
            sentence("ne", s);
        }
        open(
            "ne",
            &[
                "",
                "हजुर",
                "मलाई",
                "दुखेको छ",
                "ज्वरो छ भने",
                "औषधि खाएँ",
                "म खान्छु",
                "भयो",
                "है",
                "खानुहोस् र",
                "पानी",
            ],
        );
        for s in [
            "Bác/uống thuốc/chưa ạ?",
            "Bác/có/đau chỗ nào/không?",
            "Đừng/đứng dậy/một mình nhé.",
            "Tôi/ngồi đây/được không?",
            "Cụ/đã/ăn cơm/chưa?",
            "Không sao/đâu",
        ] {
            sentence("vi", s);
        }
        open(
            "vi",
            &[
                "",
                "Dạ",
                "Vâng",
                "Tôi không",
                "Tôi chưa",
                "Bác vẫn chưa",
                "Tôi đã hỏi nhưng vẫn chưa",
                "Hôm nay cụ có sốt nhưng không",
                "Đau quá",
                "có không",
                "uống thuốc",
                "Bồ Đào Nha",
                "nhé",
            ],
        );
    }
}
