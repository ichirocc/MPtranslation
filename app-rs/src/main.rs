//! MagiTranslator for Windows: Win32 UI over magi_core (linked in).
#![cfg_attr(windows, windows_subsystem = "windows")]
// Off Windows only the tests build; the window code that uses the rest is not compiled.
#![cfg_attr(not(windows), allow(dead_code))]

mod engine;
mod logic;
mod models;
mod net;
mod settings;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::*;

    let smoke = std::env::args().any(|a| a == "--smoke");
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

#[cfg(not(windows))]
fn main() {
    eprintln!("MagiTranslator's window is for Windows; on this system only the tests run.");
}
