//! MagiTranslator for Windows: Win32 UI over magi_core (linked in).
#![cfg_attr(windows, windows_subsystem = "windows")]
// Off Windows only the tests build; the window code that uses the rest is not compiled.
#![cfg_attr(not(windows), allow(dead_code))]

mod engine;
mod logic;
mod models;
mod net;
mod page;
mod paste;
mod settings;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::*;

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--download-models") {
        std::process::exit(download_models_cli(&args[2..]));
    }
    let smoke = args.iter().any(|a| a == "--smoke");
    // One instance: a second start brings the first window forward.
    let _mutex =
        unsafe { CreateMutexW(None, true, w!("MagiTranslator_Win_SingleInstance_8E74A2D1")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && !smoke {
        unsafe {
            if let Ok(h) = FindWindowW(None, &HSTRING::from(ui::TITLE)) {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            } else {
                MessageBoxW(
                    None,
                    w!("MagiTranslator はすでに起動しています。"),
                    w!("MagiTranslator"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
        }
        return;
    }
    std::panic::set_hook(Box::new(|p| settings::log(&format!("panic: {p}"))));
    let code = ui::run(smoke);
    std::process::exit(code);
}

/// `MagiTranslator.exe --download-models <dir> [group ...]`: the build's model
/// download (replaces download_models.ps1). Files of the right size are
/// checked with SHA-256 first; missing or bad ones are downloaded in parallel.
/// Prints to the calling console; exit code 0 on success.
#[cfg(windows)]
fn download_models_cli(args: &[String]) -> i32 {
    use std::io::Write;
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(u32::MAX); // ATTACH_PARENT_PROCESS
    }
    let say = |s: &str| {
        // The exe is a GUI program: write to redirected stdout, else to the
        // parent's console when there is one.
        let mut out = std::io::stdout();
        if writeln!(out, "{s}").and_then(|_| out.flush()).is_err() {
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                let _ = writeln!(f, "{s}");
            }
        }
        settings::log(s);
    };
    let Some(dir) = args.first() else {
        say(
            "usage: MagiTranslator.exe --download-models <dir> [translation asr-ja asr-ne whisper]",
        );
        return 2;
    };
    let dir = std::path::PathBuf::from(dir);
    let groups: Vec<&str> = if args.len() > 1 {
        args[1..].iter().map(String::as_str).collect()
    } else {
        models::ALL_GROUPS.to_vec()
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        say(&format!("cannot create {}: {e}", dir.display()));
        return 1;
    }
    for f in models::remove_obsolete(&dir) {
        say(&format!("  removed obsolete file: {f}"));
    }
    for bad in models::remove_corrupt(&dir, &groups) {
        say(&format!("  sha256 mismatch, downloading again: {bad}"));
    }
    let files = models::missing_files(&dir, &groups);
    say(&format!(
        "Models: {} file(s) to download, {} MB -> {}",
        files.len(),
        models::total_bytes(&files) / 1_048_576,
        dir.display()
    ));
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let last = std::sync::Mutex::new(0u64);
    let report = |p: models::Progress| {
        let pct = (100 * p.done).checked_div(p.total).unwrap_or(100);
        let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
        if pct >= *l + 5 || p.finished == p.count {
            *l = pct;
            say(&format!("  {pct}% ({}/{} files)", p.finished, p.count));
        }
    };
    match models::download(&dir, &files, &cancel, &report) {
        Ok(()) => {
            if let Err(e) = models::write_whisper_tokens_if_possible(&dir) {
                say(&format!("whisper_tokens.txt not written: {e}"));
            }
            say("Models ready.");
            0
        }
        Err(e) => {
            say(&format!("Download failed: {e:?}"));
            1
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("MagiTranslator's window is for Windows; on this system only the tests run.");
}
