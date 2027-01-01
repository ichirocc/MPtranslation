//! MagiTranslator core (Rust): offline speech recognition and translation
//! behind the C ABI declared in core/include/magi_core.h.
//!
//! Every exported function catches panics: none may unwind into the host
//! process. The runtime is created on first use and never destroyed, so no
//! destructor runs at process exit while worker threads may still exist;
//! `magi_shutdown` is the way to stop.

// the text rules live in MagiTranslator magi-text, shared with the phone app
pub use magi_text::{
    alternatives, check, glossary, neg_request, photo, phrases, post, prep, replace, retry,
    rewrite, script, text_util, word_table,
};
pub mod asr;
pub mod bench;
pub mod capture;
pub mod cut_denial;
pub mod denoise;
pub mod drafts;
pub mod fbank;
pub mod hum;
pub mod kaldi;
pub mod latin_case;
mod list_items;
// a line of the phrase book said with a name: the phone app's own file, private in its crate
#[path = "../../magi-text/src/plamo/named.rs"]
mod named;
pub mod nepali;
pub mod nn;
pub mod plamo;
pub mod platform;
pub mod ready;
pub mod refine;
pub mod ring;
pub mod room;
pub mod runtime;
pub mod sentence_end;
pub mod speaker;
pub mod team;
pub mod terms;
pub mod timing;
pub mod translator;
pub mod vad;
pub mod vietnamese;
pub mod voice;

use runtime::{
    AlternativeCb, AsrCb, Config, DraftCb, PartialCb, RefinedCb, Runtime, StatusCb, TransCb,
    ValidateCb,
};
use std::ffi::{c_char, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

#[repr(C)]
pub struct MagiConfig {
    pub struct_size: i32,
    pub plamo_model_path: *const c_char,
    pub lora_path: *const c_char,
    pub parakeet_enc_path: *const c_char,
    pub parakeet_dec_path: *const c_char,
    pub parakeet_vocab_path: *const c_char,
    pub nepali_path: *const c_char,
    /// folder of VietASR's four files; NULL or empty = none
    pub vietnamese_path: *const c_char,
    pub whisper_enc_path: *const c_char,
    pub whisper_dec_path: *const c_char,
    pub whisper_vocab_path: *const c_char,
    pub max_threads: i32,
    pub max_utterance_ms: i32,
    pub vad_silence_ms: i32,
}

fn rt() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(Runtime::new)
}

/// What waits for recognition and translation (for the app's log).
pub fn waiting() -> runtime::Waiting {
    rt().waiting()
}

/// The steps of one translation in milliseconds, as JSON without anybody's words (for the log).
pub fn take_times(id: i64) -> Option<String> {
    rt().take_times(id)
}

/// Hears a recording (16 kHz mono) as if it were spoken into the microphone, for measurements.
pub fn replay(pcm: Vec<f32>, source: &str, target: &str) -> bool {
    rt().replay(pcm, source, target)
}

fn guarded<R>(on_error: R, f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(on_error)
}

/// UTF-8 text from C; malformed bytes are dropped, NULL is empty.
unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    text_util::strip_invalid_utf8(CStr::from_ptr(p).to_bytes())
}

/// Like `text`, with a default for NULL.
unsafe fn text_or(p: *const c_char, default: &str) -> String {
    if p.is_null() {
        default.to_string()
    } else {
        text(p)
    }
}

/// # Safety
/// `config` must be NULL or point to a valid magi_config_t with NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn magi_init(config: *const MagiConfig) -> i32 {
    guarded(-1, || {
        if config.is_null() {
            return -1;
        }
        let c = &*config;
        if c.struct_size != std::mem::size_of::<MagiConfig>() as i32 {
            return -1;
        }
        let cfg = Config {
            plamo_model_path: text(c.plamo_model_path),
            lora_path: text(c.lora_path),
            parakeet_enc_path: text(c.parakeet_enc_path),
            parakeet_dec_path: text(c.parakeet_dec_path),
            parakeet_vocab_path: text(c.parakeet_vocab_path),
            nepali_path: text(c.nepali_path),
            vietnamese_path: text(c.vietnamese_path),
            whisper_enc_path: text(c.whisper_enc_path),
            whisper_dec_path: text(c.whisper_dec_path),
            whisper_vocab_path: text(c.whisper_vocab_path),
            max_threads: c.max_threads,
            max_utterance_ms: c.max_utterance_ms,
            vad_silence_ms: c.vad_silence_ms,
        };
        if rt().init(cfg) {
            0
        } else {
            -1
        }
    })
}

#[no_mangle]
pub extern "C" fn magi_has_nepali() -> i32 {
    guarded(0, || rt().has_nepali() as i32)
}

