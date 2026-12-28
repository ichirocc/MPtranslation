//! Speech recognition in Rust: Parakeet TDT (Japanese) with the context
//! refine N-best, IndicConformer (Nepali, nepali.rs), and Whisper
//! (Vietnamese; Nepali too while the Nepali model is not there). The networks
//! (nn::parakeet, nn::whisper) run on the engine's own thread team.
//!
//! Threading: the models sit behind one mutex (the ASR worker is their only
//! user). A run in progress can be cancelled from any thread: its cancel
//! flag is registered under a second, short-held lock, and `request_abort` /
//! `cancel_current_if` raise it; the networks look at it between layers and
//! the decoders between steps.

use crate::fbank;
use crate::nepali::Nepali;
use crate::nn::zip::Zip;
use crate::nn::{parakeet, qgemm, whisper};
use crate::refine::{self, Candidate, ContextItem, Scorer};
use crate::speaker::{self, Speaker};
use crate::team::Team;
use crate::terms::{CareTerms, MyWords};
use crate::vietnamese::Vietnamese;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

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
    /// Nepali model and Whisper: mean log probability of the text tokens
    pub avg_logprob: f32,
    pub n_tokens: usize,
    /// Nepali model and Whisper: confident enough for the text's translation
    /// to serve as context
    pub sure: bool,
    /// Whisper: probability of <|nospeech|> at the first step
    pub no_speech_prob: f32,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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

