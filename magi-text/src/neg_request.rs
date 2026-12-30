//! A Japanese request not to do something (〜ないでください, 〜てはいけません) and
//! whether the Nepali still asks not to (नखानुहोस्, गर्नु हुँदैन).
//!
//! The meaning check (crate::check) only asks whether the Nepali has some negation;
//! a translation made with phrase-book examples could turn 飲ませないでください into
//! "give it" while another word kept a न, and pass. This check decides whether a
//! translation made with examples is made once more without them, and `repair` mends
//! the forms of a lost or doubled negation that can be mended safely. The Android app
//! has the same (jane.NegRequest).
use crate::check::jregex as j;
use crate::rewrite::tables;
use fancy_regex::Regex;
use std::sync::LazyLock;

/// 〜ないでください / 〜ないでね / 〜ないで。, 〜てはいけません / 〜ちゃだめ; not the
/// obligation 〜なくちゃいけない / 〜なくてはいけない.
static JA_NOT_TO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "ないで(?:ください|下さい|くれ|ほしい|欲しい|もらえ|いただけ|頂け|おいて|ね|よ|[。！!]|$)\
         |(?<!なく)(?:ては|では|ちゃ|じゃ)(?:いけ|だめ|ダメ|駄目)",
    )
    .expect("pattern")
});

/// A negative request in one word: न + a letter, ending as a request
/// (नखानुहोस्, नछुनू, नलेऊ, नआओस्, नगर्ने गरी).
static NE_NOT_TO_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "^न[\\x{0915}-\\x{0939}\\x{0905}-\\x{0914}].*(?:नुहोस्|नुहोला|नुस्|नू|नु|ऊ|ओ|ोस्|नुपर्छ|नुपर्दछ|ने)$",
    )
    .expect("pattern")
});

/// A prohibition in more words (गर्नु हुँदैन, छुन पाइँदैन, नबोक है).
static NE_NOT_TO_PHRASE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "न[\\x{0915}-\\x{0939}][\\x{0900}-\\x{0963}]* है|हुँदैन|हुन्न|पाइँदैन|पाइन्न|मिल्दैन|मनाही|निषेध",
    )
    .expect("pattern")
});

fn is_match(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

/// The Japanese asks the listener not to do something.
pub fn ja_asks_not_to(ja: &str) -> bool {
    is_match(&JA_NOT_TO, ja)
}

/// The Nepali asks not to do something.
pub fn ne_asks_not_to(ne: &str) -> bool {
    if is_match(&NE_NOT_TO_PHRASE, ne) {
        return true;
    }
    // words: Devanagari letters and signs, not the danda (U+0964, U+0965)
    let letter = |c: char| matches!(c, '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{097F}');
    let words: Vec<&str> = ne
        .split(|c: char| !letter(c))
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| is_match(&NE_NOT_TO_WORD, w))
        // a negated noun before a request of गर्नु (नचर्चा गर्नुहोला, नबहस गर्नुहोस्): the
        // न word is a negation as the meaning check reads it (not नयाँ, नर्स ...)
        || words.windows(2).any(|p| {
            p[0].starts_with('न')
                && crate::check::ne::has_negation(p[0])
                && is_match(&NE_DO_REQUEST, p[1])
        })
}

/// गर्नु as a request (गर्नुहोस्, गर्नुहोला, गर्नुस्, गर्नू, गर).
static NE_DO_REQUEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^गर(?:्नुहोस्|्नुहोला|्नुस्|्नू|्नु)?$").expect("pattern"));

/// A request ending in the particle न (माफी माग्नुहोला न "apologize, won't you",
/// छुन न "touch it, won't you"): the verb, its request or infinitive ending, the
/// particle, then any final punctuation.
static NE_PARTICLE_REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(?:^|(?<=\\s))([\\x{0900}-\\x{0963}]+?)(?:नुहोला|नुहोस्|नुस्|न)\\s+न(\\s*[।?!.]*\\s*)$")
        .expect("pattern")
});

