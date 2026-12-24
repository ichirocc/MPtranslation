//! The window with the translated picture: the translations in the places of the original
//! print; the original, copying and saving with one button each. It holds its own copy of
//! both pictures, so that the conversation can go on.
use crate::overlay::{self, Picture, Placed, Seen};
use crate::settings::log;
use std::cell::RefCell;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat, SoftwareBitmap,
};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MagiTranslatorPicture");
const ID_SWITCH: i32 = 201;
const ID_COPY: i32 = 202;
const ID_SAVE: i32 = 203;
/// the row of buttons, in DIPs
const BAR: i32 = 44;

// ---------------- drawing ----------------

fn layout(dw: &IDWriteFactory, text: &str, size: f32, w: f32) -> Result<IDWriteTextLayout> {
    let t: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        // DirectWrite takes Devanagari from Nirmala UI by itself
        let f = dw.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size.max(1.0),
            w!("en-us"),
        )?;
        dw.CreateTextLayout(&t, &f, w.max(1.0), 100_000.0)
    }
}

/// The picture with its translations (`cells`: `paste::Job::cells`), and how many of them
/// had no room.
pub fn translated(seen: &Seen, cells: &[Option<String>]) -> Result<(Picture, usize)> {
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let measure = |t: &str, size: f32, w: f32| {
        let mut m = DWRITE_TEXT_METRICS::default();
        match layout(&dw, t, size, w).and_then(|l| unsafe { l.GetMetrics(&mut m) }) {
            Ok(()) => (m.width, m.height),
            Err(_) => (f32::MAX, f32::MAX),
        }
    };
    let texts = seen.page.by_frame(cells);
    let (bare, placed) = overlay::compose(&seen.page, &seen.picture, &texts, &measure);
    let cut = placed.iter().filter(|p| p.cut).count();
    Ok((draw(&dw, &bare, &placed)?, cut))
}

fn info(p: &Picture) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: p.w as i32,
            // from the top
            biHeight: -(p.h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn draw(dw: &IDWriteFactory, bare: &Picture, placed: &[Placed]) -> Result<Picture> {
    /// freed on every way out
    struct Memory(HDC, HBITMAP);
    impl Drop for Memory {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteDC(self.0);
                let _ = DeleteObject(self.1.into());
            }
        }
    }
    let color = |c: u32| D2D1_COLOR_F {
        r: (c >> 16 & 0xFF) as f32 / 255.0,
        g: (c >> 8 & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a: 1.0,
    };
    let mut out = bare.clone();
    unsafe {
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(None, &info(bare), DIB_RGB_COLORS, &mut bits, None, 0)?;
        let mem = Memory(CreateCompatibleDC(None), dib);
        SelectObject(mem.0, dib.into());
        // 32 bits a pixel: no gaps between the rows
        std::ptr::copy_nonoverlapping(bare.px.as_ptr(), bits as *mut u8, bare.px.len());
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        })?;
        let all = RECT {
            left: 0,
            top: 0,
            right: bare.w as i32,
            bottom: bare.h as i32,
        };
        rt.BindDC(mem.0, &all)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.BeginDraw();
        for p in placed {
            let ink = rt.CreateSolidColorBrush(&color(p.ink), None)?;
            let at = windows_numerics::Vector2 { X: p.x, Y: p.y };
            let l = layout(dw, &p.text, p.size, p.w)?;
            rt.DrawTextLayout(at, &l, &ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
            if p.cut {
                let orange = rt.CreateSolidColorBrush(&color(0xE07000), None)?;
                let r = D2D_RECT_F {
                    left: p.x - 1.0,
                    top: p.y,
                    right: p.x + p.w,
                    bottom: p.y + p.h,
                };
                rt.DrawRectangle(&r, &orange, 2.0, None);
            }
        }
        rt.EndDraw(None, None)?;
        let _ = GdiFlush();
        std::ptr::copy_nonoverlapping(bits as *const u8, out.px.as_mut_ptr(), out.px.len());
    }
    Ok(out)
}

/// As a .png file.
pub fn png(p: &Picture) -> Result<Vec<u8>> {
    let w = DataWriter::new()?;
    w.WriteBytes(&p.px)?;
    let buf = w.DetachBuffer()?;
    let raw = SoftwareBitmap::CreateCopyFromBuffer(
        &buf,
        BitmapPixelFormat::Bgra8,
        p.w as i32,
        p.h as i32,
    )?;
    // the fourth byte says nothing
    let bmp =
        SoftwareBitmap::ConvertWithAlpha(&raw, BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)?;
    let stream = InMemoryRandomAccessStream::new()?;
    let enc = BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, &stream)?.join()?;
    enc.SetSoftwareBitmap(&bmp)?;
    enc.FlushAsync()?.join()?;
    let n = stream.Size()? as u32;
    let r = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    r.LoadAsync(n)?.join()?;
    let mut out = vec![0u8; n as usize];
    r.ReadBytes(&mut out)?;
    Ok(out)
}