#[no_mangle]
pub extern "C" fn magi_has_vietnamese() -> i32 {
    guarded(0, || rt().has_vietnamese() as i32)
}

#[no_mangle]
pub extern "C" fn magi_has_whisper() -> i32 {
    guarded(0, || rt().has_whisper() as i32)
}

#[no_mangle]
pub extern "C" fn magi_has_lora_error() -> i32 {
    guarded(0, || rt().has_lora_error() as i32)
}

#[no_mangle]
pub extern "C" fn magi_has_whisper_unsupported() -> i32 {
    guarded(0, || rt().has_whisper_unsupported() as i32)
}

#[no_mangle]
pub extern "C" fn magi_set_callbacks(
    on_asr: AsrCb,
    on_trans: TransCb,
    on_status: StatusCb,
    user_data: *mut c_void,
) {
    guarded((), || {
        rt().set_callbacks(on_asr, on_trans, on_status, user_data)
    })
}

#[no_mangle]
pub extern "C" fn magi_set_partial_callback(on_partial: PartialCb) {
    guarded((), || rt().set_partial_callback(on_partial))
}

/// Other wordings of a translation (AlternativeCb in runtime.rs), looked for by
/// `magi_find_alternatives`.
#[no_mangle]
pub extern "C" fn magi_set_alternative_callback(on_found: AlternativeCb) {
    guarded((), || rt().set_alternative_callback(on_found))
}

/// Looks for other wordings of the translation `shown` of a short text between Japanese and
/// Nepali or Vietnamese, while nothing else is translated or recognised. The id the results
/// come with, or 0 when they cannot be looked for. A search before it is given up.
///
/// # Safety
/// NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn magi_find_alternatives(
    text_utf8: *const c_char,
    source_lang: *const c_char,
    target_lang: *const c_char,
    shown_utf8: *const c_char,
) -> i64 {
    guarded(0, || {
        if text_utf8.is_null() || shown_utf8.is_null() {
            return 0;
        }
        rt().find_alternatives(
            &text(text_utf8),
            &text_or(source_lang, "ja"),
            &text_or(target_lang, "ne"),
            &text(shown_utf8),
        )
    })
}

/// Translates a short text once more with `chosen_utf8` for its word `word_utf8`. The result
/// comes as those of `magi_find_alternatives`, with state 3 when it may say something else;
/// 0 when it cannot be done.
///
/// # Safety
/// NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn magi_write_with_word(
    text_utf8: *const c_char,
    source_lang: *const c_char,
    target_lang: *const c_char,
    word_utf8: *const c_char,
    chosen_utf8: *const c_char,
) -> i64 {
    guarded(0, || {
        if text_utf8.is_null() || word_utf8.is_null() || chosen_utf8.is_null() {
            return 0;
        }
        rt().write_with_word(
            &text(text_utf8),
            &text_or(source_lang, "ja"),
            &text_or(target_lang, "ne"),
            &text(word_utf8),
            &text(chosen_utf8),
        )
    })
}

/// Puts a translation back into the language it was made from, for the user to compare. The
/// result comes as those of `magi_find_alternatives` (state 0, then 1; 2 when it was cut off);
/// 0 when it cannot be done.
///
/// # Safety
/// NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn magi_translate_back(
    shown_utf8: *const c_char,
    shown_lang: *const c_char,
    original_lang: *const c_char,
) -> i64 {
    guarded(0, || {
        if shown_utf8.is_null() || shown_lang.is_null() || original_lang.is_null() {
            return 0;
        }
        rt().translate_back(&text(shown_utf8), &text(shown_lang), &text(original_lang))
    })
}

/// Gives up the search for other wordings.
#[no_mangle]
pub extern "C" fn magi_stop_alternatives() {
    guarded((), || rt().stop_alternatives())
}

/// Translations in progress (DraftCb in runtime.rs): the first translation's text
/// while the model writes it; the finished one (the translation callback)
/// replaces it. NULL turns drafts off.
#[no_mangle]
pub extern "C" fn magi_set_draft_callback(on_draft: DraftCb) {
    guarded((), || rt().set_draft_callback(on_draft))
}

#[no_mangle]
pub extern "C" fn magi_set_ja_refine_enabled(enabled: i32) {
    guarded((), || rt().set_ja_refine_enabled(enabled != 0))
}

#[no_mangle]
pub extern "C" fn magi_set_validate_callback(on_validate: ValidateCb) {
    guarded((), || rt().set_validate_callback(on_validate))
}

#[no_mangle]
pub extern "C" fn magi_set_refined_callback(on_refined: RefinedCb) {
    guarded((), || rt().set_refined_callback(on_refined))
}

