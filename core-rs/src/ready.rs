//! What the phrase book will answer for a sentence that still waits for the ones before it, shown
//! meanwhile as its draft (the Android app's jane.ReadyPhrase). The sentence's own turn gives the
//! final text and keeps the conversation in order.
use crate::phrases::{phrase_key, PhraseBook, ViPhrases};
use crate::post::ne_digits;
use crate::text_util;
use crate::word_table::WordTable;
use fancy_regex::Regex;
use std::sync::{Arc, LazyLock};

/// Questions of the kinds that decide what a short answer means (はい to "is it not painful?").
const ASKED: [&str; 4] = [
    "痛くないですか？",
    "手伝いましょうか？",
    "使ってもいいですか？",
    "お願いできますか？",
];
/// Shorter than this a sentence may mean what was said before it (the length `near` asks for).
const MIN_CHARS: usize = 7;

/// A short order says itself what it means (止めて, 離さないで, 看護師を呼んでください): not 見て or 食べて, which may
/// tell of something done.
static ORDER: LazyLock<Regex> = LazyLock::new(|| {
    let order = "^(?:.*(?:ないで|[てで](?:ください|下さい))|(?:今すぐ)?止めて|待って|離れて|逃げて|(?:救急車|看護師)を呼んで)[。！!]*$";
    Regex::new(order).unwrap()
});

/// The user's words and the phrase books, apart from the translator, which is busy.
#[derive(Default)]
pub struct Ready {
    pub(crate) phrases: Arc<PhraseBook>,
    pub(crate) vi_phrases: Arc<ViPhrases>,
    pub(crate) words: WordTable,
}

impl Ready {
    /// None when there is none, or when the sentence's turn could say something else.
    pub fn answer(&self, text: &str, src: &str, dst: &str) -> Option<String> {
        if src != "ja" {
            return None;
        }
        let said = text_util::sanitize_prompt_input(text);
        // a row of the user's table is answered as written there
        if said.contains('\n') || self.words.whole("ja", dst, &said).is_some() {
            return None;
        }
        let norm = crate::prep::normalize(&crate::prep::standard(&said));
        if (phrase_key(&norm).chars().count() < MIN_CHARS
            && !ORDER.is_match(&norm).unwrap_or(false))
            || ASKED.iter().any(|q| crate::prep::clarify(q, &norm) != norm)
        {
            return None;
        }
        let out = match dst {
            "ne" => crate::post::finish_ne(&self.phrases.lookup_ja_ne(&norm)?, &norm),
            "vi" => text_util::sanitize_care_output(&self.vi_phrases.lookup_ja_vi(&norm)?, dst),
            _ => return None,
        };
        let out = ne_digits::shown(dst, &out).into_owned();
        (!out.trim().is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Ready {
        Ready {
            phrases: PhraseBook::builtin(),
            vi_phrases: Arc::new(ViPhrases::builtin()),
            words: WordTable::default(),
        }
    }

    #[test]
    fn a_sentence_of_the_book_is_known_before_its_turn() {
        let r = ready();
        let ja = "鼻と口を覆い、隙間なくマスクを着けてください";
        let ne = PhraseBook::builtin().lookup_ja_ne(ja).unwrap();
        assert_eq!(r.answer(ja, "ja", "ne").as_deref(), Some(ne.as_str()));
        assert!(r.answer("えっと、駅はどこですか？", "ja", "vi").is_some());
    }

    #[test]
    fn a_short_order_does_not_wait() {
        let r = ready();
        for t in ["飲ませないで", "救急車を呼んで！", "離れて"] {
            for to in ["ne", "vi"] {
                assert!(r.answer(t, "ja", to).is_some(), "{t} {to}");
            }
        }
    }

    #[test]
    fn what_may_mean_something_else_waits() {
        let mut r = ready();
        for t in [
            "はい",
            "大丈夫です。",
            "結構です",
            "犬が木の上で本を読んでいました。",
        ] {
            assert_eq!(r.answer(t, "ja", "ne"), None, "{t}");
        }
        assert_eq!(r.answer("धन्यवाद।", "ne", "ja"), None);
        r.words = WordTable::parse(["鳥肌が立ちました\t\tX"]);
        let rows = r.words.whole("ja", "vi", "鳥肌が立ちました").is_some();
        assert_eq!(r.answer("鳥肌が立ちました", "ja", "vi").is_none(), rows);
    }
}