/// The model put the Nepali negation न at the end, as the particle "won't you",
/// instead of before the verb (謝らないでください -> माफी माग्नुहोला न "apologize,
/// won't you"; with and without examples alike): when the Japanese asks not to and
/// the Nepali does not, a final request with that particle is made the negative
/// request (माफी नमाग्नुहोस्, नछुनुहोस्). None when there is nothing to change.
///
/// Two negations (झ्याल नखोल्नु हुँदैन "you must not not open"), and "need not" (यहाँ खानु
/// नपर्छ) are made the plain negative request too (`plain`). "You may" and "you need not" that
/// came out as the opposite are put right (`free`).
pub fn repair(ja: &str, ne: &str) -> Option<String> {
    if let Some(within) = particles(ja, ne) {
        return Some(repair(ja, &within).unwrap_or(within));
    }
    if !ja_asks_not_to(ja) && !is_match(&JA_SO_AS_NOT, ja) {
        return free(ja, ne);
    }
    let (j, n) = (sentences(ja), sentences(ne));
    let mut b = String::with_capacity(ne.len() + 8);
    for (i, s) in n.iter().enumerate() {
        // sentence by sentence; when their numbers differ, only the last beside the last
        let beside = if j.len() == n.len() {
            Some(j[i])
        } else if i + 1 == n.len() {
            j.last().copied()
        } else {
            None
        };
        match beside {
            Some(k) => b.push_str(&plain(k, s)),
            None => b.push_str(s),
        }
    }
    if b != ne {
        return Some(b);
    }
    if !lost(ja, ne) {
        return None;
    }
    let caps = NE_PARTICLE_REQUEST.captures(ne).ok().flatten()?;
    let (all, stem, end) = (caps.get(0)?, caps.get(1)?.as_str(), caps.get(2)?.as_str());
    let out = format!("{}न{stem}नुहोस्{end}", &ne[..all.start()]);
    (!lost(ja, &out)).then_some(out)
}

/// The same particle before the end: 一人で立たないで、呼んでください -> एक्लै उभिनुहोस् न, बोलाउनुहोस् (please
/// stand up alone, call me). The ban had become a request.
static NE_PARTICLE_WITHIN: LazyLock<Regex> =
    LazyLock::new(|| tables::pattern("NegRequest.NE_PARTICLE_WITHIN"));
/// The ban comes first (座って、触らないで: the particle may be on the first request).
static JA_NOT_BUT_DO: LazyLock<Regex> =
    LazyLock::new(|| tables::pattern("NegRequest.JA_NOT_BUT_DO"));

/// Sentence by sentence, when both have as many; None when there is nothing to change.
fn particles(ja: &str, ne: &str) -> Option<String> {
    let (j, n) = (sentences(ja), sentences(ne));
    if j.len() != n.len() {
        return None;
    }
    let mut b = String::with_capacity(ne.len() + 8);
    for (said, s) in j.iter().zip(&n) {
        if ne_asks_not_to(s) || crate::check::ne::has_negation(s) {
            b.push_str(s);
        } else if ja_asks_not_to(said) {
            if n.len() > 1 {
                b.push_str(&j::replace_java(&NE_PARTICLE_REQUEST, s, "न$1नुहोस्$2", 1));
            } else {
                b.push_str(s);
            }
        } else if j::is_match(&JA_NOT_BUT_DO, &crate::rewrite::not_but_do(said)) {
            b.push_str(&j::replace_java(&NE_PARTICLE_WITHIN, s, "न$1नुहोस्", 1));
        } else {
            b.push_str(s);
        }
    }
    (b != ne).then_some(b)
}

