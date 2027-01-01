//! The runtime behind the C API: worker threads, queues and conversation state.
//!
//! Threads (all started by `init`, joined by `shutdown`):
//!
//! - capture thread (capture.rs): microphone -> VAD -> `enqueue_asr` / partial snapshots
//! - ASR worker: final transcriptions first, then the speech up to a pause
//!   (`end_at_sentence`), partial previews only when the translation side is
//!   idle (Core i3 protection)
//! - translation worker: PLaMo through the LLM lock; when idle, it computes
//!   each direction's conversation history into PLaMo's caches ahead of the
//!   next translation (Translator::warm), giving way to any other work
//!
//! The UI thread calls the C API at any time.
//!
//! No host callback is ever called while one of these locks is held, except
//! the validator, which runs under the LLM lock (see clear_history).
//!
//! Locks (never held while waiting for another one, except where noted):
//!   init_lock   serialises init / shutdown
//!   state       queues, ids, history generation, Japanese context
//!   llm         the Translator (PLaMo); taken after `state` is released
//!   cb          the UI callbacks; copied out, never held while calling the host
//!   gens        listening generations that were discarded
//!   active      the language pair being listened to
//! Stale work is recognised by generations: `listen_gen` (one per microphone
//! session) and `history_gen` (bumped by clear history and shutdown).

use crate::asr::{AsrEngine, AsrResult};
use crate::capture::{self, Capture};
use crate::ready::Ready;
use crate::refine::{self, ContextItem};
use crate::replace::Replacements;
use crate::sentence_end;
use crate::terms::heard;
use crate::text_util;
use crate::translator::{Translator, Verdict};
use crate::vad::Vad;
use crate::word_table::{self, WordTable};
use std::collections::{HashSet, VecDeque};
use std::ffi::{c_char, c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicPtr, AtomicU64, AtomicUsize, Ordering,
};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub type AsrCb = Option<unsafe extern "C" fn(i64, *const c_char, *const c_char, f64, *mut c_void)>;
pub type PartialCb =
    Option<unsafe extern "C" fn(i64, *const c_char, *const c_char, i32, f64, *mut c_void)>;
pub type RefinedCb = Option<unsafe extern "C" fn(i64, *const c_char, *const c_char, *mut c_void)>;
pub type TransCb = Option<
    unsafe extern "C" fn(i64, *const c_char, *const c_char, *const c_char, f64, *mut c_void),
>;
/// A translation in progress: (id, source text, text so far, pair, user data).
/// Sent while the model writes the first translation, at most every 120 ms;
/// the finished translation (TransCb) follows and may differ (finishing,
/// checks, a second try), so it replaces the draft.
pub type DraftCb =
    Option<unsafe extern "C" fn(i64, *const c_char, *const c_char, *const c_char, *mut c_void)>;
/// Another wording of a translation (`find_alternatives`): (search id, the wording, its Japanese,
/// state, user data). State 0: one was found, 3: one that may say something else (only for
/// `write_with_word`); then, once, 1: the search is over, or 2: it was cut
/// off (somebody spoke, another translation came, the model failed), both without texts.
pub type AlternativeCb =
    Option<unsafe extern "C" fn(i64, *const c_char, *const c_char, i32, *mut c_void)>;
pub type StatusCb = Option<unsafe extern "C" fn(*const c_char, *mut c_void)>;
pub type ValidateCb = Option<
    unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        *const c_char,
        *const c_char,
        *mut c_char,
        i32,
        *mut c_void,
    ) -> i32,
>;

const HISTORY_TTL: Duration = Duration::from_secs(180);
// Context weights and limits (docs/spec_ja_context_refine.md 4.2, 4.4).
const CTX_TYPED: f32 = 1.0;
const CTX_ASR: f32 = 0.6;
const CTX_TRANS: f32 = 0.4;
const CTX_REFINED: f32 = 0.3;
const CTX_MAX_ENTRIES: usize = 8;
const CTX_MAX_CHARS: usize = 200;
const OTHER_MIN_CHARS: usize = 3;
const REFINE_AUTO_OFF_MS: f64 = 1000.0; // mean extra time over the last 5 refined utterances
/// Voice waiting to be heard: one hour at most (the phone app's rule); beyond that the oldest goes and the
/// conversation says how many seconds were not heard. Translations are never dropped: while more wait, they go
/// without the earlier turns to catch up.
const ASR_QUEUE_MAX_SAMPLES: usize = 3600 * crate::vad::SAMPLE_RATE;
/// From the third waiting utterance on, the voice is kept as 16-bit (the phone app measured no more errors).
const ASR_QUEUE_FLOAT: usize = 2;
/// How often the translation worker looks again when warming is due but held
/// back by a final recognition or a caller waiting for the LLM lock.
const WARM_RECHECK: Duration = Duration::from_millis(50);
/// With less memory free than this, a partner language's recognition model that was not used
/// for `UNUSED_AFTER` is let go; looked at every `MEMORY_CHECK` while nothing is recognised.
const MEMORY_SHORT: u64 = 1 << 30;
const UNUSED_AFTER: Duration = Duration::from_secs(10 * 60);
const MEMORY_CHECK: Duration = Duration::from_secs(30);

pub struct Config {
    pub plamo_model_path: String,
    pub lora_path: String,
    pub parakeet_enc_path: String,
    pub parakeet_dec_path: String,
    pub parakeet_vocab_path: String,
    pub nepali_path: String,
    /// VietASR_v4.zip, or the folder of the four files before it (vietnamese::FILE_NAMES); empty = none
    pub vietnamese_path: String,
    pub whisper_enc_path: String,
    pub whisper_dec_path: String,
    pub whisper_vocab_path: String,
    pub max_threads: i32,
    pub max_utterance_ms: i32,
    pub vad_silence_ms: i32,
}

struct AsrTask {
    id: i64,
    gen: u64,
    hist_gen: u64,
    pcm: Vec<f32>,
    /// the voice while it waits far back in the line (pcm is then empty)
    pcm16: Vec<i16>,
    src: String,
    dst: String,
    /// already cut where another person begins to speak
    one_speaker: bool,
}
impl AsrTask {
    fn samples(&self) -> usize {
        self.pcm.len() + self.pcm16.len()
    }
    /// 16-bit while it waits far back in the line
    fn pack(&mut self) {
        if !self.pcm.is_empty() {
            self.pcm16 = self
                .pcm
                .iter()
                .map(|&x| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                .collect();
            self.pcm = Vec::new();
        }
    }
    fn unpack(&mut self) {
        if self.pcm.is_empty() && !self.pcm16.is_empty() {
            self.pcm = self.pcm16.iter().map(|&x| x as f32 / 32767.0).collect();
            self.pcm16 = Vec::new();
        }
    }
}
struct PartialTask {
    id: i64,
    gen: u64,
    hist_gen: u64,
    pcm: Vec<f32>,
    src: String,
}
/// The speech up to a pause, recognised while the microphone waits for its end.
struct PauseTask {
    id: i64,
    gen: u64,
    hist_gen: u64,
    pcm: Vec<f32>,
    /// the pause's number, and where to write it when the sentence is over
    pause: u64,
    over: Arc<AtomicU64>,
}
/// What was recognised in the last pause; it is the utterance's text when nothing was said after it.
struct HeardAhead {
    id: i64,
    samples: usize,
    refine: bool,
    res: AsrResult,
    ms: f64,
}
struct TransTask {
    id: i64,
    hist_gen: u64,
    text: String,
    src: String,
    dst: String,
    /// A Japanese translation of this task may become refine context (spec 4.4).
    ctx_ok: bool,
    /// A cell of a picture: neither with the conversation nor part of it.
    alone: bool,
}
/// a search for other wordings
struct OtherTask {
    id: i64,
    text: String,
    src: String,
    dst: String,
    shown: String,
    /// a word of the text and its translation (`write_with_word`), instead of a search
    word: Option<(String, String)>,
    /// `text` is a translation that goes back into `dst` (`translate_back`), instead of a search
    back: bool,
}
/// The rest of a cut word is heard this soon after what was before it.
const CUT_DENIAL_WITHIN: Duration = Duration::from_secs(8);

/// what the translation worker does next
enum Work {
    Trans(TransTask),
    Other(OtherTask),
    Warm,
    Stop,
}
struct ContextEntry {
    text: String,
    weight: f32,
    ts: Instant,
}

#[derive(Default)]
struct State {
    asr_queue: VecDeque<AsrTask>,
    pending_partial: Option<PartialTask>,
    pending_pause: Option<PauseTask>,
    heard_ahead: Option<HeardAhead>,
    trans_queue: VecDeque<TransTask>,
    /// looked for when nothing is to be translated
    other: Option<OtherTask>,
    ja_context: VecDeque<ContextEntry>,
    /// the last Japanese texts heard, for the care words told by what was said before
    ja_heard: VecDeque<String>,
    /// the last thing heard, when it was Japanese (`cut_denial`)
    last_ja: Option<(i64, String, Instant)>,
    /// said wrongly for want of its end: its translation is not shown any more
    taken_back: Option<i64>,
    next_utt_id: i64,
    /// ids up to this were cleared
    cleared_max_id: i64,
    history_gen: u64,
    ctx_pair: String,
    refine_ms: VecDeque<f64>,
    refine_auto_off: bool,
    /// utterances and translations given up because too many waited
    dropped: (u64, u64),
    times: crate::timing::Book,
}

/// What waits and what was given up since the start, for the log.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub asr: usize,
    pub trans: usize,
    pub asr_dropped: u64,
    pub trans_dropped: u64,
}

