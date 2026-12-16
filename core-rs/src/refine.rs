//! Context-based re-ranking of Japanese ASR candidates
//! (docs/spec_ja_context_refine.md, sections 4.4 and 5.3-5.5).
//!
//! Pure functions only: no ONNX, no threads. The ASR engine produces the
//! candidates (candidate 0 is always the greedy result); `choose` returns the
//! index of the candidate to use.

use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct ContextItem {
    pub text: String,
    /// typed 1.0, ASR 0.6, translation 0.4, refined ASR 0.3
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub text: String,
    /// log probability (tokens + durations)
    pub acoustic: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub lambda: f32,
    pub ctx_unit: f32,
    pub ctx_cap: f32,
    pub lex_unit: f32,
    pub lex_cap: f32,
    pub bonus_cap: f32,
    pub max_acoustic_gap: f32, // G1
    pub max_edit_ratio: f32,   // G2
    pub min_edit_allowance: usize,
    pub min_length_ratio: f32, // G6
}

impl Default for Params {
    fn default() -> Self {
        Params {
            lambda: 1.0,
            ctx_unit: 0.4,
            ctx_cap: 1.2,
            lex_unit: 0.6,
            lex_cap: 1.2,
            bonus_cap: 2.0,
            max_acoustic_gap: 2.0,
            max_edit_ratio: 0.2,
            min_edit_allowance: 2,
            min_length_ratio: 0.7,
        }
    }
}

pub fn to_u32(s: &str) -> Vec<char> {
    s.chars().collect()
}

pub fn is_kanji(c: char) -> bool {
    let u = c as u32;
    (0x4E00..=0x9FFF).contains(&u)
        || (0x3400..=0x4DBF).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || c == '々'
}
pub fn is_katakana(c: char) -> bool {
    let u = c as u32;
    (0x30A1..=0x30FA).contains(&u) || c == 'ー'
}
pub fn is_hiragana(c: char) -> bool {
    (0x3041..=0x3096).contains(&(c as u32))
}
pub fn is_word_char(c: char) -> bool {
    is_kanji(c)
        || is_katakana(c)
        || is_hiragana(c)
        || c.is_ascii_alphanumeric()
        || ('\u{FF10}'..='\u{FF19}').contains(&c)
}

/// Keep at most `max_chars` code points, dropping the start (spec 4.2).
pub fn tail_chars(s: &str, max_chars: usize) -> String {
    let n = s.chars().count();
    if n <= max_chars {
        return s.to_string();
    }
    s.chars().skip(n - max_chars).collect()
}

/// 2..4 code point n-grams made only of word characters and containing at
/// least one kanji or katakana (spec 5.3).
fn content_ngrams(u: &[char], out: &mut HashSet<Vec<char>>) {
    for i in 0..u.len() {
        let mut strong = false;
        let mut n = 1;
        while n <= 4 && i + n <= u.len() {
            let c = u[i + n - 1];
            if !is_word_char(c) {
                break;
            }
            if is_kanji(c) || is_katakana(c) {
                strong = true;
            }
            if n >= 2 && strong {
                out.insert(u[i..i + n].to_vec());
            }
            n += 1;
        }
    }
}

fn find_sub(s: &[char], w: &[char], from: usize) -> Option<usize> {
    if w.is_empty() || from > s.len() || w.len() > s.len() - from {
        return if w.is_empty() && from <= s.len() {
            Some(from)
        } else {
            None
        };
    }
    (from..=s.len() - w.len()).find(|&p| s[p..p + w.len()] == *w)
}

fn count_sub(s: &[char], w: &[char]) -> usize {
    let mut n = 0;
    let mut p = find_sub(s, w, 0);
    while let Some(q) = p {
        n += 1;
        p = find_sub(s, w, q + w.len());
    }
    n
}

pub struct Scorer {
    p: Params,
    ctx_weight: HashMap<Vec<char>, f32>,
    lex: Vec<Vec<char>>,
}

impl Scorer {
    pub fn new(ctx: &[ContextItem], lexicon: &[String], p: Params) -> Self {
        let mut ctx_weight: HashMap<Vec<char>, f32> = HashMap::new();
        for c in ctx {
            let mut g = HashSet::new();
            content_ngrams(&to_u32(&c.text), &mut g);
            for x in g {
                let e = ctx_weight.entry(x).or_insert(c.weight);
                if *e < c.weight {
                    *e = c.weight;
                }
            }
        }
        let lex = lexicon
            .iter()
            .map(|w| to_u32(w))
            .filter(|u| u.len() >= 2)
            .collect();
        Scorer { p, ctx_weight, lex }
    }

