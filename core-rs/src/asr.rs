//! Speech recognition on ONNX Runtime: Parakeet TDT (Japanese) with the
//! context refine N-best, and Whisper (Nepali, Vietnamese).
//!
//! Threading: the sessions sit behind one mutex (the ASR worker is their only
//! user). A run in progress can be cancelled from any thread: its RunOptions
//! are registered under a second, short-held lock, and `request_abort` /
//! `cancel_current_if` terminate them.

use crate::fbank;
use crate::refine::{self, Candidate, ContextItem, Scorer};
use ort::ep;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{RunOptions, Session, SessionInputValue};
use ort::value::{DynValue, Tensor, TensorElementType, ValueType};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// Result of one final transcription.
#[derive(Default, Clone, Debug)]
pub struct AsrResult {
    /// text to use (refined when `refined`)
    pub text: String,
    /// greedy text when refined, else empty
    pub original: String,
    pub refined: bool,
    /// extra decoding time spent on N-best + re-ranking
    pub refine_ms: f64,
    /// Whisper: mean log probability of the text tokens
    pub avg_logprob: f32,
    pub n_tokens: usize,
    /// Whisper: probability of <|nospeech|> at the first step
    pub no_speech_prob: f32,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The process-wide ONNX Runtime environment (loaded once from onnxruntime.dll).
fn environment() -> Option<&'static ort::environment::Environment> {
    static ENV: OnceLock<Option<ort::environment::Environment>> = OnceLock::new();
    ENV.get_or_init(|| {
        let path = crate::platform::onnxruntime_path();
        ort::init_from(path).ok()?.with_name("MagiASR").build().ok()
    })
    .as_ref()
}

fn open_session(path: &str, threads: usize) -> Option<Session> {
    if path.is_empty() {
        return None;
    }
    let env = environment()?;
    let b = Session::builder(env).ok()?;
    let b = b.with_intra_threads(threads).ok()?;
    let b = b.with_inter_threads(1).ok()?;
    let b = b.with_parallel_execution(false).ok()?;
    let b = b
        .with_optimization_level(GraphOptimizationLevel::All)
        .ok()?;
    let b = b
        .with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()])
        .ok()?;
    let mut b = b
        .with_config_entry("session.set_denormal_as_zero", "1")
        .ok()?;
    b.commit_from_file(path).ok()
}

fn tensor_info(t: &ValueType) -> (Option<TensorElementType>, Vec<i64>) {
    (
        t.tensor_type(),
        t.tensor_shape().map(|s| s.to_vec()).unwrap_or_default(),
    )
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_ascii_lowercase().contains(needle)
}
fn is_state_h(nm: &str) -> bool {
    ["states.1", "state1", "_h", "h_", "hidden"]
        .iter()
        .any(|n| contains_ci(nm, n))
        || nm == "h"
}
fn is_state_c(nm: &str) -> bool {
    ["states.2", "state2", "_c", "c_", "cell"]
        .iter()
        .any(|n| contains_ci(nm, n))
        || nm == "c"
}

/// Length to keep when the tail of ids repeats a block of 1-8 tokens (a
/// decoding loop), else ids.len(). The repeating tail must be at least 10
/// tokens and 3 periods long; one period of it is kept.
pub fn repetition_cut(ids: &[i64]) -> usize {
    let n = ids.len();
    for p in 1..=8 {
        let need = (3 * p).max(10);
        if n < need {
            continue;
        }
        let mut len = 0;
        while len + p < n && ids[n - 1 - len] == ids[n - 1 - len - p] {
            len += 1;
        }
        len += p;
        if len >= need {
            return n - len + p;
        }
    }
    n
}

fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut val, mut bits) = (0u32, -8i32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        val = (val << 6) + v as u32;
        bits += 6;
        if bits >= 0 {
            out.push(((val >> bits) & 0xFF) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

fn gpt2_byte_decoder() -> &'static HashMap<char, u8> {
    static T: OnceLock<HashMap<char, u8>> = OnceLock::new();
    T.get_or_init(|| {
        let mut bs: Vec<u32> = (33..=126).chain(161..=172).chain(174..=255).collect();
        let mut cs = bs.clone();
        let mut n = 0;
        for b in 0..256u32 {
            if !bs.contains(&b) {
                bs.push(b);
                cs.push(256 + n);
                n += 1;
            }
        }
        bs.iter()
            .zip(cs.iter())
            .filter_map(|(&b, &c)| char::from_u32(c).map(|ch| (ch, b as u8)))
            .collect()
    })
}

fn is_special(tok: &str) -> bool {
    tok.len() >= 4 && tok.starts_with("<|") && tok.ends_with("|>")
}

/// Trims an incomplete UTF-8 sequence at the end (the bytes are kept as a String afterwards).
fn bytes_to_string(mut b: Vec<u8>) -> String {
    loop {
        match std::str::from_utf8(&b) {
            Ok(_) => break,
            Err(e) if e.error_len().is_none() => b.truncate(e.valid_up_to()),
            Err(_) => return crate::text_util::strip_invalid_utf8(&b),
        }
    }
    String::from_utf8(b).unwrap_or_default()
}

fn detokenize_sp(ids: &[usize], vocab: &[String]) -> String {
    let mut out = String::new();
    for &id in ids {
        let Some(tok) = vocab.get(id) else { continue };
        if matches!(
            tok.as_str(),
            "<blk>" | "<blank>" | "<unk>" | "<pad>" | "<s>" | "</s>"
        ) {
            continue;
        }
        for (i, part) in tok.split('\u{2581}').enumerate() {
            if i > 0 && !out.is_empty() {
                out.push(' ');
            }
            out.push_str(part);
        }
    }
    out.trim_end_matches(' ').to_string()
}

fn load_vocab(path: &str) -> Vec<String> {
    let mut dst: Vec<String> = Vec::new();
    if path.is_empty() {
        return dst;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return dst;
    };
    let text = String::from_utf8_lossy(&bytes);
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if let Some(sp) = line.rfind(' ') {
            let num = &line[sp + 1..];
            if !num.is_empty() && num.len() <= 6 && num.bytes().all(|b| b.is_ascii_digit()) {
                let id: usize = num.parse().unwrap_or(usize::MAX);
                if id < 200_000 {
                    if id >= dst.len() {
                        dst.resize(id + 1, String::new());
                    }
                    dst[id] = line[..sp].to_string();
                }
                continue;
            }
        }
        dst.push(line.to_string());
    }
    dst
}

#[derive(Default)]
struct Models {
    threads: usize,
    parakeet_enc_path: String,
    parakeet_dec_path: String,
    parakeet_enc: Option<Session>,
    parakeet_dec: Option<Session>,
    parakeet_vocab: Vec<String>,
    parakeet_blank: usize,
    whisper_enc: Option<Session>,
    /// First step: prompt + audio -> logits and both key/value caches.
    whisper_dec: Option<Session>,
    /// Later steps: one token + caches -> logits and the grown self-attention cache.
    whisper_past: Option<Session>,
    whisper_layers: usize,
    whisper_vocab: Vec<String>,
    whisper_ids: HashMap<String, i64>,
    whisper_gpt2: bool,
    whisper_base64: bool,
}

pub struct AsrEngine {
    models: Mutex<Models>,
    lexicon: Mutex<Vec<String>>,
    /// RunOptions of the transcription in progress; request_abort() terminates it.
    active: Mutex<Option<Arc<RunOptions>>>,
    abort: AtomicBool,
    has_whisper: AtomicBool,
    whisper_unsupported: AtomicBool,
}

impl Default for AsrEngine {
    fn default() -> Self {
        AsrEngine {
            models: Mutex::new(Models::default()),
            lexicon: Mutex::new(refine::default_lexicon()),
            active: Mutex::new(None),
            abort: AtomicBool::new(false),
            has_whisper: AtomicBool::new(false),
            whisper_unsupported: AtomicBool::new(false),
        }
    }
}

struct Abort;

/// Whisper's sample_len: at most this many text tokens per utterance.
const WHISPER_MAX_TOKENS: usize = 224;

/// Greedy decoding state shared by both decoders.
#[derive(Default)]
struct Greedy {
    ids: Vec<i64>,
    lp_sum: f64,
    lp_n: usize,
    p_nospeech: f64,
}

impl Greedy {
    /// Takes the logits of one step (shape [1, seq, vocab]); returns the next
    /// token, or None at <|endoftext|>, a decoding loop or bad output.
    fn step(
        &mut self,
        lsh: &[i64],
        lg: &[f32],
        first: bool,
        eot: i64,
        nospeech: i64,
    ) -> Option<i64> {
        if lsh.len() < 3 || lsh[1] <= 0 || lsh[2] <= 0 {
            return None;
        }
        let (seq, voc) = (lsh[1] as usize, lsh[2] as usize);
        if lg.len() < seq * voc {
            return None;
        }
        // <|nospeech|> probability at the SOT position on the first step (No.19).
        if first && nospeech >= 0 && (nospeech as usize) < voc {
            let row = &lg[..voc];
            let mx = row.iter().fold(-1e30f32, |a, &b| a.max(b));
            let sum: f64 = row.iter().map(|&v| ((v - mx) as f64).exp()).sum();
            self.p_nospeech = ((row[nospeech as usize] - mx) as f64).exp() / sum.max(1e-12);
        }
        // Only text tokens and <|endoftext|> may follow.
        let last = &lg[(seq - 1) * voc..seq * voc];
        let allowed = voc.min((eot + 1).max(0) as usize);
        let (mut nid, mut bv) = (eot, -1e30f32);
        for (v, &x) in last[..allowed].iter().enumerate() {
            if x > bv {
                bv = x;
                nid = v as i64;
            }
        }
        if nid == eot {
            return None;
        }
        let mx = last.iter().fold(-1e30f32, |a, &b| a.max(b));
        let se: f64 = last.iter().map(|&v| ((v - mx) as f64).exp()).sum();
        self.lp_sum += (bv - mx) as f64 - se.max(1e-30).ln();
        self.lp_n += 1;
        self.ids.push(nid);
        let keep = repetition_cut(&self.ids);
        if keep < self.ids.len() {
            self.ids.truncate(keep);
            return None;
        }
        Some(nid)
    }
}

/// Output of the first decoder step.
struct FirstStep {
    shape: Vec<i64>,
    logits: Vec<f32>,
    self_kv: Vec<[DynValue; 2]>,
    cross_kv: Vec<[DynValue; 2]>,
}

fn ids_tensor(ids: &[i64]) -> Result<DynValue, Abort> {
    Ok(
        Tensor::from_array((vec![1i64, ids.len() as i64], ids.to_vec()))
            .map_err(|_| Abort)?
            .into_dyn(),
    )
}

/// Whisper_decoder_with_past.onnx in the folder of the first-step decoder.
pub fn whisper_past_path(dec: &str) -> String {
    match std::path::Path::new(dec).parent() {
        Some(d) if !dec.is_empty() => d
            .join("Whisper_decoder_with_past.onnx")
            .to_string_lossy()
            .into_owned(),
        _ => String::new(),
    }
}

/// Number of decoder layers when `dec` (first step) and `past` (cached steps)
/// are the Whisper decoder pair with a key/value cache
/// (onnx-community decoder_model + decoder_with_past_model), else None.
fn whisper_kv_layers(dec: &Session, past: &Session) -> Option<usize> {
    let has_in = |s: &Session, n: &str| {
        s.inputs()
            .iter()
            .any(|i| i.name() == n && i.dtype().tensor_type() == Some(TensorElementType::Int64))
    };
    let has_out = |s: &Session, n: &str| s.outputs().iter().any(|o| o.name() == n);
    let has_f32_in = |s: &Session, n: &str| {
        s.inputs()
            .iter()
            .any(|i| i.name() == n && i.dtype().tensor_type() == Some(TensorElementType::Float32))
    };
    if !has_in(dec, "input_ids")
        || !has_f32_in(dec, "encoder_hidden_states")
        || !has_in(past, "input_ids")
        || !has_out(dec, "logits")
        || !has_out(past, "logits")
    {
        return None;
    }
    let mut layers = 0;
    while has_out(dec, &format!("present.{layers}.decoder.key")) {
        for k in [
            "decoder.key",
            "decoder.value",
            "encoder.key",
            "encoder.value",
        ] {
            if !has_out(dec, &format!("present.{layers}.{k}"))
                || !has_f32_in(past, &format!("past_key_values.{layers}.{k}"))
            {
                return None;
            }
        }
        for k in ["decoder.key", "decoder.value"] {
            if !has_out(past, &format!("present.{layers}.{k}")) {
                return None;
            }
        }
        layers += 1;
    }
    // Every input of the cached decoder is one this code gives.
    (layers > 0 && past.inputs().len() == 1 + 4 * layers).then_some(layers)
}

/// Mean log probability below which Whisper's text is dropped (OpenAI's
/// logprob_threshold). Real ne/vi speech in tests stays above -0.5.
const WHISPER_MIN_LOGPROB: f32 = -1.0;

impl AsrEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn init(
        &self,
        p_enc: &str,
        p_dec: &str,
        p_vocab: &str,
        w_enc: &str,
        w_dec: &str,
        w_vocab: &str,
        threads: usize,
    ) -> bool {
        let mut m = lock(&self.models);
        self.abort.store(false, Ordering::SeqCst);
        *m = Models::default();
        self.has_whisper.store(false, Ordering::SeqCst);
        self.whisper_unsupported.store(false, Ordering::SeqCst);
        // Words of the previous model folder's care_lexicon_ja.txt do not carry over.
        *lock(&self.lexicon) = refine::default_lexicon();
        m.threads = threads.clamp(1, 4);
        m.parakeet_enc_path = p_enc.to_string();
        m.parakeet_dec_path = p_dec.to_string();
        m.parakeet_vocab = load_vocab(p_vocab);
        m.whisper_vocab = load_vocab(w_vocab);
        m.parakeet_blank = m.parakeet_vocab.len().saturating_sub(1);
        if let Some(i) = m
            .parakeet_vocab
            .iter()
            .position(|t| t == "<blk>" || t == "<blank>")
        {
            m.parakeet_blank = i;
        }
        let mut ids = HashMap::new();
        let mut gpt2 = false;
        for (i, t) in m.whisper_vocab.iter().enumerate() {
            if !t.is_empty() {
                ids.insert(t.clone(), i as i64);
            }
            if t.contains('Ġ') {
                gpt2 = true;
            }
        }
        m.whisper_ids = ids;
        m.whisper_gpt2 = gpt2;
        m.whisper_base64 = !gpt2 && m.whisper_vocab.len() > 220 && m.whisper_vocab[220] == "IA==";

        if m.parakeet_vocab.is_empty() || !Self::load_parakeet(&mut m) {
            return false;
        }
        if !w_enc.is_empty() && !w_dec.is_empty() && !m.whisper_vocab.is_empty() {
            self.load_whisper(&mut m, w_enc, w_dec);
        }
        true
    }

    fn load_parakeet(m: &mut Models) -> bool {
        m.parakeet_enc = open_session(&m.parakeet_enc_path, m.threads);
        m.parakeet_dec = open_session(&m.parakeet_dec_path, m.threads);
        if m.parakeet_enc.is_none() || m.parakeet_dec.is_none() {
            m.parakeet_enc = None;
            m.parakeet_dec = None;
            return false;
        }
        true
    }

    fn load_whisper(&self, m: &mut Models, enc: &str, dec: &str) {
        // The cached decoder sits next to the first-step decoder.
        let past = whisper_past_path(dec);
        let e = open_session(enc, m.threads);
        let d = open_session(dec, m.threads);
        let p = open_session(&past, m.threads);
        let layers = match (&e, &d, &p) {
            (Some(_), Some(d), Some(p)) => whisper_kv_layers(d, p),
            _ => None,
        };
        if let Some(l) = layers {
            m.whisper_enc = e;
            m.whisper_dec = d;
            m.whisper_past = p;
            m.whisper_layers = l;
            self.has_whisper.store(true, Ordering::SeqCst);
        } else if e.is_some() && d.is_some() && std::path::Path::new(&past).exists() {
            // Files there but not the expected model (e.g. an old export).
            self.whisper_unsupported.store(true, Ordering::SeqCst);
        }
    }

    pub fn has_whisper(&self) -> bool {
        self.has_whisper.load(Ordering::SeqCst)
    }
    pub fn whisper_unsupported(&self) -> bool {
        self.whisper_unsupported.load(Ordering::SeqCst)
    }

    /// Also cancels an ONNX Runtime run in progress (a long encoder pass).
    pub fn request_abort(&self) {
        self.abort.store(true, Ordering::SeqCst);
        if let Some(ro) = lock(&self.active).as_ref() {
            let _ = ro.terminate();
        }
    }
    pub fn clear_abort(&self) {
        self.abort.store(false, Ordering::SeqCst);
    }

    /// Terminates the run in progress if `pred()` is true. `pred` is evaluated
    /// under the lock that registers a run, so a run that starts afterwards is never hit.
    pub fn cancel_current_if(&self, pred: impl FnOnce() -> bool) {
        let a = lock(&self.active);
        if let Some(ro) = a.as_ref() {
            if pred() {
                let _ = ro.terminate();
            }
        }
    }

    /// Words added to the built-in caregiving lexicon (care_lexicon_ja.txt). -1 when the file cannot be read.
    pub fn load_care_lexicon(&self, path: &str) -> i32 {
        let Ok(bytes) = std::fs::read(path) else {
            return -1;
        };
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
        let words: Vec<String> = text
            .split('\n')
            .map(|l| {
                l.trim_end_matches(['\r', ' ', '\t'])
                    .trim_start_matches([' ', '\t'])
            })
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .take(2000)
            .map(str::to_string)
            .collect();
        let n = words.len() as i32;
        let mut lex = refine::default_lexicon();
        lex.extend(words);
        *lock(&self.lexicon) = lex;
        n
    }

    /// Greedy transcription (partial previews).
    pub fn transcribe(&self, pcm: &[f32], lang: &str) -> String {
        self.transcribe_ex(pcm, lang, false, &[]).text
    }

    /// Final transcription. For Japanese with refine, N-best candidates are
    /// re-ranked with ctx and the caregiving lexicon.
    pub fn transcribe_ex(
        &self,
        pcm: &[f32],
        lang: &str,
        ja_refine: bool,
        ctx: &[ContextItem],
    ) -> AsrResult {
        let mut r = AsrResult::default();
        if self.abort.load(Ordering::SeqCst) {
            return r;
        }
        // Whisper writes video-outro phrases for noise (voice.rs); no voice, no recognition.
        if lang != "ja" && !crate::voice::has_voice(pcm) {
            return r;
        }
        let mut m = lock(&self.models);
        if self.abort.load(Ordering::SeqCst) || fbank::is_silent_pcm(pcm) {
            return r;
        }
        let Ok(ro) = RunOptions::new() else { return r };
        let ro = Arc::new(ro);
        *lock(&self.active) = Some(ro.clone());
        if !self.abort.load(Ordering::SeqCst) {
            let res = if lang == "ja" {
                if (m.parakeet_enc.is_none() || m.parakeet_dec.is_none())
                    && !Self::load_parakeet(&mut m)
                {
                    Err(Abort)
                } else {
                    let lexicon = lock(&self.lexicon).clone();
                    self.run_parakeet(&mut m, &ro, pcm, ja_refine, ctx, &lexicon, &mut r)
                }
            } else if m.whisper_enc.is_some() && m.whisper_dec.is_some() && m.whisper_past.is_some()
            {
                self.run_whisper(&mut m, &ro, pcm, lang, &mut r)
            } else {
                Ok(())
            };
            if res.is_err() {
                r = AsrResult::default();
            }
        }
        *lock(&self.active) = None;
        // Both texts: a repeat collapsed in one only would read as a correction.
        r.text = crate::text_util::collapse_repeat(&r.text);
        if !r.original.is_empty() {
            r.original = crate::text_util::collapse_repeat(&r.original);
        }
        r
    }

    fn check(&self) -> Result<(), Abort> {
        if self.abort.load(Ordering::SeqCst) {
            Err(Abort)
        } else {
            Ok(())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_parakeet(
        &self,
        m: &mut Models,
        ro: &RunOptions,
        pcm: &[f32],
        ja_refine: bool,
        ctx: &[ContextItem],
        lexicon: &[String],
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        let threads = m.threads;
        let vocab = std::mem::take(&mut m.parakeet_vocab);
        let out = (|| {
            let blank = m.parakeet_blank;
            let enc = m.parakeet_enc.as_mut().ok_or(Abort)?;
            let dec = m.parakeet_dec.as_mut().ok_or(Abort)?;
            self.parakeet_inner(
                enc, dec, ro, pcm, ja_refine, ctx, lexicon, &vocab, blank, threads, res,
            )
        })();
        m.parakeet_vocab = vocab;
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn parakeet_inner(
        &self,
        enc: &mut Session,
        dec: &mut Session,
        ro: &RunOptions,
        pcm: &[f32],
        ja_refine: bool,
        ctx: &[ContextItem],
        lexicon: &[String],
        vocab: &[String],
        blank: usize,
        threads: usize,
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        self.check()?;
        let enc_in: Vec<(String, ValueType)> = enc
            .inputs()
            .iter()
            .map(|o| (o.name().to_string(), o.dtype().clone()))
            .collect();
        let enc_out: Vec<(String, ValueType)> = enc
            .outputs()
            .iter()
            .map(|o| (o.name().to_string(), o.dtype().clone()))
            .collect();
        if enc_in.len() < 2 || enc_out.is_empty() {
            return Err(Abort);
        }
        let len_first = contains_ci(&enc_in[0].0, "len");
        let (_, feat_sh) = tensor_info(&enc_in[if len_first { 1 } else { 0 }].1);
        let n_mels = if feat_sh.len() == 3 && feat_sh[1] > 0 {
            feat_sh[1] as usize
        } else {
            80
        };
        if n_mels != 80 && n_mels != 128 {
            return Err(Abort);
        }
        let (mel, frames) = fbank::compute_log_mel(pcm, n_mels, true, 0, false, threads);
        if frames == 0 {
            return Err(Abort);
        }
        self.check()?;
        let mut mel_t = vec![0.0f32; mel.len()];
        for t in 0..frames {
            for k in 0..n_mels {
                mel_t[k * frames + t] = mel[t * n_mels + k];
            }
        }
        let feat = Tensor::from_array(([1usize, n_mels, frames], mel_t))
            .map_err(|_| Abort)?
            .into_dyn();
        let len = Tensor::from_array(([1usize], vec![frames as i64]))
            .map_err(|_| Abort)?
            .into_dyn();
        let inputs: Vec<(String, SessionInputValue)> = if len_first {
            vec![
                (enc_in[0].0.clone(), len.into()),
                (enc_in[1].0.clone(), feat.into()),
            ]
        } else {
            vec![
                (enc_in[0].0.clone(), feat.into()),
                (enc_in[1].0.clone(), len.into()),
            ]
        };
        let enc_outs = enc.run_with_options(inputs, ro).map_err(|_| Abort)?;
        self.check()?;
        let (eshape, edata) = enc_outs[0].try_extract_tensor::<f32>().map_err(|_| Abort)?;
        let eshape: Vec<i64> = eshape.to_vec();
        let enc_data: Vec<f32> = edata.to_vec();
        drop(enc_outs);
        let (_, static_eshape) = tensor_info(&enc_out[0].1);
        if eshape.len() != 3 {
            return Err(Abort);
        }

        let din: Vec<(String, ValueType)> = dec
            .inputs()
            .iter()
            .map(|o| (o.name().to_string(), o.dtype().clone()))
            .collect();
        let dout: Vec<(String, ValueType)> = dec
            .outputs()
            .iter()
            .map(|o| (o.name().to_string(), o.dtype().clone()))
            .collect();
        let n_in = din.len();
        let n_out = dout.len();
        // Strict LSTM state input/output matching (No.20).
        let (mut enc_idx, mut tgt_idx, mut tgt_len_idx, mut st1, mut st2) =
            (0usize, None, None, None, None);
        for (i, (nm, _)) in din.iter().enumerate() {
            if contains_ci(nm, "enc") {
                enc_idx = i;
            } else if contains_ci(nm, "len") {
                tgt_len_idx = Some(i);
            } else if contains_ci(nm, "target")
                || contains_ci(nm, "token")
                || contains_ci(nm, "pred")
            {
                tgt_idx = Some(i);
            } else if is_state_h(nm) && st1.is_none() {
                st1 = Some(i);
            } else if is_state_c(nm) && st2.is_none() {
                st2 = Some(i);
            }
        }
        for i in 0..n_in {
            if i == enc_idx
                || Some(i) == tgt_idx
                || Some(i) == tgt_len_idx
                || Some(i) == st1
                || Some(i) == st2
            {
                continue;
            }
            if st1.is_none() {
                st1 = Some(i);
            } else if st2.is_none() {
                st2 = Some(i);
            }
        }
        if let (Some(a), Some(b)) = (st1, st2) {
            if din[a].0.contains('2') && din[b].0.contains('1') {
                std::mem::swap(&mut st1, &mut st2);
            }
        }
        if tgt_idx.is_none() && n_in >= 2 {
            tgt_idx = Some(if enc_idx == 0 { 1 } else { 0 });
        }
        let (mut ost1, mut ost2) = (None, None);
        for (oi, (nm, _)) in dout.iter().enumerate().skip(1) {
            if is_state_h(nm) && ost1.is_none() {
                ost1 = Some(oi);
            } else if is_state_c(nm) && ost2.is_none() {
                ost2 = Some(oi);
            }
        }
        for (oi, (_, ty)) in dout.iter().enumerate().skip(1) {
            if Some(oi) == ost1
                || Some(oi) == ost2
                || ty.tensor_type() != Some(TensorElementType::Float32)
            {
                continue;
            }
            if ost1.is_none() {
                ost1 = Some(oi);
            } else if ost2.is_none() {
                ost2 = Some(oi);
            }
        }

        let (_, dec_enc_sh) = tensor_info(&din[enc_idx].1);
        let dec_is_2d = dec_enc_sh.len() == 2;
        let mut expected_dim = -1i64;
        let mut time_middle = false;
        if dec_enc_sh.len() == 3 {
            if dec_enc_sh[1] > 1 {
                expected_dim = dec_enc_sh[1];
            } else if dec_enc_sh[2] > 1 {
                expected_dim = dec_enc_sh[2];
                time_middle = true;
            }
        } else if dec_is_2d && dec_enc_sh[1] > 1 {
            expected_dim = dec_enc_sh[1];
        }
        let known = |v: i64| matches!(v, 176 | 256 | 320 | 384 | 512 | 640 | 768 | 1024);
        let dim_first = (expected_dim > 0 && eshape[1] == expected_dim)
            || (expected_dim <= 0
                && static_eshape.len() == 3
                && static_eshape[1] > 0
                && static_eshape[2] <= 0)
            || (expected_dim <= 0 && known(eshape[1]) && !known(eshape[2]));
        let enc_dim = (if dim_first { eshape[1] } else { eshape[2] }) as usize;
        let enc_len = (if dim_first { eshape[2] } else { eshape[1] }) as usize;

        let st_shape = |idx: Option<usize>| -> Vec<i64> {
            match idx {
                Some(i) if i < n_in => tensor_info(&din[i].1)
                    .1
                    .into_iter()
                    .map(|d| if d <= 0 { 1 } else { d })
                    .collect(),
                _ => vec![2, 1, 640],
            }
        };
        let st1_sh = st_shape(st1);
        let st2_sh = st_shape(st2);
        let st1_sz: usize = st1_sh.iter().product::<i64>() as usize;
        let st2_sz: usize = st2_sh.iter().product::<i64>() as usize;
        let tgt_ty = tgt_idx.map(|i| tensor_info(&din[i].1));
        let tgt_i64 = matches!(&tgt_ty, Some((Some(TensorElementType::Int64), _)));
        let tgt_1d = matches!(&tgt_ty, Some((_, s)) if s.len() == 1);
        let len_i64 = tgt_len_idx
            .map(|i| din[i].1.tensor_type() == Some(TensorElementType::Int64))
            .unwrap_or(false);

        let frame_of = |t: usize| -> Vec<f32> {
            (0..enc_dim)
                .map(|d| {
                    if dim_first {
                        enc_data[d * enc_len + t]
                    } else {
                        enc_data[t * enc_dim + d]
                    }
                })
                .collect()
        };

        struct Step {
            logits: Vec<f32>,
            s1: Option<Vec<f32>>,
            s2: Option<Vec<f32>>,
        }
        let mut run_step =
            |ef: &[f32], tok: usize, s1: &[f32], s2: &[f32]| -> Result<Step, Abort> {
                self.check()?;
                let mut inputs: Vec<(String, SessionInputValue)> = Vec::with_capacity(n_in);
                for (i, (name, _)) in din.iter().enumerate() {
                    let v: DynValue = if i == enc_idx {
                        let shape: Vec<i64> = if dec_is_2d {
                            vec![1, enc_dim as i64]
                        } else if time_middle {
                            vec![1, 1, enc_dim as i64]
                        } else {
                            vec![1, enc_dim as i64, 1]
                        };
                        Tensor::from_array((shape, ef.to_vec()))
                            .map_err(|_| Abort)?
                            .into_dyn()
                    } else if Some(i) == tgt_idx {
                        let shape: Vec<i64> = if tgt_1d { vec![1] } else { vec![1, 1] };
                        if tgt_i64 {
                            Tensor::from_array((shape, vec![tok as i64]))
                                .map_err(|_| Abort)?
                                .into_dyn()
                        } else {
                            Tensor::from_array((shape, vec![tok as i32]))
                                .map_err(|_| Abort)?
                                .into_dyn()
                        }
                    } else if Some(i) == tgt_len_idx {
                        if len_i64 {
                            Tensor::from_array((vec![1i64], vec![1i64]))
                                .map_err(|_| Abort)?
                                .into_dyn()
                        } else {
                            Tensor::from_array((vec![1i64], vec![1i32]))
                                .map_err(|_| Abort)?
                                .into_dyn()
                        }
                    } else if Some(i) == st1 {
                        Tensor::from_array((st1_sh.clone(), s1.to_vec()))
                            .map_err(|_| Abort)?
                            .into_dyn()
                    } else if Some(i) == st2 {
                        Tensor::from_array((st2_sh.clone(), s2.to_vec()))
                            .map_err(|_| Abort)?
                            .into_dyn()
                    } else {
                        continue;
                    };
                    inputs.push((name.clone(), v.into()));
                }
                let outs = dec.run_with_options(inputs, ro).map_err(|_| Abort)?;
                let (lsh, lg) = outs[0].try_extract_tensor::<f32>().map_err(|_| Abort)?;
                let total = *lsh.last().unwrap_or(&0) as usize;
                let logits = lg[..total.min(lg.len())].to_vec();
                let state = |idx: Option<usize>, want: usize| -> Option<Vec<f32>> {
                    let i = idx.filter(|&i| i > 0 && i < n_out && i < outs.len())?;
                    let (_, d) = outs[i].try_extract_tensor::<f32>().ok()?;
                    (d.len() == want).then(|| d.to_vec())
                };
                Ok(Step {
                    logits,
                    s1: state(ost1, st1_sz),
                    s2: state(ost2, st2_sz),
                })
            };

        // Log-softmax pieces of one joint output: token part [0, vsz), duration part after it.
        struct Joint {
            vsz: usize,
            log_z: f32,
            dur: usize,
            lp_dur: f32,
            has_dur: bool,
        }
        let analyse = |lg: &[f32]| -> Joint {
            let total = lg.len();
            let vsz = total.min(vocab.len());
            let mx = lg[..vsz].iter().fold(-1e30f32, |a, &b| a.max(b));
            let se: f64 = lg[..vsz].iter().map(|&v| ((v - mx) as f64).exp()).sum();
            let log_z = mx + se.max(1e-30).ln() as f32;
            let mut j = Joint {
                vsz,
                log_z,
                dur: 0,
                lp_dur: 0.0,
                has_dur: total > vsz,
            };
            if total > vsz {
                let d = &lg[vsz..];
                let mut dm = -1e30f32;
                let mut best = 0;
                for (i, &v) in d.iter().enumerate() {
                    if v > dm {
                        dm = v;
                        best = i;
                    }
                }
                let ds: f64 = d.iter().map(|&v| ((v - dm) as f64).exp()).sum();
                j.dur = best;
                j.lp_dur = -(ds.max(1e-30).ln() as f32);
            }
            j
        };
        const MAX_SYMBOLS_PER_FRAME: usize = 6;

        // Greedy TDT decoding; also gives the acoustic score of its path.
        let mut g_ids: Vec<usize> = Vec::new();
        let mut g_score = 0.0f32;
        {
            let mut s1 = vec![0.0f32; st1_sz];
            let mut s2 = vec![0.0f32; st2_sz];
            let mut last = blank;
            let mut t = 0usize;
            while t < enc_len {
                let ef = frame_of(t);
                let mut advance = 1usize;
                for _ in 0..MAX_SYMBOLS_PER_FRAME {
                    let st = run_step(&ef, last, &s1, &s2)?;
                    if st.logits.is_empty() {
                        break;
                    }
                    let j = analyse(&st.logits);
                    let (mut bid, mut bv) = (blank, -1e30f32);
                    for (v, &x) in st.logits[..j.vsz].iter().enumerate() {
                        if x > bv {
                            bv = x;
                            bid = v;
                        }
                    }
                    g_score += (bv - j.log_z) + j.lp_dur;
                    advance = j.dur.max(1);
                    if bid == blank {
                        break;
                    }
                    g_ids.push(bid);
                    last = bid;
                    if let Some(v) = st.s1 {
                        s1 = v;
                    }
                    if let Some(v) = st.s2 {
                        s2 = v;
                    }
                    if j.has_dur && j.dur > 0 {
                        break;
                    }
                    advance = 1; // duration 0 (or no duration head): next symbol on this frame
                }
                t += advance;
            }
        }
        res.text = detokenize_sp(&g_ids, vocab);
        if !ja_refine || res.text.is_empty() {
            return Ok(());
        }

        // N-best by frame-synchronous TDT beam search (spec 5.2).
        let t_begin = Instant::now();
        #[derive(Clone)]
        struct Hyp {
            ids: Vec<usize>,
            s1: Vec<f32>,
            s2: Vec<f32>,
            last: usize,
            score: f32,
            sym: usize,
        }
        const BEAM: usize = 4;
        const SECOND_TOKEN_MARGIN: f32 = 2.5;
        let prune = |v: &mut Vec<Hyp>| {
            v.sort_by(|x, y| {
                y.score
                    .partial_cmp(&x.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut out: Vec<Hyp> = Vec::new();
            for h in v.drain(..) {
                if !out.iter().any(|k| k.ids == h.ids) {
                    out.push(h);
                    if out.len() >= BEAM {
                        break;
                    }
                }
            }
            *v = out;
        };
        let mut buckets: BTreeMap<usize, Vec<Hyp>> = BTreeMap::new();
        buckets.insert(
            0,
            vec![Hyp {
                ids: vec![],
                s1: vec![0.0; st1_sz],
                s2: vec![0.0; st2_sz],
                last: blank,
                score: 0.0,
                sym: 0,
            }],
        );
        let mut finished: Vec<Hyp> = Vec::new();
        while let Some((t, mut pool)) = buckets.pop_first() {
            if t >= enc_len {
                finished.append(&mut pool);
                continue;
            }
            let ef = frame_of(t);
            while !pool.is_empty() {
                prune(&mut pool);
                let mut same_frame = Vec::new();
                for h in &pool {
                    let st = run_step(&ef, h.last, &h.s1, &h.s2)?;
                    if st.logits.is_empty() {
                        continue;
                    }
                    let j = analyse(&st.logits);
                    let (mut top1, mut top2) = (blank, None::<usize>);
                    let (mut v1, mut v2) = (-1e30f32, -1e30f32);
                    for (v, &x) in st.logits[..j.vsz].iter().enumerate() {
                        if x > v1 {
                            v2 = v1;
                            top2 = Some(top1);
                            v1 = x;
                            top1 = v;
                        } else if x > v2 {
                            v2 = x;
                            top2 = Some(v);
                        }
                    }
                    let mut choices = vec![(top1, v1)];
                    if let Some(t2) = top2 {
                        if v1 - v2 < SECOND_TOKEN_MARGIN {
                            choices.push((t2, v2));
                        }
                    }
                    for (tok, val) in choices {
                        let mut nh = h.clone();
                        nh.score += (val - j.log_z) + j.lp_dur;
                        let adv = j.dur.max(1);
                        if tok == blank {
                            nh.sym = 0;
                            buckets.entry(t + adv).or_default().push(nh);
                            continue;
                        }
                        nh.ids.push(tok);
                        nh.last = tok;
                        if let Some(v) = &st.s1 {
                            nh.s1 = v.clone();
                        }
                        if let Some(v) = &st.s2 {
                            nh.s2 = v.clone();
                        }
                        let stay = (!j.has_dur || j.dur == 0) && h.sym + 1 < MAX_SYMBOLS_PER_FRAME;
                        if stay {
                            nh.sym = h.sym + 1;
                            same_frame.push(nh);
                        } else {
                            nh.sym = 0;
                            let step = if j.has_dur && j.dur > 0 { adv } else { 1 };
                            buckets.entry(t + step).or_default().push(nh);
                        }
                    }
                }
                pool = same_frame;
            }
            // Keep bucket sizes bounded before they are popped.
            for v in buckets.values_mut() {
                if v.len() > BEAM * 4 {
                    prune(v);
                }
            }
        }
        prune(&mut finished);

        let mut cands = vec![Candidate {
            text: res.text.clone(),
            acoustic: g_score,
        }];
        for h in &finished {
            if h.ids == g_ids {
                continue;
            }
            let tx = detokenize_sp(&h.ids, vocab);
            if !tx.is_empty() && !cands.iter().any(|c| c.text == tx) {
                cands.push(Candidate {
                    text: tx,
                    acoustic: h.score,
                });
            }
        }
        let scorer = Scorer::new(ctx, lexicon, refine::Params::default());
        let pick = refine::choose(&cands, &scorer);
        res.refine_ms = t_begin.elapsed().as_secs_f64() * 1000.0;
        if pick != 0 {
            res.original = std::mem::take(&mut res.text);
            res.text = cands[pick].text.clone();
            res.refined = true;
        }
        Ok(())
    }

    fn run_whisper(
        &self,
        m: &mut Models,
        ro: &RunOptions,
        pcm: &[f32],
        lang: &str,
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        self.check()?;
        let threads = m.threads;
        let vocab_len = m.whisper_vocab.len();
        let tok = |name: &str, fb: i64| m.whisper_ids.get(name).copied().unwrap_or(fb);
        let enc = m.whisper_enc.as_mut().ok_or(Abort)?;
        let (_, esh) = tensor_info(enc.inputs()[0].dtype());
        if esh.len() >= 2 && esh[1] > 0 && esh[1] != 80 && esh[1] != 128 {
            return Err(Abort);
        }
        let n_mels = if (esh.len() >= 2 && esh[1] == 128)
            || ((esh.len() < 2 || esh[1] <= 0) && vocab_len >= 51866)
        {
            128
        } else {
            80
        };
        let target_f = if esh.len() >= 3 && esh[2] > 0 {
            esh[2] as usize
        } else {
            3000
        };
        let (mel, frames) = fbank::compute_log_mel(pcm, n_mels, false, target_f, true, threads);
        if frames == 0 {
            return Err(Abort);
        }
        self.check()?;
        let mut mel_t = vec![0.0f32; mel.len()];
        for t in 0..frames {
            for k in 0..n_mels {
                mel_t[k * frames + t] = mel[t * n_mels + k];
            }
        }
        let ein = enc.inputs()[0].name().to_string();
        let feat = Tensor::from_array(([1usize, n_mels, frames], mel_t))
            .map_err(|_| Abort)?
            .into_dyn();
        let enc_outs = enc
            .run_with_options(vec![(ein, SessionInputValue::from(feat))], ro)
            .map_err(|_| Abort)?;
        self.check()?;
        let (hs_shape, hs_data) = enc_outs[0].try_extract_tensor::<f32>().map_err(|_| Abort)?;
        let hidden = Tensor::from_array((hs_shape.to_vec(), hs_data.to_vec()))
            .map_err(|_| Abort)?
            .into_dyn();
        drop(enc_outs);

        let v3 = if n_mels == 128 { 1 } else { 0 };
        let sot = tok("<|startoftranscript|>", 50258);
        let lang_id = if lang == "vi" {
            tok("<|vi|>", 50278)
        } else {
            tok("<|ne|>", 50313)
        };
        let trans = tok("<|transcribe|>", 50359 + v3);
        let nospeech = tok("<|nospeech|>", 50362 + v3);
        let nots = tok("<|notimestamps|>", 50363 + v3);
        let eot = tok("<|endoftext|>", 50257);

        let prompt = [sot, lang_id, trans, nots];
        let layers = m.whisper_layers;
        let dec = m.whisper_dec.as_mut().ok_or(Abort)?;
        let first = Self::whisper_first_step(dec, ro, &hidden, &prompt, layers)?;
        let past = m.whisper_past.as_mut().ok_or(Abort)?;
        let g = self.whisper_greedy(past, ro, first, layers, eot, nospeech)?;
        let (out_ids, lp_sum, lp_n, p_nospeech) = (g.ids, g.lp_sum, g.lp_n, g.p_nospeech);
        let avg = if lp_n > 0 {
            (lp_sum / lp_n as f64) as f32
        } else {
            0.0
        };
        res.no_speech_prob = p_nospeech as f32;
        // Whisper skips a segment only when it is also decoded with low confidence.
        if p_nospeech > 0.60 && (lp_n == 0 || avg < -1.0) {
            return Ok(());
        }
        // Very unsure text is noise turned into words (or the wrong language).
        if lp_n > 0 && avg < WHISPER_MIN_LOGPROB {
            return Ok(());
        }
        let text = Self::detokenize_whisper(m, &out_ids);
        if crate::text_util::is_whisper_hallucination(&text) {
            return Ok(());
        }
        if lp_n > 0 {
            res.avg_logprob = avg;
        }
        res.n_tokens = lp_n;
        res.text = text;
        Ok(())
    }

    /// The prompt and the audio through the first-step decoder: its logits and
    /// the key/value caches (self-attention of the prompt, cross-attention of the audio).
    fn whisper_first_step(
        dec: &mut Session,
        ro: &RunOptions,
        hidden: &DynValue,
        prompt: &[i64],
        layers: usize,
    ) -> Result<FirstStep, Abort> {
        let inputs: Vec<(String, SessionInputValue)> = vec![
            ("input_ids".to_string(), ids_tensor(prompt)?.into()),
            ("encoder_hidden_states".to_string(), hidden.into()),
        ];
        let mut outs = dec.run_with_options(inputs, ro).map_err(|_| Abort)?;
        let (lsh, lg) = outs["logits"]
            .try_extract_tensor::<f32>()
            .map_err(|_| Abort)?;
        let (shape, logits) = (lsh.to_vec(), lg.to_vec());
        let mut take = |n: String| outs.remove(n.as_str()).ok_or(Abort);
        let mut self_kv = Vec::with_capacity(layers);
        let mut cross_kv = Vec::with_capacity(layers);
        for l in 0..layers {
            self_kv.push([
                take(format!("present.{l}.decoder.key"))?,
                take(format!("present.{l}.decoder.value"))?,
            ]);
            cross_kv.push([
                take(format!("present.{l}.encoder.key"))?,
                take(format!("present.{l}.encoder.value"))?,
            ]);
        }
        Ok(FirstStep {
            shape,
            logits,
            self_kv,
            cross_kv,
        })
    }

    /// Greedy decoding with the key/value cache: after the first step, one
    /// token per run (decoder_with_past). The audio's cross-attention cache
    /// from the first step is reused as is; nothing is computed twice.
    fn whisper_greedy(
        &self,
        past: &mut Session,
        ro: &RunOptions,
        first: FirstStep,
        layers: usize,
        eot: i64,
        nospeech: i64,
    ) -> Result<Greedy, Abort> {
        let mut g = Greedy::default();
        let FirstStep {
            shape,
            logits,
            mut self_kv,
            cross_kv,
        } = first;
        let Some(mut nid) = g.step(&shape, &logits, true, eot, nospeech) else {
            return Ok(g);
        };
        for _ in 1..WHISPER_MAX_TOKENS {
            self.check()?;
            let mut inputs: Vec<(String, SessionInputValue)> = Vec::with_capacity(layers * 4 + 1);
            inputs.push(("input_ids".to_string(), ids_tensor(&[nid])?.into()));
            for (l, ([k, v], [ck, cv])) in self_kv.drain(..).zip(cross_kv.iter()).enumerate() {
                inputs.push((format!("past_key_values.{l}.decoder.key"), k.into()));
                inputs.push((format!("past_key_values.{l}.decoder.value"), v.into()));
                inputs.push((format!("past_key_values.{l}.encoder.key"), ck.into()));
                inputs.push((format!("past_key_values.{l}.encoder.value"), cv.into()));
            }
            let mut outs = past.run_with_options(inputs, ro).map_err(|_| Abort)?;
            let next = {
                let (lsh, lg) = outs["logits"]
                    .try_extract_tensor::<f32>()
                    .map_err(|_| Abort)?;
                g.step(lsh, lg, false, eot, nospeech)
            };
            let Some(n) = next else { break };
            for l in 0..layers {
                let k = outs
                    .remove(format!("present.{l}.decoder.key").as_str())
                    .ok_or(Abort)?;
                let v = outs
                    .remove(format!("present.{l}.decoder.value").as_str())
                    .ok_or(Abort)?;
                self_kv.push([k, v]);
            }
            nid = n;
        }
        Ok(g)
    }

    fn detokenize_whisper(m: &Models, ids: &[i64]) -> String {
        let toks = ids
            .iter()
            .filter_map(|&i| usize::try_from(i).ok())
            .filter_map(|i| m.whisper_vocab.get(i));
        let out = if m.whisper_base64 {
            let mut b = Vec::new();
            for t in toks.filter(|t| !is_special(t)) {
                match decode_base64(t) {
                    Some(v) => b.extend(v),
                    None => b.extend(t.as_bytes()),
                }
            }
            bytes_to_string(b)
        } else if m.whisper_gpt2 {
            let dec = gpt2_byte_decoder();
            let mut b = Vec::new();
            for t in toks.filter(|t| !is_special(t)) {
                for ch in t.chars() {
                    match dec.get(&ch) {
                        Some(&x) => b.push(x),
                        None => b.extend(ch.to_string().as_bytes()),
                    }
                }
            }
            bytes_to_string(b)
        } else {
            let ids: Vec<usize> = ids
                .iter()
                .filter_map(|&i| usize::try_from(i).ok())
                .collect();
            detokenize_sp(&ids, &m.whisper_vocab)
        };
        out.trim_matches(' ').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_cut() {
        let mut ids: Vec<i64> = (0..5).collect();
        ids.extend(std::iter::repeat_n(7, 12));
        assert_eq!(repetition_cut(&ids), 6);
        let mut ab: Vec<i64> = vec![1, 2, 3];
        for _ in 0..6 {
            ab.extend([8, 9]);
        }
        assert_eq!(repetition_cut(&ab), 5);
        let plain: Vec<i64> = (0..30).collect();
        assert_eq!(repetition_cut(&plain), 30);
    }

    #[test]
    fn detok() {
        let v: Vec<String> = ["<blk>", "▁こん", "にち", "は", "▁Hi"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(detokenize_sp(&[1, 2, 3, 0, 4], &v), "こんにちは Hi");
        assert_eq!(decode_base64("IA==").unwrap(), b" ");
        assert_eq!(bytes_to_string(vec![0xE3, 0x81, 0x82, 0xE3, 0x81]), "あ");
        let d = gpt2_byte_decoder();
        assert_eq!(d.get(&'Ġ'), Some(&b' '));
    }
}
