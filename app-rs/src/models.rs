//! Model files: the list in model_manifest.json (compiled in), what is
//! missing, the paths given to magi_init, and downloading.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

pub const GROUP_TRANSLATION: &str = "translation";
pub const GROUP_ASR_JA: &str = "asr-ja";
pub const GROUP_ASR_NE: &str = "asr-ne";
pub const GROUP_ASR_VI: &str = "asr-vi";
/// Never loaded when the Nepali and the Vietnamese model are there: not part of `ALL_GROUPS`.
/// Files from before still help out while one of those is missing.
pub const GROUP_WHISPER: &str = "whisper";
/// Reads handwriting in pictures; only for those who ask for it, not part of `ALL_GROUPS`.
pub const GROUP_HAND: &str = "ocr-hand";
/// Tells voices apart, for recordings in which two people speak; only for those who ask for it,
/// not part of `ALL_GROUPS`.
pub const GROUP_VOICES: &str = "voices";
/// What the translation model has learned about care work (a LoRA). It lies in public encrypted
/// only and is fetched by `care.rs`, for those who gave the app its key; never put into an
/// installer: not part of `ALL_GROUPS`.
pub const GROUP_CARE: &str = "translation-care";
/// How the files of `GROUP_CARE` are named: `Care_lora_<version>.gguf`.
const CARE_PREFIX: &str = "Care_lora_";
pub const ALL_GROUPS: [&str; 4] = [GROUP_TRANSLATION, GROUP_ASR_JA, GROUP_ASR_NE, GROUP_ASR_VI];

pub const PLAMO: &str = "plamo-3-translate-0.8b-Q4_K_M.gguf";
/// The Japanese model of the Android app: every part in one archive.
pub const JAPANESE: &str = "Parakeet_ja_v5.zip";
/// The archive before that one: used until the new one is there.
pub const JAPANESE_V4: &str = "Parakeet_ja_v4.zip";
/// The three files of the Japanese model of 3.1 and earlier. They still work
/// (without the repair of care terms) until the archive is there.
pub const P_ENC: &str = "encoder.int8.onnx";
pub const P_DEC: &str = "decoder_joint.int8.onnx";
pub const P_VOCAB: &str = "tokens.txt";
pub const NEPALI: &str = "Parakeet_ne_v2.zip";
/// VietASR trained further (the Vietnamese model of the Android app): every part in one archive.
pub const VIETNAMESE: &str = "VietASR_v4.zip";
/// The trained models before it, newest first: they stay when v4 is there; without v4 the app hears
/// with the newest of them again (the way back).
pub const VIETNAMESE_V3: &str = "VietASR_v3.zip";
pub const VIETNAMESE_V2: &str = "VietASR_v2.zip";
pub const VOICES: &str = "Speaker_campplus_zh_en.onnx";
pub const W_ENC: &str = "Whisper_encoder.onnx";
pub const W_DEC: &str = "Whisper_decoder.onnx";
pub const W_VOCAB: &str = "whisper_tokens.txt";
pub const DEFAULT_LORA: &str = "personal_lora.gguf";

#[derive(Deserialize, Clone, Debug)]
pub struct ModelFile {
    pub group: String,
    #[allow(dead_code)]
    pub required: bool,
    pub target: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// `GROUP_CARE` only: SHA-256 of the files put in by hand that this one takes the place of.
    #[serde(default)]
    pub replaces: Vec<String>,
    /// `GROUP_CARE` only: the encrypted file `url` leads to (`size` and `sha256` are those of the
    /// opened one).
    #[serde(default)]
    pub enc: Option<Encrypted>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Encrypted {
    /// bound into the encryption (AAD)
    pub version: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
struct WhisperTokens {
    vocab: String,
    added_tokens: String,
    target: String,
}

#[derive(Deserialize)]
struct Manifest {
    files: Vec<ModelFile>,
    whisper_tokens: Option<WhisperTokens>,
}

static MANIFEST: LazyLock<Manifest> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../model_manifest.json")).expect("model_manifest.json")
});

fn is_complete(path: &Path, f: &ModelFile) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() == f.size)
        .unwrap_or(false)
}

/// Files of the given groups not in `dir` yet (a file of the wrong size counts as missing).
pub fn missing_files(dir: &Path, groups: &[&str]) -> Vec<ModelFile> {
    MANIFEST
        .files
        .iter()
        .filter(|f| f.enc.is_none() && groups.contains(&f.group.as_str()))
        .filter(|f| !is_complete(&dir.join(&f.target), f))
        .cloned()
        .collect()
}

/// The voice model's path when it is in `dir`.
pub fn voices(dir: &Path) -> Option<String> {
    let there = missing_files(dir, &[GROUP_VOICES]).is_empty();
    there.then(|| dir.join(VOICES).to_string_lossy().into_owned())
}

