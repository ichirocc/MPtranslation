//! Settings (%LOCALAPPDATA%\MagiTranslator\settings.json, same names as the
//! former C# app so an existing file is read) and the log file.
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct Settings {
    pub model_dir: String,
    pub lora_path: Option<String>,
    pub lora_disabled: bool,
    pub ja_refine_enabled: bool,
    pub target_lang: String,
    pub font_scale: f64,
    #[serde(skip)]
    pub model_dir_fallback_used: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            model_dir: bundled_model_dir().to_string_lossy().into_owned(),
            lora_path: None,
            lora_disabled: false,
            ja_refine_enabled: false,
            target_lang: "ne".into(),
            font_scale: 1.25,
            model_dir_fallback_used: false,
        }
    }
}

/// models next to the executable.
pub fn bundled_model_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("models")))
        .unwrap_or_else(|| PathBuf::from("models"))
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("MagiTranslator")
}

fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

/// One line to magi.log (rotated to magi.log.1 above 1 MB). Never conversation text.
pub fn log(msg: &str) {
    if cfg!(test) {
        println!("LOG {msg}");
    }
    let _g = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = app_data_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("magi.log");
    if fs::metadata(&path)
        .map(|m| m.len() > 1024 * 1024)
        .unwrap_or(false)
    {
        let _ = fs::rename(&path, dir.join("magi.log.1"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {msg}", now_string());
    }
}

fn now_string() -> String {
    #[cfg(windows)]
    {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
    #[cfg(not(windows))]
    {
        let s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{s}")
    }
}

impl Settings {
    pub fn load() -> Settings {
        Self::load_from(&settings_path(), &bundled_model_dir())
    }

    pub fn load_from(path: &Path, bundled: &Path) -> Settings {
        let mut s = match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Settings>(text.trim_start_matches('\u{feff}'))
            {
                Ok(s) => s,
                Err(e) => {
                    log(&format!("Settings Load error: {e}"));
                    // Keep the unreadable file for inspection; the next save writes defaults.
                    let _ = fs::copy(path, path.with_extension("json.bad"));
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        };
        if !s.font_scale.is_finite() || !(0.75..=2.0).contains(&s.font_scale) {
            s.font_scale = 1.25;
        }
        if s.target_lang != "ne" && s.target_lang != "vi" {
            s.target_lang = "ne".into();
        }
        if s.model_dir.trim().is_empty() || !Path::new(&s.model_dir).is_dir() {
            if !s.model_dir.trim().is_empty() && s.model_dir != bundled.to_string_lossy() {
                log(&format!(
                    "Configured ModelDir missing ({}), falling back to bundled.",
                    s.model_dir
                ));
                s.model_dir_fallback_used = true;
            }
            s.model_dir = bundled.to_string_lossy().into_owned();
        }
        s
    }

    pub fn save(&self) -> bool {
        self.save_to(&settings_path())
    }

    /// Written to a temporary file and moved over the old one.
    pub fn save_to(&self, path: &Path) -> bool {
        let _g = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let r = (|| -> std::io::Result<()> {
            if let Some(d) = path.parent() {
                fs::create_dir_all(d)?;
            }
            let tmp = path.with_extension("json.tmp");
            fs::write(
                &tmp,
                serde_json::to_string_pretty(self).map_err(std::io::Error::other)?,
            )?;
            fs::rename(&tmp, path)
        })();
        drop(_g);
        if let Err(e) = &r {
            log(&format!("Settings Save error: {e}"));
        }
        r.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_csharp_file_and_fixes_bad_values() {
        let d = std::env::temp_dir().join(format!("magi_set_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("settings.json");
        fs::write(
            &p,
            "\u{feff}{\"ModelDir\":\"/nonexistent\",\"LoraPath\":null,\"LoraDisabled\":true,\"JaRefineEnabled\":true,\"TargetLang\":\"xx\",\"FontScale\":9}",
        )
        .unwrap();
        let s = Settings::load_from(&p, &d);
        assert!(s.lora_disabled && s.ja_refine_enabled);
        assert_eq!(s.target_lang, "ne");
        assert_eq!(s.font_scale, 1.25);
        assert_eq!(s.model_dir, d.to_string_lossy());
        assert!(s.model_dir_fallback_used);
        assert!(s.save_to(&p));
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains("\"ModelDir\"") && t.contains("\"FontScale\""));
        let _ = fs::remove_dir_all(&d);
    }
}
