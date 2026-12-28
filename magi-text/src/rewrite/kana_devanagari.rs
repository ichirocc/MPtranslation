//! KanaDevanagari: katakana names in Devanagari as Nepali usually spells Japanese names (タナカ -> तानाका);
//! the model translates a name word by word or leaves it out.
use std::collections::HashMap;
use std::sync::LazyLock;

const SYLLABLES: &[(&str, &str)] = &[
    ("ア", "अ"),
    ("イ", "इ"),
    ("ウ", "उ"),
    ("エ", "ए"),
    ("オ", "ओ"),
    ("カ", "का"),
    ("キ", "कि"),
    ("ク", "कु"),
    ("ケ", "के"),
    ("コ", "को"),
    ("ガ", "गा"),
    ("ギ", "गि"),
    ("グ", "गु"),
    ("ゲ", "गे"),
    ("ゴ", "गो"),
    ("サ", "सा"),
    ("シ", "शि"),
    ("ス", "सु"),
    ("セ", "से"),
    ("ソ", "सो"),
    ("ザ", "जा"),
    ("ジ", "जि"),
    ("ズ", "जु"),
    ("ゼ", "जे"),
    ("ゾ", "जो"),
    ("タ", "ता"),
    ("チ", "चि"),
    ("ツ", "त्सु"),
    ("テ", "ते"),
    ("ト", "तो"),
    ("ダ", "दा"),
    ("ヂ", "जि"),
    ("ヅ", "जु"),
    ("デ", "दे"),
    ("ド", "दो"),
    ("ナ", "ना"),
    ("ニ", "नि"),
    ("ヌ", "नु"),
    ("ネ", "ने"),
    ("ノ", "नो"),
    ("ハ", "हा"),
    ("ヒ", "हि"),
    ("フ", "फु"),
    ("ヘ", "हे"),
    ("ホ", "हो"),
    ("バ", "बा"),
    ("ビ", "बि"),
    ("ブ", "बु"),
    ("ベ", "बे"),
    ("ボ", "बो"),
    ("パ", "पा"),
    ("ピ", "पि"),
    ("プ", "पु"),
    ("ペ", "पे"),
    ("ポ", "पो"),
    ("マ", "मा"),
    ("ミ", "मि"),
    ("ム", "मु"),
    ("メ", "मे"),
    ("モ", "मो"),
    ("ヤ", "या"),
    ("ユ", "यु"),
    ("ヨ", "यो"),
    ("ラ", "रा"),
    ("リ", "रि"),
    ("ル", "रु"),
    ("レ", "रे"),
    ("ロ", "रो"),
    ("ワ", "वा"),
    ("ヲ", "वो"),
    ("ヴ", "भु"),
    ("キャ", "क्या"),
    ("キュ", "क्यु"),
    ("キョ", "क्यो"),
    ("ギャ", "ग्या"),
    ("ギュ", "ग्यु"),
    ("ギョ", "ग्यो"),
    ("シャ", "शा"),
    ("シュ", "शु"),
    ("ショ", "शो"),
    ("シェ", "शे"),
    ("ジャ", "जा"),
    ("ジュ", "जु"),
    ("ジョ", "जो"),
    ("ジェ", "जे"),
    ("チャ", "चा"),
    ("チュ", "चु"),
    ("チョ", "चो"),
    ("チェ", "चे"),
    ("ニャ", "न्या"),
    ("ニュ", "न्यु"),
    ("ニョ", "न्यो"),
    ("ヒャ", "ह्या"),
    ("ヒュ", "ह्यु"),
    ("ヒョ", "ह्यो"),
    ("ビャ", "ब्या"),
    ("ビュ", "ब्यु"),
    ("ビョ", "ब्यो"),
    ("ピャ", "प्या"),
    ("ピュ", "प्यु"),
    ("ピョ", "प्यो"),
    ("ミャ", "म्या"),
    ("ミュ", "म्यु"),
    ("ミョ", "म्यो"),
    ("リャ", "र्या"),
    ("リュ", "र्यु"),
    ("リョ", "र्यो"),
    ("ファ", "फा"),
    ("フィ", "फि"),
    ("フェ", "फे"),
    ("フォ", "फो"),
    ("ティ", "टि"),
    ("ディ", "डि"),
    ("トゥ", "टु"),
    ("ドゥ", "डु"),
    ("ウィ", "वि"),
    ("ウェ", "वे"),
    ("ウォ", "वो"),
    ("ウァ", "वा"),
    ("ヴァ", "भा"),
    ("ヴィ", "भि"),
    ("ヴェ", "भे"),
    ("ヴォ", "भो"),
    ("ヴュ", "भ्यु"),
    ("ツァ", "त्सा"),
    ("ツィ", "त्सि"),
    ("ツェ", "त्से"),
    ("ツォ", "त्सो"),
    ("クァ", "क्वा"),
    ("クィ", "क्वि"),
    ("クェ", "क्वे"),
    ("クォ", "क्वो"),
    ("グァ", "ग्वा"),
    ("テュ", "ट्यु"),
    ("デュ", "ड्यु"),
    ("フュ", "फ्यु"),
    ("シィ", "सि"),
    ("ジィ", "जि"),
    ("イェ", "ये"),
    ("キェ", "क्ये"),
    ("ギェ", "ग्ये"),
    ("ニェ", "न्ये"),
    ("チィ", "चि"),
    ("ァ", "अ"),
    ("ィ", "इ"),
    ("ゥ", "उ"),
    ("ェ", "ए"),
    ("ォ", "ओ"),
    ("ャ", "या"),
    ("ュ", "यु"),
    ("ョ", "यो"),
];