impl State {
    fn prune_ctx(&mut self, now: Instant) {
        while self
            .ja_context
            .front()
            .is_some_and(|e| now.duration_since(e.ts) > HISTORY_TTL)
        {
            self.ja_context.pop_front();
        }
    }
    fn push_ctx(&mut self, text: &str, weight: f32) {
        if text.is_empty() {
            return;
        }
        let now = Instant::now();
        self.prune_ctx(now);
        self.ja_context.push_back(ContextEntry {
            text: refine::tail_chars(text, CTX_MAX_CHARS),
            weight,
            ts: now,
        });
        while self.ja_context.len() > CTX_MAX_ENTRIES {
            self.ja_context.pop_front();
        }
    }
    /// Switching the language pair (ne <-> vi) starts a new conversation (spec 4.3).
    fn note_ctx_pair(&mut self, other: &str) {
        if !self.ctx_pair.is_empty() && self.ctx_pair != other {
            self.ja_context.clear();
        }
        self.ctx_pair = other.to_string();
    }
}

#[derive(Clone, Copy)]
struct Callbacks {
    asr: AsrCb,
    trans: TransCb,
    status: StatusCb,
    partial: PartialCb,
    refined: RefinedCb,
    draft: DraftCb,
    alternative: AlternativeCb,
    user_data: *mut c_void,
}
// The callbacks are plain C function pointers and an opaque user pointer that
// the host promises may be used from our threads.
unsafe impl Send for Callbacks {}

/// The host's user pointer, carried into a draft sink on the translation worker.
struct UserData(*mut c_void);
// SAFETY: as for Callbacks.
unsafe impl Send for UserData {}
impl UserData {
    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Default for Callbacks {
    fn default() -> Self {
        Callbacks {
            asr: None,
            trans: None,
            status: None,
            partial: None,
            refined: None,
            draft: None,
            alternative: None,
            user_data: std::ptr::null_mut(),
        }
    }
}

#[derive(Default)]
struct Gens {
    min_valid: u64,
    discarded: HashSet<u64>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Text for C: interior NULs are dropped.
fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// Which of the core's own threads the current thread is (host callbacks run on them).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Worker {
    None,
    /// ASR or translation worker
    Engine,
    /// microphone capture thread
    Capture,
}

thread_local! {
    static WORKER: std::cell::Cell<Worker> = const { std::cell::Cell::new(Worker::None) };
}

pub(crate) fn mark_worker(kind: Worker) {
    WORKER.with(|w| w.set(kind));
}

fn worker() -> Worker {
    WORKER.with(|w| w.get())
}

fn on_worker() -> bool {
    worker() != Worker::None
}

pub struct Runtime {
    init_lock: Mutex<()>,
    state: Mutex<State>,
    asr_cv: Condvar,
    trans_cv: Condvar,
    llm: Mutex<Option<Translator>>,
    /// the phrase books, for a sentence that waits while the translator is busy
    ready: Mutex<Arc<Ready>>,
    asr: AsrEngine,
    capture: Mutex<Capture>,
    /// heard next instead of the microphone (`replay`)
    sound: Mutex<Option<Vec<f32>>>,
    cb: Mutex<Callbacks>,
    validate: AtomicUsize,
    /// user_data for the validator, readable without the callback lock (the
    /// translation thread calls the validator while it holds the LLM lock).
    validate_ud: AtomicPtr<c_void>,
    gens: Mutex<Gens>,
    active: Mutex<(String, String)>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    initialized: AtomicBool,
    workers_running: AtomicBool,
    is_listening: AtomicBool,
    asr_busy: AtomicBool,
    trans_busy: AtomicBool,
    /// callers other than the translation worker waiting for the LLM lock
    llm_wanted: AtomicUsize,
    /// the search for other wordings that is wanted (0: none), and the last id given
    other_wanted: AtomicI64,
    other_ids: AtomicI64,
    lora_error: AtomicBool,
    ja_refine_enabled: AtomicBool,
    listen_gen: AtomicU64,
    asr_cur_gen: AtomicU64,
    asr_cur_hist: AtomicU64,
    asr_running: AtomicBool,
    /// listening began: the ASR worker makes sure the model is in memory
    asr_wanted: AtomicBool,
    max_utt_ms: AtomicI32,
    vad_sil_ms: AtomicI32,
    /// where the user's words are: next to the models, and the folder of `load_words`
    words_at: Mutex<[PathBuf; 2]>,
    /// the user's word table is used
    word_table: AtomicBool,
    /// its rows with a reading put right what was heard
    words_by_sound: AtomicBool,
    /// a Japanese recording ends at a pause when the sentence is over
    end_at_sentence: AtomicBool,
    /// The noise reducer works on an utterance so far (one at a time).
    noise_feeding: AtomicBool,
    /// the tone of the source is carried into the Japanese
    ja_tone: AtomicBool,
    replacements: Mutex<Replacements>,
    /// the user's words in Latin letters with their capitals (latin_case)
    latin_case: Mutex<crate::latin_case::LatinCase>,
}

impl Runtime {
    pub fn new() -> Runtime {
        Runtime {
            init_lock: Mutex::new(()),
            state: Mutex::new(State {
                next_utt_id: 1,
                ..Default::default()
            }),
            asr_cv: Condvar::new(),
            trans_cv: Condvar::new(),
            llm: Mutex::new(None),
            ready: Mutex::default(),
            asr: AsrEngine::default(),
            capture: Mutex::new(Capture::default()),
            sound: Mutex::new(None),
            cb: Mutex::new(Callbacks::default()),
            validate: AtomicUsize::new(0),
            validate_ud: AtomicPtr::new(std::ptr::null_mut()),
            gens: Mutex::new(Gens {
                min_valid: 1,
                ..Default::default()
            }),
            active: Mutex::new((String::new(), String::new())),
            workers: Mutex::new(Vec::new()),
            initialized: AtomicBool::new(false),
            workers_running: AtomicBool::new(false),
            is_listening: AtomicBool::new(false),
            asr_busy: AtomicBool::new(false),
            trans_busy: AtomicBool::new(false),
            llm_wanted: AtomicUsize::new(0),
            other_wanted: AtomicI64::new(0),
            other_ids: AtomicI64::new(0),
            lora_error: AtomicBool::new(false),
            ja_refine_enabled: AtomicBool::new(false),
            listen_gen: AtomicU64::new(0),
            asr_cur_gen: AtomicU64::new(0),
            asr_cur_hist: AtomicU64::new(0),
            asr_running: AtomicBool::new(false),
            asr_wanted: AtomicBool::new(false),
            max_utt_ms: AtomicI32::new(12000),
            vad_sil_ms: AtomicI32::new(1000),
            words_at: Mutex::default(),
            word_table: AtomicBool::new(true),
            words_by_sound: AtomicBool::new(false),
            end_at_sentence: AtomicBool::new(false),
            noise_feeding: AtomicBool::new(false),
            ja_tone: AtomicBool::new(true),
            replacements: Mutex::default(),
            latin_case: Mutex::default(),
        }
    }

    // ---- lifecycle -------------------------------------------------------

