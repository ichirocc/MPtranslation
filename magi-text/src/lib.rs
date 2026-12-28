//! The text rules shared by the phone app (MagiTranslator, through rtranslator-native) and the
//! Windows version (MPtranslation core-rs): what is rewritten before and after the translation
//! model, the glossary hints, the number and negation checks. They began as a copy of the app's
//! Java (`app/src/main/java/nie/translator/rtranslator/jane`); `src/rules/*.tsv` are still written
//! from it by `tools/android/sync_rules.sh` until the Java is gone. One rule, one place.
pub mod alternatives;
pub mod check;
pub mod glossary;
pub mod neg_request;
pub mod phrases;
pub mod post;
pub mod prep;
pub mod replace;
pub mod retry;
pub mod rewrite;
pub mod script;
pub mod text_util;
pub mod word_table;