/// A byte-level token's bytes (GPT-2 characters or base64); special tokens have none.
fn token_bytes(tok: &str, gpt2: bool, base64: bool) -> Vec<u8> {
    if is_special(tok) {
        return Vec::new();
    }
    if base64 {
        return decode_base64(tok).unwrap_or_else(|| tok.as_bytes().to_vec());
    }
    if !gpt2 {
        return tok.as_bytes().to_vec();
    }
    let dec = gpt2_byte_decoder();
    let mut b = Vec::new();
    for ch in tok.chars() {
        match dec.get(&ch) {
            Some(&x) => b.push(x),
            None => b.extend(ch.to_string().as_bytes()),
        }
    }
    b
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

/// Parakeet for Japanese.
struct Japanese {
    enc: parakeet::Encoder,
    dec: parakeet::Decoder,
    vocab: Vec<String>,
    blank: usize,
    /// what puts care terms right: only with the model they were learnt from
    terms: Option<CareTerms>,
}

impl Japanese {
    /// Loads the archive of the Android app (Parakeet_ja_v5.zip) without
    /// unpacking it, or the three files of NVIDIA's model.
    fn load(paths: &[String; 3], team: &Team, kernel: qgemm::Kernel) -> Result<Japanese, String> {
        let [enc, dec, vocab] = paths.each_ref().map(String::as_str);
        let zip = enc.ends_with(".zip").then(|| Zip::open(enc)).transpose()?;
        let (enc, dec) = std::thread::scope(|s| {
            let dec = std::thread::Builder::new()
                .name("magi-load-p-dec".into())
                .spawn_scoped(s, || match &zip {
                    Some(z) => {
                        let (d, j) = (z.model("decoder.int8.onnx")?, z.model("joint.int8.onnx")?);
                        parakeet::Decoder::from_models(&d, &j, team, kernel)
                    }
                    None => parakeet::Decoder::load(dec, team, kernel),
                })
                .ok();
            let enc = match &zip {
                Some(z) => z
                    .model("encoder.int8.onnx")
                    .and_then(|m| parakeet::Encoder::from_model(&m, team, kernel)),
                None => parakeet::Encoder::load(enc, team, kernel),
            };
            (enc, joined(dec))
        });
        let (enc, dec) = (enc?, dec?);
        // With the archive, `vocab` is the archive itself (the app passes its
        // path three times): reading it as a token list would hold about 2 GB
        // for a moment and leave that much in the heap. Its own list is inside.
        let (mut vocab, mut terms) = match &zip {
            Some(_) => (Vec::new(), None),
            None => (load_vocab(vocab), None),
        };
        if let Some(z) = &zip {
            let names = z.bytes("vocab.txt")?;
            vocab = String::from_utf8_lossy(&names)
                .lines()
                .map(str::to_string)
                .collect();
            terms = Some(CareTerms::load(z, &vocab, enc.d)?);
            // the last output is "nothing"
            vocab.push("<blank>".into());
        }
        let blank = vocab
            .iter()
            .position(|t| t == "<blk>" || t == "<blank>")
            .unwrap_or(vocab.len().saturating_sub(1));
        // the vocabulary names the decoder's tokens (blank included)
        if enc.d != dec.enc_dim || dec.tokens != vocab.len() || blank >= dec.tokens {
            return Err("the Japanese model's parts do not fit".into());
        }
        Ok(Japanese {
            enc,
            dec,
            vocab,
            blank,
            terms,
        })
    }
}

/// Silence added behind the speech for the model of the Android app: without it
/// the last syllable is often missing.
const TAIL: usize = fbank::SAMPLE_RATE / 2;

#[derive(Default)]
struct Models {
    threads: usize,
    /// the networks' threads
    team: Option<Team>,
    /// encoder, decoder and vocabulary, or three times the archive with all of them
    japanese_paths: [String; 3],
    japanese: Option<Japanese>,
    nepali: Option<Nepali>,
    vietnamese: Option<Vietnamese>,
    /// the Nepali and the Vietnamese archive, to load again what `release_unused` let go
    nepali_path: String,
    vietnamese_path: String,
    /// when the Nepali and the Vietnamese model were last used (or loaded)
    used: [Option<Instant>; 2],
    whisper_enc: Option<whisper::Encoder>,
    whisper_dec: Option<whisper::Decoder>,
    whisper_vocab: Vec<String>,
    /// every Whisper token's bytes (empty when the vocabulary has none)
    whisper_bytes: Vec<Vec<u8>>,
    whisper_ids: HashMap<String, i64>,
    whisper_gpt2: bool,
    whisper_base64: bool,
}

/// The user's words with their readings, and what looks for them: made at the next Japanese speech, with the model's
/// vocabulary.
#[derive(Default)]
struct Mine {
    rows: String,
    words: Option<Arc<MyWords>>,
}

/// The voice model that cuts a recording where another person begins (speaker), loaded at the first long one.
#[derive(Default)]
enum Voices {
    #[default]
    Off,
    File(String),
    Loaded(Arc<Speaker>),
}

pub struct AsrEngine {
    models: Mutex<Models>,
    lexicon: Mutex<Vec<String>>,
    mine: Mutex<Mine>,
    voices: Mutex<Voices>,
    /// Cancel flag of the transcription in progress; request_abort() raises it.
    active: Mutex<Option<Arc<AtomicBool>>>,
    abort: AtomicBool,
    has_nepali: AtomicBool,
    has_vietnamese: AtomicBool,
    has_whisper: AtomicBool,
    whisper_unsupported: AtomicBool,
    /// Loud noise taken out before the Japanese recognition (setting noise_reducer, on by default).
    noise: Mutex<Noise>,
    noise_on: AtomicBool,
    /// What the noise reducer did, for the log (`take_notes`).
    notes: Mutex<Vec<String>>,
}

/// The noise reducer, loaded at the first noisy Japanese speech.
#[derive(Default)]
struct Noise {
    ear: Option<crate::denoise::Ear>,
    /// too slow or not loadable: not tried again before this
    off_until: Option<Instant>,
}

/// Too slow or not loadable: the noise reducer is not tried again for this long (the phone's RETRY_MS).
const NOISE_RETRY: Duration = Duration::from_secs(5 * 60);

impl Default for AsrEngine {
    fn default() -> Self {
        AsrEngine {
            models: Mutex::new(Models::default()),
            lexicon: Mutex::new(refine::default_lexicon()),
            mine: Mutex::default(),
            voices: Mutex::default(),
            active: Mutex::new(None),
            abort: AtomicBool::new(false),
            has_nepali: AtomicBool::new(false),
            has_vietnamese: AtomicBool::new(false),
            has_whisper: AtomicBool::new(false),
            whisper_unsupported: AtomicBool::new(false),
            noise: Mutex::default(),
            noise_on: AtomicBool::new(true),
            notes: Mutex::default(),
        }
    }
}

struct Abort;

/// The model a loading thread returned; a thread that could not start or
/// panicked is a failed load (a failed Parakeet is loaded again on first use).
fn joined<T>(h: Option<std::thread::ScopedJoinHandle<'_, Result<T, String>>>) -> Result<T, String> {
    match h {
        Some(h) => h
            .join()
            .unwrap_or_else(|_| Err("model loading panicked".into())),
        None => Err("no thread for model loading".into()),
    }
}

/// Whisper's sample_len: at most this many text tokens per utterance.
const WHISPER_MAX_TOKENS: usize = 224;

/// Greedy decoding state of Whisper.
#[derive(Default)]
struct Greedy<'a> {
    ids: Vec<i64>,
    lp_sum: f64,
    lp_n: usize,
    p_nospeech: f64,
    /// the scripts the language may use (None: any)
    script: Option<crate::script::Filter<'a>>,
}

/// One decoding step's logits over the vocabulary, for `Greedy::step`.
trait StepLogits {
    fn len(&self) -> usize;
    /// The first token in 0..n whose logit is the highest above -1e30 among
    /// those `keep` accepts, with that logit.
    fn best(&mut self, n: usize, keep: &mut dyn FnMut(usize) -> bool) -> Option<(usize, f32)>;
    /// The highest logit (at least -1e30) and the sum of exp(logit - highest).
    fn norm(&mut self) -> (f32, f64);
}

/// Exact logits, as one row.
struct ExactLogits<'a>(&'a [f32]);

impl StepLogits for ExactLogits<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn best(&mut self, n: usize, keep: &mut dyn FnMut(usize) -> bool) -> Option<(usize, f32)> {
        let (mut best, mut bv) = (None, -1e30f32);
        for (v, &x) in self.0[..n.min(self.0.len())].iter().enumerate() {
            if x > bv && keep(v) {
                bv = x;
                best = Some(v);
            }
        }
        best.map(|v| (v, bv))
    }

    fn norm(&mut self) -> (f32, f64) {
        let mx = self.0.iter().fold(-1e30f32, |a, &b| a.max(b));
        (mx, self.0.iter().map(|&v| ((v - mx) as f64).exp()).sum())
    }
}