    pub fn init(&'static self, cfg: Config) -> bool {
        // From a callback on one of our own threads this would join that thread.
        if on_worker() {
            return false;
        }
        let _g = lock(&self.init_lock);
        if self.initialized.load(Ordering::SeqCst) {
            self.shutdown_unlocked(true);
        }
        self.lora_error.store(false, Ordering::SeqCst);
        self.asr.clear_abort();
        let total = if cfg.max_threads > 0 {
            cfg.max_threads.clamp(1, 8) as usize
        } else {
            crate::platform::physical_cores()
        };
        // Both teams get every core: a step uses all of them while the other
        // team is idle and half while both work (team.rs), so the part that
        // is working (hearing or translating) is not held to half the machine.
        let (asr_threads, llm_threads) = (total, total);
        self.max_utt_ms.store(
            (if cfg.max_utterance_ms > 0 {
                cfg.max_utterance_ms
            } else {
                12000
            })
            .clamp(3000, 28000),
            Ordering::SeqCst,
        );
        self.vad_sil_ms.store(
            (if cfg.vad_silence_ms > 0 {
                cfg.vad_silence_ms
            } else {
                1000
            })
            .clamp(300, 3000),
            Ordering::SeqCst,
        );

        // PLaMo and the ASR models load in parallel (both are large files).
        let (tr, asr_ok) = std::thread::scope(|s| {
            let llm = s.spawn(|| Translator::load(&cfg.plamo_model_path, llm_threads));
            let asr_ok = self.asr.init(
                &cfg.parakeet_enc_path,
                &cfg.parakeet_dec_path,
                &cfg.parakeet_vocab_path,
                &cfg.nepali_path,
                &cfg.vietnamese_path,
                &cfg.whisper_enc_path,
                &cfg.whisper_dec_path,
                &cfg.whisper_vocab_path,
                asr_threads,
            );
            (llm.join().ok().flatten(), asr_ok)
        });
        let Some(mut tr) = tr else { return false };
        if !asr_ok {
            return false;
        }
        if !cfg.lora_path.is_empty() && !tr.load_lora(&cfg.lora_path) {
            self.lora_error.store(true, Ordering::SeqCst);
        }
        // Optional facility lexicon and glossary next to the models (spec 5.5).
        lock(&self.words_at)[0] = Path::new(&cfg.parakeet_vocab_path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        self.read_words(&mut tr);
        *lock(&self.llm) = Some(tr);
        {
            let mut st = lock(&self.state);
            st.ja_context.clear();
            st.ctx_pair.clear();
            st.refine_ms.clear();
            st.refine_auto_off = false;
        }
        self.workers_running.store(true, Ordering::SeqCst);
        let asr = std::thread::Builder::new()
            .name("magi-asr".into())
            .spawn(move || self.asr_loop());
        let trans = std::thread::Builder::new()
            .name("magi-trans".into())
            .spawn(move || self.trans_loop());
        let started = asr.is_ok() && trans.is_ok();
        lock(&self.workers).extend(asr.into_iter().chain(trans));
        // Marked initialized either way, so the shutdown below stops what did start.
        self.initialized.store(true, Ordering::SeqCst);
        if !started {
            self.shutdown_unlocked(true);
        }
        started
    }

    /// The user's words from both folders; the one of `load_words` counts first.
    fn read_words(&self, tr: &mut Translator) {
        let dirs: Vec<PathBuf> = lock(&self.words_at)
            .iter()
            .filter(|d| !d.as_os_str().is_empty())
            .cloned()
            .collect();
        let files = |name: &str| -> Vec<PathBuf> { dirs.iter().map(|d| d.join(name)).collect() };
        let read = |name: &str| {
            let paths = files(name).into_iter().rev();
            paths.filter_map(|p| std::fs::read(p).ok())
        };
        let table = if self.word_table.load(Ordering::SeqCst) {
            let texts: Vec<String> = read(word_table::FILE)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .collect();
            WordTable::parse(texts.iter().map(String::as_str))
        } else {
            WordTable::default()
        };
        self.asr
            .load_care_lexicons(&files("care_lexicon_ja.txt"), table.japanese());
        let by_sound = self.words_by_sound.load(Ordering::SeqCst);
        self.asr.set_my_words(if by_sound {
            table.readings() + &crate::terms::table_names(table.japanese())
        } else {
            String::new()
        });
        *lock(&self.latin_case) = crate::latin_case::LatinCase::new(table.japanese());
        tr.set_word_table(table);
        let texts = read("asr_replace.tsv");
        let text = texts.fold(String::new(), |a, b| {
            let t = String::from_utf8_lossy(&b);
            a + t.trim_start_matches('\u{FEFF}') + "\n"
        });
        *lock(&self.replacements) = Replacements::parse(&text);
        tr.load_user_words(&dirs);
        *lock(&self.ready) = Arc::new(tr.ready());
    }

    /// Whether the word table is used; from the next `load_words` or `init`.
    pub fn use_word_table(&self, on: bool) {
        self.word_table.store(on, Ordering::SeqCst);
    }

    /// The file of the voice model that cuts a recording where another person begins to speak; empty: it stays whole.
    pub fn use_voice_model(&self, path: &str) {
        self.asr.set_voice_model(path);
    }

    /// Whether a Japanese recording ends at a short pause when the sentence is over (sentence_end); from the next
    /// `start_listening`.
    /// Setting noise_reducer (on by default): loud noise taken out before the Japanese recognition.
    pub fn noise_reducer(&self, on: bool) {
        self.asr.set_noise_reducer(on);
    }

    pub fn end_at_sentence(&self, on: bool) {
        self.end_at_sentence.store(on, Ordering::SeqCst);
    }

    /// Whether the word table's readings put right what was heard; from the next `load_words` or `init`.
    pub fn use_words_by_sound(&self, on: bool) {
        self.words_by_sound.store(on, Ordering::SeqCst);
    }

    pub fn load_words(&self, dir: &str) -> bool {
        if on_worker() {
            return false;
        }
        let _g = lock(&self.init_lock);
        lock(&self.words_at)[1] = PathBuf::from(dir);
        self.llm_wanted.fetch_add(1, Ordering::SeqCst);
        let mut llm = lock(&self.llm);
        self.llm_wanted.fetch_sub(1, Ordering::SeqCst);
        if let Some(tr) = llm.as_mut() {
            self.read_words(tr);
        }
        true
    }

    pub fn unload_models(&self) {
        if on_worker() {
            return;
        }
        let _g = lock(&self.init_lock);
        if !self.initialized.load(Ordering::SeqCst) {
            self.asr.unload();
        }
    }

    pub fn shutdown(&self) {
        if on_worker() {
            return; // see init: a worker cannot join itself
        }
        let _g = lock(&self.init_lock);
        self.shutdown_unlocked(false);
    }

    fn shutdown_unlocked(&self, keep_callbacks: bool) {
        if !self.initialized.swap(false, Ordering::SeqCst) {
            return;
        }
        self.asr.request_abort(); // No.40: abort in-flight decoding immediately
        self.listen_gen.fetch_add(1, Ordering::SeqCst);
        {
            // Nothing recorded before shutdown is processed afterwards.
            let mut g = lock(&self.gens);
            g.min_valid = self.listen_gen.load(Ordering::SeqCst) + 1;
            g.discarded.clear();
        }
        lock(&self.state).history_gen += 1;
        self.is_listening.store(false, Ordering::SeqCst);
        self.set_active_pair("", "");
        lock(&self.capture).stop();
        {
            // Set under the state lock so a worker cannot miss the wake-up.
            let _st = lock(&self.state);
            self.workers_running.store(false, Ordering::SeqCst);
        }
        self.asr_cv.notify_all();
        self.trans_cv.notify_all();
        let handles: Vec<JoinHandle<()>> = lock(&self.workers).drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
        {
            let mut st = lock(&self.state);
            st.asr_queue.clear();
            st.pending_partial = None;
            st.pending_pause = None;
            st.heard_ahead = None;
            st.last_ja = None;
            st.trans_queue.clear();
            st.ja_context.clear();
        }
        if !keep_callbacks {
            *lock(&self.cb) = Callbacks::default();
            self.validate_ud
                .store(std::ptr::null_mut(), Ordering::SeqCst);
        }
        *lock(&self.llm) = None; // a new engine never sees the old conversation
    }

    // ---- simple setters / getters ----------------------------------------

    pub fn has_nepali(&self) -> bool {
        self.asr.has_nepali()
    }
    pub fn has_vietnamese(&self) -> bool {
        self.asr.has_vietnamese()
    }
    pub fn has_whisper(&self) -> bool {
        self.asr.has_whisper()
    }
    pub fn has_lora_error(&self) -> bool {
        self.lora_error.load(Ordering::SeqCst)
    }
    pub fn has_whisper_unsupported(&self) -> bool {
        self.asr.whisper_unsupported()
    }
    pub fn set_callbacks(&self, a: AsrCb, t: TransCb, s: StatusCb, ud: *mut c_void) {
        let mut c = lock(&self.cb);
        c.asr = a;
        c.trans = t;
        c.status = s;
        c.user_data = ud;
        self.validate_ud.store(ud, Ordering::SeqCst);
    }
    pub fn set_partial_callback(&self, p: PartialCb) {
        lock(&self.cb).partial = p;
    }
    pub fn set_draft_callback(&self, d: DraftCb) {
        lock(&self.cb).draft = d;
    }
    pub fn set_alternative_callback(&self, a: AlternativeCb) {
        lock(&self.cb).alternative = a;
    }
    pub fn set_refined_callback(&self, r: RefinedCb) {
        lock(&self.cb).refined = r;
    }
    pub fn set_validate_callback(&self, v: ValidateCb) {
        self.validate
            .store(v.map(|f| f as usize).unwrap_or(0), Ordering::SeqCst);
    }
    pub fn set_ja_tone(&self, on: bool) {
        self.ja_tone.store(on, Ordering::SeqCst);
    }

    pub fn set_ja_refine_enabled(&self, on: bool) {
        self.ja_refine_enabled.store(on, Ordering::SeqCst);
        if on {
            let mut st = lock(&self.state);
            st.refine_ms.clear();
            st.refine_auto_off = false;
        }
    }
    pub fn load_care_lexicon(&self, path: &str) -> i32 {
        if path.is_empty() {
            return -1;
        }
        self.asr.load_care_lexicon(path)
    }
    /// External context (spec 7): 0 = ASR, 1 = typed, 2 = translation.
    pub fn add_ja_context(&self, text: &str, source: i32) {
        if text.is_empty() {
            return;
        }
        let w = match source {
            1 => CTX_TYPED,
            2 => CTX_TRANS,
            _ => CTX_ASR,
        };
        lock(&self.state).push_ctx(text, w);
    }
    pub fn load_lora(&self, path: &str) -> bool {
        // The translation thread holds the LLM lock while it calls the validator.
        if on_worker() {
            return false;
        }
        // Idle warming gives way (between layers) when someone waits here.
        self.llm_wanted.fetch_add(1, Ordering::SeqCst);
        let ok = {
            let mut llm = lock(&self.llm);
            self.llm_wanted.fetch_sub(1, Ordering::SeqCst);
            match llm.as_mut() {
                Some(tr) => tr.load_lora(path),
                None => return false,
            }
        };
        if ok {
            self.lora_error.store(false, Ordering::SeqCst);
            lock(&self.state).ja_context.clear();
        }
        ok
    }

    // ---- listening -------------------------------------------------------

    fn set_active_pair(&self, s: &str, d: &str) {
        *lock(&self.active) = (s.to_string(), d.to_string());
    }

    /// Hears a recording (16 kHz mono) as if it were spoken into the microphone.
    pub fn replay(&'static self, pcm: Vec<f32>, s: &str, d: &str) -> bool {
        self.stop_listening();
        *lock(&self.sound) = Some(pcm);
        let ok = self.start_listening(s, d);
        // not taken when it was refused
        lock(&self.sound).take();
        ok
    }

    pub fn start_listening(&'static self, s: &str, d: &str) -> bool {
        // On the capture thread it would have to stop (join) itself first.
        if !self.initialized.load(Ordering::SeqCst) || worker() == Worker::Capture {
            return false;
        }
        if !text_util::valid_pair(s, d) || !self.asr.hears(s) {
            return false;
        }
        // Two threads starting at once: the second waits here and sees the first's result.
        let mut cap = lock(&self.capture);
        // No.25: pressing the same active mic button again keeps the speech in progress.
        if self.is_listening.load(Ordering::SeqCst)
            && *lock(&self.active) == (s.to_string(), d.to_string())
        {
            return true;
        }
        // Changing the language pair while listening discards the cut-off session (with the
        // utterance stop flushes now). Switching the microphone within the same pair (staff ->
        // partner and back) and a session ended by Stop are kept.
        lock(&self.state).note_ctx_pair(if s == "ja" { d } else { s });
        let was_listening = self.is_listening.load(Ordering::SeqCst);
        let (ps, pd) = lock(&self.active).clone();
        let same_langs = ps == d && pd == s;
        let prev_gen = self.listen_gen.load(Ordering::SeqCst);
        cap.stop();
        if was_listening && !same_langs {
            self.discard_listen_gen(prev_gen);
            // Stop recognising a discarded utterance now instead of finishing it.
            self.asr
                .cancel_current_if(|| self.asr_cur_gen.load(Ordering::SeqCst) == prev_gen);
        }
        let gen = self.listen_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.set_active_pair(s, d);
        self.is_listening.store(true, Ordering::SeqCst);

        let mut vad = Vad::new(
            self.max_utt_ms.load(Ordering::SeqCst),
            self.vad_sil_ms.load(Ordering::SeqCst),
            s == "ja",
        );
        let over_at = Arc::new(AtomicU64::new(0));
        if s == "ja" && self.end_at_sentence.load(Ordering::SeqCst) {
            vad = vad.ending_early(over_at.clone());
        }
        let (s1, d1, s2, s3) = (s.to_string(), d.to_string(), s.to_string(), s.to_string());
        let cbs = capture::Callbacks {
            alloc_id: Box::new(move || {
                let mut st = lock(&self.state);
                let id = st.next_utt_id;
                st.next_utt_id += 1;
                id
            }),
            on_end: Box::new(move |id, ago_ms| {
                lock(&self.state).times.cut(id, Instant::now(), ago_ms);
            }),
            on_chunk: Box::new(move |mut id, pcm| {
                let (hg, cleared) = {
                    let mut st = lock(&self.state);
                    if id <= 0 {
                        id = st.next_utt_id;
                        st.next_utt_id += 1;
                    }
                    st.times.audio(id, pcm.len());
                    // Started before "clear history": the UI already dropped it.
                    (st.history_gen, id <= st.cleared_max_id)
                };
                if pcm.is_empty() || cleared {
                    // Short/rejected utterance: tell the UI to dismiss any partial bubble.
                    self.notify_partial(id, "", &s1, 1, 0.0);
                    return;
                }
                self.enqueue_asr(AsrTask {
                    id,
                    gen,
                    hist_gen: hg,
                    pcm,
                    pcm16: Vec::new(),
                    src: s1.clone(),
                    dst: d1.clone(),
                    one_speaker: false,
                });
            }),
            on_partial: Box::new(move |id, pcm| {
                if s2 != "ja" {
                    return; // partial preview is Japanese Parakeet only
                }
                {
                    let mut st = lock(&self.state);
                    if id <= st.cleared_max_id {
                        return;
                    }
                    // Always overwrite with the latest single snapshot; never queue partials.
                    let hist_gen = st.history_gen;
                    st.pending_partial = Some(PartialTask {
                        id,
                        gen,
                        hist_gen,
                        pcm,
                        src: s2.clone(),
                    });
                }
                self.asr_cv.notify_one();
            }),
            on_pause: Box::new(move |id, pause, pcm| {
                {
                    let mut st = lock(&self.state);
                    if id <= st.cleared_max_id {
                        return;
                    }
                    let hist_gen = st.history_gen;
                    st.pending_pause = Some(PauseTask {
                        id,
                        gen,
                        hist_gen,
                        pcm,
                        pause,
                        over: over_at.clone(),
                    });
                }
                self.asr_cv.notify_one();
            }),
            // for the log only (no text): how loud each utterance was against the room
            on_levels: Box::new(move |_, line| self.notify_status(&line)),
            on_so_far: Box::new(move |pcm| {
                // the noise reducer's work while the person speaks; skipped while the one before goes on
                if s3 != "ja"
                    || !self.asr.noise_reducer()
                    || self.noise_feeding.swap(true, Ordering::SeqCst)
                {
                    return;
                }
                let pcm = pcm.to_vec();
                let spawned =
                    std::thread::Builder::new()
                        .name("magi-noise".into())
                        .spawn(move || {
                            self.asr.so_far(&pcm);
                            self.noise_feeding.store(false, Ordering::SeqCst);
                            self.noise_notes();
                        });
                if spawned.is_err() {
                    self.noise_feeding.store(false, Ordering::SeqCst);
                }
            }),
            on_error: Box::new(move |err| {
                self.is_listening.store(false, Ordering::SeqCst);
                self.set_active_pair("", "");
                self.notify_status(err);
            }),
        };
        let sound = lock(&self.sound).take();
        let ok = match sound {
            Some(sound) => cap.play(sound, vad, cbs),
            None => cap.start(vad, cbs),
        };
        let mic = (cap.channels, cap.rate);
        // The host is told only after the capture lock is released: a status
        // callback may call magi_stop_listening, which takes that lock.
        drop(cap);
        if ok && mic.0 > 0 {
            // whether this PC could tell where a voice comes from (two microphones or more)
            self.notify_status(&format!("mic: {} channels, {} Hz", mic.0, mic.1));
        }
        if !ok {
            self.is_listening.store(false, Ordering::SeqCst);
            self.set_active_pair("", "");
        } else {
            self.asr_wanted.store(true, Ordering::SeqCst);
            self.asr_cv.notify_one();
        }
        self.update_status();
        ok
    }

    pub fn stop_listening(&self) {
        self.is_listening.store(false, Ordering::SeqCst);
        self.set_active_pair("", "");
        if worker() == Worker::Capture {
            // From a callback on the capture thread (e.g. "mic_disconnected"): another
            // thread may hold the capture lock while it waits for this thread to end,
            // so only ask it to stop; it ends when the callback returns.
            if let Ok(mut c) = self.capture.try_lock() {
                c.stop();
            }
        } else {
            lock(&self.capture).stop();
        }
        self.update_status();
    }

    fn discard_listen_gen(&self, gen: u64) {
        let mut g = lock(&self.gens);
        g.discarded.insert(gen);
        // The ASR queue holds at most 8 tasks, so very old entries cannot matter.
        g.discarded.retain(|&x| x + 64 >= gen);
    }

    fn listen_gen_valid(&self, gen: u64) -> bool {
        let g = lock(&self.gens);
        gen >= g.min_valid && !g.discarded.contains(&gen)
    }

    fn hist_gen(&self) -> u64 {
        lock(&self.state).history_gen
    }

    // ---- text input / clear ----------------------------------------------

    /// `alone`: a cell of a picture. The lines before it say nothing about it (とろみA after
    /// とろみなし came out as "not thickened A") and cost half of the time.
    pub fn translate_text(&self, txt: &str, s: &str, d: &str, alone: bool) -> i64 {
        if !self.initialized.load(Ordering::SeqCst) || txt.is_empty() {
            return -1;
        }
        let clean = text_util::sanitize_prompt_input(txt);
        if !clean.bytes().any(|c| c > b' ') || !text_util::valid_pair(s, d) {
            return -1;
        }
        let id = {
            // No.9 & No.10: id, history generation and enqueue are atomic under the state lock.
            let mut st = lock(&self.state);
            let id = st.next_utt_id;
            st.next_utt_id += 1;
            st.times
                .put(id, crate::timing::Times::typed(Instant::now()));
            let hg = st.history_gen;
            st.note_ctx_pair(if s == "ja" { d } else { s });
            // Typed Japanese is reliable context; typed text of the other side did
            // not go through ASR, so its translation may be context too.
            if s == "ja" && !alone {
                st.push_ctx(&clean, CTX_TYPED);
            }
            st.trans_queue.push_back(TransTask {
                id,
                hist_gen: hg,
                text: clean,
                src: s.into(),
                dst: d.into(),
                ctx_ok: s != "ja" && !alone,
                alone,
            });
            id
        };
        self.trans_cv.notify_one();
        if !alone {
            self.show_ready(id, txt, s, d);
        }
        id
    }

    /// A sentence of the phrase book that waits for the ones before it: its translation is shown
    /// now, as a draft. Its own turn gives the final one.
    fn show_ready(&self, id: i64, text: &str, src: &str, dst: &str) {
        let waits = self.trans_busy.load(Ordering::SeqCst)
            || lock(&self.state).trans_queue.iter().any(|t| t.id != id);
        let Some(f) = self.callbacks().draft.filter(|_| waits) else {
            return;
        };
        let ready = lock(&self.ready).clone();
        if let Some(out) = ready.answer(text, src, dst) {
            let (text, out, pair) = (cs(text), cs(&out), cs(&format!("{src}->{dst}")));
            let ud = self.callbacks().user_data;
            // SAFETY: a C callback the host registered for our threads.
            unsafe { f(id, text.as_ptr(), out.as_ptr(), pair.as_ptr(), ud) };
        }
    }

    /// Looks for other wordings of the translation `shown` once nothing is to be translated; a
    /// search before it is given up. The id its results come with (`AlternativeCb`), or 0 when
    /// they cannot be looked for (languages, a long text, no engine).
    pub fn find_alternatives(&self, text: &str, src: &str, dst: &str, shown: &str) -> i64 {
        if !self.workers_running.load(Ordering::SeqCst)
            || shown.trim().is_empty()
            || !Translator::has_alternatives(src, dst, text)
        {
            return 0;
        }
        self.ask_other(text, src, dst, shown, None, false)
    }

    /// Puts the translation `shown` (in `src`) back into the language it was made from (`dst`),
    /// for the user to compare, once nothing is to be translated. The result comes as those of
    /// `find_alternatives`, which it ends; 0 when it cannot be done.
    pub fn translate_back(&self, shown: &str, src: &str, dst: &str) -> i64 {
        if !self.workers_running.load(Ordering::SeqCst) || shown.trim().is_empty() || src == dst {
            return 0;
        }
        self.ask_other(shown, src, dst, "", None, true)
    }

    /// Translates `text` once more with `chosen` for its word `word`. The result comes as those
    /// of `find_alternatives`, which it ends; 0 when it cannot be done.
    pub fn write_with_word(
        &self,
        text: &str,
        src: &str,
        dst: &str,
        word: &str,
        chosen: &str,
    ) -> i64 {
        if !self.workers_running.load(Ordering::SeqCst)
            || !Translator::has_alternatives(src, dst, text)
        {
            return 0;
        }
        self.ask_other(
            text,
            src,
            dst,
            "",
            Some((word.into(), chosen.into())),
            false,
        )
    }

    fn ask_other(
        &self,
        text: &str,
        src: &str,
        dst: &str,
        shown: &str,
        word: Option<(String, String)>,
        back: bool,
    ) -> i64 {
        let mut st = lock(&self.state);
        let id = self.other_ids.fetch_add(1, Ordering::SeqCst) + 1;
        self.other_wanted.store(id, Ordering::SeqCst);
        st.other = Some(OtherTask {
            id,
            text: text.to_string(),
            src: src.to_string(),
            dst: dst.to_string(),
            shown: shown.to_string(),
            word,
            back,
        });
        drop(st);
        self.trans_cv.notify_all();
        id
    }

    /// Gives the search up; nothing more comes from it (one result may be on its way).
    pub fn stop_alternatives(&self) {
        let mut st = lock(&self.state);
        st.other = None;
        self.other_wanted.store(0, Ordering::SeqCst);
    }

    pub fn clear_history(&self) -> i64 {
        let max_cleared = {
            // No.9 & No.10: generation bump, queue clears and id watermark under one lock.
            let mut st = lock(&self.state);
            st.history_gen += 1;
            let m = st.next_utt_id - 1;
            st.cleared_max_id = m;
            st.asr_queue.clear();
            st.pending_partial = None;
            st.pending_pause = None;
            st.heard_ahead = None;
            st.last_ja = None;
            st.trans_queue.clear();
            st.ja_context.clear();
            st.ja_heard.clear();
            st.refine_ms.clear();
            st.refine_auto_off = false;
            m
        };
        // A recognition still running for the cleared conversation is stopped.
        let hg = self.hist_gen();
        self.asr.cancel_current_if(|| {
            self.asr_running.load(Ordering::SeqCst)
                && self.asr_cur_hist.load(Ordering::SeqCst) != hg
        });
        // PLaMo's own history is dropped by the translation worker when it sees
        // the new generation (Translator::sync_history). Taking the LLM lock here
        // would deadlock when the host clears history from inside the validator
        // callback, which runs on the translation thread under that lock.
        self.update_status();
        max_cleared
    }

    // ---- queues ----------------------------------------------------------

    /// The steps of the translation `id`, shown now, as one JSON object; asked once.
    pub fn take_times(&self, id: i64) -> Option<String> {
        let t = lock(&self.state).times.take(id)?;
        Some(t.json(id, Instant::now()))
    }

    pub fn waiting(&self) -> Waiting {
        let st = lock(&self.state);
        Waiting {
            asr: st.asr_queue.len(),
            trans: st.trans_queue.len(),
            asr_dropped: st.dropped.0,
            trans_dropped: st.dropped.1,
        }
    }

    fn enqueue_asr(&self, mut task: AsrTask) {
        let dropped = {
            let mut st = lock(&self.state);
            if st.asr_queue.len() >= ASR_QUEUE_FLOAT {
                task.pack();
            }
            st.asr_queue.push_back(task);
            let id = st.asr_queue.back().map_or(0, |t| t.id);
            // more than an hour of voice waits: the oldest goes, and the conversation says so
            let mut dropped = Vec::new();
            while st.asr_queue.len() > 1
                && st.asr_queue.iter().map(AsrTask::samples).sum::<usize>() > ASR_QUEUE_MAX_SAMPLES
            {
                if let Some(t) = st.asr_queue.pop_front() {
                    dropped.push((t.id, t.src.clone(), t.samples()));
                }
            }
            st.dropped.0 += dropped.len() as u64;
            // Discard any stale partial for the same or earlier utterance.
            if st.pending_partial.as_ref().is_some_and(|p| p.id <= id) {
                st.pending_partial = None;
            }
            if st.pending_pause.as_ref().is_some_and(|p| p.id <= id) {
                st.pending_pause = None;
            }
            dropped
        };
        for (id, lang, n) in dropped {
            let secs = n.div_ceil(crate::vad::SAMPLE_RATE);
            self.notify_trans(id, "", &lang, &format!("asr_drop:{secs}"), 0.0);
            self.notify_status("queue_drop");
        }
        self.asr_cv.notify_one();
    }

    fn enqueue_trans(&self, task: TransTask) {
        {
            let mut st = lock(&self.state);
            if task.hist_gen != st.history_gen {
                return;
            }
            st.times.with(task.id, |t| t.text_at = Some(Instant::now()));
            st.trans_queue.push_back(task);
        }
        self.trans_cv.notify_one();
    }

    fn push_ctx_if(&self, text: &str, weight: f32, expected_hist_gen: u64) {
        let mut st = lock(&self.state);
        if st.history_gen == expected_hist_gen {
            st.push_ctx(text, weight);
        }
    }

    /// Care words heard as everyday words, by the words beside them and the texts before (terms::heard).
    fn put_care_words_right(&self, res: &mut AsrResult, expected_hist_gen: u64) {
        let earlier: Vec<String> = lock(&self.state).ja_heard.iter().cloned().collect();
        let text = heard::put_right(&res.text, earlier.iter().map(String::as_str));
        // the user's own list has the last word
        let text = lock(&self.replacements).apply(&text);
        // adl -> ADL, as the user wrote it: the model has small letters only
        let text = lock(&self.latin_case).restore(&text);
        let kept = heard::remembered(&res.text);
        if text != res.text {
            let was = std::mem::replace(&mut res.text, text);
            if res.original.is_empty() {
                res.original = was;
            }
            res.refined = true;
        }
        let mut st = lock(&self.state);
        if st.history_gen == expected_hist_gen {
            st.ja_heard.push_back(kept);
            while st.ja_heard.len() > heard::EARLIER {
                st.ja_heard.pop_front();
            }
        }
    }

    fn recent_ja_context(&self) -> Vec<ContextItem> {
        let mut st = lock(&self.state);
        st.prune_ctx(Instant::now());
        st.ja_context
            .iter()
            .map(|e| ContextItem {
                text: e.text.clone(),
                weight: e.weight,
            })
            .collect()
    }

    fn refine_active(&self) -> bool {
        self.ja_refine_enabled.load(Ordering::SeqCst) && !lock(&self.state).refine_auto_off
    }

    /// True when refining just got switched off for being too slow (spec 9).
    fn record_refine_ms(&self, ms: f64) -> bool {
        let mut st = lock(&self.state);
        st.refine_ms.push_back(ms);
        if st.refine_ms.len() > 5 {
            st.refine_ms.pop_front();
        }
        if st.refine_auto_off || st.refine_ms.len() < 5 {
            return false;
        }
        if st.refine_ms.iter().sum::<f64>() / 5.0 <= REFINE_AUTO_OFF_MS {
            return false;
        }
        st.refine_auto_off = true;
        true
    }

    // ---- workers ---------------------------------------------------------

    fn asr_loop(&self) {
        mark_worker(Worker::Engine);
        while self.workers_running.load(Ordering::SeqCst) {
            let (final_task, pause_task, partial_task) = {
                let mut st = lock(&self.state);
                while self.workers_running.load(Ordering::SeqCst)
                    && st.asr_queue.is_empty()
                    && st.pending_partial.is_none()
                    && st.pending_pause.is_none()
                {
                    if self.asr_wanted.swap(false, Ordering::SeqCst) {
                        drop(st);
                        self.look_after_memory(true);
                        st = lock(&self.state);
                        continue;
                    }
                    let (g, waited) = self
                        .asr_cv
                        .wait_timeout(st, MEMORY_CHECK)
                        .unwrap_or_else(|e| e.into_inner());
                    st = g;
                    if waited.timed_out() {
                        drop(st);
                        self.look_after_memory(false);
                        st = lock(&self.state);
                    }
                }
                if !self.workers_running.load(Ordering::SeqCst) {
                    break;
                }
                if let Some(mut t) = st.asr_queue.pop_front() {
                    self.asr_busy.store(true, Ordering::SeqCst); // with the pop: status never reads "idle" in between
                    t.unpack();
                    (Some(t), None, None)
                } else if let Some(p) = st.pending_pause.take() {
                    (None, Some(p), None)
                } else {
                    let p = st.pending_partial.take();
                    // Core i3 protection: partial preview only when the translation worker is idle.
                    // Its idle work (warming PLaMo's caches) does not hold the preview back: the
                    // Japanese preview is short, and the speaker sees their words as they talk.
                    let idle = !self.trans_busy.load(Ordering::SeqCst) && st.trans_queue.is_empty();
                    (None, None, if idle { p } else { None })
                }
            };
            let final_of = final_task.as_ref().map(|t| (t.id, t.src.clone()));
            let r = catch_unwind(AssertUnwindSafe(|| {
                if let Some(t) = final_task {
                    self.run_final(t);
                } else if let Some(p) = pause_task {
                    self.run_pause(p);
                } else if let Some(p) = partial_task {
                    self.run_partial(p);
                }
            }));
            if r.is_err() {
                self.asr_running.store(false, Ordering::SeqCst);
                self.asr_busy.store(false, Ordering::SeqCst);
                // The utterance's partial bubble is dismissed, not left waiting.
                if let Some((id, src)) = final_of {
                    self.notify_partial(id, "", &src, 1, 0.0);
                }
                self.update_status();
            }
        }
    }

    /// Idle work of the ASR worker: the model of the language listened to is there before the
    /// first words (`begins`), and one not used for a while goes when the memory is short.
    fn look_after_memory(&self, begins: bool) {
        let lang = if self.is_listening.load(Ordering::SeqCst) {
            lock(&self.active).0.clone()
        } else {
            String::new()
        };
        let r = catch_unwind(AssertUnwindSafe(|| {
            if begins && !self.asr.prepare(&lang) {
                self.notify_status("asr_model_gone");
            }
            let free = crate::platform::memory().available;
            if free > 0 && free < MEMORY_SHORT {
                self.asr.release_unused(UNUSED_AFTER, &lang)
            } else {
                Vec::new()
            }
        }));
        for l in r.unwrap_or_default() {
            self.notify_status(&format!("model_released:{l}"));
        }
    }

    /// Recognises speech of the listening session `gen`; also how long it took.
    fn hear(&self, pcm: &[f32], src: &str, refine: bool, gen: u64, hist: u64) -> (AsrResult, f64) {
        self.asr_cur_gen.store(gen, Ordering::SeqCst);
        self.asr_cur_hist.store(hist, Ordering::SeqCst);
        self.asr_running.store(true, Ordering::SeqCst);
        let ctx = if refine {
            self.recent_ja_context()
        } else {
            Vec::new()
        };
        let t0 = Instant::now();
        let res = self.asr.transcribe_ex(pcm, src, refine, &ctx);
        self.asr_running.store(false, Ordering::SeqCst);
        self.noise_notes();
        (res, t0.elapsed().as_secs_f64() * 1000.0)
    }

    /// The speech up to a pause: the utterance ends here when its sentence is over.
    fn run_pause(&self, p: PauseTask) {
        if p.gen != self.listen_gen.load(Ordering::SeqCst) || p.hist_gen != self.hist_gen() {
            return;
        }
        let refine = self.refine_active();
        let (res, ms) = self.hear(&p.pcm, "ja", refine, p.gen, p.hist_gen);
        if res.text.is_empty() {
            return; // also a cancelled run: the finished utterance is recognised anew
        }
        let over = sentence_end::complete(&res.text, "ja");
        lock(&self.state).heard_ahead = Some(HeardAhead {
            id: p.id,
            samples: p.pcm.len(),
            refine,
            res,
            ms,
        });
        if over {
            p.over.store(p.pause, Ordering::SeqCst);
        }
    }

    /// Cuts the recording where another person begins to speak: the first part is returned, the others wait in front
    /// of the queue as utterances of their own.
    fn first_speaker(&self, mut task: AsrTask) -> AsrTask {
        let cuts = if task.one_speaker {
            Vec::new()
        } else {
            self.asr.speaker_cuts(&task.pcm)
        };
        task.one_speaker = true;
        let mut parts: Vec<Vec<f32>> = Vec::new();
        for &at in cuts.iter().rev() {
            parts.push(task.pcm.split_off(at)); // the last part first
        }
        let mut st = lock(&self.state);
        if st.history_gen != task.hist_gen {
            return task;
        }
        let first = st.next_utt_id;
        st.next_utt_id += parts.len() as i64;
        for (id, pcm) in (first..first + parts.len() as i64).rev().zip(parts) {
            st.times.split(task.id, id);
            st.times.audio(id, pcm.len());
            st.asr_queue.push_front(AsrTask {
                id,
                gen: task.gen,
                hist_gen: task.hist_gen,
                pcm,
                pcm16: Vec::new(),
                src: task.src.clone(),
                dst: task.dst.clone(),
                one_speaker: true,
            });
        }
        task
    }

    fn run_final(&self, task: AsrTask) {
        if !self.listen_gen_valid(task.gen) || task.hist_gen != self.hist_gen() {
            self.asr_busy.store(false, Ordering::SeqCst);
            self.notify_partial(task.id, "", &task.src, 1, 0.0);
            self.update_status();
            return;
        }
        self.update_status();
        self.asr_cur_gen.store(task.gen, Ordering::SeqCst);
        self.asr_cur_hist.store(task.hist_gen, Ordering::SeqCst);
        let task = self.first_speaker(task);
        let refine = task.src == "ja" && self.refine_active();
        let ahead = lock(&self.state)
            .heard_ahead
            .take()
            .filter(|h| (h.id, h.samples, h.refine) == (task.id, task.pcm.len(), refine));
        let (mut res, ms) = match ahead {
            Some(h) => (h.res, h.ms),
            None => self.hear(&task.pcm, &task.src, refine, task.gen, task.hist_gen),
        };
        // for the log only (no text): how sure the model was of what it wrote, and whether it wrote
        // anything. The lines below which a text is not shown are set from these numbers.
        // Not for a hearing that was broken off (stopped, history cleared): it says nothing.
        if self.listen_gen_valid(task.gen) && task.hist_gen == self.hist_gen() {
            self.notify_status(&heard_line(task.id, &task.src, task.pcm.len(), &res));
        }
        if task.src == "ja" && !res.text.is_empty() {
            self.put_care_words_right(&mut res, task.hist_gen);
        }
        self.asr_busy.store(false, Ordering::SeqCst);
        let whole = self.with_cut_denial(&task, &res.text);
        let alone = whole.is_some();
        if let Some(whole) = whole {
            res.text = whole;
            res.refined = false;
        }
        let mut text = res.text.clone();
        if task.src == "ja" && crate::hum::only(&text) {
            text.clear();
        }
        if text.is_empty() || !self.listen_gen_valid(task.gen) || task.hist_gen != self.hist_gen() {
            self.notify_partial(task.id, "", &task.src, 1, 0.0);
            self.update_status();
            return;
        }
        // Punctuation-only changes from the N-best are not reported as corrections.
        let word_change = res.refined && !refine::same_words(&res.text, &res.original);
        let mut ctx_ok = false;
        if task.src == "ja" {
            // A refined result weighs less so a mistake cannot reinforce itself (spec 4.4).
            self.push_ctx_if(
                &text,
                if word_change { CTX_REFINED } else { CTX_ASR },
                task.hist_gen,
            );
            if refine && self.record_refine_ms(res.refine_ms) {
                self.notify_status("ja_refine_auto_off");
            }
        } else {
            // Only confidently recognised speech of the other side may feed context.
            ctx_ok = res.sure && text.chars().count() >= OTHER_MIN_CHARS;
        }
        if word_change {
            self.notify_status("ja_refined");
            self.notify_refined(task.id, &text, &res.original);
        }
        self.notify_partial(task.id, &text, &task.src, 1, ms);
        self.notify_asr(task.id, &text, &task.src, ms);
        self.enqueue_trans(TransTask {
            id: task.id,
            hist_gen: task.hist_gen,
            text: text.clone(),
            src: task.src.clone(),
            dst: task.dst.clone(),
            ctx_ok,
            // the turn before says the opposite
            alone,
        });
        self.show_ready(task.id, &text, &task.src, &task.dst);
        self.update_status();
    }

    /// The sentence before this utterance with its denial, when this is the rest of its last word
    /// (`cut_denial`). The translation made without it says the opposite: it is taken back.
    fn with_cut_denial(&self, task: &AsrTask, text: &str) -> Option<String> {
        if text.is_empty() {
            return None;
        }
        let mut st = lock(&self.state);
        let last = st.last_ja.take();
        if task.src != "ja" || st.history_gen != task.hist_gen {
            return None;
        }
        let now = Instant::now();
        let found = last
            .filter(|l| l.0 > st.cleared_max_id && now - l.2 < CUT_DENIAL_WITHIN)
            .and_then(|l| Some((l.0, crate::cut_denial::joined(&l.1, text)?)));
        let whole = found.as_ref().map_or(text, |f| &f.1).to_string();
        st.last_ja = Some((task.id, whole, now));
        let (id, whole) = found?;
        st.trans_queue.retain(|t| t.id != id);
        st.taken_back = Some(id);
        drop(st);
        self.notify_status(&format!("taken_back:{id}"));
        Some(whole)
    }

    fn run_partial(&self, p: PartialTask) {
        if p.gen != self.listen_gen.load(Ordering::SeqCst) || p.hist_gen != self.hist_gen() {
            return;
        }
        let (res, ms) = self.hear(&p.pcm, &p.src, false, p.gen, p.hist_gen);
        let text = res.text;
        if !text.is_empty()
            && p.gen == self.listen_gen.load(Ordering::SeqCst)
            && p.hist_gen == self.hist_gen()
        {
            self.notify_partial(p.id, &text, &p.src, 0, ms);
        }
    }

    fn trans_loop(&self) {
        mark_worker(Worker::Engine);
        // When PLaMo's caches should be warmed next (None: not before a translation).
        let mut warm_at: Option<Instant> = None;
        while self.workers_running.load(Ordering::SeqCst) {
            let work = {
                let mut st = lock(&self.state);
                loop {
                    if !self.workers_running.load(Ordering::SeqCst) {
                        break Work::Stop;
                    }
                    if let Some(t) = st.trans_queue.pop_front() {
                        // Set with the pop: the ASR worker checks it (under this lock) before a partial preview.
                        self.trans_busy.store(true, Ordering::SeqCst);
                        break Work::Trans(t);
                    }
                    if st.other.is_some() {
                        if self.warm_may_run() {
                            if let Some(o) = st.other.take() {
                                break Work::Other(o);
                            }
                        }
                        // somebody speaks: after that
                        st = self
                            .trans_cv
                            .wait_timeout(st, WARM_RECHECK)
                            .unwrap_or_else(|e| e.into_inner())
                            .0;
                        continue;
                    }
                    let now = Instant::now();
                    st = match warm_at {
                        Some(at) if at <= now && self.warm_may_run() => break Work::Warm,
                        // due but held back: look again soon
                        Some(at) => {
                            let wait = if at <= now { WARM_RECHECK } else { at - now };
                            self.trans_cv
                                .wait_timeout(st, wait)
                                .unwrap_or_else(|e| e.into_inner())
                                .0
                        }
                        None => self.trans_cv.wait(st).unwrap_or_else(|e| e.into_inner()),
                    };
                }
            };
            let task = match work {
                Work::Trans(t) => t,
                Work::Other(o) => {
                    self.run_alternatives(o);
                    continue;
                }
                Work::Warm => {
                    warm_at = self.warm_caches();
                    continue;
                }
                Work::Stop => continue,
            };
            let (id, text, pair) = (
                task.id,
                task.text.clone(),
                format!("{}->{}", task.src, task.dst),
            );
            let r = catch_unwind(AssertUnwindSafe(|| self.run_translation(task)));
            if r.is_err() {
                self.trans_busy.store(false, Ordering::SeqCst);
                // The bubble gets a failed (empty) translation instead of waiting forever;
                // typed text goes back to the input box in the UI.
                self.notify_trans(id, &text, "", &pair, 0.0);
                self.notify_status("decode_error");
                self.update_status();
            }
            // The history changed: its new start goes into the cache while nothing else runs.
            warm_at = Some(Instant::now());
        }
    }

    /// Warming waits while a final recognition runs (on a Core i3 the two would
    /// share cores, and the recognition leads to the next translation) and while
    /// another thread waits for the LLM lock.
    fn warm_may_run(&self) -> bool {
        !self.asr_busy.load(Ordering::SeqCst) && self.llm_wanted.load(Ordering::SeqCst) == 0
    }

    /// Idle work of the translation worker: each direction's history goes into
    /// PLaMo's caches, so the next translation computes only its new input.
    /// Gives way between layers to a queued translation, a final recognition,
    /// a caller of the LLM lock, a cleared conversation or shutdown. Returns
    /// when to warm again.
    fn warm_caches(&self) -> Option<Instant> {
        let hg = self.hist_gen();
        let stop = || {
            if !self.workers_running.load(Ordering::SeqCst) || !self.warm_may_run() {
                return true;
            }
            let st = lock(&self.state);
            !st.trans_queue.is_empty() || st.history_gen != hg
        };
        let r = catch_unwind(AssertUnwindSafe(|| {
            lock(&self.llm).as_mut().map(|tr| tr.warm(hg, &stop))
        }));
        match r {
            Ok(Some(w)) if w.finished => w.next,
            Ok(Some(_)) => Some(Instant::now()), // gave way: again once idle
            _ => None,
        }
    }

    /// A search for other wordings: gives way as `warm_caches`, and ends when it is not
    /// wanted any more.
    fn run_alternatives(&self, o: OtherTask) {
        let wanted = || self.other_wanted.load(Ordering::SeqCst) == o.id;
        let valid = || {
            self.workers_running.load(Ordering::SeqCst)
                && wanted()
                && self.warm_may_run()
                && lock(&self.state).trans_queue.is_empty()
        };
        let tell = |text: &str, back: &str, state: i32| {
            let c = self.callbacks();
            if let (Some(f), true) = (c.alternative, wanted()) {
                let (t, b) = (cs(text), cs(back));
                // SAFETY: a C callback the host registered for our threads.
                unsafe { f(o.id, t.as_ptr(), b.as_ptr(), state, c.user_data) };
            }
        };
        let r = catch_unwind(AssertUnwindSafe(|| {
            let mut llm = lock(&self.llm);
            let tr = llm.as_mut()?;
            tr.set_tone(self.ja_tone.load(Ordering::SeqCst));
            if o.back {
                let r = tr.back_translation(&o.text, &o.src, &o.dst, &valid);
                return r.ok().map(|t| {
                    t.map_or(0, |t| {
                        tell(&t, "", 0);
                        1
                    })
                });
            }
            if let Some((word, chosen)) = &o.word {
                let r = tr.with_word(&o.text, &o.src, &o.dst, (word, chosen), &valid);
                return r.ok().map(|c| {
                    c.map_or(0, |(c, kept)| {
                        tell(&c.text, &c.back, if kept { 0 } else { 3 });
                        1
                    })
                });
            }
            let mut found = |c: crate::alternatives::Choice| tell(&c.text, &c.back, 0);
            tr.alternatives(&o.text, &o.src, &o.dst, &o.shown, &valid, &mut found)
                .ok()
        }));
        tell("", "", if matches!(r, Ok(Some(_))) { 1 } else { 2 });
    }

    fn run_translation(&self, task: TransTask) {
        if task.hist_gen != self.hist_gen() {
            self.trans_busy.store(false, Ordering::SeqCst);
            self.update_status();
            return;
        }
        self.update_status();
        let t1 = Instant::now();
        let valid =
            || self.workers_running.load(Ordering::SeqCst) && task.hist_gen == self.hist_gen();
        let vfn = self.validate.load(Ordering::SeqCst);
        let validator = move |src: &str, sl: &str, out: &str, dl: &str| -> Verdict {
            self.call_validator(vfn, src, sl, out, dl)
        };
        // more translations wait: this one without the earlier turns, to catch up (the phone app's rule)
        let rush = !lock(&self.state).trans_queue.is_empty();
        let outcome = {
            let mut llm = lock(&self.llm);
            match llm.as_mut() {
                Some(tr) if valid() => {
                    tr.sync_history(task.hist_gen);
                    tr.set_rush(rush);
                    tr.set_alone(task.alone);
                    let c = self.callbacks();
                    tr.set_draft(c.draft.map(|f| {
                        let (id, src) = (task.id, cs(&task.text));
                        let pair = cs(&format!("{}->{}", task.src, task.dst));
                        let ud = UserData(c.user_data);
                        Box::new(move |so_far: &str| {
                            let d = cs(so_far);
                            // SAFETY: a C callback the host registered for our threads.
                            unsafe { f(id, src.as_ptr(), d.as_ptr(), pair.as_ptr(), ud.ptr()) };
                        }) as crate::translator::DraftSink
                    }));
                    let ud = UserData(c.user_data);
                    let id = task.id;
                    tr.set_slow(c.status.map(|f| {
                        Box::new(move || {
                            let s = cs(&format!("trans_slow:{id}"));
                            // SAFETY: a C callback the host registered for our threads.
                            unsafe { f(s.as_ptr(), ud.ptr()) };
                        }) as crate::translator::SlowSink
                    }));
                    tr.set_tone(self.ja_tone.load(Ordering::SeqCst));
                    let out =
                        tr.translate(&task.text, &task.src, &task.dst, &valid, Some(&validator));
                    tr.set_draft(None);
                    tr.set_slow(None);
                    out
                }
                _ => Default::default(),
            }
        };
        let tms = t1.elapsed().as_secs_f64() * 1000.0;
        lock(&self.state).times.with(task.id, |t| {
            t.begun = Some(t1);
            t.made = Some(Instant::now());
            t.done(&task.src, &task.dst, &task.text, &outcome);
        });
        self.trans_busy.store(false, Ordering::SeqCst);
        let tr = outcome.text;
        let mut shown = false;
        let wrong = lock(&self.state).taken_back == Some(task.id);
        if task.hist_gen == self.hist_gen() && !wrong {
            self.notify_trans(
                task.id,
                &task.text,
                &tr,
                &format!("{}->{}", task.src, task.dst),
                tms,
            );
            shown = true;
            // A cut-off translation is not reliable context.
            if task.ctx_ok
                && task.dst == "ja"
                && !tr.is_empty()
                && outcome.err == Default::default()
            {
                self.push_ctx_if(&tr, CTX_TRANS, task.hist_gen);
            }
        }
        self.update_status();
        if let Some(st) = outcome.err.status() {
            self.notify_status(st);
        }
        // Warnings for the reader; the translation is still shown.
        if shown && !tr.is_empty() {
            if task.dst == "ne" && crate::drafts::is_draft(&tr) {
                self.notify_status("phrase_draft");
            }
            let said = if outcome.input.is_empty() {
                &task.text
            } else {
                &outcome.input
            };
            // 5 mg must not become 500 g, nor 5 g
            let doubt_numbers = !text_util::numbers_consistent(said, &tr)
                || !crate::check::units::units_consistent(said, &tr);
            if !text_util::script_matches(&tr, &task.dst) {
                self.notify_status("check_language");
            } else if !outcome.issues.is_empty() {
                let also = if doubt_numbers && !outcome.issues.contains("NUMBER_LOST") {
                    ",NUMBER_LOST"
                } else {
                    ""
                };
                self.notify_status(&format!("check_meaning:{}{also}", outcome.issues));
            } else if doubt_numbers {
                self.notify_status("check_numbers");
            }
        }
    }

    fn call_validator(&self, vfn: usize, src: &str, sl: &str, out: &str, dl: &str) -> Verdict {
        if vfn == 0 {
            // Built-in checks (crate::check): no host call, safe on any thread.
            let (score, issues) = crate::check::score(src, sl, out, dl);
            return Verdict {
                score,
                issues: crate::check::hard_kinds(&issues),
            };
        }
        // SAFETY: vfn was stored from a non-null ValidateCb.
        let f: unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
            *mut c_char,
            i32,
            *mut c_void,
        ) -> i32 = unsafe { std::mem::transmute(vfn) };
        let ud = self.validate_ud.load(Ordering::SeqCst);
        let mut buf = [0u8; 256];
        let (a, b, c, d) = (cs(src), cs(sl), cs(out), cs(dl));
        let sc = unsafe {
            f(
                a.as_ptr(),
                b.as_ptr(),
                c.as_ptr(),
                d.as_ptr(),
                buf.as_mut_ptr() as *mut c_char,
                buf.len() as i32,
                ud,
            )
        };
        buf[buf.len() - 1] = 0;
        let end = buf.iter().position(|&x| x == 0).unwrap_or(0);
        Verdict {
            score: if sc < 0 { -1 } else { sc },
            issues: String::from_utf8_lossy(&buf[..end]).into_owned(),
        }
    }

