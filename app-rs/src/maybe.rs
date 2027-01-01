//! Sentences of a picture that are one of the phrase book but for a few letters lost or read as letters of
//! their shape (magi_core::photo::phrases, as the Android app): the frame is marked with what may stand there.
//! The text itself is never changed: 利用者さんを一人にしないで is no misreading of a phrase that says 二人.
use crate::page::Page;
use magi_core::phrases::parse;
use std::sync::LazyLock;

/// The Japanese of the phrase books.
static BOOKS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let ne = [
        include_str!("../../magi-text/src/phrases/own.tsv"),
        include_str!("../../magi-text/src/phrases/builtin.tsv"),
    ];
    let ne = ne.iter().flat_map(|t| parse(t).entries);
    let ne = ne.filter(|e| !e.ne_to_ja_only).map(|e| e.source);
    let vi = include_str!("../../magi-text/src/phrases/builtin_ja_vi.tsv").lines();
    let vi = vi.filter(|l| !l.starts_with('#'));
    let vi = vi.filter_map(|l| Some(l.split_once('\t')?.0.to_string()));
    ne.chain(vi).collect()
});

/// Marks the frames; how many.
pub fn mark(page: &mut Page) -> usize {
    let units = |s: &str| s.encode_utf16().count();
    // a line for each frame
    let line = |t: &str| t.replace(['\n', '\r'], " ");
    let all: Vec<String> = page.frames.iter().map(|f| line(&f.text)).collect();
    let found = magi_core::photo::phrases::find(&all.join("\n"), BOOKS.iter().map(String::as_str));
    for c in &found {
        let mut end = 0;
        let of = all.iter().position(|t| {
            end += units(t) + 1;
            c.start < end
        });
        if let Some(f) = of.and_then(|i| page.frames.get_mut(i)) {
            f.doubt
                .push(format!("「{}」は「{}」？", c.shown_before, c.shown_after));
        }
    }
    found.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Frame;
    use crate::paste::Boxed;

    #[test]
    fn a_phrase_misread_by_a_letter_is_marked_and_stays() {
        let texts = [
            "本日の予定",
            "・足が床につかないときは足台を使つてください",
            "足が床につかないときは足台を使ってください",
            "足が床につくときは足台を使ってください",
            "体温 36.5",
        ];
        let frame = |t: &&str| Frame {
            text: t.to_string(),
            place: Boxed {
                text: String::new(),
                x: 0.0,
                y: 0.0,
                w: 9.0,
                h: 9.0,
            },
            parts: Vec::new(),
            cell: None,
            doubt: Vec::new(),
            clipped: false,
        };
        let mut page = Page {
            frames: texts.iter().map(frame).collect(),
            ..Page::default()
        };
        assert_eq!(mark(&mut page), 1);
        let marked: Vec<usize> = (0..5)
            .filter(|i| !page.frames[*i].doubt.is_empty())
            .collect();
        assert_eq!(marked, [1], "{:?}", page.doubts());
        assert!(page.doubts()[0].contains('っ'), "{:?}", page.doubts());
        assert_eq!(page.frames[1].text, texts[1]);
        // the whole phrase book read right: no marks
        let whole = BOOKS.iter().map(|t| frame(&t.as_str()));
        let mut page = Page {
            frames: whole.collect(),
            ..Page::default()
        };
        let t = std::time::Instant::now();
        assert_eq!(mark(&mut page), 0, "{:?}", page.doubts());
        eprintln!("{} frames {:?}", page.frames.len(), t.elapsed());
    }
}
