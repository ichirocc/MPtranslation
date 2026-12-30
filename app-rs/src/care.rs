//! What the translation model has learned about care work (a LoRA), fetched and kept up to date by
//! the app (the user's card, 2026-12-31: "いまの本番を暗号にして公開する").
//!
//! In public there is only the encrypted file, the one the Android app carries
//! (PersonalModelCrypto): nonce (12) + ciphertext + GCM tag (16), AES-256-GCM, AAD = the version.
//! The key is in no repository, release or installer: the user chooses its file once
//! ("personal-model-key<TAB>base64 of 32 bytes"), and Windows keeps it for this user (DPAPI).
//! It is never logged or shown.
use crate::models::{self, DlError, ModelFile};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const KEY_TAG: &str = "personal-model-key\t";
const NONCE: usize = 12;

pub type Key = [u8; 32];

/// The key in a key file; None for any other file.
pub fn read_key(path: &Path) -> Option<Key> {
    // a key file is one short line
    if std::fs::metadata(path).ok()?.len() > 4096 {
        return None;
    }
    parse_key(&std::fs::read_to_string(path).ok()?)
}

fn parse_key(text: &str) -> Option<Key> {
    let line = text.trim_start_matches('\u{feff}').lines().next()?;
    let b64 = line.strip_prefix(KEY_TAG)?.trim();
    let key = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    key.try_into().ok()
}

fn key_file() -> PathBuf {
    crate::settings::app_data_dir().join("care_key.bin")
}

pub fn has_key() -> bool {
    key_file().is_file()
}

pub fn keep_key(key: &Key) -> bool {
    dpapi(key, true).is_some_and(|b| std::fs::write(key_file(), b).is_ok())
}

pub fn forget_key() {
    let _ = std::fs::remove_file(key_file());
}

fn kept_key() -> Option<Key> {
    dpapi(&std::fs::read(key_file()).ok()?, false)?
        .try_into()
        .ok()
}

/// Closed (`lock`) or opened by Windows for the user who is signed in.
#[cfg(windows)]
fn dpapi(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let given = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    let quiet = CRYPTPROTECT_UI_FORBIDDEN;
    unsafe {
        let r = match lock {
            true => CryptProtectData(&given, None, None, None, None, quiet, &mut out),
            false => CryptUnprotectData(&given, None, None, None, None, quiet, &mut out),
        };
        r.ok()?;
        let b = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        Some(b)
    }
}

#[cfg(not(windows))]
fn dpapi(_: &[u8], _: bool) -> Option<Vec<u8>> {
    None
}

/// None: another key, another version, or a damaged file.
fn open(enc: &[u8], key: &Key, version: &str) -> Option<Vec<u8>> {
    let (nonce, msg) = enc.split_at_checked(NONCE)?;
    let nonce: [u8; NONCE] = nonce.try_into().ok()?;
    let aad = version.as_bytes();
    Aes256Gcm::new(&(*key).into())
        .decrypt(&Nonce::from(nonce), Payload { msg, aad })
        .ok()
}

#[derive(Debug, PartialEq)]
pub enum CareError {
    Cancelled,
    /// the key does not open the file
    Key,
    Failed(String),
}

/// Fetches the listed LoRA when it is not in `dir`, opens it and puts it there; its path. What was
/// used before stays until the new one has been checked.
pub fn fetch(dir: &Path, stop: &AtomicBool) -> Result<PathBuf, CareError> {
    let failed = |s: &str| CareError::Failed(s.into());
    let f = models::care().ok_or(failed("none listed"))?;
    let target = dir.join(&f.target);
    if models::care_to_fetch(dir).is_none() {
        return Ok(target);
    }
    let key = kept_key().ok_or(CareError::Key)?;
    let enc = f.enc.as_ref().ok_or(failed("not encrypted"))?;
    // the encrypted file, with the size and hash checks and the resuming of every model
    let closed = ModelFile {
        target: format!("{}.enc", f.target),
        size: enc.size,
        sha256: enc.sha256.clone(),
        ..f.clone()
    };
    if !models::has_free_space(dir, enc.size + f.size) {
        return Err(failed("no space left"));
    }
    let file = std::slice::from_ref(&closed);
    models::download(dir, file, stop, &|_| ()).map_err(|e| match e {
        DlError::Cancelled => CareError::Cancelled,
        DlError::Failed(m) => CareError::Failed(m),
    })?;
    put(dir, f, &closed.target, &key)?;
    Ok(target)
}

