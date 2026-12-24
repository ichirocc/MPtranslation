//! JaNormalizer.MODERN, from `rules/tables.tsv` (written from the Java source by
//! tools/android/sync_rules.sh): older and literary forms, Shinshu dialect, slang,
//! onomatopoeia, idioms, hiragana care words and spoken contractions, each with its one
//! modern reading (for the model only).
use crate::rewrite::tables;
use std::sync::LazyLock;

pub(super) static MODERN: LazyLock<Vec<(&'static str, &'static str)>> =
    LazyLock::new(|| tables::pairs("JaNormalizer.MODERN"));