/// A file name of `GROUP_CARE`, of any version.
fn is_care(name: &str) -> bool {
    name.starts_with(CARE_PREFIX) && name.ends_with(".gguf")
}

/// A LoRA of `GROUP_CARE` in `dir`: chosen by the app, so a newer version may take its place.
fn is_fetched_care(dir: &Path, path: &Path) -> bool {
    path.parent() == Some(dir)
        && path
            .file_name()
            .is_some_and(|n| is_care(&n.to_string_lossy()))
}

/// The LoRA to use. `picked`: the file the user chose, when it is there. A file put in by hand
/// (chosen, or personal_lora.gguf) stays in use, unless the fetched one (`care`) says that it is a
/// later version of just that file.
fn lora_of(dir: &Path, picked: Option<&Path>, care: Option<&ModelFile>) -> Option<PathBuf> {
    let default = dir.join(DEFAULT_LORA);
    // the user gave the key and had this one fetched: personal_lora.gguf has had its day
    let fetched = picked.is_some_and(|p| is_fetched_care(dir, p));
    let by_hand = picked
        .map(Path::to_path_buf)
        .or_else(|| default.is_file().then(|| default.clone()))
        .filter(|_| !fetched);
    let care = care.filter(|f| is_complete(&dir.join(&f.target), f));
    match (by_hand, care) {
        (Some(p), Some(f)) => {
            let earlier = !f.replaces.is_empty()
                && sha256_of(&p)
                    .is_ok_and(|h| f.replaces.iter().any(|r| r.eq_ignore_ascii_case(&h)));
            Some(if earlier { dir.join(&f.target) } else { p })
        }
        (Some(p), None) => Some(p),
        (None, Some(f)) => Some(dir.join(&f.target)),
        // the new version is not there yet: the one before it
        (None, None) => care_files(dir)
            .pop()
            .map(|n| dir.join(n))
            .or_else(|| default.is_file().then_some(default)),
    }
}

/// The names of all versions in `dir`, the latest last.
fn care_files(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut all: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_care(n))
        .collect();
    all.sort();
    all
}

/// Earlier versions, once the listed one is there. Only names of our own.
fn remove_old_care(dir: &Path, care: Option<&ModelFile>) -> Vec<String> {
    let Some(f) = care.filter(|f| is_complete(&dir.join(&f.target), f)) else {
        return Vec::new();
    };
    let mut old = care_files(dir);
    old.retain(|n| *n != f.target && fs::remove_file(dir.join(n)).is_ok());
    old
}

/// The LoRA of the list, when it is not in `dir` yet.
pub fn care_to_fetch(dir: &Path) -> Option<&'static ModelFile> {
    care().filter(|f| !is_complete(&dir.join(&f.target), f))
}

/// The LoRA of the list.
pub fn care() -> Option<&'static ModelFile> {
    MANIFEST.files.iter().find(|f| f.group == GROUP_CARE)
}

pub fn total_bytes(files: &[ModelFile]) -> u64 {
    files.iter().map(|f| f.size).sum()
}

/// What ModelManager.Validate returned.
pub struct ModelCheck {
    pub is_ready: bool,
    /// Only an earlier Japanese model is there.
    pub old_japanese: bool,
    pub has_nepali: bool,
    pub has_vietnamese: bool,
    /// Only the earlier Vietnamese model is there.
    pub old_vietnamese: bool,
    pub has_whisper: bool,
    pub missing_override_lora: bool,
    pub missing_required: Vec<&'static str>,
    pub paths: CorePaths,
}

#[derive(Clone, Debug, Default)]
pub struct CorePaths {
    pub plamo: String,
    pub lora: Option<String>,
    pub p_enc: String,
    pub p_dec: String,
    pub p_vocab: String,
    pub nepali: Option<String>,
    /// the archive, or the models folder when only the four files of the earlier model are there
    pub vietnamese: Option<String>,
    pub w_enc: Option<String>,
    pub w_dec: Option<String>,
    pub w_vocab: Option<String>,
}

fn at_least(p: &Path, n: u64) -> bool {
    fs::metadata(p)
        .map(|m| m.is_file() && m.len() >= n)
        .unwrap_or(false)
}