/// The request closes the sentence: what the last Nepali verb answers to (not
/// 食べないでと言われました).
static JA_NOT_TO_END: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:ないで(?:ください|下さい|くれ|ほしい|欲しい|(?:もらえ|いただけ|頂け)\S{0,5})?|ないように(?:して(?:おいて)?(?:ください|下さい|くれ|ほしい|欲しい)?|お願い(?:します|いたします|致します)?)|(?<!なく)(?<!ない)(?:ては|では|ちゃ|じゃ)(?:いけない|いけません|だめ|ダメ|駄目)(?:なん)?)(?:です|だ|から|よ|ね|な)*$",
    )
});

/// The last verb and a second negation, "need not", or नगर्नुहोस् beside another verb
/// (नखोल्नु हुँदैन, खानु नपर्छ, उठ्नु नगर्नुहोस्).
static NE_NOT_NOT: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:^|(?<=\s))([\u0900-\u0963]+)नु\s?(?:कृपया\s)?(हुँदैन|हुदैन|हुन्न|नहुन्छ|नहुनेछ|नहुनुहोस्|नहोस्|नहोला|नपर्छ|नपर्नुहोस्|नगर्नुहोस्|नगर्नुहोला|नगर्नु)(?=(?:\s+(?:है|न|नि|कृपया))?\s*$)",
    )
});

/// नबन्द गर्नु: the noun before गर्नु carries the negation.
static NE_LAST_WORD: LazyLock<Regex> = LazyLock::new(|| j::p(r"([\u0900-\u0963]+)(\s+)$"));

/// नबन्द गर्नुहोस्, नबन्द नगर्नुहोस्: the one negation belongs to गर्नु.
static NE_NOT_NOUN: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:^|(?<=\s))न(बन्द|सुरु|शुरु|प्रयोग|काम|कुरा|फोन|चिन्ता|हतार|ढिलो|गल्ती|सफा)(\s+)न?(गर्नु(?:होस्|होला|स्))(?=(?:\s+(?:है|न|नि|कृपया))?\s*$)",
    )
});

static SENTENCE: LazyLock<Regex> = LazyLock::new(|| j::p(r"[^。！!？?।\n]*[。！!？?।\n]*\s*"));

/// 〜ないようにしてください: only for a second negation in the Nepali; 転ばないように気をつけて is no
/// such request.
static JA_SO_AS_NOT: LazyLock<Regex> = LazyLock::new(|| j::p("ないように(?:して|お願い)"));

macro_rules! fine {
    () => {
        r"(?:いい|良い|よい|かまいません|構いません|かまわない|構わない|大丈夫)(?:です|から|よ|ね|な)*[。！!\s]*$"
    };
}
/// 〜てもいいです: you may; 〜なくてもいいです: you need not.
static JA_MAY: LazyLock<Regex> = LazyLock::new(|| j::p(concat!("(?<!なく)[てで]も", fine!())));
static JA_NEED_NOT: LazyLock<Regex> = LazyLock::new(|| j::p(concat!("なくても?", fine!())));
static JA_FREE: LazyLock<Regex> =
    LazyLock::new(|| j::p(concat!("(?:なくても?|[てで]も)", fine!())));

/// The last verb and "must not" (हुँदैन) or "need not" (पर्दैन).
static NE_LAST_NOT: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:^|(?<=\s))([\u0900-\u0963]+)नु\s?(हुँदैन|हुदैन|हुन्न|नहुन्छ|पर्दैन|नपर्छ)(?=(?:\s+(?:है|न|नि))?[।.!\s]*$)",
    )
});

/// Something else is said besides the permission: お酒はだめですが、水は飲んでもいいです. The last "must
/// not" may belong to that, and a ban must never become a permission.
static JA_MORE: LazyLock<Regex> = LazyLock::new(|| {
    j::p(concat!(
        r"だめ|ダメ|駄目|いけ(?:ない|ません|なく)|な(?:らない|りません)|ないで|禁止|でき(?:ない|ません)|控え|避け|やめて(?:[、,]|くだ|下さ|おい)|以外|しか|ただ|けど|けれど|のに|でも[、,]|(?<=[ぁ-ん])が[、,\s]",
        r"|ない(?:です)?(?:[。、,]|が|し)|ません"
    ))
});
static NE_MORE: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:^|\s)(?:तर|किनभने|बरु|नत्र)(?=\s)|[,;।!?]|हुन्छ|सकिन्छ|सक्छ|मिल्छ|पाइन्छ|पर्छ|हुँदैन|हुन्न|पर्दैन|नुहोस्",
    )
});
static NE_YES: LazyLock<Regex> =
    LazyLock::new(|| j::p(r"^(?:हो|हजुर|अँ|होइन|हुन्छ|ठीक छ|ठिक छ|अहँ)[,।!]\s*"));

