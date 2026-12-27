//! Plays WAV files (16 kHz mono 16-bit) to the whole app core as if they were spoken into the
//! microphone and prints how long each step of each translation took (request 31).
//! Usage: replay PLAMO_GGUF ASR_DIR FROM TO [early] WAV...
//! `early`: utterances may end at a finished sentence (magi_end_at_sentence).
//! stdout: one JSON object for each translation; stderr: what was heard and written.
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::time::{Duration, Instant};

static HEARD: AtomicI64 = AtomicI64::new(0);
static DONE: AtomicI64 = AtomicI64::new(0);

fn read_wav(p: &str) -> Vec<f32> {
    let b = std::fs::read(p).unwrap_or_default();
    let pcm = b.get(44..).unwrap_or_default().as_chunks::<2>().0;
    pcm.iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect()
}

unsafe extern "C" fn on_asr(_: i64, _: *const c_char, _: *const c_char, _: f64, _: *mut c_void) {
    HEARD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn on_trans(
    id: i64,
    src: *const c_char,
    tr: *const c_char,
    _: *const c_char,
    _: f64,
    _: *mut c_void,
) {
    if let Some(t) = magi_core::take_times(id) {
        println!("{t}");
    }
    let s = |p| CStr::from_ptr(p).to_string_lossy();
    eprintln!("  {} => {}", s(src), s(tr));
    DONE.fetch_add(1, SeqCst);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let c = |s: String| CString::new(s).unwrap();
    let d = &a[2];
    let ja = ["Parakeet_ja_v5.zip", "Parakeet_ja_v4.zip"]
        .map(|n| format!("{d}/{n}"))
        .into_iter()
        .find(|z| std::path::Path::new(z).is_file())
        .expect("no Japanese model in ASR_DIR");
    let ja = c(ja);
    let paths = [
        c(a[1].clone()),
        c(format!("{d}/Parakeet_ne_v2.zip")),
        c(d.clone()),
        c(String::new()),
    ];
    let none = paths[3].as_ptr();
    let config = magi_core::MagiConfig {
        struct_size: std::mem::size_of::<magi_core::MagiConfig>() as i32,
        plamo_model_path: paths[0].as_ptr(),
        lora_path: none,
        parakeet_enc_path: ja.as_ptr(),
        parakeet_dec_path: ja.as_ptr(),
        parakeet_vocab_path: ja.as_ptr(),
        nepali_path: paths[1].as_ptr(),
        vietnamese_path: paths[2].as_ptr(),
        whisper_enc_path: none,
        whisper_dec_path: none,
        whisper_vocab_path: none,
        max_threads: 0,
        max_utterance_ms: 12000,
        vad_silence_ms: 1000,
    };
    assert_eq!(unsafe { magi_core::magi_init(&config) }, 0, "init");
    magi_core::magi_set_callbacks(Some(on_asr), Some(on_trans), None, std::ptr::null_mut());
    let early = a.iter().any(|x| x == "early");
    magi_core::magi_end_at_sentence(early as i32);
    for wav in a[5..].iter().filter(|x| *x != "early") {
        eprintln!("{wav}");
        let pcm = read_wav(wav);
        let speech = Duration::from_millis(pcm.len() as u64 / 16);
        let begun = Instant::now();
        assert!(magi_core::replay(pcm, &a[3], &a[4]), "not started");
        // the recording, its last pause, then until nothing has come for a while
        std::thread::sleep(speech + Duration::from_millis(1500));
        let mut quiet = 0;
        while quiet < 10 && begun.elapsed() < speech + Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(100));
            let w = magi_core::waiting();
            let busy = w.asr + w.trans > 0 || DONE.load(SeqCst) < HEARD.load(SeqCst);
            quiet = if busy { 0 } else { quiet + 1 };
        }
        magi_core::magi_stop_listening();
    }
}