pub fn validate(dir: &Path, override_lora: Option<&str>, lora_disabled: bool) -> ModelCheck {
    let s = |n: &str| dir.join(n).to_string_lossy().into_owned();
    let mut missing = Vec::new();
    let override_ok = override_lora
        .filter(|p| !p.is_empty())
        // (a version the app fetched may have been replaced since)
        .map(|p| Path::new(p).is_file() || is_fetched_care(dir, Path::new(p)));
    let missing_override_lora = !lora_disabled && override_ok == Some(false);
    let picked = override_lora.filter(|_| override_ok == Some(true));
    let lora = match lora_disabled {
        true => None,
        false => {
            lora_of(dir, picked.map(Path::new), care()).map(|p| p.to_string_lossy().into_owned())
        }
    };
    const MB: u64 = 1024 * 1024;
    if !at_least(&dir.join(PLAMO), 100 * MB) {
        missing.push(PLAMO);
    }
    let new_japanese = at_least(&dir.join(JAPANESE), 100 * MB);
    let v4 = at_least(&dir.join(JAPANESE_V4), 100 * MB);
    let three_files = at_least(&dir.join(P_ENC), 10 * MB)
        && at_least(&dir.join(P_DEC), MB)
        && at_least(&dir.join(P_VOCAB), 1024);
    let old_japanese = !new_japanese && (v4 || three_files);
    if !new_japanese && !old_japanese {
        missing.push(JAPANESE);
    }
    // The core takes an archive as all three paths.
    let [p_enc, p_dec, p_vocab] = match old_japanese {
        true if v4 => [JAPANESE_V4; 3],
        true => [P_ENC, P_DEC, P_VOCAB],
        false => [JAPANESE; 3],
    }
    .map(s);
    let has_nepali = at_least(&dir.join(NEPALI), 10 * MB);
    let trained = [VIETNAMESE, VIETNAMESE_V3, VIETNAMESE_V2]
        .into_iter()
        .find(|n| at_least(&dir.join(n), 10 * MB));
    let vietnamese = if let Some(n) = trained {
        Some(s(n))
    } else {
        let earlier = OLD_VIETNAMESE
            .iter()
            .all(|(n, _)| at_least(&dir.join(n), 1024));
        earlier.then(|| dir.to_string_lossy().into_owned())
    };
    let has_vietnamese = vietnamese.is_some();
    let old_vietnamese = has_vietnamese && !dir.join(VIETNAMESE).is_file();
    let has_whisper = at_least(&dir.join(W_ENC), MB)
        && at_least(&dir.join(W_DEC), MB)
        && at_least(&dir.join(W_VOCAB), 1024);
    // Whisper hears only what has no model of its own: with both, it is not
    // loaded (1.1 GB of memory kept free).
    let load_whisper = has_whisper && !(has_nepali && has_vietnamese);
    ModelCheck {
        is_ready: missing.is_empty(),
        old_japanese,
        has_nepali,
        has_vietnamese,
        old_vietnamese,
        has_whisper: load_whisper,
        missing_override_lora,
        missing_required: missing,
        paths: CorePaths {
            plamo: s(PLAMO),
            lora,
            p_enc,
            p_dec,
            p_vocab,
            nepali: has_nepali.then(|| s(NEPALI)),
            vietnamese,
            w_enc: load_whisper.then(|| s(W_ENC)),
            w_dec: load_whisper.then(|| s(W_DEC)),
            w_vocab: load_whisper.then(|| s(W_VOCAB)),
        },
    }
}

/// `dir` when we can write there, otherwise %LOCALAPPDATA%\MagiTranslator\models.
pub fn writable_model_dir(dir: &Path) -> PathBuf {
    let probe = dir.join(format!(".write_test_{}", std::process::id()));
    let ok = fs::create_dir_all(dir).is_ok() && fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    if ok {
        return dir.to_path_buf();
    }
    let fb = crate::settings::app_data_dir().join("models");
    let _ = fs::create_dir_all(&fb);
    fb
}

/// Free space above `bytes` + 200 MB (true when it cannot be read).
pub fn has_free_space(dir: &Path, bytes: u64) -> bool {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let mut free = 0u64;
        let h = HSTRING::from(dir.as_os_str());
        if unsafe { GetDiskFreeSpaceExW(&h, Some(&mut free), None, None) }.is_ok() {
            return free > bytes + 200 * 1024 * 1024;
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = (dir, bytes);
        true
    }
}

pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// How a weights file is told from another of the same name: its size and the start of its
/// SHA-256, "29.6 MB・54f86031".
pub fn file_mark(path: &Path) -> std::io::Result<String> {
    let mb = fs::metadata(path)?.len() as f64 / 1e6;
    let hash = sha256_of(path)?;
    Ok(format!("{mb:.1} MB・{}", &hash[..8]))
}