/// 忘れてもいいですよ: बिर्सिनु हुँदैन (you must not forget) -> बिर्सिन सक्नुहुन्छ; 全部食べなくてもいいです:
/// सबै नखानु पर्दैन (you need not leave it), सबै खानु हुँदैन -> सबै खानु पर्दैन. None when there is
/// nothing to change, or when more than that is said.
fn free(ja: &str, ne: &str) -> Option<String> {
    let c = j::captures(&NE_LAST_NOT, ne)?;
    let all = c.get(0)?;
    let before = &ne[..all.start()];
    if j::is_match(&JA_MORE, &j::replace(&JA_FREE, ja, "", 1))
        || j::is_match(&NE_MORE, &j::replace(&NE_YES, before, "", 1))
    {
        return None;
    }
    let (verb, not) = (j::group(&c, 1), j::group(&c, 2));
    let after = &ne[all.end()..];
    let need_not = not.ends_with("पर्दैन") || not.ends_with("पर्छ");
    if !need_not && j::is_match(&JA_MAY, ja) {
        return Some(format!("{before}{verb}न सक्नुहुन्छ{after}"));
    }
    if (need_not && !negated(verb)) || !j::is_match(&JA_NEED_NOT, ja) {
        return None;
    }
    let bare = verb.strip_prefix('न').filter(|_| negated(verb));
    Some(format!("{before}{}नु पर्दैन{after}", bare.unwrap_or(verb)))
}

fn sentences(text: &str) -> Vec<&str> {
    SENTENCE
        .find_iter(text)
        .flatten()
        .map(|m| m.as_str())
        .filter(|s| !j::trim(s).is_empty())
        .collect()
}

fn java_space(c: char) -> bool {
    j::space(c)
}

/// झ्याल नखोल्नु हुँदैन -> झ्याल नखोल्नुहोस्, ढोका नबन्द गर्नु नहुन्छ -> ढोका बन्द नगर्नुहोस्, यहाँ खानु
/// नपर्छ -> यहाँ नखानुहोस्; one negation (खानु हुँदैन, चिन्ता नगर्नुहोस्) stays, only नहुन्छ and
/// नहुनेछ are written हुँदैन.
fn plain(ja: &str, ne: &str) -> String {
    let ja = ja.trim_end_matches(|c| "。！!".contains(c) || java_space(c));
    if !is_match(&JA_NOT_TO_END, ja) {
        return ne.to_string();
    }
    let end = ne.trim_end_matches(|c| "।?？!！.".contains(c) || java_space(c));
    let stop = &ne[end.len()..];
    if let Some(t) = do_then_not(ja, end) {
        return t + stop;
    }
    if let Some(t) = let_not(ja, end) {
        return t + stop;
    }
    let caps = NE_NOT_NOT.captures(end).ok().flatten();
    let Some((c, all, second)) = caps.as_ref().and_then(|c| Some((c, c.get(0)?, c.get(2)?))) else {
        return j::replace_java(&NE_NOT_NOUN, end, "$1$2न$3", 1) + stop;
    };
    let mut before = end[..all.start()].to_string();
    let verb = j::group(c, 1);
    let after = format!("{}{stop}", &end[all.end()..]);
    let not_ok = matches!(second.as_str(), "नहुन्छ" | "नहुनेछ");
    let must_not = second.as_str().starts_with("हु") || not_ok;
    let one = if not_ok {
        format!("{}हुँदैन{after}", &end[..second.start()])
    } else {
        ne.to_string()
    };
    if verb == "गर्" {
        let noun = NE_LAST_WORD
            .captures(before.as_str())
            .ok()
            .flatten()
            .and_then(|n| {
                let word = j::group(&n, 1);
                negated(word).then(|| {
                    let bare = word.strip_prefix('न').unwrap_or(word);
                    format!(
                        "{}{bare}{}",
                        &before[..n.get(0).unwrap().start()],
                        j::group(&n, 2)
                    )
                })
            });
        match noun {
            Some(b) => before = b,
            None if must_not => return one,
            None => {}
        }
        return format!("{before}नगर्नुहोस्{after}");
    }
    if negated(verb) {
        return format!("{before}{verb}नुहोस्{after}");
    }
    if must_not {
        one
    } else {
        format!("{before}न{verb}नुहोस्{after}")
    }
}