static SYLLABLE: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| SYLLABLES.iter().copied().collect());

/// "ー" after this sign or vowel
fn long(c: char) -> char {
    match c {
        'ि' => 'ी',
        'ु' => 'ू',
        'इ' => 'ई',
        'उ' => 'ऊ',
        'अ' => 'आ',
        c => c,
    }
}

/// None when the word has something that cannot be written so.
pub fn transliterate(kana: &str) -> Option<String> {
    let kana: Vec<char> = kana.chars().collect();
    let is = |i: usize, any_of: &str| kana.get(i).is_some_and(|&c| any_of.contains(c));
    let mut out: Vec<char> = Vec::new();
    let mut geminate = false;
    let mut i = 0;
    while i < kana.len() {
        match kana[i] {
            'ッ' => geminate = true,
            '・' => {
                // between two names: ラム・バハドゥル
                if out.last().is_some_and(|&c| c != ' ') {
                    out.push(' ');
                }
                geminate = false;
            }
            'ー' => {
                let last = out.last_mut()?;
                *last = long(*last);
            }
            'ン' => {
                // a virama only before a consonant: न्इ is no cluster, न्या is nya
                let before_consonant =
                    i + 1 < kana.len() && !is(i + 1, "アイウエオヤユヨワヲーァィゥェォャュョン");
                out.extend(if before_consonant { "न्" } else { "न" }.chars());
            }
            c => {
                let of = |len: usize| {
                    let s: String = kana.get(i..i + len)?.iter().collect();
                    SYLLABLE.get(s.as_str()).map(|s| (*s, len))
                };
                let (syllable, len) = of(2).or_else(|| of(1))?;
                // a long vowel: サトウ -> सातो, オオシマ -> ओशिमा, ユウキ -> यूकि; not イノウエ -> इनोउए
                if len == 1 && !geminate && !is(i + 1, "アイウエオ") {
                    match (c, out.last().copied()) {
                        ('ウ' | 'オ', Some('ो' | 'ओ')) => {
                            i += 1;
                            continue;
                        }
                        ('ウ', Some('ु')) => {
                            out.pop();
                            out.push('ू');
                            i += 1;
                            continue;
                        }
                        _ => {}
                    }
                }
                if geminate {
                    // ッタ -> त्ता
                    let first = syllable.chars().next().filter(|c| ('क'..='ह').contains(c));
                    out.extend(first.into_iter().flat_map(|c| [c, '्']));
                    geminate = false;
                }
                out.extend(syllable.chars());
                i += len;
                continue;
            }
        }
        i += 1;
    }
    (!out.is_empty()).then(|| out.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_as_the_app_spells_them() {
        for (kana, ne) in [
            ("タナカ", "तानाका"),
            ("サトウ", "सातो"),
            ("オオシマ", "ओशिमा"),
            ("ユウキ", "यूकि"),
            ("イノウエ", "इनोउए"),
            ("サット", "सात्तो"),
            ("ケンタ", "केन्ता"),
            ("ケンイチ", "केनइचि"),
            ("シンヤ", "शिनया"),
            ("ツァー", "त्सा"),
        ] {
            assert_eq!(transliterate(kana).as_deref(), Some(ne), "{kana}");
        }
        assert_eq!(transliterate("タナカ様"), None);
        assert_eq!(transliterate("ー"), None);
    }
}