/// Screened logits (whisper::Screened): the token choices are those of the
/// exact logits; the normalizer counts tokens far below the best at their
/// int8 values.
struct ScreenedLogits<'a> {
    s: &'a mut whisper::Screened,
    head: &'a whisper::Head,
    team: &'a Team,
}

impl StepLogits for ScreenedLogits<'_> {
    fn len(&self) -> usize {
        self.s.len()
    }

    fn best(&mut self, n: usize, keep: &mut dyn FnMut(usize) -> bool) -> Option<(usize, f32)> {
        self.s.best(self.head, self.team, n, keep)
    }

    fn norm(&mut self) -> (f32, f64) {
        self.s.norm(self.team)
    }
}

impl Greedy<'_> {
    /// The <|nospeech|> probability from the logits at the SOT position of
    /// the first step (No.19).
    fn nospeech(&mut self, row: &[f32], nospeech: i64) {
        if nospeech >= 0 && (nospeech as usize) < row.len() {
            let mx = row.iter().fold(-1e30f32, |a, &b| a.max(b));
            let sum: f64 = row.iter().map(|&v| ((v - mx) as f64).exp()).sum();
            self.p_nospeech = ((row[nospeech as usize] - mx) as f64).exp() / sum.max(1e-12);
        }
    }

    /// Takes one step's logits; returns the next token, or None at
    /// <|endoftext|>, a decoding loop or bad output.
    fn step(&mut self, lg: &mut dyn StepLogits, eot: i64) -> Option<i64> {
        let voc = lg.len();
        if voc == 0 {
            return None;
        }
        // Only text tokens and <|endoftext|> may follow.
        let allowed = voc.min((eot + 1).max(0) as usize);
        let pick = |b: Option<(usize, f32)>| b.map_or((eot, -1e30f32), |(v, x)| (v as i64, x));
        let (mut nid, mut bv) = pick(lg.best(allowed, &mut |_| true));
        // Another script (or broken UTF-8): the best token the language allows
        // (the end of the text when no text token is better).
        if let Some(f) = &self.script {
            if nid != eot && !f.allows(nid as usize) {
                (nid, bv) = pick(lg.best(allowed, &mut |v| v as i64 == eot || f.allows(v)));
            }
        }
        if nid == eot {
            return None;
        }
        if let Some(f) = &mut self.script {
            f.push(nid as usize);
        }
        let (mx, se) = lg.norm();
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

/// Mean log probability below which Whisper's text is dropped (OpenAI's
/// logprob_threshold). Real ne/vi speech in tests stays above -0.5.
const WHISPER_MIN_LOGPROB: f32 = -1.0;
/// Mean log probability from which a text is trusted (AsrResult::sure).
/// Nepali model: of texts below it, about half the letters are wrong.
const WHISPER_SURE: f32 = -0.7;
const NEPALI_SURE: f32 = -0.5;
/// VietASR: the Android app counts a text as Vietnamese from this score on.
const VIETNAMESE_SURE: f32 = -0.3;

impl AsrEngine {
    /// Loads the models (the Nepali model, VietASR (the folder of its four
    /// files) and Whisper only when their paths are given) and starts the
    /// engine's `threads` (1-8) threads. False when Parakeet cannot be loaded.
    #[allow(clippy::too_many_arguments)]
    pub fn init(
        &self,
        p_enc: &str,
        p_dec: &str,
        p_vocab: &str,
        ne_zip: &str,
        vi_path: &str,
        w_enc: &str,
        w_dec: &str,
        w_vocab: &str,
        threads: usize,
    ) -> bool {
        let mut m = lock(&self.models);
        self.abort.store(false, Ordering::SeqCst);
        *m = Models::default();
        self.has_nepali.store(false, Ordering::SeqCst);
        self.has_vietnamese.store(false, Ordering::SeqCst);
        self.has_whisper.store(false, Ordering::SeqCst);
        self.whisper_unsupported.store(false, Ordering::SeqCst);
        // Words of the previous model folder's care_lexicon_ja.txt do not carry over.
        *lock(&self.lexicon) = refine::default_lexicon();
        m.threads = threads.clamp(1, 8);
        match Team::new(m.threads, "magi-asr") {
            Ok(t) => {
                // counts double while cores are shared by weight (team::set_hearing_first)
                t.set_weight(2);
                m.team = Some(t)
            }
            Err(_) => return false,
        }
        m.japanese_paths = [p_enc, p_dec, p_vocab].map(str::to_string);
        m.nepali_path = ne_zip.to_string();
        m.vietnamese_path = vi_path.to_string();
        m.whisper_vocab = load_vocab(w_vocab);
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
        m.whisper_bytes = if gpt2 || m.whisper_base64 {
            let base64 = m.whisper_base64;
            m.whisper_vocab
                .iter()
                .map(|t| token_bytes(t, gpt2, base64))
                .collect()
        } else {
            Vec::new()
        };

        let want_whisper = !w_enc.is_empty() && !w_dec.is_empty() && !m.whisper_vocab.is_empty();
        let Some(team) = m.team.as_ref() else {
            return false;
        };
        // The model files load at once: each is read and checked on its own
        // thread, and their weights' repacking takes turns on the team.
        let kernel = qgemm::kernel();
        let paths = &m.japanese_paths;
        let (ja, ne, vi, wh) = std::thread::scope(|s| {
            let named = |n: &str| std::thread::Builder::new().name(n.into());
            let ne = (!ne_zip.is_empty())
                .then(|| {
                    named("magi-load-ne")
                        .spawn_scoped(s, || Nepali::load(ne_zip, team, kernel))
                        .ok()
                })
                .flatten();
            let vi = (!vi_path.is_empty())
                .then(|| {
                    named("magi-load-vi")
                        .spawn_scoped(s, || Vietnamese::open(vi_path, team, kernel))
                        .ok()
                })
                .flatten();
            let we = want_whisper
                .then(|| {
                    named("magi-load-w-enc")
                        .spawn_scoped(s, || whisper::Encoder::load(w_enc, team, kernel))
                        .ok()
                })
                .flatten();
            let wd = want_whisper
                .then(|| {
                    named("magi-load-w-dec")
                        .spawn_scoped(s, || whisper::Decoder::load(w_dec, team, kernel))
                        .ok()
                })
                .flatten();
            let ja = Japanese::load(paths, team, kernel);
            let wh = want_whisper.then(|| (joined(we), joined(wd)));
            (ja, joined(ne), joined(vi), wh)
        });
        m.japanese = ja.ok();
        if m.japanese.is_none() {
            return false;
        }
        m.nepali = ne.ok();
        self.has_nepali.store(m.nepali.is_some(), Ordering::SeqCst);
        m.vietnamese = vi.ok();
        self.has_vietnamese
            .store(m.vietnamese.is_some(), Ordering::SeqCst);
        m.used = [Some(Instant::now()); 2];
        if let Some((e, d)) = wh {
            self.accept_whisper(&mut m, e, d, w_enc, w_dec);
        }
        true
    }

    /// Loads Parakeet again (after a failed init).
    fn load_parakeet(m: &mut Models) -> bool {
        let Some(team) = m.team.as_ref() else {
            return false;
        };
        m.japanese = Japanese::load(&m.japanese_paths, team, qgemm::kernel()).ok();
        m.japanese.is_some()
    }

    /// Has the model of `lang` in memory, loading it again when it was let go.
    pub fn prepare(&self, lang: &str) -> bool {
        self.load_again(&mut lock(&self.models), lang)
    }

    fn load_again(&self, m: &mut Models, lang: &str) -> bool {
        let Some(team) = m.team.as_ref() else {
            return false;
        };
        let kernel = qgemm::kernel();
        match lang {
            "ne" if self.has_nepali() => {
                if m.nepali.is_none() {
                    m.nepali = Nepali::load(&m.nepali_path, team, kernel).ok();
                }
                m.used[0] = Some(Instant::now());
                m.nepali.is_some()
            }
            "vi" if self.has_vietnamese() => {
                if m.vietnamese.is_none() {
                    m.vietnamese = Vietnamese::open(&m.vietnamese_path, team, kernel).ok();
                }
                m.used[1] = Some(Instant::now());
                m.vietnamese.is_some()
            }
            _ => true,
        }
    }

    /// Lets go of the Nepali and the Vietnamese model when not used for `idle`, except the one
    /// for `keep`; `prepare` or the next speech loads it again. Returns the languages let go.
    pub fn release_unused(&self, idle: Duration, keep: &str) -> Vec<&'static str> {
        let mut m = lock(&self.models);
        let old = |t: Option<Instant>| t.is_none_or(|t| t.elapsed() >= idle);
        let mut gone = Vec::new();
        if keep != "ne" && old(m.used[0]) && m.nepali.take().is_some() {
            gone.push("ne");
        }
        if keep != "vi" && old(m.used[1]) && m.vietnamese.take().is_some() {
            gone.push("vi");
        }
        gone
    }

    fn accept_whisper(
        &self,
        m: &mut Models,
        e: Result<whisper::Encoder, String>,
        d: Result<whisper::Decoder, String>,
        enc: &str,
        dec: &str,
    ) {
        match (e, d) {
            (Ok(e), Ok(d)) if e.d == d.d && (e.n_mels == 80 || e.n_mels == 128) => {
                m.whisper_enc = Some(e);
                m.whisper_dec = Some(d);
                self.has_whisper.store(true, Ordering::SeqCst);
            }
            _ => {
                // Files there but not the expected model (e.g. another export).
                if std::path::Path::new(enc).exists() && std::path::Path::new(dec).exists() {
                    self.whisper_unsupported.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    pub fn has_nepali(&self) -> bool {
        self.has_nepali.load(Ordering::SeqCst)
    }
    pub fn has_vietnamese(&self) -> bool {
        self.has_vietnamese.load(Ordering::SeqCst)
    }
    pub fn has_whisper(&self) -> bool {
        self.has_whisper.load(Ordering::SeqCst)
    }
    /// Whether speech in `lang` can be recognised with the models loaded.
    pub fn hears(&self, lang: &str) -> bool {
        lang == "ja"
            || self.has_whisper()
            || (lang == "ne" && self.has_nepali())
            || (lang == "vi" && self.has_vietnamese())
    }
    pub fn whisper_unsupported(&self) -> bool {
        self.whisper_unsupported.load(Ordering::SeqCst)
    }

    /// Also stops a run in progress (at its next layer or decoding step).
    pub fn request_abort(&self) {
        self.abort.store(true, Ordering::SeqCst);
        if let Some(f) = lock(&self.active).as_ref() {
            f.store(true, Ordering::SeqCst);
        }
    }
    pub fn clear_abort(&self) {
        self.abort.store(false, Ordering::SeqCst);
    }

    /// Stops the run in progress if `pred()` is true. `pred` is evaluated
    /// under the lock that registers a run, so a run that starts afterwards is never hit.
    pub fn cancel_current_if(&self, pred: impl FnOnce() -> bool) {
        let a = lock(&self.active);
        if let Some(f) = a.as_ref() {
            if pred() {
                f.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Words added to the built-in caregiving lexicon (care_lexicon_ja.txt). -1 when the file cannot be read.
    pub fn load_care_lexicon(&self, path: &str) -> i32 {
        let Some(words) = Self::lexicon_words(Path::new(path)) else {
            return -1;
        };
        let n = words.len() as i32;
        self.set_lexicon(words);
        n
    }

    /// The same from several files, any of which may be missing, and `more` words.
    pub fn load_care_lexicons(&self, paths: &[PathBuf], more: impl Iterator<Item = String>) {
        self.set_lexicon(
            paths
                .iter()
                .filter_map(|p| Self::lexicon_words(p))
                .flatten()
                .chain(more),
        );
    }

    fn set_lexicon(&self, words: impl IntoIterator<Item = String>) {
        let mut lex = refine::default_lexicon();
        lex.extend(words);
        *lock(&self.lexicon) = lex;
    }

    /// The user's words to be written their way when they are said (word_table's readings); empty: none.
    pub fn set_my_words(&self, rows: String) {
        *lock(&self.mine) = Mine { rows, words: None };
    }

    /// The file of the voice model; empty: recordings stay whole.
    pub fn set_voice_model(&self, path: &str) {
        *lock(&self.voices) = match path {
            "" => Voices::Off,
            p => Voices::File(p.to_string()),
        };
    }

    fn speaker(&self) -> Option<Arc<Speaker>> {
        let mut v = lock(&self.voices);
        if let Voices::File(path) = &*v {
            // a file that cannot be read is not tried again until it is set anew
            *v = Speaker::load(path).map_or(Voices::Off, |s| Voices::Loaded(Arc::new(s)));
        }
        match &*v {
            Voices::Loaded(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// The places (samples) where another person begins to speak; none for one voice, without the model, and when
    /// the run is stopped.
    pub fn speaker_cuts(&self, pcm: &[f32]) -> Vec<usize> {
        if pcm.len() < speaker::LEAST_SAMPLES || self.abort.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let Some(speaker) = self.speaker() else {
            return Vec::new();
        };
        let m = lock(&self.models);
        let Some(team) = m.team.as_ref() else {
            return Vec::new();
        };
        let flag = Arc::new(AtomicBool::new(false));
        *lock(&self.active) = Some(flag.clone());
        let speech = crate::voice::speech(pcm, speaker::FRAME);
        let cuts = speaker.cuts(team, pcm, &speech, &|| self.cancelled(&flag));
        *lock(&self.active) = None;
        cuts.unwrap_or_default()
    }

    fn my_words(&self, vocab: &[String]) -> Option<Arc<MyWords>> {
        let mut mine = lock(&self.mine);
        if mine.rows.is_empty() {
            return None;
        }
        if mine.words.is_none() {
            mine.words = Some(Arc::new(crate::terms::my_words(&mine.rows, vocab)));
        }
        mine.words.clone().filter(|w| !w.is_empty())
    }

    /// Closes the files of the models.
    pub fn unload(&self) {
        *lock(&self.models) = Models::default();
        *lock(&self.voices) = Voices::Off;
        for has in [&self.has_nepali, &self.has_vietnamese, &self.has_whisper] {
            has.store(false, Ordering::SeqCst);
        }
    }

    fn lexicon_words(path: &Path) -> Option<Vec<String>> {
        let bytes = std::fs::read(path).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
        let words = text
            .split('\n')
            .map(|l| {
                l.trim_end_matches(['\r', ' ', '\t'])
                    .trim_start_matches([' ', '\t'])
            })
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .take(2000)
            .map(str::to_string)
            .collect();
        Some(words)
    }

    fn note(&self, line: &str) {
        let mut n = lock(&self.notes);
        if n.len() < 20 {
            n.push(line.to_string());
        }
    }

    /// What happened since the last call, one line each (no text that was said).
    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.notes))
    }

    /// Setting noise_reducer: loud noise taken out before the Japanese recognition.
    pub fn set_noise_reducer(&self, on: bool) {
        self.noise_on.store(on, Ordering::SeqCst);
        if !on {
            lock(&self.noise).ear = None;
        }
    }

    pub fn noise_reducer(&self) -> bool {
        self.noise_on.load(Ordering::SeqCst)
            && lock(&self.noise)
                .off_until
                .is_none_or(|t| Instant::now() >= t)
    }

    /// The loaded reducer, loaded now if need be; None while it is off.
    fn ear<'a>(&self, n: &'a mut Noise) -> Option<&'a mut crate::denoise::Ear> {
        if !self.noise_on.load(Ordering::SeqCst) || n.off_until.is_some_and(|t| Instant::now() < t)
        {
            return None;
        }
        if n.ear.is_none() {
            let t0 = Instant::now();
            match crate::denoise::Ear::load(crate::denoise::FILE) {
                Ok(e) => {
                    self.note(&format!(
                        "noise_reducer: loaded in {} ms, pace {:.2}",
                        t0.elapsed().as_millis(),
                        e.pace()
                    ));
                    n.ear = Some(e);
                }
                Err(e) => {
                    self.note(&format!("noise_reducer: not loaded: {e}"));
                    n.off_until = Some(t0 + NOISE_RETRY);
                }
            }
        }
        n.ear.as_mut()
    }

    /// The Japanese utterance so far, while the person speaks (any thread but the recognition's).
    pub fn so_far(&self, pcm: &[f32]) {
        let mut n = lock(&self.noise);
        let Some(ear) = self.ear(&mut n) else {
            return;
        };
        if !matches!(ear.feed(pcm), Ok(true)) {
            self.note(&format!(
                "noise_reducer: too slow ({:.2} of the sound's length): off for a while",
                ear.pace()
            ));
            n.ear = None;
            n.off_until = Some(Instant::now() + NOISE_RETRY);
        }
    }

    /// What the Japanese recognition hears of the whole utterance.
    fn heard<'a>(&self, pcm: &'a [f32]) -> std::borrow::Cow<'a, [f32]> {
        let mut n = lock(&self.noise);
        let Some(ear) = self.ear(&mut n) else {
            return pcm.into();
        };
        let t0 = Instant::now();
        let heard = ear.heard(pcm);
        let what = match &heard {
            Ok(crate::denoise::Heard::Mixed(_)) => "noise reduced",
            // The phone writes nothing here. Soft and far voices are what this computer hears:
            // until that is measured, they are heard as they came rather than dropped.
            Ok(crate::denoise::Heard::NoVoice) => "no voice? heard as it came",
            Ok(crate::denoise::Heard::Raw) => return pcm.into(),
            Err(_) => "failed, heard as it came",
        };
        self.note(&format!(
            "noise_reducer: {} ms of audio, {what}, {} ms after its end, pace {:.2}",
            pcm.len() / 16,
            t0.elapsed().as_millis(),
            ear.pace()
        ));
        match heard {
            Ok(crate::denoise::Heard::Mixed(y)) => y.into(),
            _ => pcm.into(),
        }
    }

    /// Greedy transcription (partial previews).
    pub fn transcribe(&self, pcm: &[f32], lang: &str) -> String {
        self.transcribe_in(pcm, lang, false, &[], true).text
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
        self.transcribe_in(pcm, lang, ja_refine, ctx, false)
    }

    fn transcribe_in(
        &self,
        pcm: &[f32],
        lang: &str,
        ja_refine: bool,
        ctx: &[ContextItem],
        preview: bool,
    ) -> AsrResult {
        let mut r = AsrResult::default();
        if self.abort.load(Ordering::SeqCst) {
            return r;
        }
        // Whisper writes video-outro phrases for noise (voice.rs); no voice, no
        // recognition. The others write nothing for noise by themselves
        // (VietASR checks its lone filler words itself).
        let own_model = lang == "ja"
            || (lang == "ne" && self.has_nepali())
            || (lang == "vi" && self.has_vietnamese());
        if !own_model && !crate::voice::has_voice(pcm) {
            return r;
        }
        let mut m = lock(&self.models);
        if self.abort.load(Ordering::SeqCst) || fbank::is_silent_pcm(pcm) {
            return r;
        }
        let flag = Arc::new(AtomicBool::new(false));
        *lock(&self.active) = Some(flag.clone());
        if !self.abort.load(Ordering::SeqCst) {
            self.load_again(&mut m, lang);
            let res = if lang == "ja" {
                if m.japanese.is_none() && !Self::load_parakeet(&mut m) {
                    Err(Abort)
                } else {
                    let lexicon = lock(&self.lexicon).clone();
                    // partial previews hear the sound as it came
                    let pcm = if preview { pcm.into() } else { self.heard(pcm) };
                    self.run_parakeet(&m, &flag, &pcm, ja_refine, ctx, &lexicon, &mut r)
                }
            } else if let (Some(ne), "ne") = (&m.nepali, lang) {
                self.run_nepali(&m, ne, &flag, pcm, &mut r)
            } else if let (Some(vi), "vi") = (&m.vietnamese, lang) {
                self.run_vietnamese(&m, vi, &flag, pcm, &mut r)
            } else if m.whisper_enc.is_some() && m.whisper_dec.is_some() {
                self.run_whisper(&m, &flag, pcm, lang, &mut r)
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

    /// The run was cancelled.
    fn cancelled(&self, flag: &AtomicBool) -> bool {
        self.abort.load(Ordering::SeqCst) || flag.load(Ordering::SeqCst)
    }

    fn check(&self, flag: &AtomicBool) -> Result<(), Abort> {
        if self.cancelled(flag) {
            Err(Abort)
        } else {
            Ok(())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_parakeet(
        &self,
        m: &Models,
        flag: &AtomicBool,
        pcm: &[f32],
        ja_refine: bool,
        ctx: &[ContextItem],
        lexicon: &[String],
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        self.check(flag)?;
        let team = m.team.as_ref().ok_or(Abort)?;
        let ja = m.japanese.as_ref().ok_or(Abort)?;
        let (enc, dec, vocab, blank) = (&ja.enc, &ja.dec, &ja.vocab, ja.blank);
        let mut pcm = std::borrow::Cow::Borrowed(pcm);
        if ja.terms.is_some() {
            let n = pcm.len() + TAIL;
            pcm.to_mut().resize(n, 0.0);
        }
        let (mel, frames) = fbank::compute_log_mel(&pcm, enc.n_mels, true, 0, false, m.threads);
        if frames == 0 {
            return Err(Abort);
        }
        self.check(flag)?;
        let cancel = || self.cancelled(flag);
        let encoded = enc.forward(team, &mel, &cancel).map_err(|_| Abort)?;
        drop(mel);
        self.check(flag)?;
        let enc_len = encoded.len() / enc.d;
        // the joint's projection of every frame, once
        let proj = dec.project_frames(team, &encoded);
        let hd = dec.hidden;
        let frame = |t: usize| &proj[t * hd..(t + 1) * hd];
        let zero = dec.zero_state();
        let predict = |rows: &[(usize, &[f32], &[f32])]| dec.predict(team, rows).map_err(|_| Abort);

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
        let n_out = dec.outputs;
        let mut lg: Vec<f32> = Vec::new();

        // Greedy TDT decoding; also gives the acoustic score of its path.
        // `cur`: the prediction network after the last token (it changes only
        // when a token is emitted, so it is computed once per token).
        let mut g_ids: Vec<usize> = Vec::new();
        let mut g_at: Vec<usize> = Vec::new(); // the frame of each token
        let mut g_score = 0.0f32;
        {
            let mut cur = predict(&[(blank, &zero[..], &zero[..])])?
                .pop()
                .ok_or(Abort)?;
            let mut t = 0usize;
            while t < enc_len {
                self.check(flag)?;
                let mut advance = 1usize;
                for _ in 0..MAX_SYMBOLS_PER_FRAME {
                    dec.joint(team, &[(frame(t), &cur.g[..])], &mut lg);
                    let j = analyse(&lg[..n_out]);
                    let (mut bid, mut bv) = (blank, -1e30f32);
                    for (v, &x) in lg[..j.vsz].iter().enumerate() {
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
                    g_at.push(t);
                    cur = predict(&[(bid, &cur.h[..], &cur.c[..])])?
                        .pop()
                        .ok_or(Abort)?;
                    if j.has_dur && j.dur > 0 {
                        break;
                    }
                    advance = 1; // duration 0 (or no duration head): next symbol on this frame
                }
                t += advance;
            }
        }
        res.text = detokenize_sp(&g_ids, vocab);
        let mine = self.my_words(&vocab[..blank]);
        // the user's words and the care terms of the text whose tokens were written at these frames
        let put_right = |ids: &[usize], at: &[usize], res: &mut AsrResult| {
            let written: Vec<(usize, usize)> =
                ids.iter().copied().zip(at.iter().copied()).collect();
            let (vocab, mine) = (&vocab[..blank], mine.as_deref());
            let terms = ja.terms.as_ref();
            let new =
                terms.and_then(|c| c.repair(&encoded, &written, vocab, mine, lexicon, m.threads));
            if let Some(text) = new {
                let heard = std::mem::replace(&mut res.text, text);
                if res.original.is_empty() {
                    res.original = heard;
                }
                res.refined = true;
            }
        };
        if res.text.is_empty() {
            return Ok(());
        }
        if !ja_refine {
            put_right(&g_ids, &g_at, res);
            return Ok(());
        }

        // N-best by frame-synchronous TDT beam search (spec 5.2). A
        // hypothesis is its last token and the state before it (`from`, the
        // parent's prediction; None: no history); `cur` caches the prediction
        // network's output for them. The hypotheses of a frame run as one
        // batch, each row as its own call.
        let t_begin = Instant::now();
        #[derive(Clone)]
        struct Hyp {
            ids: Vec<usize>,
            /// the frame of each
            at: Vec<usize>,
            last: usize,
            from: Option<Arc<parakeet::Pred>>,
            cur: Option<Arc<parakeet::Pred>>,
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
                at: vec![],
                last: blank,
                from: None,
                cur: None,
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
            while !pool.is_empty() {
                self.check(flag)?;
                prune(&mut pool);
                // predictions the pool still needs, as one batch
                let need: Vec<usize> = (0..pool.len()).filter(|&i| pool[i].cur.is_none()).collect();
                if !need.is_empty() {
                    let preds = {
                        let rows: Vec<(usize, &[f32], &[f32])> = need
                            .iter()
                            .map(|&i| match &pool[i].from {
                                Some(p) => (pool[i].last, &p.h[..], &p.c[..]),
                                None => (pool[i].last, &zero[..], &zero[..]),
                            })
                            .collect();
                        predict(&rows)?
                    };
                    for (&i, p) in need.iter().zip(preds) {
                        pool[i].cur = Some(Arc::new(p));
                    }
                }
                {
                    let rows: Vec<(&[f32], &[f32])> = pool
                        .iter()
                        .map(|h| {
                            (
                                frame(t),
                                h.cur.as_ref().map(|p| &p.g[..]).unwrap_or(&zero[..hd]),
                            )
                        })
                        .collect();
                    dec.joint(team, &rows, &mut lg);
                }
                let mut same_frame = Vec::new();
                for (hi, h) in pool.iter().enumerate() {
                    let out = &lg[hi * n_out..(hi + 1) * n_out];
                    let j = analyse(out);
                    let (mut top1, mut top2) = (blank, None::<usize>);
                    let (mut v1, mut v2) = (-1e30f32, -1e30f32);
                    for (v, &x) in out[..j.vsz].iter().enumerate() {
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
                        nh.at.push(t);
                        nh.from = h.cur.clone();
                        nh.last = tok;
                        nh.cur = None;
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
        let mut written = vec![(&g_ids, &g_at)];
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
                written.push((&h.ids, &h.at));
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
        put_right(written[pick].0, written[pick].1, res);
        Ok(())
    }

    fn run_nepali(
        &self,
        m: &Models,
        model: &Nepali,
        flag: &AtomicBool,
        pcm: &[f32],
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        let team = m.team.as_ref().ok_or(Abort)?;
        let cancel = || self.cancelled(flag);
        let heard = model.hear(team, pcm, &cancel).map_err(|_| Abort)?;
        res.sure = heard.n_tokens > 0 && heard.avg_logprob >= NEPALI_SURE;
        res.avg_logprob = heard.avg_logprob;
        res.n_tokens = heard.n_tokens;
        res.text = heard.text;
        Ok(())
    }

    fn run_vietnamese(
        &self,
        m: &Models,
        model: &Vietnamese,
        flag: &AtomicBool,
        pcm: &[f32],
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        let team = m.team.as_ref().ok_or(Abort)?;
        let cancel = || self.cancelled(flag);
        let heard = model.hear(team, pcm, &cancel).map_err(|_| Abort)?;
        res.sure = heard.n_tokens > 0 && heard.avg_logprob >= VIETNAMESE_SURE;
        res.avg_logprob = heard.avg_logprob;
        res.n_tokens = heard.n_tokens;
        res.text = heard.text;
        Ok(())
    }

    fn run_whisper(
        &self,
        m: &Models,
        flag: &AtomicBool,
        pcm: &[f32],
        lang: &str,
        res: &mut AsrResult,
    ) -> Result<(), Abort> {
        self.check(flag)?;
        let team = m.team.as_ref().ok_or(Abort)?;
        let enc = m.whisper_enc.as_ref().ok_or(Abort)?;
        let dec = m.whisper_dec.as_ref().ok_or(Abort)?;
        let tok = |name: &str, fb: i64| m.whisper_ids.get(name).copied().unwrap_or(fb);
        let n_mels = enc.n_mels;
        let (mel, frames) = fbank::compute_log_mel(pcm, n_mels, false, enc.frames, true, m.threads);
        if frames != enc.frames {
            return Err(Abort);
        }
        self.check(flag)?;
        let mut mel_t = vec![0.0f32; mel.len()];
        for t in 0..frames {
            for k in 0..n_mels {
                mel_t[k * frames + t] = mel[t * n_mels + k];
            }
        }
        drop(mel);
        let cancel = || self.cancelled(flag);
        let hidden = enc.forward(team, &mel_t, &cancel).map_err(|_| Abort)?;
        drop(mel_t);
        self.check(flag)?;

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
        // The audio's cross-attention keys and values once; then the prompt
        // in one step (exact logits of its first position for <|nospeech|>
        // and of its last for the first token) and one token per step, with
        // the decoder's key/value cache. Later steps screen the vocabulary
        // with the output layer's int8 copy: the tokens chosen are those of
        // the exact logits (whisper::Screened).
        let mut st = dec.start(team, &hidden);
        drop(hidden);
        let voc = dec.vocab;
        let mut lg = Vec::new();
        dec.forward(team, &mut st, &prompt, &[0, prompt.len() - 1], &mut lg)
            .map_err(|_| Abort)?;
        if lg.len() != 2 * voc {
            return Err(Abort);
        }
        let mut g = Greedy {
            script: crate::script::Filter::new(lang, &m.whisper_bytes),
            ..Default::default()
        };
        g.nospeech(&lg[..voc], nospeech);
        if let Some(mut nid) = g.step(&mut ExactLogits(&lg[voc..]), eot) {
            let mut sc = whisper::Screened::default();
            let mut h = Vec::new();
            for _ in 1..WHISPER_MAX_TOKENS {
                self.check(flag)?;
                h.clear();
                dec.forward_hidden(team, &mut st, &[nid], &[0], &mut h)
                    .map_err(|_| Abort)?;
                dec.head().screen(team, &h, &mut sc);
                let mut step = ScreenedLogits {
                    s: &mut sc,
                    head: dec.head(),
                    team,
                };
                let Some(n) = g.step(&mut step, eot) else {
                    break;
                };
                nid = n;
            }
        }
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
            res.sure = avg >= WHISPER_SURE;
        }
        res.n_tokens = lp_n;
        res.text = text;
        Ok(())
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