/// The request and then its ban (this app only): 部屋から出て行かないでください -> कोठाबाट निस्कनुहोस्, कृपया
/// नगर्नुहोस् (leave the room, please do not), 階段を降りて行かないでください -> सिँढीबाट तल ओर्लनुहोस्,
/// नजानुहोस् (go down, do not go), with no mark, as the ban is there.
static NE_DO_THEN_NOT: LazyLock<Regex> = LazyLock::new(|| {
    j::p(
        r"(?:^|(?<=\s))([\u0900-\u0963]+)नुहोस्\s*[,।]?\s*(?:कृपया\s+)?(?:यसो\s+|त्यसो\s+)?न(गर्|जा|आउ)नुहोस्(?=(?:\s+(?:है|न|नि))?\s*$)",
    )
});
/// One doing with 行く or 来る: 降りて行かないで
static JA_GO_ON: LazyLock<Regex> =
    LazyLock::new(|| j::p("[てで](?:行か|いか|来|こ)ないで(?:ください|下さい|ね|よ)*$"));
/// Something else is asked for first: 座って、触らないでください
static JA_FIRST_DO: LazyLock<Regex> = LazyLock::new(|| j::p("[てで]、|ください.|下さい."));

/// 傷に触らないでください -> चोटलाई छुन नदिनुहोस् (do not let it be touched) -> नछुनुहोस्, 食べさせないで ->
/// खुवाउन नदिनुहोस् (do not let them feed) -> नखुवाउनुहोस्; and न written twice, ननखानुहोस्, which is
/// no word (ननिस्कनुहोस् is one).
fn let_not(ja: &str, end: &str) -> Option<String> {
    static TOUCH: LazyLock<Regex> = LazyLock::new(|| j::p("触(?:ら|れ)ないで"));
    static FEED: LazyLock<Regex> = LazyLock::new(|| j::p("(?:食べさせ|飲ませ)ないで"));
    static NE_TOUCH: LazyLock<Regex> = LazyLock::new(|| j::p(r"(?<=^|\s)छुन नदिनुहोस्"));
    static NE_FEED: LazyLock<Regex> = LazyLock::new(|| j::p(r"(?<=^|\s)खुवाउन नदिनुहोस्"));
    static TWICE: LazyLock<Regex> =
        LazyLock::new(|| j::p(r"(?<=^|\s)नन(?=(?:खा|खुवाउ|पिउ|पि|छु|जा|गर्|लगाउ|हटाउ|सुत्|उठ्|चढ्)नुहोस्)"));
    let mut t = j::replace_java(&TWICE, end, "न", 1);
    if j::is_match(&TOUCH, ja) {
        t = j::replace_java(&NE_TOUCH, &t, "नछुनुहोस्", 1);
    }
    if j::is_match(&FEED, ja) {
        t = j::replace_java(&NE_FEED, &t, "नखुवाउनुहोस्", 1);
    }
    (t != end).then_some(t)
}