/// # Safety
/// `text_utf8` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn magi_add_ja_context(text_utf8: *const c_char, source: i32) {
    guarded((), || rt().add_ja_context(&text(text_utf8), source))
}

/// # Safety
/// `path_utf8` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn magi_load_care_lexicon(path_utf8: *const c_char) -> i32 {
    guarded(-1, || rt().load_care_lexicon(&text(path_utf8)))
}

/// The folder of the user's own words, read beside the files next to the models (see
/// magi_core.h). Read again at once when the engine runs; blocks until a translation in
/// progress is done.
///
/// # Safety
/// `dir_utf8` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn magi_load_words(dir_utf8: *const c_char) -> i32 {
    guarded(-1, || rt().load_words(&text(dir_utf8)) as i32 - 1)
}

/// Whether the tone of the Nepali or Vietnamese (है, nhé, words to a close person) is carried
/// into the Japanese, on at first; counts from the next sentence.
#[no_mangle]
pub extern "C" fn magi_set_ja_tone(on: i32) {
    guarded((), || rt().set_ja_tone(on != 0))
}

/// Whether the user's word table (my_words.tsv) is used, on at first; counts from the next
/// magi_load_words or magi_init.
#[no_mangle]
pub extern "C" fn magi_use_word_table(on: i32) {
    guarded((), || rt().use_word_table(on != 0))
}

/// Whether the readings of the word table put right what was heard (off at first); counts from the next
/// magi_load_words or magi_init.
#[no_mangle]
pub extern "C" fn magi_use_words_by_sound(on: i32) {
    guarded((), || rt().use_words_by_sound(on != 0))
}

/// Whether loud noise is taken out before the Japanese recognition, in noisy places only (on at first).
#[no_mangle]
pub extern "C" fn magi_noise_reducer(on: i32) {
    guarded((), || rt().noise_reducer(on != 0))
}

/// Whether a Japanese recording ends at a short pause when the sentence is over (off at first); counts from the
/// next magi_start_listening.
#[no_mangle]
pub extern "C" fn magi_end_at_sentence(on: i32) {
    guarded((), || rt().end_at_sentence(on != 0))
}

/// The voice model (CAM++) that cuts a recording where another person begins to speak, so that each one's words are
/// an utterance of their own. NULL or empty (as at first): recordings stay whole.
///
/// # Safety
/// `path_utf8` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn magi_use_voice_model(path_utf8: *const c_char) {
    guarded((), || rt().use_voice_model(&text(path_utf8)))
}

/// Lets go of the speech models' files after magi_shutdown, so that they can be deleted.
/// Does nothing while the engine runs.
#[no_mangle]
pub extern "C" fn magi_unload_models() {
    guarded((), || rt().unload_models())
}

/// # Safety
/// Both arguments must be NULL or NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn magi_start_listening(
    source_lang: *const c_char,
    target_lang: *const c_char,
) -> i32 {
    guarded(-1, || {
        if rt().start_listening(&text_or(source_lang, "ja"), &text_or(target_lang, "ne")) {
            0
        } else {
            -1
        }
    })
}

#[no_mangle]
pub extern "C" fn magi_stop_listening() {
    guarded((), || rt().stop_listening())
}

/// # Safety
/// Every argument must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn magi_translate_text(
    text_utf8: *const c_char,
    source_lang: *const c_char,
    target_lang: *const c_char,
) -> i64 {
    guarded(-1, || {
        if text_utf8.is_null() {
            return -1;
        }
        rt().translate_text(
            &text(text_utf8),
            &text_or(source_lang, "ja"),
            &text_or(target_lang, "ne"),
            false,
        )
    })
}

/// `magi_translate_text` for a cell of a picture: without the conversation, and not part of it.
///
/// # Safety
/// As `magi_translate_text`.
#[no_mangle]
pub unsafe extern "C" fn magi_translate_cell(
    text_utf8: *const c_char,
    source_lang: *const c_char,
    target_lang: *const c_char,
) -> i64 {
    guarded(-1, || {
        if text_utf8.is_null() {
            return -1;
        }
        rt().translate_text(
            &text(text_utf8),
            &text_or(source_lang, "ja"),
            &text_or(target_lang, "ne"),
            true,
        )
    })
}

/// # Safety
/// `lora_path_utf8` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn magi_load_lora(lora_path_utf8: *const c_char) -> i32 {
    guarded(-1, || {
        if rt().load_lora(&text(lora_path_utf8)) {
            0
        } else {
            -1
        }
    })
}

#[no_mangle]
pub extern "C" fn magi_clear_history() -> i64 {
    guarded(0, || rt().clear_history())
}

#[no_mangle]
pub extern "C" fn magi_shutdown() {
    guarded((), || rt().shutdown())
}