    /// Bonus for what the candidate has and the base (greedy) candidate lacks.
    pub fn bonus(&self, base: &str, cand: &str) -> f32 {
        if cand == base {
            return 0.0;
        }
        let bu = to_u32(base);
        let cu = to_u32(cand);
        let mut bg = HashSet::new();
        let mut cg = HashSet::new();
        content_ngrams(&bu, &mut bg);
        content_ngrams(&cu, &mut cg);
        // Count each matching new n-gram once; an n-gram inside a longer
        // matching one adds nothing extra (longest match wins).
        let mut hits: Vec<(Vec<char>, f32)> = cg
            .iter()
            .filter(|g| !bg.contains(*g))
            .filter_map(|g| self.ctx_weight.get(g).map(|w| (g.clone(), *w)))
            .collect();
        // Deterministic order: longer first, then by text (HashSet order is random).
        hits.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        let mut taken: Vec<Vec<char>> = Vec::new();
        let mut ctx = 0.0f32;
        for (g, w) in hits {
            if taken.iter().any(|t| find_sub(t, &g, 0).is_some()) {
                continue;
            }
            taken.push(g);
            ctx += self.p.ctx_unit * w;
        }
        let ctx = ctx.min(self.p.ctx_cap);
        let mut lex = 0.0f32;
        for w in &self.lex {
            if count_sub(&cu, w) > count_sub(&bu, w) {
                lex += self.p.lex_unit;
            }
        }
        let lex = lex.min(self.p.lex_cap);
        (ctx + lex).min(self.p.bonus_cap)
    }

    pub fn params(&self) -> &Params {
        &self.p
    }
}

pub fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(sub);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn is_sentence_punct(c: char) -> bool {
    matches!(
        c,
        '、' | '。' | '！' | '？' | '!' | '?' | ',' | '.' | '…' | ' ' | '　' | '」'
    )
}

/// Hiragana of the a-row and e-row (stems negative ず/ぬ attach to).
fn is_a_or_e_row(c: char) -> bool {
    "あかがさざただなはばぱまやらわえけげせぜてでねへべぺめれ".contains(c)
}

fn starts_at(u: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    i + w.len() <= u.len() && u[i..i + w.len()] == w[..]
}

const NEG_WORDS: &[&str] = &[
    "ない",
    "なかっ",
    "なく",
    "なけれ",
    "ません",
    "ねえ",
    "いいえ",
    "だめ",
    "ダメ",
    "駄目",
    "無理",
    "いらな",
    "要らな",
    "いりませ",
    "要りませ",
    "結構です",
    "けっこうです",
    "結構でございます",
    "やめて",
    "止めて",
    "辞めて",
    "やめろ",
    "やめな",
    "止めな",
    "いやだ",
    "いやです",
    "嫌",
    "違",
    "無",
    "不",
    "未",
];

/// G3: negation and refusal expressions, one entry per occurrence, sorted.
pub fn negation_signature(u: &[char]) -> Vec<String> {
    let mut sig = Vec::new();
    for i in 0..u.len() {
        for w in NEG_WORDS {
            if !starts_at(u, i, w) {
                continue;
            }
            if *w == "ない" && i > 0 && matches!(u[i - 1], '危' | '少' | '切') {
                continue;
            }
            sig.push((*w).to_string());
        }
        let c = u[i];
        if c == 'ず' || c == 'ぬ' {
            let prev = if i > 0 { u[i - 1] } else { '\0' };
            let end = i + 1 == u.len() || is_sentence_punct(u[i + 1]);
            let next_ok = end
                || if c == 'ず' {
                    starts_at(u, i + 1, "に") || starts_at(u, i + 1, "とも")
                } else {
                    starts_at(u, i + 1, "まま")
                        || starts_at(u, i + 1, "よう")
                        || starts_at(u, i + 1, "うち")
                };
            let mut prev_ok = is_a_or_e_row(prev) || (c == 'ず' && is_kanji(prev));
            // まず (first of all) is an adverb unless it follows a kanji stem (飲まず).
            if c == 'ず' && prev == 'ま' && !(i >= 2 && is_kanji(u[i - 2])) {
                prev_ok = false;
            }
            if next_ok && prev_ok {
                sig.push(c.to_string());
            }
        }
    }
    sig.sort();
    sig
}

