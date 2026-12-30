//! Care terms of Japanese speech put right after the recognition (更衣 written as
//! 行為, 臥床 as 画商): chosen by the sentence, by what the model believed in and
//! by the sounds that were said.
//!
//! The files sentence_repair, sound_reader, sound_repair, my_words and char_model are those of the Android app
//! (MagiTranslator, rtranslator-native/src, magi.496) with other paths: change them there first.
//! Their tables, core/data/asr_so*, were learnt from the encoder's output of
//! Parakeet_ja_v4 and need the CTC head. Measured again with its successor, Parakeet_ja_v5.

pub mod char_model;
mod my_words;
mod sentence_repair;
mod sound_reader;
#[allow(dead_code)] // the Android app also shows what was changed
mod sound_repair;

use crate::nn::zip::Zip;
// the words put right by the words beside them: the shared crate's, tables and all
pub use magi_text::heard;
pub use my_words::MyWords;
use sentence_repair::SentenceTerms;
use sound_repair::SoundTerms;
use std::collections::HashMap;

/// How usual a run of Japanese characters is: the statistics at the end of the table of care
/// terms, for the app to choose between letters that look alike in pictures.
pub fn usual_text() -> Option<char_model::CharModel> {
    let table = include_bytes!("../../../core/data/asr_sentence_terms.bin");
    let at = table.windows(5).position(|w| w == b"MJCM1")?;
    char_model::CharModel::read(&table[at..])
}

/// The vocabulary's pieces with their numbers, and the length of the longest in
/// UTF-16 units.
fn pieces(vocab: &[String]) -> (HashMap<&str, usize>, usize) {
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut longest = 1;
    for (i, v) in vocab.iter().enumerate() {
        if v.is_empty() || v.starts_with('<') {
            continue;
        }
        ids.entry(v.as_str()).or_insert(i);
        longest = longest.max(v.encode_utf16().count());
    }
    (ids, longest)
}

/// Longest match on the vocabulary's pieces, measured in UTF-16 units.
fn cut(text: &str, ids: &HashMap<&str, usize>, longest: usize) -> Option<Vec<usize>> {
    let u: Vec<u16> = text.encode_utf16().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < u.len() {
        let (id, l) = (1..=longest.min(u.len() - i)).rev().find_map(|l| {
            let s = String::from_utf16(&u[i..i + l]).ok()?;
            Some((*ids.get(s.as_str())?, l))
        })?;
        out.push(id);
        i += l;
    }
    Some(out)
}

/// Rows for `my_words` beside the user's readings, as on the phone: the user's words of up to three kanji that are family
/// names (only with a title or a given name after them), and the places of Nagano (only as a city, town or village).
pub fn table_names(words: impl Iterator<Item = String>) -> String {
    let kanji = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c) || c == '々';
    let mut out = String::new();
    for w in words {
        let w = w.trim();
        if (1..=3).contains(&w.chars().count()) && w.chars().all(kanji) {
            if let Some(r) = crate::rewrite::surnames::reading(w) {
                out += &format!("{w}\t{r}\ttitle\n");
            }
        }
    }
    let places = include_str!("../../../magi-text/src/rules/place_kanji.tsv");
    for l in places.lines().filter(|l| !l.starts_with('#')) {
        let mut c = l.split('\t');
        if let (Some(reading), Some(name)) = (c.next(), c.next()) {
            out += &format!("{name}\t{reading}\tplace\n");
        }
    }
    out
}

/// The user's words to be put right by their readings. `rows`: a word and its reading in kana a line, separated by a
/// tab. Everyday words stay as they are when they are written.
pub fn my_words(rows: &str, vocab: &[String]) -> MyWords {
    let guard = concat!(
        include_str!("../../../core/data/asr_sound_guard.txt"),
        "\n",
        include_str!("../../../core/data/asr_katakana_guard.txt")
    );
    MyWords::new(rows, guard, vocab)
}

