//! Runs the ASR engine on 16 kHz mono 16-bit WAV files (developer check).
//! Usage: asr_check MODEL_DIR LANG REFINE(0|1) LIST
//! LIST lines: WAV_PATH [TAB CONTEXT1|CONTEXT2...]
//! Prints: WAV TAB TEXT TAB ORIGINAL TAB REFINED TAB N_TOKENS TAB AVG_LOGPROB
//! (and the time of each file to stderr). MAGI_THREADS: threads (default 4).
//! ASR_CHECK_RELEASE=1: the partner models are let go before every file (and loaded again).
//! Vietnamese goes to VietASR when its files are in MODEL_DIR (MAGI_NO_VIETASR=1: to Whisper).
use magi_core::asr::AsrEngine;
use magi_core::refine::ContextItem;

fn read_wav(p: &str) -> Vec<f32> {
    let b = std::fs::read(p).unwrap_or_default();
    if b.len() < 44 {
        return Vec::new();
    }
    b[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = &a[1];
    let e = AsrEngine::default();
    let zip = ["Parakeet_ja_v5.zip", "Parakeet_ja_v4.zip"]
        .map(|n| format!("{d}/{n}"))
        .into_iter()
        .find(|z| std::path::Path::new(z).is_file());
    let ja = if let Some(zip) = zip {
        [zip.clone(), zip.clone(), zip]
    } else {
        ["encoder.int8.onnx", "decoder_joint.int8.onnx", "tokens.txt"].map(|n| format!("{d}/{n}"))
    };
    let ok = e.init(
        &ja[0],
        &ja[1],
        &ja[2],
        &format!("{d}/Parakeet_ne_v2.zip"),
        // VietASR when its files are there (MAGI_NO_VIETASR=1: Whisper hears Vietnamese)
        if std::env::var("MAGI_NO_VIETASR").is_ok() {
            ""
        } else {
            d.as_str()
        },
        &format!("{d}/Whisper_encoder.onnx"),
        &format!("{d}/Whisper_decoder.onnx"),
        &format!("{d}/whisper_tokens.txt"),
        // MAGI_THREADS: threads of the speech models (default 4)
        std::env::var("MAGI_THREADS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(4),
    );
    eprintln!(
        "init {ok} nepali {} whisper {}",
        e.has_nepali(),
        e.has_whisper()
    );
    let refine = a[3] == "1";
    for line in std::fs::read_to_string(&a[4]).unwrap().lines() {
        let mut parts = line.split('\t');
        let wav = parts.next().unwrap_or("");
        let ctx: Vec<ContextItem> = parts
            .next()
            .unwrap_or("")
            .split('|')
            .filter(|s| !s.is_empty())
            .map(|s| ContextItem {
                text: s.to_string(),
                weight: 1.0,
            })
            .collect();
        if std::env::var_os("ASR_CHECK_RELEASE").is_some() {
            let before = magi_core::platform::memory().used_now >> 20;
            let gone = e.release_unused(std::time::Duration::ZERO, "");
            eprintln!(
                "let go {gone:?}, {before} -> {} MB used",
                magi_core::platform::memory().used_now >> 20
            );
        }
        let t0 = std::time::Instant::now();
        let r = e.transcribe_ex(&read_wav(wav), &a[2], refine, &ctx);
        eprintln!("{wav}\t{} ms", t0.elapsed().as_millis());
        println!(
            "{wav}\t{}\t{}\t{}\t{}\t{:.4}{}",
            r.text,
            r.original,
            r.refined as i32,
            r.n_tokens,
            r.avg_logprob,
            if std::env::var_os("ASR_CHECK_NOSPEECH").is_some() {
                format!("\t{:.3}", r.no_speech_prob)
            } else {
                String::new()
            }
        );
    }
}