/// whisper_tokens.txt ("token id" per line) from the tokenizer's vocab.json
/// and added_tokens.json, when they are newer than it.
pub fn write_whisper_tokens_if_possible(dir: &Path) -> std::io::Result<()> {
    let Some(wt) = &MANIFEST.whisper_tokens else {
        return Ok(());
    };
    let (vocab, added, target) = (
        dir.join(&wt.vocab),
        dir.join(&wt.added_tokens),
        dir.join(&wt.target),
    );
    if !vocab.is_file() || !added.is_file() {
        return Ok(());
    }
    let mtime = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    if let (Some(t), Some(v), Some(a)) = (mtime(&target), mtime(&vocab), mtime(&added)) {
        if t >= v && t >= a {
            return Ok(());
        }
    }
    let mut map: BTreeMap<i64, String> = BTreeMap::new();
    for p in [&vocab, &added] {
        let v: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&fs::read(p)?).map_err(std::io::Error::other)?;
        for (k, id) in v {
            if let Some(id) = id.as_i64() {
                map.insert(id, k);
            }
        }
    }
    let mut out = String::new();
    for (id, tok) in map {
        out.push_str(&tok);
        out.push(' ');
        out.push_str(&id.to_string());
        out.push('\n');
    }
    let tmp = target.with_extension("txt.tmp");
    fs::write(&tmp, out)?;
    fs::rename(&tmp, &target)
}

/// Overall download progress (all files together).
pub struct Progress {
    /// files finished (verified) so far
    pub finished: usize,
    pub count: usize,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug)]
pub enum DlError {
    Cancelled,
    Failed(String),
}

/// Files downloaded at the same time: the servers limit one connection's
/// speed, so a few connections finish sooner; more would only compete.
const PARALLEL: usize = 3;

/// Downloads `files` into `dir` in parallel (resuming *.part files), checks
/// size and SHA-256, then writes whisper_tokens.txt. Runs on a worker thread;
/// `progress` is called from the download threads.
pub fn download(
    dir: &Path,
    files: &[ModelFile],
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<(), DlError> {
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    use std::sync::Mutex;
    fs::create_dir_all(dir).map_err(|e| DlError::Failed(e.to_string()))?;
    let todo: Vec<&ModelFile> = files
        .iter()
        .filter(|f| !is_complete(&dir.join(&f.target), f))
        .collect();
    let total: u64 = todo.iter().map(|f| f.size).sum();
    let done: Vec<AtomicU64> = todo.iter().map(|_| AtomicU64::new(0)).collect();
    let finished = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    // Set on the first failure (or the user's cancel) so the other files stop.
    let stop = AtomicBool::new(false);
    let first_err: Mutex<Option<DlError>> = Mutex::new(None);
    let last_report = Mutex::new(std::time::Instant::now() - std::time::Duration::from_secs(1));
    let report = |force: bool| {
        let mut l = last_report.lock().unwrap_or_else(|e| e.into_inner());
        if force || l.elapsed().as_millis() > 250 {
            *l = std::time::Instant::now();
            progress(Progress {
                finished: finished.load(Ordering::SeqCst),
                count: todo.len(),
                done: done.iter().map(|d| d.load(Ordering::Relaxed)).sum(),
                total,
            });
        }
    };
    let all_done = AtomicBool::new(false);
    std::thread::scope(|s| {
        // Copies the user's cancel into `stop` (the workers watch only `stop`).
        let watcher = s.spawn(|| {
            while !all_done.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    stop.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        let workers: Vec<_> = (0..PARALLEL.min(todo.len()))
            .map(|_| {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= todo.len() || stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let f = todo[i];
                    let r = download_one(f, &dir.join(&f.target), &stop, &|d| {
                        done[i].store(d, Ordering::Relaxed);
                        report(false);
                    });
                    match r {
                        Ok(()) => {
                            done[i].store(f.size, Ordering::Relaxed);
                            finished.fetch_add(1, Ordering::SeqCst);
                            report(true);
                        }
                        Err(e) => {
                            stop.store(true, Ordering::SeqCst);
                            let mut g = first_err.lock().unwrap_or_else(|e| e.into_inner());
                            // A real failure wins over the Cancelled of the others it stopped.
                            if g.is_none() || matches!(*g, Some(DlError::Cancelled)) {
                                *g = Some(e);
                            }
                            break;
                        }
                    }
                })
            })
            .collect();
        for w in workers {
            let _ = w.join();
        }
        all_done.store(true, Ordering::SeqCst);
        let _ = watcher.join();
    });
    if cancel.load(Ordering::SeqCst) {
        return Err(DlError::Cancelled);
    }
    if let Some(e) = first_err.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }
    // A worker that ended without a result (a panic) must not read as success.
    let got = finished.load(Ordering::SeqCst);
    if got < todo.len() {
        return Err(DlError::Failed(format!(
            "{} of {} files were not downloaded",
            todo.len() - got,
            todo.len()
        )));
    }
    if let Err(e) = write_whisper_tokens_if_possible(dir) {
        crate::settings::log(&format!("whisper_tokens.txt not written: {e}"));
    }
    Ok(())
}

