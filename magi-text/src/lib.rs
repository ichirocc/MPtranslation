//! The text rules shared by the phone app (MagiTranslator, through rtranslator-native) and the
//! Windows version (MPtranslation core-rs): what is rewritten before and after the translation
//! model, the glossary hints, the number and negation checks. They began as a copy of the app's
//! Java (`app/src/main/java/nie/translator/rtranslator/jane`); `src/rules/*.tsv` are still written
//! from it by `tools/sync_rules.sh` until the Java is gone. One rule, one place.
pub mod alternatives;
pub mod check;
mod given_phrases;
mod given_terms;
pub mod glossary;
pub mod heard;
mod in_use;
pub mod name_hints;
pub mod neg_request;
pub mod parity;
pub mod photo;
pub mod phrases;
pub mod plamo;
pub mod post;
pub mod prep;
pub mod quality;
pub mod replace;
pub mod retry;
pub mod rewrite;
pub mod script;
pub mod sentences;
pub mod text_util;
pub mod word_table;

pub use in_use::use_table;
