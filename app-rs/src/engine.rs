//! The bridge to magi_core: its callbacks run on the core's threads; they
//! copy the text, queue an Event and wake the UI thread. Nothing else is
//! shared between threads.
use crate::models::CorePaths;
use magi_core as core;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Mutex;

#[derive(Debug)]
pub enum Event {
    Partial {
        id: i64,
        text: String,
        lang: String,
        is_final: bool,
    },
    Asr {
        id: i64,
        text: String,
        lang: String,
        ms: f64,
    },
    Refined {
        id: i64,
        refined: String,
        original: String,
    },
    Trans {
        id: i64,
        src: String,
        tr: String,
        pair: String,
        ms: f64,
    },
    /// The first translation while it is written; `Trans` with the same id takes its place.
    TransDraft {
        id: i64,
        so_far: String,
    },
    /// Another wording of a translation and its Japanese; then, without texts, the end of the
    /// search (`over`) or that it was cut off.
    Alternative {
        id: i64,
        found: Option<(String, String)>,
        /// it seems to say what the sentence says
        kept: bool,
        over: bool,
    },
    Status(String),
    /// From the app's own worker threads.
    InitDone {
        rc: i32,
    },
    /// the text of a pasted picture, or why there is none
    PictureRead {
        key: u64,
        page: Result<crate::overlay::Seen, String>,
    },
    DownloadProgress(String),
    /// the reader for handwriting is there; the error is the line for the user
    HandReader(Result<(), String>),
    /// the voice model was downloaded, or why not
    VoiceModel(Result<(), String>),
    DownloadDone(Result<std::path::PathBuf, String>),
    /// the models fetched behind the conversation are there
    PartsDone(Result<(), String>),
    /// the models could not be fetched a minute ago
    TryModels,
    /// the downloaded models are deleted; the names of those that are still there
    ModelsDeleted(Vec<String>),
    /// the look for a new version that the user asked for has ended
    LookedForNew,
    /// once a minute, for what the app does by itself
    Minute,
    /// The size and the start of the SHA-256 of the LoRA in use.
    LoraMark {
        path: String,
        mark: String,
    },
    /// the LoRA the user gave the key of is there; the error is the line for the user
    CareDone(Result<std::path::PathBuf, String>),
    LoraDone {
        rc: i32,
        path: Option<String>,
    },
}

static QUEUE: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

/// `wake` is called (from any thread) after an event was queued.
pub fn set_waker(wake: Box<dyn Fn() + Send>) {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
}

pub fn post(e: Event) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back(e);
    if let Some(w) = WAKE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        w();
    }
}

/// Every queued event, oldest first (UI thread).
pub fn drain() -> Vec<Event> {
    QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain(..)
        .collect()
}

