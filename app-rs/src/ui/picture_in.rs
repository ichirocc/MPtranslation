//! Other ways to bring a picture in, beside pasting and dropping: a picture file chosen in the open dialog, and a photo
//! taken with the PC's camera (the Windows Camera app; its new photo in the Camera Roll is read). Both end in
//! `App::take_files`, as a dropped file does. Shown as a menu under the "切り取って訳す" button.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_DROPFILES};

use super::{capture_screen, menu_under, with_app, CAPTURE};

const OPEN: &str = "画像のファイルを開いて訳す…";
const CAMERA: &str = "カメラで撮って訳す";
/// how long a photo of the Camera app is waited for
const CAMERA_WAIT: Duration = Duration::from_secs(10 * 60);

/// The menu of the capture button: cut out of the screen, a picture file, the camera.
pub(super) fn menu(hwnd: HWND) {
    let Some(button) = with_app(|a| a.c.capture) else {
        return;
    };
    let items = [
        (CAPTURE.to_string(), false),
        (OPEN.to_string(), false),
        (CAMERA.to_string(), false),
    ];
    match menu_under(hwnd, button, &[&items]) {
        Some((0, 0)) => capture_screen(hwnd),
        Some((0, 1)) if with_app(|a| a.can_take_picture()).unwrap_or(false) => {
            if let Some(f) = open(hwnd) {
                with_app(|a| a.take_files(&[f]));
            }
        }
        Some((0, 2)) if with_app(|a| a.can_take_picture()).unwrap_or(false) => {
            let say = if camera(hwnd) {
                "カメラで撮ると、ここで読みます（10分まで待ちます）"
            } else {
                "カメラのアプリを開けませんでした"
            };
            with_app(|a| a.status(say));
        }
        _ => {}
    }
}

/// A picture file chosen in the open dialog.
fn open(owner: HWND) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let spec = [COMDLG_FILTERSPEC {
            pszName: w!("画像"),
            pszSpec: w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.webp;*.heic"),
        }];
        dlg.SetFileTypes(&spec).ok()?;
        dlg.SetTitle(w!("訳す画像を開く")).ok()?;
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Opens the Windows Camera app and waits, on its own thread, for a new picture in the Camera Roll; that one comes
/// to the window as a dropped file. False when the app could not be opened.
fn camera(hwnd: HWND) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let Some(dir) = camera_roll() else {
        return false;
    };
    let since = SystemTime::now();
    let ok = unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            w!("microsoft.windows.camera:"),
            None,
            None,
            SW_SHOWNORMAL,
        )
        .0 as usize
            > 32
    };
    if !ok {
        return false;
    }
    let window = hwnd.0 as usize;
    std::thread::spawn(move || {
        if let Some(f) = wait_for_photo(&dir, since, CAMERA_WAIT) {
            post_dropped(HWND(window as *mut _), &f.to_string_lossy());
        }
    });
    true
}

/// The Camera Roll (where the Windows Camera app saves; OneDrive may have moved it).
fn camera_roll() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_CameraRoll, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_CameraRoll, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// The first picture written in `dir` after `since`, once its size holds still; None after `wait`.
fn wait_for_photo(dir: &Path, since: SystemTime, wait: Duration) -> Option<PathBuf> {
    let end = SystemTime::now() + wait;
    while SystemTime::now() < end {
        std::thread::sleep(Duration::from_millis(700));
        let Some(f) = newest_picture(dir, since) else {
            continue;
        };
        let size = |f: &Path| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
        let a = size(&f);
        std::thread::sleep(Duration::from_millis(500));
        if a > 0 && size(&f) == a {
            return Some(f);
        }
    }
    None
}

/// The newest picture file in `dir` written after `since`.
fn newest_picture(dir: &Path, since: SystemTime) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let t = e.metadata().ok()?.modified().ok()?;
            (t > since && crate::paste::is_picture(&p.to_string_lossy())).then_some((t, p))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// Hands a file to the window as Explorer drops one (WM_DROPFILES; the window frees it with DragFinish).
fn post_dropped(hwnd: HWND, file: &str) {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::Memory::*;
    let names: Vec<u16> = file.encode_utf16().chain([0, 0]).collect();
    let mut d = vec![0u8; 20];
    d[0] = 20; // where the names begin
    d[16] = 1; // in UTF-16
    d.extend(names.iter().flat_map(|u| u.to_le_bytes()));
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, d.len()) else {
            return;
        };
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return;
        }
        std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
        let _ = GlobalUnlock(h);
        if PostMessageW(Some(hwnd), WM_DROPFILES, WPARAM(h.0 as usize), LPARAM(0)).is_err() {
            let _ = GlobalFree(Some(h));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_photo_is_found_once_written() {
        let dir = std::env::temp_dir().join(format!("magi_camera_roll_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.jpg"), b"x").unwrap();
        let since = SystemTime::now();
        assert_eq!(wait_for_photo(&dir, since, Duration::from_secs(2)), None);
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(dir.join("note.txt"), b"x").unwrap();
        std::fs::write(dir.join("WIN_20261225.jpg"), b"photo").unwrap();
        assert_eq!(
            wait_for_photo(&dir, since, Duration::from_secs(5)),
            Some(dir.join("WIN_20261225.jpg"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