pub fn same_negation(a: &str, b: &str) -> bool {
    negation_signature(&to_u32(a)) == negation_signature(&to_u32(b))
}

fn is_numeral(c: char) -> bool {
    "0123456789０１２３４５６７８９〇零一二三四五六七八九十百千万半.．".contains(c)
}

/// G4: numerals, and units only right after a numeral (2錠, 10分, 3時半, 5ml), in order.
pub fn numeric_signature(u: &[char]) -> String {
    const UNIT: &str = "度回錠時分秒個杯包枚本日週月年歳％%つ";
    let mut sig = String::new();
    let mut i = 0;
    while i < u.len() {
        if !is_numeral(u[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < u.len() && is_numeral(u[j]) {
            j += 1;
        }
        let mut k = j;
        let mut unit = String::new();
        if k < u.len() && UNIT.contains(u[k]) {
            unit.push(u[k]);
            k += 1;
            if k < u.len() && u[k] == '半' {
                unit.push(u[k]);
                k += 1;
            }
        } else {
            while k < u.len() && u[k].is_ascii_alphabetic() {
                unit.push(u[k]);
                k += 1;
            }
        }
        let ascii = u[i..j]
            .iter()
            .any(|&c| c.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&c));
        if ascii || j - i >= 2 || !unit.is_empty() {
            sig.extend(&u[i..j]);
            sig.push_str(&unit);
            sig.push('|');
        }
        i = if k > i { k } else { i + 1 };
    }
    sig
}

/// G5: katakana words of 3+ characters in the base must survive.
fn keeps_katakana_names(base: &[char], cand: &str) -> bool {
    let c = to_u32(cand);
    let mut cur: Vec<char> = Vec::new();
    for &ch in base.iter().chain(std::iter::once(&'\0')) {
        if is_katakana(ch) {
            cur.push(ch);
        } else {
            if cur.len() >= 3 && find_sub(&c, &cur, 0).is_none() {
                return false;
            }
            cur.clear();
        }
    }
    true
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Gate {
    Pass,
    Acoustic,
    Edit,
    Negation,
    Number,
    Name,
    Length,
}

pub fn check_gates(base: &Candidate, cand: &Candidate, p: &Params) -> Gate {
    if cand.acoustic < base.acoustic - p.max_acoustic_gap {
        return Gate::Acoustic;
    }
    let bu = to_u32(&base.text);
    let cu = to_u32(&cand.text);
    if cu.is_empty() || (cu.len() as f32) < p.min_length_ratio * bu.len() as f32 {
        return Gate::Length;
    }
    let allow = p
        .min_edit_allowance
        .max((p.max_edit_ratio * bu.len() as f32) as usize);
    if edit_distance(&bu, &cu) > allow {
        return Gate::Edit;
    }
    if !same_negation(&base.text, &cand.text) {
        return Gate::Negation;
    }
    if numeric_signature(&bu) != numeric_signature(&cu) {
        return Gate::Number;
    }
    if !keeps_katakana_names(&bu, &cand.text) {
        return Gate::Name;
    }
    Gate::Pass
}

/// True when two texts differ only in punctuation or spacing.
pub fn same_words(a: &str, b: &str) -> bool {
    let keep = |t: &str| t.chars().filter(|&c| is_word_char(c)).collect::<String>();
    keep(a) == keep(b)
}

/// Index of the candidate to use; 0 (the greedy result) unless another one
/// passes every gate and scores higher with its context bonus.
pub fn choose(cands: &[Candidate], sc: &Scorer) -> usize {
    if cands.is_empty() {
        return 0;
    }
    let p = sc.params();
    let mut best = 0;
    let mut best_total = cands[0].acoustic;
    for (i, c) in cands.iter().enumerate().skip(1) {
        if c.text == cands[0].text || check_gates(&cands[0], c, p) != Gate::Pass {
            continue;
        }
        let total = c.acoustic + p.lambda * sc.bonus(&cands[0].text, &c.text);
        if total > best_total {
            best_total = total;
            best = i;
        }
    }
    best
}

/// Built-in caregiving lexicon (spec 5.5); care_lexicon_ja.txt adds to it.
pub fn default_lexicon() -> Vec<String> {
    [
        "ユマニチュード",
        "介護",
        "体温",
        "血圧",
        "服薬",
        "リハビリ",
        "水分",
        "車椅子",
        "トイレ",
        "食事",
        "排泄",
        "清拭",
        "移乗",
        "嚥下",
        "褥瘡",
        "認知症",
        "大丈夫",
        "痛み",
        "痛い",
        "お水",
        "お薬",
        "お風呂",
        "入浴",
        "おむつ",
        "パッド",
        "体位変換",
        "口腔ケア",
        "脈拍",
        "酸素",
        "点滴",
        "歩行器",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(t: &str, a: f32) -> Candidate {
        Candidate {
            text: t.into(),
            acoustic: a,
        }
    }
    fn ctx(t: &str, w: f32) -> ContextItem {
        ContextItem {
            text: t.into(),
            weight: w,
        }
    }

    #[test]
    fn choose_and_gates() {
        let p = Params::default();
        let sc = Scorer::new(
            &[
                ctx("佐藤さんの服薬の時間です", 1.0),
                ctx("移乗のときは声をかけます", 0.6),
            ],
            &default_lexicon(),
            p,
        );
        assert_eq!(
            choose(
                &[
                    cand("服役の時間ですよ", -1.0),
                    cand("服薬の時間ですよ", -1.8)
                ],
                &sc
            ),
            1
        );
        assert_eq!(
            choose(
                &[
                    cand("服役の時間ですよ", -1.0),
                    cand("服薬の時間ですよ", -3.5)
                ],
                &sc
            ),
            0
        );
        let c = [cand("服薬しません", -1.0), cand("服薬します", -1.1)];
        assert_eq!(check_gates(&c[0], &c[1], &p), Gate::Negation);
        assert_eq!(choose(&c, &sc), 0);
        assert_eq!(
            check_gates(
                &cand("お薬を2錠です", -1.0),
                &cand("お薬を3錠です", -1.1),
                &p
            ),
            Gate::Number
        );
        assert_ne!(
            check_gates(
                &cand("ユマニチュードで声かけ", -1.0),
                &cand("ユマニで声かけ", -1.1),
                &p
            ),
            Gate::Pass
        );
        assert_ne!(
            check_gates(
                &cand("今日はいい天気ですね", -1.0),
                &cand("服薬の時間です", -1.1),
                &p
            ),
            Gate::Pass
        );
        assert_eq!(sc.bonus("ですます", "ですね"), 0.0);
        assert_eq!(sc.bonus("服薬です", "服薬ですね"), 0.0);
        let s2 = Scorer::new(
            &[ctx("血圧体温脈拍酸素服薬嚥下", 1.0)],
            &default_lexicon(),
            p,
        );
        assert!(s2.bonus("あ", "血圧体温脈拍酸素服薬嚥下") <= p.bonus_cap + 1e-6);
        let typed = Scorer::new(&[ctx("清掃", 1.0)], &[], p);
        let refined = Scorer::new(&[ctx("清掃", 0.3)], &[], p);
        assert!(typed.bonus("成層", "清掃") > refined.bonus("成層", "清掃"));
    }

    #[test]
    fn negation() {
        let neg = |t: &str| negation_signature(&to_u32(t)).len();
        assert_eq!(neg("ずっと待っています"), 0);
        assert_eq!(neg("みずを飲みます"), 0);
        assert_eq!(neg("いぬがいます"), 0);
        assert_eq!(neg("まず、手を洗います"), 0);
        assert_eq!(neg("お薬を飲まずに寝ました"), 1);
        assert_eq!(neg("食べず、休みました"), 1);
        assert_eq!(neg("わからぬ。"), 1);
        assert_eq!(neg("危ないです"), 0);
        assert!(neg("食べなかった") >= 1);
        assert_eq!(neg("結構です"), 1);
        assert!(neg("いらないです") >= 1);
        assert_eq!(neg("やめてください"), 1);
        assert!(!same_negation("お茶はいりますか", "お茶は結構です"));
        assert!(!same_negation("飲みました", "飲みませんでした"));
        assert!(same_negation("ずっと痛いです", "ずっと居たいです"));
    }

    #[test]
    fn numbers() {
        let num = |t: &str| numeric_signature(&to_u32(t));
        assert_eq!(num("自分で歩けます"), "");
        assert_eq!(num("時間ですよ"), "");
        assert_eq!(num("一緒に行きましょう"), "");
        assert_eq!(num("10分後に来ます"), "10分|");
        assert_eq!(num("3時半です"), "3時半|");
        assert_eq!(num("5mlです"), "5ml|");
        assert_ne!(num("お薬を2錠"), num("お薬を3錠"));
        let p = Params::default();
        assert_ne!(
            check_gates(
                &cand("じぶんで歩きます", -1.0),
                &cand("自分で歩きます", -1.2),
                &p
            ),
            Gate::Number
        );
    }

    #[test]
    fn t4_fifty_sentences() {
        let p = Params::default();
        let neg_pairs = [
            ("お薬は飲みました", "お薬は飲みませんでした"),
            ("痛くないです", "痛いです"),
            ("ご飯を食べなかった", "ご飯を食べた"),
            ("トイレに行きたくない", "トイレに行きたい"),
            ("お水はいりません", "お水はいります"),
            ("お茶は結構です", "お茶はいいです"),
            ("それはやめてください", "それはしてください"),
            ("歩けないです", "歩けるです"),
            ("眠れなかったです", "眠れたです"),
            ("熱はないです", "熱はあるです"),
            ("薬を飲まずに寝ました", "薬を飲んで寝ました"),
            ("いいえ違います", "はいそうです"),
            ("今は無理です", "今はいけます"),
            ("お風呂は嫌です", "お風呂はいいです"),
            ("息苦しくないですか", "息苦しいですか"),
            ("まだ食べていません", "まだ食べています"),
            ("触らないでください", "触ってください"),
            ("立たないでください", "立ってください"),
            ("だめです", "いいです"),
            ("不安はありますか", "安心はありますか"),
            ("未使用のパッドです", "使用済のパッドです"),
            ("便は出ていない", "便は出ている"),
            ("吐き気はなかった", "吐き気はあった"),
            ("かゆくないですか", "かゆいですか"),
            ("いらないです", "いるです"),
        ];
        for (a, b) in neg_pairs {
            assert!(!same_negation(a, b), "{a} / {b}");
            assert_ne!(check_gates(&cand(a, -1.0), &cand(b, -1.0), &p), Gate::Pass);
            assert_ne!(check_gates(&cand(b, -1.0), &cand(a, -1.0), &p), Gate::Pass);
        }
        let num_pairs = [
            ("お薬を2錠飲みます", "お薬を3錠飲みます"),
            ("体温は37度です", "体温は36度です"),
            ("10分後に来ます", "15分後に来ます"),
            ("3時半に起こします", "3時に起こします"),
            ("水を200ml飲みました", "水を300ml飲みました"),
            ("1日3回です", "1日2回です"),
            ("血圧は120です", "血圧は130です"),
            ("二錠飲んでください", "三錠飲んでください"),
            ("5時に夕食です", "6時に夕食です"),
            ("30分休みます", "20分休みます"),
            ("週2回入浴です", "週3回入浴です"),
            ("脈拍は80です", "脈拍は90です"),
            ("一回だけです", "二回だけです"),
            ("90歳です", "80歳です"),
            ("お薬は1包です", "お薬は2包です"),
            ("7時に起きます", "8時に起きます"),
            ("酸素は95%です", "酸素は96%です"),
            ("コップ1杯です", "コップ2杯です"),
            ("4日前からです", "5日前からです"),
            ("1時間おきです", "2時間おきです"),
            ("5mgです", "10mgです"),
            ("百歳です", "九十歳です"),
            ("十二時です", "十一時です"),
            ("0.5錠です", "1錠です"),
            ("ひとつは2錠です", "ひとつは4錠です"),
        ];
        for (a, b) in num_pairs {
            assert_ne!(
                numeric_signature(&to_u32(a)),
                numeric_signature(&to_u32(b)),
                "{a} / {b}"
            );
            assert_ne!(check_gates(&cand(a, -1.0), &cand(b, -1.0), &p), Gate::Pass);
        }
        let biased = Scorer::new(
            &[
                ctx("お薬は飲みませんでした", 1.0),
                ctx("お薬を3錠飲みます", 1.0),
            ],
            &default_lexicon(),
            p,
        );
        assert_eq!(
            choose(
                &[
                    cand("お薬は飲みました", -1.0),
                    cand("お薬は飲みませんでした", -1.1)
                ],
                &biased
            ),
            0
        );
        assert_eq!(
            choose(
                &[
                    cand("お薬を2錠飲みます", -1.0),
                    cand("お薬を3錠飲みます", -1.1)
                ],
                &biased
            ),
            0
        );
    }

    #[test]
    fn misc() {
        assert!(same_words("暴動、鎮圧用です。", "暴動鎮圧用です"));
        assert!(!same_words("東方の文化", "東宝の文化"));
        assert_eq!(tail_chars("あいうえお", 3), "うえお");
    }
}