unsafe fn s(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

unsafe extern "C" fn on_asr(id: i64, t: *const c_char, l: *const c_char, ms: f64, _: *mut c_void) {
    let lang = s(l);
    post(Event::Asr {
        id,
        text: s(t),
        lang: if lang.is_empty() { "ja".into() } else { lang },
        ms,
    });
}
unsafe extern "C" fn on_partial(
    id: i64,
    t: *const c_char,
    l: *const c_char,
    fin: i32,
    _ms: f64,
    _: *mut c_void,
) {
    let lang = s(l);
    post(Event::Partial {
        id,
        text: s(t),
        lang: if lang.is_empty() { "ja".into() } else { lang },
        is_final: fin != 0,
    });
}
unsafe extern "C" fn on_refined(id: i64, r: *const c_char, o: *const c_char, _: *mut c_void) {
    post(Event::Refined {
        id,
        refined: s(r),
        original: s(o),
    });
}
unsafe extern "C" fn on_trans(
    id: i64,
    sp: *const c_char,
    tr: *const c_char,
    pair: *const c_char,
    ms: f64,
    _: *mut c_void,
) {
    post(Event::Trans {
        id,
        src: s(sp),
        tr: s(tr),
        pair: s(pair),
        ms,
    });
}
unsafe extern "C" fn on_draft(
    id: i64,
    _: *const c_char,
    so_far: *const c_char,
    _: *const c_char,
    _: *mut c_void,
) {
    post(Event::TransDraft {
        id,
        so_far: s(so_far),
    });
}
unsafe extern "C" fn on_alternative(
    id: i64,
    text: *const c_char,
    back: *const c_char,
    state: i32,
    _: *mut c_void,
) {
    post(Event::Alternative {
        id,
        found: matches!(state, 0 | 3).then(|| (s(text), s(back))),
        kept: state != 3,
        over: state == 1,
    });
}
unsafe extern "C" fn on_status(st: *const c_char, _: *mut c_void) {
    post(Event::Status(s(st)));
}

fn cs(t: &str) -> CString {
    CString::new(t.replace('\0', "")).unwrap_or_default()
}

/// The trials of the hearing that are on.
#[derive(Clone, Debug, Default)]
pub struct Hearing {
    /// a Japanese recording ends at a short pause when the sentence is over
    pub end_at_sentence: bool,
    /// the word table's readings put right what was heard
    pub words_by_sound: bool,
    /// the voice model that cuts a recording where another person begins to speak
    pub voices: Option<String>,
    /// loud noise taken out before the Japanese recognition (on at first, not a trial)
    pub noise_reducer: bool,
}

/// Takes the trials over: the words count from the next `load_words`, the others from the next recording.
pub fn set_hearing(h: &Hearing) {
    core::magi_noise_reducer(h.noise_reducer as i32);
    core::magi_end_at_sentence(h.end_at_sentence as i32);
    core::magi_use_words_by_sound(h.words_by_sound as i32);
    let voices = cs(h.voices.as_deref().unwrap_or_default());
    unsafe { core::magi_use_voice_model(voices.as_ptr()) };
}

/// Sets the callbacks and starts the engine (blocking: run it off the UI thread).
pub fn init(p: &CorePaths, refine: bool) -> i32 {
    core::magi_set_callbacks(
        Some(on_asr),
        Some(on_trans),
        Some(on_status),
        std::ptr::null_mut(),
    );
    core::magi_set_partial_callback(Some(on_partial));
    core::magi_set_refined_callback(Some(on_refined));
    core::magi_set_draft_callback(Some(on_draft));
    core::magi_set_alternative_callback(Some(on_alternative));
    // The translation checks run inside magi_core.
    core::magi_set_validate_callback(None);
    core::magi_set_ja_refine_enabled(refine as i32);
    load_words();
    let keep: Vec<Option<CString>> = vec![
        Some(cs(&p.plamo)),
        p.lora.as_deref().map(cs),
        Some(cs(&p.p_enc)),
        Some(cs(&p.p_dec)),
        Some(cs(&p.p_vocab)),
        p.nepali.as_deref().map(cs),
        p.w_enc.as_deref().map(cs),
        p.w_dec.as_deref().map(cs),
        p.w_vocab.as_deref().map(cs),
        p.vietnamese.as_deref().map(cs),
    ];
    let ptr = |i: usize| {
        keep[i]
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(std::ptr::null())
    };
    let cfg = core::MagiConfig {
        struct_size: std::mem::size_of::<core::MagiConfig>() as i32,
        plamo_model_path: ptr(0),
        lora_path: ptr(1),
        parakeet_enc_path: ptr(2),
        parakeet_dec_path: ptr(3),
        parakeet_vocab_path: ptr(4),
        nepali_path: ptr(5),
        vietnamese_path: ptr(9),
        whisper_enc_path: ptr(6),
        whisper_dec_path: ptr(7),
        whisper_vocab_path: ptr(8),
        max_threads: 0,
        max_utterance_ms: 12000,
        vad_silence_ms: 1000,
    };
    unsafe { core::magi_init(&cfg) }
}

/// Reads the user's own words again (blocking while a sentence is translated).
pub fn load_words() {
    let d = cs(&crate::words::dir().to_string_lossy());
    let table = crate::words::TABLE_ON.load(std::sync::atomic::Ordering::SeqCst);
    core::magi_use_word_table(table as i32);
    unsafe { core::magi_load_words(d.as_ptr()) };
}
/// Closes every model file, so that they can be deleted (blocking).
pub fn unload() {
    core::magi_shutdown();
    core::magi_unload_models();
}
pub fn shutdown() {
    core::magi_shutdown();
}
pub fn has_nepali() -> bool {
    core::magi_has_nepali() == 1
}
pub fn has_vietnamese() -> bool {
    core::magi_has_vietnamese() == 1
}
pub fn has_whisper() -> bool {
    core::magi_has_whisper() == 1
}
/// Whether the partner's language can be recognised with the models loaded.
pub fn hears(lang: &str) -> bool {
    has_whisper() || (lang == "ne" && has_nepali()) || (lang == "vi" && has_vietnamese())
}
pub fn has_whisper_unsupported() -> bool {
    core::magi_has_whisper_unsupported() == 1
}
/// The steps of translation `id` until now, for the log; asked once.
pub fn take_times(id: i64) -> Option<String> {
    core::take_times(id)
}
/// For the log: what waits after this one, and what was given up so far (recognition+translation).
pub fn waiting() -> String {
    let w = core::waiting();
    let given_up = match (w.asr_dropped, w.trans_dropped) {
        (0, 0) => String::new(),
        (a, t) => format!(", dropped {a}+{t}"),
    };
    format!("waiting {}+{}{given_up}", w.asr, w.trans)
}
pub fn has_lora_error() -> bool {
    core::magi_has_lora_error() == 1
}
pub fn set_tone(on: bool) {
    core::magi_set_ja_tone(on as i32);
}
pub fn set_refine(on: bool) {
    core::magi_set_ja_refine_enabled(on as i32);
}
/// 0 on success.
pub fn start_listening(src: &str, dst: &str) -> i32 {
    let (a, b) = (cs(src), cs(dst));
    unsafe { core::magi_start_listening(a.as_ptr(), b.as_ptr()) }
}
pub fn stop_listening() {
    core::magi_stop_listening();
}
/// The utterance id (> 0), or <= 0 when not accepted.
pub fn translate(text: &str, src: &str, dst: &str) -> i64 {
    let (t, a, b) = (cs(text), cs(src), cs(dst));
    unsafe { core::magi_translate_text(t.as_ptr(), a.as_ptr(), b.as_ptr()) }
}
/// The same for a cell of a picture: without the conversation, and not part of it.
pub fn translate_cell(text: &str, src: &str, dst: &str) -> i64 {
    let (t, a, b) = (cs(text), cs(src), cs(dst));
    unsafe { core::magi_translate_cell(t.as_ptr(), a.as_ptr(), b.as_ptr()) }
}
/// Looks for other wordings of a translation: the id they come with, 0 when it cannot.
pub fn find_alternatives(text: &str, src: &str, dst: &str, shown: &str) -> i64 {
    let (t, a, b, s) = (cs(text), cs(src), cs(dst), cs(shown));
    unsafe { core::magi_find_alternatives(t.as_ptr(), a.as_ptr(), b.as_ptr(), s.as_ptr()) }
}
/// Translates a text once more with a chosen translation for one of its words: the id of the
/// result, 0 when it cannot.
pub fn write_with_word(text: &str, src: &str, dst: &str, word: &str, chosen: &str) -> i64 {
    let (t, a, b) = (cs(text), cs(src), cs(dst));
    let (w, c) = (cs(word), cs(chosen));
    unsafe {
        core::magi_write_with_word(t.as_ptr(), a.as_ptr(), b.as_ptr(), w.as_ptr(), c.as_ptr())
    }
}
/// Puts a translation back into the language it was made from: the id of the result, 0 when it
/// cannot.
pub fn translate_back(shown: &str, lang: &str, original: &str) -> i64 {
    let (t, a, b) = (cs(shown), cs(lang), cs(original));
    unsafe { core::magi_translate_back(t.as_ptr(), a.as_ptr(), b.as_ptr()) }
}
pub fn stop_alternatives() {
    core::magi_stop_alternatives();
}
/// "" removes the LoRA. 0 on success (blocking).
pub fn load_lora(path: &str) -> i32 {
    let p = cs(path);
    unsafe { core::magi_load_lora(p.as_ptr()) }
}
/// Ids up to the returned one belong to the cleared history.
pub fn clear_history() -> i64 {
    core::magi_clear_history()
}