/// Files that earlier versions downloaded and nothing reads now, with the
/// size they were downloaded with: (name, bytes).
/// Whisper_decoder_with_past.onnx: the Whisper decoder now keeps its own
/// key/value cache, so the second decoder model (427 MB) is not used.
/// Parakeet_ne_v1.zip: the first version of the Nepali model.
pub const OBSOLETE: [(&str, u64); 2] = [
    ("Whisper_decoder_with_past.onnx", 426_540_585),
    ("Parakeet_ne_v1.zip", 153_119_219),
];

/// The earlier Japanese models, with the sizes they were downloaded with. Obsolete
/// only once the archive that takes their place is complete.
const OLD_JAPANESE: [(&str, u64); 4] = [
    (JAPANESE_V4, 564_980_433),
    (P_ENC, 652_467_248),
    (P_DEC, 11_627_915),
    (P_VOCAB, 28_557),
];

/// The four files of the earlier Vietnamese model. They stay when the archive is
/// there: without the archive the app hears with them again (the way back).
const OLD_VIETNAMESE: [(&str, u64); 4] = [
    ("VietASR_encoder.int8.onnx", 70_876_129),
    ("VietASR_decoder.int8.onnx", 1_308_690),
    ("VietASR_joiner.int8.onnx", 1_033_417),
    ("VietASR_tokens.txt", 25_847),
];

/// Removes the obsolete files from `dir`: a file only when it has the size
/// we downloaded (so a file another program put there is kept), and any
/// partial download of one. Returns the names removed.
pub fn remove_obsolete(dir: &Path) -> Vec<String> {
    let replaced = |by: &str| {
        MANIFEST
            .files
            .iter()
            .any(|f| f.target == by && is_complete(&dir.join(by), f))
    };
    let old = OLD_JAPANESE.iter().filter(|_| replaced(JAPANESE));
    let mut gone = Vec::new();
    for &(name, size) in OBSOLETE.iter().chain(old) {
        let p = dir.join(name);
        let ours = fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() == size);
        if ours && fs::remove_file(&p).is_ok() {
            gone.push(name.to_string());
        }
        let part = format!("{name}.part");
        if fs::metadata(dir.join(&part)).is_ok_and(|m| m.is_file())
            && fs::remove_file(dir.join(&part)).is_ok()
        {
            gone.push(part);
        }
    }
    gone.extend(remove_old_care(dir, care()));
    gone
}

/// The files in `dir` that this app downloads or makes from a download, with those begun; never
/// a LoRA or anything the user put there.
pub fn downloaded(dir: &Path) -> Vec<PathBuf> {
    let made = MANIFEST.whisper_tokens.iter().map(|w| w.target.as_str());
    let models = MANIFEST.files.iter().filter(|f| f.group != GROUP_CARE);
    let names = models.map(|f| f.target.as_str()).chain(made);
    let mut all: Vec<PathBuf> = names
        .chain(OLD_VIETNAMESE.iter().map(|(n, _)| *n))
        .chain([VIETNAMESE_V3, VIETNAMESE_V2])
        .flat_map(|n| [dir.join(n), dir.join(format!("{n}.part"))])
        .filter(|p| p.is_file())
        .collect();
    all.sort();
    all.dedup();
    all
}

/// Removes files of `groups` that have the right size but the wrong SHA-256
/// (so they are downloaded again); returns their names. Used by the build.
pub fn remove_corrupt(dir: &Path, groups: &[&str]) -> Vec<String> {
    let mut bad = Vec::new();
    for f in MANIFEST
        .files
        .iter()
        .filter(|f| groups.contains(&f.group.as_str()))
    {
        let p = dir.join(&f.target);
        if is_complete(&p, f)
            && sha256_of(&p)
                .map(|h| h != f.sha256.to_lowercase())
                .unwrap_or(true)
        {
            let _ = fs::remove_file(&p);
            bad.push(f.target.clone());
        }
    }
    bad
}

