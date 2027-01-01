//! MagiTranslator for Windows: Win32 UI over magi_core (linked in).
#![cfg_attr(windows, windows_subsystem = "windows")]
// Off Windows only the tests build; the window code that uses the rest is not compiled.
#![cfg_attr(not(windows), allow(dead_code))]

mod amount;
mod care;
mod engine;
mod form;
mod gpu_probe;
mod logfile;
mod logic;
mod lookalike;
mod maybe;
mod models;
mod negation;
mod net;
mod overlay;
mod page;
mod paste;
mod pc;
mod ppocr;
mod settings;
mod shot;
mod signs;
mod struck;
#[cfg(windows)]
mod ui;
mod update;
mod warp;
mod words;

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
    if args.get(1).map(String::as_str) == Some("--bench") {
        std::process::exit(bench_cli(args.get(2).map(std::path::PathBuf::from)));
    }
    let smoke = args.iter().any(|a| a == "--smoke");
    // One instance: a second start brings the first window forward.
    let _mutex =
        unsafe { CreateMutexW(None, true, w!("MagiTranslator_Win_SingleInstance_8E74A2D1")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && !smoke {
        unsafe {
            if let Ok(h) = FindWindowW(None, &HSTRING::from(ui::TITLE)) {
                // it may wait beside the clock
                if !IsWindowVisible(h).as_bool() {
                    let _ = ShowWindow(h, SW_SHOW);
                }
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
    // the place only: a panic's text can hold part of a conversation (same as the phone app)
    std::panic::set_hook(Box::new(|p| {
        let at = p
            .location()
            .map_or_else(|| "?".to_string(), |l| format!("{}:{}", l.file(), l.line()));
        settings::log(&format!("panic at {at}"))
    }));
    // the setup does not start while this lock is held
    let unlock = || {
        if let Ok(h) = _mutex {
            unsafe {
                let _ = windows::Win32::System::Threading::ReleaseMutex(h);
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    };
    // a new version that waited for the app to be closed: now, and the setup starts the app again
    if !smoke && update::install_at_start(settings::Settings::load().auto_update, unlock) {
        return;
    }
    let code = ui::run(smoke);
    if !smoke {
        unlock();
        update::install_if_ready(settings::Settings::load().auto_update);
    }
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
            "usage: MagiTranslator.exe --download-models <dir> [translation asr-ja asr-ne asr-vi whisper]",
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

/// `MagiTranslator.exe --bench` (Start menu: "MagiTranslator 速さの測定"):
/// times the installed models on this PC in a console window, then saves the
/// report to %LOCALAPPDATA%\MagiTranslator\speed_check.txt and opens it.
/// `--bench OUT.txt` (the build's check): writes the report to OUT.txt only,
/// without a window, Notepad or waiting.
#[cfg(windows)]
fn bench_cli(out: Option<std::path::PathBuf>) -> i32 {
    use magi_core::bench as core_bench;
    use std::io::Write;
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Console::{AllocConsole, AttachConsole, SetConsoleOutputCP};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    // The app itself would share the cores and skew the numbers.
    let _mutex =
        unsafe { CreateMutexW(None, true, w!("MagiTranslator_Win_SingleInstance_8E74A2D1")) };
    let quiet = out.is_some();
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if quiet {
            return 1;
        }
        unsafe {
            MessageBoxW(
                None,
                w!("MagiTranslator を閉じてから、もう一度「速さの測定」を開いてください。"),
                w!("MagiTranslator 速さの測定"),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return 1;
    }
    unsafe {
        if AttachConsole(u32::MAX).is_err() && !quiet {
            let _ = AllocConsole();
        }
        let _ = SetConsoleOutputCP(65001);
    }
    let console = std::fs::OpenOptions::new().write(true).open("CONOUT$").ok();
    let console = std::sync::Mutex::new(console);
    let say = |s: &str| {
        if let Some(f) = console.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = writeln!(f, "{s}");
        }
    };
    let st = settings::Settings::load();
    let check = models::validate(std::path::Path::new(&st.model_dir), None, true);
    if !check.is_ready {
        say("モデルがそろっていません。MagiTranslator を一度起動して、ダウンロードを済ませてください。");
        if !quiet {
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
        return 1;
    }
    let p = &check.paths;
    let paths = core_bench::BenchPaths {
        plamo: p.plamo.clone(),
        p_enc: p.p_enc.clone(),
        p_dec: p.p_dec.clone(),
        p_vocab: p.p_vocab.clone(),
        vi_path: p.vietnamese.clone().unwrap_or_default(),
        w_enc: p.w_enc.clone().unwrap_or_default(),
        w_dec: p.w_dec.clone().unwrap_or_default(),
        w_vocab: p.w_vocab.clone().unwrap_or_default(),
    };
    say("測定には 10 分ほどかかります。そのあいだ、ほかのアプリはなるべく閉じておいてください。");
    say("終わると、結果がメモ帳で開きます。");
    say("");
    let before = pc::power();
    let system = format!("{}\n始めの{}", pc::windows_line(), pc::power_line(&before));
    say(&system);
    if before.ac == 0 {
        say("電池で動いています。電源につなぐと、速さが変わることがあります。");
    }
    say("");
    let mut report = core_bench::run(&paths, &mut |s| say(s));
    for line in gpu_probe::report(magi_core::platform::physical_cores()) {
        say(&line);
        report.push_str(&line);
        report.push('\n');
    }
    let system = format!("{system}\n終わりの{}", pc::power_line(&pc::power()));
    let file = out.clone().unwrap_or_else(|| {
        let dir = settings::app_data_dir();
        let _ = std::fs::create_dir_all(&dir);
        dir.join("speed_check.txt")
    });
    let version = concat!(env!("CARGO_PKG_VERSION"), " ", env!("MAGI_COMMIT"));
    // CRLF and a BOM so that Notepad on any Windows shows it right
    let text = format!("\u{feff}{report}{system}\nアプリ {version}\n").replace('\n', "\r\n");
    match std::fs::write(&file, text) {
        Ok(()) if quiet => return 0,
        Ok(()) => {
            say("");
            say(&format!("保存しました: {}", file.display()));
            let _ = std::process::Command::new("notepad.exe").arg(&file).spawn();
        }
        Err(e) => {
            say(&format!("保存できませんでした: {e}"));
            if quiet {
                return 1;
            }
        }
    }
    say("このウィンドウは 1 分後に閉じます。");
    std::thread::sleep(std::time::Duration::from_secs(60));
    0
}

#[cfg(not(windows))]
fn main() {
    eprintln!("MagiTranslator's window is for Windows; on this system only the tests run.");
}