/// Opens `closed` with the key and puts it in its place. After a wrong key the encrypted file stays:
/// it need not be fetched again.
fn put(dir: &Path, f: &ModelFile, closed: &str, key: &Key) -> Result<(), CareError> {
    let io = |e: std::io::Error| CareError::Failed(e.to_string());
    let version = f.enc.as_ref().map_or("", |e| &e.version);
    let bytes = std::fs::read(dir.join(closed)).map_err(io)?;
    let plain = open(&bytes, key, version).ok_or(CareError::Key)?;
    let tmp = dir.join(format!("{}.tmp", f.target));
    let r = (|| {
        std::fs::write(&tmp, &plain).map_err(io)?;
        let hash = models::sha256_of(&tmp).map_err(io)?;
        if plain.len() as u64 != f.size || !hash.eq_ignore_ascii_case(&f.sha256) {
            return Err(CareError::Failed("sha256 differs after opening".into()));
        }
        std::fs::rename(&tmp, dir.join(&f.target)).map_err(io)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    } else {
        let _ = std::fs::remove_file(dir.join(closed));
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_file_is_told_from_other_files() {
        let b64 = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        for t in [
            format!("personal-model-key\t{b64}"),
            format!("\u{feff}personal-model-key\t{b64}\r\n"),
        ] {
            assert_eq!(parse_key(&t), Some([7; 32]));
        }
        let short = base64::engine::general_purpose::STANDARD.encode([7u8; 16]);
        for t in [
            String::new(),
            b64.clone(),
            format!("personal-model-key {b64}"),
            format!("personal-model-key\t{short}"),
            "#!jane ja-ne-terms\n".into(),
        ] {
            assert_eq!(parse_key(&t), None, "{t}");
        }
    }

    #[test]
    fn only_the_right_key_and_version_open_it_and_nothing_half_is_left() {
        let d = std::env::temp_dir().join(format!("magi_care_open_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (key, text) = ([7u8; 32], b"what was learned".as_slice());
        let nonce = [3u8; NONCE];
        let sealed = Aes256Gcm::new(&key.into())
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: text,
                    aad: b"v-1",
                },
            )
            .unwrap();
        let closed = "Care_lora_v-1.gguf.enc";
        std::fs::write(d.join(closed), [&nonce[..], &sealed].concat()).unwrap();
        std::fs::write(d.join("plain"), text).unwrap();
        let mut f = ModelFile {
            target: "Care_lora_v-1.gguf".into(),
            size: text.len() as u64,
            sha256: models::sha256_of(&d.join("plain")).unwrap(),
            enc: Some(models::Encrypted {
                version: "v-2".into(),
                size: 0,
                sha256: String::new(),
            }),
            ..models::care().unwrap().clone()
        };
        let there = |n: &str| d.join(n).is_file();
        assert_eq!(put(&d, &f, closed, &key), Err(CareError::Key));
        f.enc.as_mut().unwrap().version = "v-1".into();
        assert_eq!(put(&d, &f, closed, &[8; 32]), Err(CareError::Key));
        let right = std::mem::replace(&mut f.sha256, "0".repeat(64));
        assert!(matches!(
            put(&d, &f, closed, &key),
            Err(CareError::Failed(_))
        ));
        assert!(!there(&f.target) && !there("Care_lora_v-1.gguf.tmp") && there(closed));
        f.sha256 = right;
        assert_eq!(put(&d, &f, closed, &key), Ok(()));
        assert_eq!(std::fs::read(d.join(&f.target)).unwrap(), text);
        assert!(!there(closed));
        assert_eq!(open(b"short", &key, "v-1"), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_closes_the_key_and_opens_it_again() {
        let shut = dpapi(&[7; 32], true).unwrap();
        assert!(!shut.windows(32).any(|w| w == [7; 32]));
        assert_eq!(dpapi(&shut, false).unwrap(), [7; 32]);
        assert_eq!(dpapi(&[1, 2, 3], false), None);
    }

    /// By hand, with the real files: CARE_ENC and CARE_KEY name them. Neither is in the repository.
    #[test]
    #[ignore]
    fn the_listed_file_opens_with_the_real_key() {
        let at = |n: &str| PathBuf::from(std::env::var(n).unwrap());
        let d = std::env::temp_dir().join(format!("magi_care_real_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = models::care().unwrap();
        let enc = f.enc.as_ref().unwrap();
        std::fs::copy(at("CARE_ENC"), d.join("c.enc")).unwrap();
        assert_eq!(models::sha256_of(&d.join("c.enc")).unwrap(), enc.sha256);
        assert_eq!(std::fs::metadata(d.join("c.enc")).unwrap().len(), enc.size);
        put(&d, f, "c.enc", &read_key(&at("CARE_KEY")).unwrap()).unwrap();
        assert!(models::care_to_fetch(&d).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