/// निस्कनुहोस्, कृपया नगर्नुहोस् -> ननिस्कनुहोस्
fn do_then_not(ja: &str, end: &str) -> Option<String> {
    if j::is_match(&JA_FIRST_DO, ja) {
        return None;
    }
    let c = j::captures(&NE_DO_THEN_NOT, end)?;
    let (all, verb) = (c.get(0)?, j::group(&c, 1));
    if j::group(&c, 2) != "गर्" && !j::is_match(&JA_GO_ON, ja) {
        return None;
    }
    let not = if negated(verb) { "" } else { "न" };
    Some(format!(
        "{}{not}{verb}नुहोस्{}",
        &end[..all.start()],
        &end[all.end()..]
    ))
}

/// न and a letter (नखोल्, नबन्द), as the checker reads it; नष्ट (destroyed) is a word of its
/// own, निकाल् has no negation.
fn negated(word: &str) -> bool {
    word.chars().count() > 2
        && word.starts_with('न')
        && !word.starts_with("नष्ट")
        && crate::check::ne::has_negation(word)
}

/// The Japanese asks not to do something and the Nepali does not.
pub fn lost(ja: &str, ne: &str) -> bool {
    ja_asks_not_to(ja) && !ne_asks_not_to(ne)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_requests_not_to() {
        for s in [
            "この薬は今は飲ませないでください。",
            "気にしないでね。",
            "1ケアごとに手袋を替えて、そのまま他の人に触れないで。",
            "ここで走ってはいけません。",
            "触っちゃだめだよ。",
            "勝手に出さないで下さい",
        ] {
            assert!(ja_asks_not_to(s), "{s}");
        }
        for s in [
            "色々やらなくちゃいけないですね。",
            "書かなくてはいけません。",
            "声をかけずに座ります。",
            "薬を飲みませんでした。",
            "食べないでいると体に悪いです。",
        ] {
            assert!(!ja_asks_not_to(s), "{s}");
        }
    }

    #[test]
    fn nepali_requests_not_to() {
        for s in [
            "यो औषधि अहिले नखुवाउनुहोस्।",
            "आफ्नो बिरामी कार्ड नबिर्सनुहोस्।",
            "अघि सिनियरले भन्नुभएको कुरामा धेरै चिन्ता नलेऊ है।",
            "सङ्कोच नमान है।",
            "कतै पनि काट्न बाँकी ठाउँ छोड्नु हुँदैन।",
            "कृपया सेवाग्राहीको जानकारी बाहिर नचर्चा गर्नुहोला।",
        ] {
            assert!(ne_asks_not_to(s), "{s}");
        }
        for s in [
            "यो औषधि अहिले खुवाउनुहोस्।",
            // a negation, but no request not to
            "उहाँले खाना खानुभएन, औषधि खुवाउनुहोस्।",
            "नमस्ते, बस्नुहोस्।",
            "कोठा नयाँ गर्नुहोस्।",
            "नर्स गर्नुहोस्।",
        ] {
            assert!(!ne_asks_not_to(s), "{s}");
        }
    }

    #[test]
    fn repaired() {
        let r = |ja: &str, ne: &str| repair(ja, ne);
        assert_eq!(
            r(
                "謝らないでください。",
                "अह, होइन, त्यस्तो कुरा, माफी माग्नुहोला न।"
            )
            .as_deref(),
            Some("अह, होइन, त्यस्तो कुरा, माफी नमाग्नुहोस्।")
        );
        assert_eq!(
            r("絶対触らないでね。", "बटनलाई कदापि छुन न।").as_deref(),
            Some("बटनलाई कदापि नछुनुहोस्।")
        );
        assert_eq!(
            r("無理にあげないでください", "जबरजस्ती दिनुहोला न").as_deref(),
            Some("जबरजस्ती नदिनुहोस्")
        );
        // two negations, "need not", a negated noun
        for (ja, ne, fixed) in [
            (
                "窓を開けないでください。",
                "झ्याल नखोल्नु हुँदैन।",
                "झ्याल नखोल्नुहोस्।",
            ),
            (
                "ドアを閉めないでください。",
                "ढोका नबन्द गर्नु नहुन्छ।",
                "ढोका बन्द नगर्नुहोस्।",
            ),
            (
                "ここで食べないでください。",
                "यहाँ खानु नपर्छ।",
                "यहाँ नखानुहोस्।",
            ),
            (
                "廊下では走らないでください。",
                "करिडोरमा दौडिनु नहोला।",
                "करिडोरमा नदौडिनुहोस्।",
            ),
        ] {
            assert_eq!(r(ja, ne).as_deref(), Some(fixed));
        }
        assert_eq!(r("ここで食べないでください。", "यहाँ खानु हुँदैन।"), None);
        // the request is kept, or the Japanese does not ask not to
        assert_eq!(r("触らないでね。", "नछुनुहोस् है।"), None);
        assert_eq!(r("食べてね。", "खानुहोस् न।"), None);
        // no particle at the end: left as it is
        assert_eq!(r("触らないでね。", "छुनुहोस्।"), None);
    }

    #[test]
    fn asked_for_and_then_forbidden() {
        let r = |ja, ne| repair(ja, ne);
        assert_eq!(
            r(
                "部屋から出て行かないでください。",
                "कोठाबाट निस्कनुहोस्, कृपया नगर्नुहोस्।"
            )
            .as_deref(),
            Some("कोठाबाट ननिस्कनुहोस्।")
        );
        assert_eq!(
            r(
                "窓を閉めて行かないでください。",
                "झ्याल बन्द गर्नुहोस्, कृपया नगर्नुहोस्।"
            )
            .as_deref(),
            Some("झ्याल बन्द नगर्नुहोस्।")
        );
        assert_eq!(
            r(
                "階段を降りて行かないでください。",
                "सिँढीबाट तल ओर्लनुहोस्, नजानुहोस्।"
            )
            .as_deref(),
            Some("सिँढीबाट तल नओर्लनुहोस्।")
        );
        for (ja, ne, want) in [
            (
                "傷に触らないでください。",
                "चोटलाई छुन नदिनुहोस्।",
                "चोटलाई नछुनुहोस्।",
            ),
            (
                "急いで食べさせないでください。",
                "हतार-हतार खुवाउन नदिनुहोस्।",
                "हतार-हतार नखुवाउनुहोस्।",
            ),
            (
                "薬を飲まないでください。",
                "औषधि ननखानुहोस्।",
                "औषधि नखानुहोस्।",
            ),
        ] {
            assert_eq!(r(ja, ne).as_deref(), Some(want));
        }
        assert_eq!(
            r("子どもに触らせないでください。", "बच्चालाई छुन नदिनुहोस्।"),
            None
        );
        assert_eq!(
            r("ベッドから出ないでください。", "ओछ्यानबाट ननिस्कनुहोस्।"),
            None
        );
        // two things are said, or nothing is forbidden twice
        assert_eq!(
            r("ここにいて、行かないでください。", "यहाँ बस्नुहोस्, नजानुहोस्।"),
            None
        );
        assert_eq!(
            r("ここにいて。行かないでください。", "यहाँ बस्नुहोस्। नजानुहोस्।"),
            None
        );
        assert_eq!(
            r("座って、触らないでください。", "बस्नुहोस्, कृपया नगर्नुहोस्।"),
            None
        );
        assert_eq!(r("心配しないでください。", "चिन्ता नगर्नुहोस्।"), None);
    }

    #[test]
    fn lost_request() {
        assert!(lost("薬を飲ませないでください。", "औषधि खुवाउनुहोस्।"));
        assert!(lost(
            "食事中は話しかけないでください。",
            "खाना नखाएको बेला कुरा गर्नुहोस्।"
        ));
        assert!(!lost("薬を飲ませないでください。", "औषधि नखुवाउनुहोस्।"));
        assert!(!lost("薬を飲ませてください。", "औषधि खुवाउनुहोस्।"));
    }
}