    // ---- notifications -----------------------------------------------------

    fn update_status(&self) {
        let (has_asr_q, has_trans_q) = {
            let st = lock(&self.state);
            (!st.asr_queue.is_empty(), !st.trans_queue.is_empty())
        };
        // No.39: do not report "idle" while queued tasks are still pending.
        let s = if self.trans_busy.load(Ordering::SeqCst) || has_trans_q {
            "translating"
        } else if self.asr_busy.load(Ordering::SeqCst) || has_asr_q {
            "recognizing"
        } else if self.is_listening.load(Ordering::SeqCst) {
            "listening"
        } else {
            "idle"
        };
        self.notify_status(s);
    }

    /// A copy of the callbacks: the host is called without our lock held, so
    /// it may call any function of the API (set_callbacks too) from a callback.
    fn callbacks(&self) -> Callbacks {
        *lock(&self.cb)
    }

    /// What the noise reducer did, into the log.
    fn noise_notes(&self) {
        for n in self.asr.take_notes() {
            self.notify_status(&n);
        }
    }

    fn notify_status(&self, s: &str) {
        let c = self.callbacks();
        if let Some(f) = c.status {
            let a = cs(s);
            unsafe { f(a.as_ptr(), c.user_data) };
        }
    }
    fn notify_asr(&self, id: i64, t: &str, l: &str, ms: f64) {
        let c = self.callbacks();
        if let Some(f) = c.asr {
            let (a, b) = (cs(t), cs(l));
            unsafe { f(id, a.as_ptr(), b.as_ptr(), ms, c.user_data) };
        }
    }
    fn notify_refined(&self, id: i64, refined: &str, original: &str) {
        let c = self.callbacks();
        if let Some(f) = c.refined {
            let (a, b) = (cs(refined), cs(original));
            unsafe { f(id, a.as_ptr(), b.as_ptr(), c.user_data) };
        }
    }
    fn notify_partial(&self, id: i64, t: &str, l: &str, is_final: i32, ms: f64) {
        let c = self.callbacks();
        if let Some(f) = c.partial {
            let (a, b) = (cs(t), cs(l));
            unsafe { f(id, a.as_ptr(), b.as_ptr(), is_final, ms, c.user_data) };
        }
    }
    fn notify_trans(&self, id: i64, s: &str, tr: &str, pair: &str, ms: f64) {
        let c = self.callbacks();
        if let Some(f) = c.trans {
            let (a, b, p) = (cs(s), cs(tr), cs(pair));
            unsafe { f(id, a.as_ptr(), b.as_ptr(), p.as_ptr(), ms, c.user_data) };
        }
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

/// `heard: #7 vi score -0.42, 9 tokens, sure, 2300 ms of sound`; a model that gives no score (Japanese)
/// has `score -`, a text that is not written `nothing`.
fn heard_line(id: i64, lang: &str, samples: usize, res: &crate::asr::AsrResult) -> String {
    let score = if res.n_tokens > 0 {
        format!("{:.2}", res.avg_logprob)
    } else {
        "-".to_string()
    };
    let what = if res.text.is_empty() {
        "nothing"
    } else if res.n_tokens == 0 {
        "text"
    } else if res.sure {
        "sure"
    } else {
        "unsure"
    };
    format!(
        "heard: #{id} {lang} score {score}, {} tokens, {what}, {} ms of sound",
        res.n_tokens,
        samples / 16
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_line_of_a_hearing_holds_no_text() {
        let mut r = crate::asr::AsrResult {
            text: "xin chào".into(),
            avg_logprob: -1.52,
            n_tokens: 4,
            ..Default::default()
        };
        assert_eq!(
            heard_line(7, "vi", 36800, &r),
            "heard: #7 vi score -1.52, 4 tokens, unsure, 2300 ms of sound"
        );
        r.sure = true;
        assert!(heard_line(7, "vi", 16000, &r).contains(", sure, 1000 ms"));
        r.text.clear();
        assert!(heard_line(7, "vi", 16000, &r).contains(", nothing, "));
        let ja = crate::asr::AsrResult {
            text: "こんにちは".into(),
            ..Default::default()
        };
        assert_eq!(
            heard_line(8, "ja", 16000, &ja),
            "heard: #8 ja score -, 0 tokens, text, 1000 ms of sound"
        );
    }
}
