//! New versions from GitHub (the user's card, 2026-12-28: "付ける（モデルなしを公開）").
//!
//! Every build of main publishes its setup WITHOUT models (and without any LoRA) as a
//! release `pc-bN`, with `update.json` beside it: the build number N, the setup's file
//! name, size and SHA-256. Every few hours (and when the user presses the button in the
//! settings) the app reads that file of the newest release; a
//! higher number than its own is downloaded to %LOCALAPPDATA%\MagiTranslator\update and
//! checked, and it is installed silently after the app has been closed, or while nobody uses
//! the PC and nothing on the screen would be lost (`Standing`); never while Windows shuts down. Models stay where they are; the app fetches a
//! model the new version needs at its next start, as it does now.
//!
//! A build without a number (one made on a developer's PC: 0) never updates itself.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// the newest release's description; GitHub redirects to it
pub const URL: &str =
    "https://github.com/ichirocc/MPtranslation/releases/latest/download/update.json";
/// how long between two looks
/// (a day, up to b309: a PC stayed a day behind, or two after a look that failed)
pub const EVERY_SECS: u64 = 3 * 3600;
/// a setup without models is about 50 MB; anything far larger is not ours
const MAX_BYTES: u64 = 400 << 20;

/// This build's number (the workflow's run number), 0 when built elsewhere.
pub fn own_build() -> u64 {
    env!("MAGI_BUILD").parse().unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Offer {
    pub build: u64,
    /// the setup's name in the release
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

impl Offer {
    /// Read from update.json; None for anything odd.
    pub fn parse(text: &str) -> Option<Offer> {
        let o: Offer = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let name_ok = !o.file.is_empty()
            && o.file.ends_with(".exe")
            && o.file
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            && !o.file.starts_with('.');
        let sha_ok = o.sha256.len() == 64 && o.sha256.chars().all(|c| c.is_ascii_hexdigit());
        (o.build > 0 && name_ok && sha_ok && o.size > 0 && o.size <= MAX_BYTES).then_some(o)
    }

    /// Worth taking: newer than this build, and this build has a number at all.
    pub fn newer_than(&self, own: u64) -> bool {
        own > 0 && self.build > own
    }

    pub fn url(&self) -> String {
        format!(
            "https://github.com/ichirocc/MPtranslation/releases/download/pc-b{}/{}",
            self.build, self.file
        )
    }
}

/// Time for another look: never looked, the time has passed, or the clock went back.
pub fn due(last: u64, now: u64) -> bool {
    last == 0 || now < last || now - last >= EVERY_SECS
}

pub fn dir() -> PathBuf {
    crate::settings::app_data_dir().join("update")
}

/// What was downloaded and checked: (build, setup) of `ready.json` in `dir`.
pub fn ready_in(dir: &Path, own: u64) -> Option<(u64, PathBuf)> {
    let o = Offer::parse(&std::fs::read_to_string(dir.join("ready.json")).ok()?)?;
    let p = dir.join(&o.file);
    let size = std::fs::metadata(&p).ok()?.len();
    (o.newer_than(own) && size == o.size).then_some((o.build, p))
}

pub fn ready() -> Option<(u64, PathBuf)> {
    ready_in(&dir(), own_build())
}

/// Leaves only what `keep` names (and the time of the last look).
fn tidy(dir: &Path, keep: Option<&str>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name != "last_check" && Some(name.as_str()) != keep && name != "ready.json" {
            // (the mark of a start's try goes too: it belongs to the setup that goes)
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What the settings show about new versions.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Now {
    /// made by hand: it never updates itself
    ByHand,
    NotAsked,
    Looking,
    Newest,
    Failed,
    /// downloaded and checked
    Ready(u64),
}

/// the button's last look: 0 none, 1 running, 2 nothing newer, 3 failed
static ASKED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn now_state() -> Now {
    use std::sync::atomic::Ordering;
    if own_build() == 0 {
        return Now::ByHand;
    }
    match ASKED.load(Ordering::SeqCst) {
        1 => Now::Looking,
        a => match (ready(), a) {
            (Some((b, _)), _) => Now::Ready(b),
            (None, 2) => Now::Newest,
            (None, 3) => Now::Failed,
            _ => Now::NotAsked,
        },
    }
}

/// The button: a look at once, whatever the clock and the switch say. `done` is called at its end.
pub fn look_now(done: impl FnOnce() + Send + 'static) {
    use std::sync::atomic::Ordering;
    if own_build() == 0 || ASKED.swap(1, Ordering::SeqCst) == 1 {
        return;
    }
    std::thread::spawn(move || {
        let ok = look(&std::sync::atomic::AtomicBool::new(false), true);
        ASKED.store(if ok { 2 } else { 3 }, Ordering::SeqCst);
        done();
    });
}

/// One look, when it is time or `now`. Logs what it did; never asks anything. False: it failed.
fn look(cancel: &std::sync::atomic::AtomicBool, now_please: bool) -> bool {
    // the button and the clock write the same files
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let own = own_build();
    if own == 0 {
        return true;
    }
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    let stamp = d.join("last_check");
    let last = std::fs::read_to_string(&stamp)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let now = now_secs();
    if !now_please && !due(last, now) {
        return true;
    }
    // written at the end: a look that was cut off (the PC was shut down) is done again at once
    let looked = || std::fs::write(&stamp, now.to_string());
    match fetch_offer(cancel) {
        Ok(Some(o)) if o.newer_than(own) => {
            if ready_in(&d, own).is_some_and(|(b, _)| b == o.build) {
                let _ = looked();
                return true;
            }
            tidy(&d, None);
            let _ = std::fs::remove_file(d.join("ready.json"));
            match fetch_setup(&o, &d, cancel) {
                Ok(()) => {
                    let _ = std::fs::write(
                        d.join("ready.json"),
                        serde_json::to_string(&o).unwrap_or_default(),
                    );
                    let _ = looked();
                    crate::settings::log(&format!(
                        "update: build {} ready (this is {own}); installed after closing",
                        o.build
                    ));
                    true
                }
                Err(e) => {
                    tidy(&d, None);
                    // the next round of `start` tries again, not the next day
                    let _ = std::fs::remove_file(&stamp);
                    crate::settings::log(&format!("update: build {} not taken: {e}", o.build));
                    false
                }
            }
        }
        Ok(_) => {
            let _ = looked();
            // nothing newer: an older download is of no use
            if ready_in(&d, own).is_none() {
                tidy(&d, None);
                let _ = std::fs::remove_file(d.join("ready.json"));
            }
            true
        }
        Err(e) => {
            let _ = std::fs::remove_file(&stamp);
            crate::settings::log(&format!("update: look failed: {e}"));
            false
        }
    }
}

fn read_all(
    url: &str,
    limit: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let r = crate::net::get(url, 0, cancel).map_err(|e| match e {
        crate::net::NetError::Cancelled => "cancelled".to_string(),
        crate::net::NetError::Failed(s) => s,
    })?;
    let mut b = Vec::new();
    r.take(limit + 1)
        .read_to_end(&mut b)
        .map_err(|e| e.to_string())?;
    if b.len() as u64 > limit {
        return Err("too large".into());
    }
    Ok(b)
}

/// The newest release's offer; Ok(None) when it has none (a release made by hand).
fn fetch_offer(cancel: &std::sync::atomic::AtomicBool) -> Result<Option<Offer>, String> {
    match read_all(URL, 64 << 10, cancel) {
        Ok(b) => Ok(Offer::parse(&String::from_utf8_lossy(&b))),
        Err(e) if e.contains("HTTP 404") => Ok(None),
        Err(e) => Err(e),
    }
}

fn fetch_setup(o: &Offer, d: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let b = read_all(&o.url(), o.size, cancel)?;
    if b.len() as u64 != o.size {
        return Err(format!("size {} instead of {}", b.len(), o.size));
    }
    let h: String = Sha256::digest(&b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    if !h.eq_ignore_ascii_case(&o.sha256) {
        return Err("sha256 differs".into());
    }
    let tmp = d.join(format!("{}.part", o.file));
    std::fs::write(&tmp, &b).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, d.join(&o.file)).map_err(|e| e.to_string())
}

/// Looks now and then, for as long as the app runs; the switch is read from the settings each time.
pub fn start() {
    use std::sync::atomic::{AtomicBool, Ordering};
    if own_build() == 0 {
        return;
    }
    std::thread::spawn(move || {
        let cancel = AtomicBool::new(false);
        // (the engine is there already; 120 s here missed every short use of the app)
        std::thread::sleep(std::time::Duration::from_secs(20));
        loop {
            if crate::settings::Settings::load().auto_update {
                let ok = look(&cancel, false);
                // for the settings; the button's own look says it itself
                let _ = ASKED.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |a| {
                    (a != 1).then_some(if ok { 2 } else { 3 })
                });
            }
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    });
}

/// Whether the start may install `build` first: once for each build. A setup that failed must not
/// keep the app from starting, so the second start goes on with the old version (the setup is then
/// tried again when the app is closed).
fn first_try_at_start(dir: &Path, build: u64) -> bool {
    let mark = dir.join("start_tried");
    let tried = std::fs::read_to_string(&mark)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok());
    if tried == Some(build) {
        return false;
    }
    std::fs::write(&mark, build.to_string()).is_ok()
}

/// At the start, before any window: a setup that waits (the PC was shut down with the app open, or
/// the app waits beside the clock and is never closed) is installed now, and the setup starts the
/// app again. True: the setup runs, this process has to end. `unlock` lets the one-instance lock go.
#[cfg(windows)]
pub fn install_at_start(on: bool, unlock: impl FnOnce()) -> bool {
    if !on {
        return false;
    }
    let Some((build, setup)) = ready() else {
        return false;
    };
    if !first_try_at_start(&dir(), build) {
        return false;
    }
    crate::settings::log(&format!("update: installing build {build} at the start"));
    unlock();
    run_setup(&setup, true)
}

/// How long nobody has touched the PC before the app does something by itself.
pub const IDLE_SECS: u64 = 600;

/// How the app stands, for a setup that waits while the app stays open.
#[derive(Clone, Copy, Debug)]
pub struct Standing {
    /// seconds without mouse or keyboard
    pub untouched: u64,
    /// a microphone is on, or something is being read, translated or loaded
    pub busy: bool,
    /// the window was closed with × and waits beside the clock
    pub hidden: bool,
    /// a conversation, a text in the box or another window that would be lost
    pub holds: bool,
}

impl Standing {
    /// The app may close and come back as the new version.
    pub fn may_install(&self) -> bool {
        self.untouched >= IDLE_SECS && !self.busy && (self.hidden || !self.holds)
    }
}

/// The app was installed for this user only: its setup asks Windows nothing. (One for all users
/// asks for an administrator, whom nobody answers while the PC is left alone.)
#[cfg(windows)]
fn for_this_user() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut n = 0u32;
    // the AppId of installer/*.iss
    // SAFETY: only the size is asked for
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E74A2D1-4B9E-4D1F-9E23-6B5A7C1D8F02}_is1"),
            w!("UninstallString"),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut n),
        )
    }
    .is_ok()
}