// ---------------- the window ----------------

struct View {
    hwnd: HWND,
    buttons: [HWND; 3],
    note: HWND,
    original: Picture,
    translated: Picture,
    show_original: bool,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

impl View {
    fn shown(&self) -> &Picture {
        if self.show_original {
            &self.original
        } else {
            &self.translated
        }
    }

    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0 }
    }

    fn place(&self) {
        let px = |v: i32| (v as f32 * self.scale()) as i32;
        unsafe {
            let mut x = 8;
            for (b, wide) in self.buttons.iter().zip([130, 90, 90]) {
                let _ = MoveWindow(*b, px(x), px(8), px(wide), px(28), true);
                x += wide + 6;
            }
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let _ = MoveWindow(
                self.note,
                px(x + 4),
                px(13),
                (rc.right - px(x + 8)).max(0),
                px(24),
                true,
            );
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn say(&self, t: &str) {
        unsafe {
            let _ = SetWindowTextW(self.note, &HSTRING::from(t));
        }
    }

    fn paint(&self, dc: HDC) {
        let p = self.shown();
        let bar = (BAR as f32 * self.scale()) as i32;
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
            let (w, h) = (rc.right, rc.bottom - bar);
            if w <= 0 || h <= 0 || p.w == 0 || p.h == 0 {
                return;
            }
            // all of it, never larger than twice
            let k = (w as f32 / p.w as f32).min(h as f32 / p.h as f32).min(2.0);
            let (cw, ch) = ((p.w as f32 * k) as i32, (p.h as f32 * k) as i32);
            let (x, y) = ((w - cw) / 2, bar + (h - ch) / 2);
            SetStretchBltMode(dc, HALFTONE);
            let _ = SetBrushOrgEx(dc, 0, 0, None);
            StretchDIBits(
                dc,
                x,
                y,
                cw,
                ch,
                0,
                0,
                p.w as i32,
                p.h as i32,
                Some(p.px.as_ptr() as *const _),
                &info(p),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
}

/// Shows both pictures (in the window that is open already, if there is one).
pub fn show(owner: HWND, font: HFONT, original: Picture, translated: Picture, cut: usize) {
    let note = if cut > 0 {
        format!("橙色の枠：場所が足りず「…」で切った訳が{cut}か所。全文は吹き出しにあります")
    } else {
        "数字と薬の名前は、元の画像と見比べてください".into()
    };
    let mut new = Some((original, translated));
    let open = with_view(|v| {
        if let Some((o, t)) = new.take() {
            (v.original, v.translated, v.show_original) = (o, t, false);
        }
        v.say(&note);
        v.switch(false);
        v.hwnd
    });
    let hwnd = match (open, new) {
        (Some(h), _) => h,
        (None, Some((o, t))) => match create(owner, font, o, t) {
            Ok(h) => {
                with_view(|v| {
                    v.say(&note);
                    v.place();
                });
                h
            }
            Err(e) => return log(&format!("picture window: {e}")),
        },
        _ => return,
    };
    unsafe {
        // not in front of what the user is typing in
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// Closes the window and lets go of its pictures.
pub fn close() {
    if let Some(h) = with_view(|v| v.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn create(owner: HWND, font: HFONT, original: Picture, translated: Picture) -> Result<HWND> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        // a second registration does nothing
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as _)).unwrap_or_default(),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let k = GetDpiForWindow(owner).max(96) as f32 / 96.0;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("訳した画像"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (820.0 * k) as i32,
            (680.0 * k) as i32,
            Some(owner),
            None,
            Some(hinst),
            None,
        )?;
        let child = |class: PCWSTR, text: PCWSTR, style: WINDOW_STYLE, id: i32| -> Result<HWND> {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                text,
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(id as isize as *mut _)),
                Some(hinst),
                None,
            )?;
            SendMessageW(
                h,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            Ok(h)
        };
        let made = (|| -> Result<_> {
            Ok((
                [
                    child(w!("BUTTON"), w!("元の画像を見る"), WS_TABSTOP, ID_SWITCH)?,
                    child(w!("BUTTON"), w!("コピー"), WS_TABSTOP, ID_COPY)?,
                    child(w!("BUTTON"), w!("保存..."), WS_TABSTOP, ID_SAVE)?,
                ],
                child(w!("STATIC"), w!(""), WINDOW_STYLE(0), 0)?,
            ))
        })();
        let (buttons, note) = match made {
            Ok(m) => m,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };
        let view = View {
            hwnd,
            buttons,
            note,
            original,
            translated,
            show_original: false,
        };
        VIEW.with(|v| *v.borrow_mut() = Some(view));
        Ok(hwnd)
    }
}

impl View {
    fn switch(&mut self, original: bool) {
        self.show_original = original;
        let label = if original {
            "訳した画像を見る"
        } else {
            "元の画像を見る"
        };
        unsafe {
            let _ = SetWindowTextW(self.buttons[0], &HSTRING::from(label));
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }
}

/// Copies as a picture (CF_DIB), which every program can paste.
fn copy(owner: HWND, p: &Picture) -> bool {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    const CF_DIB: u32 = 8;
    let mut head = info(p).bmiHeader;
    // from the bottom, as older programs expect it
    head.biHeight = p.h as i32;
    let size = std::mem::size_of::<BITMAPINFOHEADER>();
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, size + p.px.len()) else {
            return false;
        };
        let to = GlobalLock(h) as *mut u8;
        if to.is_null() {
            let _ = GlobalFree(Some(h));
            return false;
        }
        std::ptr::copy_nonoverlapping(&head as *const _ as *const u8, to, size);
        let row = 4 * p.w;
        for (i, line) in p.px.chunks_exact(row.max(1)).rev().enumerate() {
            std::ptr::copy_nonoverlapping(line.as_ptr(), to.add(size + i * row), row);
        }
        let _ = GlobalUnlock(h);
        for _ in 0..5 {
            if OpenClipboard(Some(owner)).is_ok() {
                let _ = EmptyClipboard();
                // the clipboard owns the memory only when this succeeds
                let ok = SetClipboardData(CF_DIB, Some(HANDLE(h.0))).is_ok();
                let _ = CloseClipboard();
                if ok {
                    return true;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let _ = GlobalFree(Some(h));
    }
    false
}

/// Where to save; None when the user cancels.
fn ask_file(owner: HWND) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let kind = [COMDLG_FILTERSPEC {
            pszName: w!("画像 (*.png)"),
            pszSpec: w!("*.png"),
        }];
        dlg.SetFileTypes(&kind).ok()?;
        dlg.SetDefaultExtension(w!("png")).ok()?;
        dlg.SetFileName(w!("訳した画像.png")).ok()?;
        dlg.Show(Some(owner)).ok()?;
        let name = dlg
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(Into::into)
    }
}

fn command(hwnd: HWND, id: i32) {
    match id {
        ID_SWITCH => {
            with_view(|v| v.switch(!v.show_original));
        }
        ID_COPY => {
            with_view(|v| {
                v.say(if copy(hwnd, v.shown()) {
                    "画像をコピーしました"
                } else {
                    "コピーに失敗しました"
                })
            });
        }
        ID_SAVE => {
            // the dialog runs with nothing borrowed
            let Some(p) = with_view(|v| v.shown().clone()) else {
                return;
            };
            if let Some(f) = ask_file(hwnd) {
                let done = png(&p).map_err(|e| e.to_string());
                let done = done.and_then(|b| std::fs::write(&f, b).map_err(|e| e.to_string()));
                with_view(|v| match &done {
                    Ok(()) => v.say("保存しました"),
                    Err(e) => {
                        log(&format!("picture not saved: {e}"));
                        v.say("保存できませんでした")
                    }
                });
            }
        }
        _ => {}
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                with_view(|v| v.paint(dc));
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            with_view(|v| v.place());
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // the place Windows proposes on the new monitor
            let r = unsafe { &*(lp.0 as *const RECT) };
            unsafe {
                let _ = MoveWindow(
                    hwnd,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    true,
                );
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            command(hwnd, (wp.0 & 0xFFFF) as i32);
            LRESULT(0)
        }
        WM_DESTROY => {
            VIEW.with(|v| {
                if let Ok(mut v) = v.try_borrow_mut() {
                    v.take();
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/layouts.py: every picture read and drawn anew with made-up translations; to
    /// MAGI_DRAWN as .png, to be looked at.
    #[test]
    #[ignore = "needs Windows with the Japanese reader"]
    fn drawn() {
        let to = std::path::PathBuf::from(std::env::var("MAGI_DRAWN").unwrap());
        for name in ["table", "screen", "columns", "vertical"] {
            let dir = std::env::var("MAGI_LAYOUTS").unwrap();
            let bytes = std::fs::read(format!("{dir}/{name}.png")).unwrap();
            let seen = super::super::ocr::read(&bytes).unwrap();
            let mut job = crate::paste::Job::new(&seen.page.text(), "ja", "ne");
            while let Some(t) = job.current().map(str::to_string) {
                let n = t.chars().count();
                let word = "बिहानको खानापछि औषधि खुवाउनुहोस् ";
                job.done(&word.repeat(n.div_ceil(12)));
            }
            let cells = job.cells();
            let (p, cut) = translated(&seen, &cells).unwrap();
            assert_eq!((p.w, p.h), (seen.picture.w, seen.picture.h));
            assert!(p.px != seen.picture.px);
            let f = png(&p).unwrap();
            // what was drawn can be read back
            assert!(f.starts_with(b"\x89PNG"));
            std::fs::write(to.join(format!("{name}.png")), f).unwrap();
            println!("DRAWN {name} {} frames, {cut} cut", seen.page.frames.len());
        }
    }
}
