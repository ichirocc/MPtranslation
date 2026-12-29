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
    /// the tone of the other side is carried into the Japanese
    pub ja_tone: bool,
    /// the word table is used (words::TABLE)
    pub word_table: bool,
    /// three trials of the hearing, off until they have been tried on a real PC (engine::Hearing)
    pub end_at_sentence: bool,
    pub speaker_split: bool,
    pub words_by_sound: bool,
    /// loud noise taken out before the Japanese recognition, in noisy places only (as the phone, magi.543)
    pub noise_reducer: bool,
    pub target_lang: String,
    pub font_scale: f64,
    /// the LoRA used last, to be switched on again
    pub lora_last: Option<String>,
    pub log_on: bool,
    /// the recognised and translated sentences, too (the user's decision, 2026-12-25)
    pub log_texts: bool,
    pub log_days: u32,
    /// "light", "dark", or "auto": as Windows has it
    pub look: String,
    /// translating over other programs: on, with which of the keys, and whether the user was
    /// told where the app waits
    pub over_apps: bool,
    pub over_key: usize,
    pub tray_told: bool,
    /// where the window was: left, top, right, bottom in pixels, and whether it filled the screen
    pub window: Option<[i32; 4]>,
    pub window_full: bool,
    /// new versions from GitHub, looked for once a day and installed after closing (update.rs)
    pub auto_update: bool,
    /// the user deleted the models: they are not fetched again without a question
    pub models_deleted: bool,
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
            ja_tone: true,
            word_table: true,
            end_at_sentence: false,
            speaker_split: false,
            words_by_sound: false,
            noise_reducer: true,
            target_lang: "ne".into(),
            font_scale: 1.25,
            lora_last: None,
            log_on: true,
            log_texts: true,
            log_days: 7,
            look: "auto".into(),
            over_apps: false,
            over_key: 0,
            tray_told: false,
            window: None,
            window_full: false,
            auto_update: true,
            models_deleted: false,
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

pub fn log_dir() -> PathBuf {
    app_data_dir().join("logs")
}

/// What the user hands on when something goes wrong: the version, the settings, whether the log
/// can be written, and the log. The folder of the Windows user is named after a person: not shown.
pub fn log_report(version: &str) -> String {
    let settings = serde_json::to_string_pretty(&Settings::load()).unwrap_or_default();
    let t = format!(
        "MagiTranslator for Windows {version}\n{}\n{}\n\n=== 設定 ===\n{settings}\n\n{}",
        now_string(),
        crate::logfile::state(),
        crate::logfile::all(&log_dir(), 4 << 20)
    );
    match std::env::var("USERPROFILE") {
        Ok(home) if home.len() > 3 => without_home(&t, &home),
        _ => t,
    }
}

fn without_home(t: &str, home: &str) -> String {
    // as it stands in the settings file, too
    t.replace(&home.replace('\\', "\\\\"), "%USERPROFILE%")
        .replace(home, "%USERPROFILE%")
}

/// Deletes the logs of every day and the ones of earlier versions; how many are left.
pub fn delete_logs() -> usize {
    let _g = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old = ["magi.log", "magi.log.1"].map(|f| app_data_dir().join(f));
    let left = old
        .iter()
        .filter(|p| p.exists() && fs::remove_file(p).is_err())
        .count();
    left + crate::logfile::delete_all(&log_dir())
}

fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

/// One line to the log of the day; before the window is there (command line), to magi.log
/// (rotated to magi.log.1 above 1 MB). Never conversation text: that is logfile::sentence.
pub fn log(msg: &str) {
    if cfg!(test) {
        println!("LOG {msg}");
    }
    if crate::logfile::line(msg) {
        return;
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

pub fn now_string() -> String {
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

/// The time of day as the phone shows it beside a message ("9:02", "17:30"); "" off Windows.
pub fn clock() -> String {
    #[cfg(windows)]
    {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!("{}:{:02}", t.wHour, t.wMinute)
    }
    #[cfg(not(windows))]
    {
        String::new()
    }
}

impl Settings {
    pub fn log_rules(&self) -> crate::logfile::Rules {
        crate::logfile::Rules {
            on: self.log_on,
            texts: self.log_texts,
            days: self.log_days,
        }
    }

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
        if !(1..=365).contains(&s.log_days) {
            s.log_days = 7;
        }
        if !["light", "dark"].contains(&s.look.as_str()) {
            s.look = "auto".into();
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
    fn the_name_of_the_windows_user_is_not_handed_on() {
        let t = r#"C:\Users\hanako\m "ModelDir": "C:\\Users\\hanako\\m""#;
        let want = r#"%USERPROFILE%\m "ModelDir": "%USERPROFILE%\\m""#;
        assert_eq!(without_home(t, r"C:\Users\hanako"), want);
    }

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
        // not in an older file: the log is on, a week of it
        assert!(s.log_on && s.log_texts && s.log_days == 7);
        assert_eq!(s.look, "auto");
        assert!(!s.end_at_sentence && !s.speaker_split && !s.words_by_sound);
        assert!(!s.over_apps && s.over_key == 0);
        assert!(s.window.is_none() && !s.window_full);
        assert_eq!(s.model_dir, d.to_string_lossy());
        assert!(s.model_dir_fallback_used);
        assert!(s.save_to(&p));
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains("\"ModelDir\"") && t.contains("\"FontScale\""));
        let _ = fs::remove_dir_all(&d);
    }
}