/// While the app stays open: true when the setup that waits may go in now; the app then closes and
/// the setup starts it again, beside the clock when it was there. Once for each build.
#[cfg(windows)]
pub fn may_install_now(s: Standing) -> bool {
    if !s.may_install() || !for_this_user() {
        return false;
    }
    let Some((build, _)) = ready() else {
        return false;
    };
    if !first_try_at_start(&dir(), build) {
        return false;
    }
    if s.hidden {
        let _ = std::fs::write(dir().join(HIDDEN), "");
    }
    crate::settings::log(&format!(
        "update: build {build} goes in, nobody uses the PC"
    ));
    ask_install();
    true
}

/// left for the next start: the window stays beside the clock
const HIDDEN: &str = "stay_hidden";

/// The app was beside the clock when it made way for the setup. Read once.
#[cfg(windows)]
pub fn stays_hidden() -> bool {
    std::fs::remove_file(dir().join(HIDDEN)).is_ok()
}

static ASKED_INSTALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The user pressed 「今すぐ入れる」: the app closes next.
pub fn ask_install() {
    ASKED_INSTALL.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// After the window is gone and the one-instance lock is let go: the downloaded setup,
/// silently. Not while Windows shuts down or the user signs out. After the button of the settings
/// (`ask_install`) also with the switch off, and the setup starts the app again.
#[cfg(windows)]
pub fn install_if_ready(on: bool) {
    let asked = ASKED_INSTALL.load(std::sync::atomic::Ordering::SeqCst);
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    if !(on || asked) || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
        return;
    }
    let Some((build, setup)) = ready() else {
        return;
    };
    crate::settings::log(&format!("update: installing build {build}"));
    if !run_setup(&setup, asked) && asked {
        // the app was to come back
        if let Ok(me) = std::env::current_exe() {
            let _ = std::process::Command::new(me).spawn();
        }
    }
}