pub struct CareTerms {
    /// the CTC head of the model: a row of weights for each output, and the biases
    weights: Vec<f32>,
    bias: Vec<f32>,
    terms: SoundTerms,
    choice: SentenceTerms,
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

impl CareTerms {
    /// With the CTC head in the model's archive; `d` numbers for each frame of
    /// the encoder's output.
    pub fn load(archive: &Zip, vocab: &[String], d: usize) -> Result<CareTerms, String> {
        let weights = floats(&archive.bytes("ctc_w.bin")?);
        let bias = floats(&archive.bytes("ctc_b.bin")?);
        if bias.len() != vocab.len() + 1 || weights.len() != bias.len() * d {
            return Err("the CTC head does not fit".into());
        }
        let table = include_bytes!("../../../core/data/asr_sentence_terms.bin");
        let choice = SentenceTerms::read(table).ok_or("damaged table of care terms")?;
        let terms = SoundTerms::new(
            include_str!("../../../core/data/asr_sound_terms.tsv"),
            include_str!("../../../core/data/asr_sound_guard.txt"),
            include_str!("../../../core/data/asr_sound_context.tsv"),
            vocab,
        );
        Ok(CareTerms {
            weights,
            bias,
            terms,
            choice,
        })
    }

    /// The log probabilities of the CTC head for every frame.
    fn believed(&self, enc: &[f32], threads: usize) -> Vec<f32> {
        let nv = self.bias.len();
        let d = self.weights.len() / nv;
        let len = enc.len() / d;
        let mut lp = vec![0f32; len * nv];
        let per = len.div_ceil(threads.max(1)).max(1);
        std::thread::scope(|s| {
            for (rows, enc) in lp.chunks_mut(per * nv).zip(enc.chunks(per * d)) {
                s.spawn(move || {
                    for (row, x) in rows.chunks_exact_mut(nv).zip(enc.chunks_exact(d)) {
                        for ((v, w), b) in row
                            .iter_mut()
                            .zip(self.weights.chunks_exact(d))
                            .zip(&self.bias)
                        {
                            *v = b + w.iter().zip(x).map(|(a, b)| a * b).sum::<f32>();
                        }
                        let top = row.iter().copied().fold(f32::MIN, f32::max);
                        let all = row.iter().map(|v| (v - top).exp()).sum::<f32>().ln() + top;
                        row.iter_mut().for_each(|v| *v -= all);
                    }
                });
            }
        });
        lp
    }

    /// The text of `written` (pieces of `vocab` and their frames) with the user's words (`mine`) and then its care
    /// terms put right, None when nothing changes. `enc`: the encoder's output; `keep`: words that stay when they are
    /// written, as those of `mine` do.
    pub fn repair(
        &self,
        enc: &[f32],
        written: &[(usize, usize)],
        vocab: &[String],
        mine: Option<&MyWords>,
        keep: &[String],
        threads: usize,
    ) -> Option<String> {
        let nv = self.bias.len();
        let d = self.weights.len() / nv;
        let len = enc.len() / d;
        let lp = self.believed(enc, threads);
        let mut text = SoundTerms::characters(written, vocab);
        let keep = || keep.iter().map(String::as_str);
        let changed = mine.is_some_and(|m| !m.repair(&lp, nv, len, &mut text, keep()).is_empty());
        let keep = keep().chain(mine.iter().flat_map(|m| m.words()));
        let (text, fixes) = self
            .choice
            .repair(&self.terms, &lp, nv, enc, d, len, &text, keep);
        (changed || !fixes.is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    /// a family name of the user's without a reading, no other word, and the places with their readings
    #[test]
    fn rows_of_the_tables() {
        let words = ["佐藤", "歩行器", "デイサービス"].map(String::from);
        let rows = super::table_names(words.into_iter());
        let name: Vec<&str> = rows.lines().filter(|l| l.ends_with("\ttitle")).collect();
        assert_eq!(name, ["佐藤\tサトウ\ttitle"]);
        assert!(rows.contains("箕輪\tミノワ\tplace\n"));
        let places = rows.lines().filter(|l| l.ends_with("\tplace"));
        assert!(places.count() > 100 && !rows.contains('#'));
    }
}