fn download_one(
    f: &ModelFile,
    target: &Path,
    stop: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<(), DlError> {
    let part = target.with_file_name(format!("{}.part", f.target));
    let mut attempt = 1;
    loop {
        let r = (|| -> Result<(), DlError> {
            let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if have > f.size {
                let _ = fs::remove_file(&part);
                have = 0;
            }
            if have < f.size {
                let mut fetched = crate::net::get(&f.url, have, stop).map_err(|e| match e {
                    crate::net::NetError::Cancelled => DlError::Cancelled,
                    crate::net::NetError::Failed(m) => {
                        DlError::Failed(format!("{}: {m}", f.target))
                    }
                })?;
                if !fetched.resumed {
                    have = 0; // the server ignored Range
                }
                let mut out = fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .append(have > 0)
                    .truncate(have == 0)
                    .open(&part)
                    .map_err(|e| DlError::Failed(e.to_string()))?;
                let mut done = have;
                let mut buf = vec![0u8; 1 << 20];
                loop {
                    if stop.load(Ordering::SeqCst) {
                        return Err(DlError::Cancelled);
                    }
                    let n = fetched
                        .read(&mut buf)
                        .map_err(|e| DlError::Failed(format!("{}: {e}", f.target)))?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])
                        .map_err(|e| DlError::Failed(e.to_string()))?;
                    done += n as u64;
                    progress(done);
                }
            }
            let len = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if len != f.size {
                return Err(DlError::Failed(format!(
                    "{}: size {len}, expected {}",
                    f.target, f.size
                )));
            }
            progress(len);
            let hash = sha256_of(&part).map_err(|e| DlError::Failed(e.to_string()))?;
            if hash != f.sha256.to_lowercase() {
                let _ = fs::remove_file(&part);
                return Err(DlError::Failed(format!("{}: sha256 mismatch", f.target)));
            }
            let _ = fs::remove_file(target);
            fs::rename(&part, target).map_err(|e| DlError::Failed(e.to_string()))
        })();
        match r {
            Err(DlError::Failed(m)) if attempt < 3 && !stop.load(Ordering::SeqCst) => {
                crate::settings::log(&format!(
                    "Model download retry {attempt} ({}): {m}",
                    f.target
                ));
                for _ in 0..(50 * attempt) {
                    if stop.load(Ordering::SeqCst) {
                        return Err(DlError::Cancelled);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                attempt += 1;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_has_all_groups_and_no_obsolete_files() {
        for g in ALL_GROUPS {
            assert!(MANIFEST.files.iter().any(|f| f.group == g));
        }
        for n in [W_ENC, W_DEC, PLAMO, JAPANESE, NEPALI, VIETNAMESE] {
            assert!(MANIFEST.files.iter().any(|f| f.target == n), "{n}");
        }
        for (n, _) in OBSOLETE
            .into_iter()
            .chain(OLD_JAPANESE)
            .chain(OLD_VIETNAMESE)
        {
            assert!(MANIFEST.files.iter().all(|f| f.target != n), "{n}");
        }
        assert!(MANIFEST.files.iter().all(|f| f.sha256.len() == 64));
    }

    #[test]
    fn a_weights_file_is_told_by_size_and_hash() {
        let p = std::env::temp_dir().join(format!("magi_mark_{}", std::process::id()));
        fs::write(&p, b"abc").unwrap();
        assert_eq!(file_mark(&p).unwrap(), "0.0 MB・ba7816bf");
        fs::remove_file(&p).unwrap();
        assert!(file_mark(&p).is_err());
    }

    #[test]
    fn a_fetched_lora_never_pushes_out_a_file_of_the_user() {
        let d = std::env::temp_dir().join(format!("magi_care_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let put = |n: &str, b: &[u8]| fs::write(d.join(n), b).unwrap();
        let uses = |picked: Option<&Path>, f: &ModelFile| {
            lora_of(&d, picked, Some(f))
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        };
        let mut new = ModelFile {
            group: GROUP_CARE.into(),
            required: false,
            target: "Care_lora_20270102.gguf".into(),
            url: String::new(),
            size: 3,
            sha256: String::new(),
            replaces: Vec::new(),
            enc: None,
        };
        assert_eq!(uses(None, &new), None);
        // the version before it works until the new one is whole
        put("Care_lora_20270101.gguf", b"old one");
        put(&new.target, b"ne");
        fs::rename(d.join(&new.target), d.join(format!("{}.part", new.target))).unwrap();
        assert_eq!(uses(None, &new).unwrap(), "Care_lora_20270101.gguf");
        assert!(remove_old_care(&d, Some(&new)).is_empty());
        put(&new.target, b"new");
        assert_eq!(uses(None, &new).unwrap(), new.target);
        // switched off and on again, the setting names the version of then: still the newest
        let then = d.join("Care_lora_20270101.gguf");
        assert_eq!(uses(Some(&then), &new).unwrap(), new.target);
        assert_eq!(remove_old_care(&d, Some(&new)), ["Care_lora_20270101.gguf"]);
        // the settings still name the version that has just gone
        let named = then.to_str();
        let c = validate(&d, named, false);
        assert!(!c.missing_override_lora && c.paths.lora.is_some_and(|p| p.ends_with(&new.target)));
        // the user's own files stay in use ...
        put(DEFAULT_LORA, b"abc");
        assert_eq!(uses(Some(&then), &new).unwrap(), new.target);
        put("mine.gguf", b"mine");
        let mine = d.join("mine.gguf");
        assert_eq!(uses(None, &new).unwrap(), DEFAULT_LORA);
        assert_eq!(uses(Some(&d.join(&new.target)), &new).unwrap(), new.target);
        assert_eq!(uses(Some(&mine), &new).unwrap(), "mine.gguf");
        // ... but an earlier version of just this one gives way, and is not deleted
        new.replaces =
            vec!["BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD".into()];
        assert_eq!(uses(None, &new).unwrap(), new.target);
        assert_eq!(uses(Some(&mine), &new).unwrap(), "mine.gguf");
        assert!(remove_old_care(&d, Some(&new)).is_empty());
        assert!(d.join(DEFAULT_LORA).is_file());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_listed_lora_has_our_name_and_is_in_no_installer() {
        assert!(!ALL_GROUPS.contains(&GROUP_CARE));
        for f in MANIFEST.files.iter() {
            assert_eq!(f.group == GROUP_CARE, is_care(&f.target), "{}", f.target);
            assert_eq!(f.group == GROUP_CARE, f.enc.is_some());
            assert!(f.group == GROUP_CARE || f.replaces.is_empty());
        }
        assert!(
            MANIFEST
                .files
                .iter()
                .filter(|f| f.group == GROUP_CARE)
                .count()
                <= 1
        );
    }

    #[test]
    fn an_encrypted_file_is_not_fetched_like_the_others() {
        assert!(care_to_fetch(Path::new("/nonexistent")).is_some());
        assert!(missing_files(Path::new("/nonexistent"), &[GROUP_CARE]).is_empty());
    }

    #[test]
    fn obsolete_files_are_removed_only_when_they_are_ours() {
        let d = std::env::temp_dir().join(format!("magi_obsolete_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let (name, size) = OBSOLETE[0];
        // Another program's file of the same name (other size) is kept.
        fs::write(d.join(name), b"not ours").unwrap();
        fs::write(d.join(format!("{name}.part")), b"partial").unwrap();
        assert_eq!(remove_obsolete(&d), vec![format!("{name}.part")]);
        assert!(d.join(name).exists());
        // The file earlier versions downloaded (its exact size) is removed.
        fs::File::create(d.join(name))
            .unwrap()
            .set_len(size)
            .unwrap();
        assert_eq!(remove_obsolete(&d), vec![name.to_string()]);
        assert!(!d.join(name).exists());
        assert!(remove_obsolete(&d).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_earlier_japanese_model_works_until_the_archive_is_there() {
        let d = std::env::temp_dir().join(format!("magi_japanese_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let put = |name: &str, size: u64| {
            let f = fs::File::create(d.join(name)).unwrap();
            f.set_len(size).unwrap();
        };
        for (name, size) in OLD_JAPANESE.into_iter().chain([(PLAMO, 200 << 20)]) {
            put(name, size);
        }
        let c = validate(&d, None, false);
        assert!(c.is_ready && c.old_japanese);
        assert!(c.paths.p_enc.ends_with(JAPANESE_V4) && c.paths.p_enc == c.paths.p_vocab);
        fs::remove_file(d.join(JAPANESE_V4)).unwrap();
        let c = validate(&d, None, false);
        assert!(c.is_ready && c.old_japanese && c.paths.p_vocab.ends_with(P_VOCAB));
        put(JAPANESE_V4, OLD_JAPANESE[0].1);
        // Half an archive takes nothing away.
        put(&format!("{JAPANESE}.part"), 200 << 20);
        assert!(remove_obsolete(&d).is_empty());
        let size = missing_files(&d, &[GROUP_ASR_JA])[0].size;
        put(JAPANESE, size);
        assert_eq!(remove_obsolete(&d), [JAPANESE_V4, P_ENC, P_DEC, P_VOCAB]);
        let c = validate(&d, None, false);
        assert!(c.is_ready && !c.old_japanese);
        assert!(c.paths.p_enc.ends_with(JAPANESE) && c.paths.p_enc == c.paths.p_vocab);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn parallel_download_stops_on_cancel_and_corrupt_files_are_removed() {
        let d = std::env::temp_dir().join(format!("magi_dl_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let files = missing_files(&d, &ALL_GROUPS);
        let cancel = AtomicBool::new(true);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let t = std::time::Instant::now();
        let r = download(&d, &files, &cancel, &|_| {
            calls.fetch_add(1, Ordering::SeqCst);
        });
        assert!(matches!(r, Err(DlError::Cancelled)));
        assert!(t.elapsed().as_secs() < 5);
        // A file of the right size with the wrong content is removed.
        let f = MANIFEST.files.iter().find(|f| f.target == NEPALI).unwrap();
        let p = d.join(NEPALI);
        fs::File::create(&p).unwrap().set_len(f.size).unwrap();
        assert_eq!(
            remove_corrupt(&d, &[GROUP_ASR_NE]),
            vec![NEPALI.to_string()]
        );
        assert!(!p.exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn whisper_is_left_out_when_both_partner_models_are_there() {
        let d = std::env::temp_dir().join(format!("magi_partner_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let put = |name: &str, size: u64| {
            fs::File::create(d.join(name))
                .unwrap()
                .set_len(size)
                .unwrap();
        };
        for n in [W_ENC, W_DEC] {
            put(n, 2 << 20);
        }
        put(W_VOCAB, 4096);
        put(NEPALI, 20 << 20);
        let c = validate(&d, None, false);
        assert!(c.has_whisper && c.has_nepali && !c.has_vietnamese && c.paths.w_enc.is_some());
        // the four files of the earlier model work until the archive is there
        for (n, size) in OLD_VIETNAMESE {
            put(n, size);
        }
        let c = validate(&d, None, false);
        assert!(c.has_vietnamese && c.old_vietnamese);
        assert_eq!(c.paths.vietnamese.as_deref(), d.to_str());
        put(&format!("{VIETNAMESE}.part"), 20 << 20);
        assert!(remove_obsolete(&d).is_empty());
        put(VIETNAMESE, missing_files(&d, &[GROUP_ASR_VI])[0].size);
        assert!(remove_obsolete(&d).is_empty());
        let c = validate(&d, None, false);
        assert!(c.has_vietnamese && !c.old_vietnamese);
        assert!(c.paths.vietnamese.is_some_and(|p| p.ends_with(VIETNAMESE)));
        assert!(!c.has_whisper && c.paths.w_enc.is_none() && c.paths.w_vocab.is_none());
        // v3 and v2 beside v4: v4 is used, they stay
        put(VIETNAMESE_V3, 56_254_047);
        put(VIETNAMESE_V2, 56_247_012);
        assert!(remove_obsolete(&d).is_empty());
        let c = validate(&d, None, false);
        assert!(!c.old_vietnamese && c.paths.vietnamese.is_some_and(|p| p.ends_with(VIETNAMESE)));
        // the way back: without v4, v3 (and v4 is offered again)
        fs::remove_file(d.join(VIETNAMESE)).unwrap();
        let c = validate(&d, None, false);
        assert!(
            c.old_vietnamese
                && c.paths
                    .vietnamese
                    .is_some_and(|p| p.ends_with(VIETNAMESE_V3))
        );
        assert!(downloaded(&d).contains(&d.join(VIETNAMESE_V3)));
        // without v3 too, v2
        fs::remove_file(d.join(VIETNAMESE_V3)).unwrap();
        let c = validate(&d, None, false);
        assert!(
            c.old_vietnamese
                && c.paths
                    .vietnamese
                    .is_some_and(|p| p.ends_with(VIETNAMESE_V2))
        );
        assert!(downloaded(&d).contains(&d.join(VIETNAMESE_V2)));
        // and without v2, the earlier model again
        fs::remove_file(d.join(VIETNAMESE_V2)).unwrap();
        let c = validate(&d, None, false);
        assert!(c.old_vietnamese && c.paths.vietnamese.as_deref() == d.to_str());
        let all = downloaded(&d);
        assert!(OLD_VIETNAMESE.iter().all(|(n, _)| all.contains(&d.join(n))));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn validate_and_tokens() {
        let d = std::env::temp_dir().join(format!("magi_models_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let c = validate(&d, Some("/no/such.gguf"), false);
        assert!(!c.is_ready && c.missing_override_lora);
        assert!(!c.has_whisper && !c.has_nepali && c.paths.nepali.is_none());
        assert!(!c.has_vietnamese && c.paths.vietnamese.is_none());
        assert_eq!(c.missing_required, [PLAMO, JAPANESE]);
        let asked = MANIFEST.files.iter().filter(|f| f.group == GROUP_HAND);
        assert_eq!(asked.clone().count(), 3);
        for n in [crate::ppocr::FIND, crate::ppocr::READ, crate::ppocr::SIGNS] {
            assert!(asked.clone().any(|f| f.target == n), "{n}");
        }
        assert!(voices(&d).is_none());
        let of_voices = missing_files(&d, &[GROUP_VOICES]);
        assert!(of_voices.len() == 1 && of_voices[0].target == VOICES);
        // handwriting, voices and Whisper only when asked for by name; the LoRA with its key
        let whisper = missing_files(&d, &[GROUP_WHISPER]);
        assert_eq!(whisper.len(), 4);
        let first = missing_files(&d, &ALL_GROUPS);
        assert_eq!(first.len(), MANIFEST.files.len() - 3 - 1 - 4 - 1);
        assert!(total_bytes(&first) < 1_400_000_000);
        fs::write(d.join("whisper_vocab.json"), "{\"a\":1,\"A\":0}").unwrap();
        fs::write(d.join("whisper_added_tokens.json"), "{\"<|en|>\":2}").unwrap();
        write_whisper_tokens_if_possible(&d).unwrap();
        assert_eq!(
            fs::read_to_string(d.join(W_VOCAB)).unwrap(),
            "A 0\na 1\n<|en|> 2\n"
        );
        let _ = fs::remove_dir_all(&d);
    }
}