/// The same folder and the same way (for this user / for all) as before: Inno Setup keeps them; an
/// installation for all users asks Windows once (UAC). `/MAGISTART=1`: the setup starts the app
/// when it is done (installer/*.iss, [Run]).
#[cfg(windows)]
fn run_setup(setup: &Path, start_after: bool) -> bool {
    let mut c = std::process::Command::new(setup);
    c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]);
    if start_after {
        c.arg("/MAGISTART=1");
    }
    match c.spawn() {
        Ok(_) => true,
        Err(e) => {
            crate::settings::log(&format!("update: could not start the setup: {e}"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(build: u64, file: &str, size: u64, sha: &str) -> String {
        format!(r#"{{"build":{build},"file":"{file}","size":{size},"sha256":"{sha}"}}"#)
    }
    const SHA: &str = "28ac4d1d00000000000000000000000000000000000000000000000000005e1c";

    #[test]
    fn an_offer_is_read_only_when_everything_fits() {
        let o = Offer::parse(&json(
            130,
            "MagiTranslator-Update-b130.exe",
            49_000_000,
            SHA,
        ))
        .unwrap();
        assert_eq!(o.build, 130);
        assert!(o.url().ends_with("/pc-b130/MagiTranslator-Update-b130.exe"));
        // a path, another kind of file, a short hash, nothing, too large, no number
        for bad in [
            json(130, "..\\x.exe", 1, SHA),
            json(130, "a/b.exe", 1, SHA),
            json(130, "setup.msi", 1, SHA),
            json(130, "s.exe", 1, "abc"),
            json(130, "s.exe", 0, SHA),
            json(130, "s.exe", 2 << 30, SHA),
            json(0, "s.exe", 1, SHA),
            "<html>".into(),
        ] {
            assert!(Offer::parse(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn only_a_newer_build_is_taken_and_never_by_a_build_without_number() {
        let o = Offer::parse(&json(130, "s.exe", 1, SHA)).unwrap();
        assert!(o.newer_than(129));
        assert!(!o.newer_than(130));
        assert!(!o.newer_than(131));
        assert!(!o.newer_than(0));
    }

    #[test]
    fn it_goes_in_by_itself_only_when_nothing_is_lost() {
        let free = Standing {
            untouched: IDLE_SECS,
            busy: false,
            hidden: false,
            holds: false,
        };
        assert!(free.may_install());
        let touched = Standing {
            untouched: IDLE_SECS - 1,
            ..free
        };
        assert!(!touched.may_install());
        assert!(!Standing { busy: true, ..free }.may_install());
        // a conversation on the screen stays; one that was closed with × does not count
        let holds = Standing {
            holds: true,
            ..free
        };
        assert!(!holds.may_install());
        let hidden = Standing {
            hidden: true,
            ..holds
        };
        assert!(hidden.may_install());
        assert!(!Standing {
            busy: true,
            ..hidden
        }
        .may_install());
    }

    #[test]
    fn every_few_hours() {
        assert!(due(0, 1000));
        assert!(!due(1000, 1000 + EVERY_SECS - 1));
        assert!(due(1000, 1000 + EVERY_SECS));
        assert!(due(1000, 999)); // the clock went back
    }

    #[test]
    fn a_ready_setup_must_be_whole_and_newer() {
        let d = std::env::temp_dir().join(format!("magi_update_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ready.json"), json(130, "s.exe", 3, SHA)).unwrap();
        assert!(ready_in(&d, 129).is_none()); // no file yet
        std::fs::write(d.join("s.exe"), b"ab").unwrap();
        assert!(ready_in(&d, 129).is_none()); // cut short
        std::fs::write(d.join("s.exe"), b"abc").unwrap();
        assert_eq!(ready_in(&d, 129).map(|r| r.0), Some(130));
        assert!(ready_in(&d, 130).is_none()); // already this build
        std::fs::write(d.join("old.exe"), b"x").unwrap();
        tidy(&d, Some("s.exe"));
        assert!(!d.join("old.exe").exists() && d.join("s.exe").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The whole way from GitHub, as a PC goes it (only on Windows: WinHTTP).
    #[test]
    #[ignore = "network"]
    #[cfg(windows)]
    fn newest_release_is_fetched_whole() {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let o = fetch_offer(&cancel).unwrap().expect("no update.json");
        assert!(o.newer_than(283), "{o:?}");
        let d = std::env::temp_dir().join(format!("magi_update_net_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        fetch_setup(&o, &d, &cancel).unwrap();
        std::fs::write(d.join("ready.json"), serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(ready_in(&d, 283).map(|r| r.0), Some(o.build));
        println!("UPDATE build {} fetched, {} bytes", o.build, o.size);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_start_tries_a_build_only_once() {
        let d = std::env::temp_dir().join(format!("magi_update_start_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(first_try_at_start(&d, 130));
        assert!(!first_try_at_start(&d, 130)); // it failed: the app starts as it is
        assert!(first_try_at_start(&d, 131)); // a newer one is tried again
        assert!(!first_try_at_start(&d, 131));
        // no folder to write the mark into: no try (it could be tried forever)
        assert!(!first_try_at_start(&d.join("none"), 132));
        let _ = std::fs::remove_dir_all(&d);
    }
}
