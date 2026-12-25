//! The window with the translated picture: the translations in the places of the original
//! print; the original, copying and saving with one button each. It holds its own copy of
//! both pictures, so that the conversation can go on. A click on a frame opens its panel:
//! the original print, the Japanese as it was read (to be put right), the translation.
use crate::overlay::{self, Picture, Placed, Seen};
use crate::paste::Boxed;
use crate::settings::log;
use std::cell::RefCell;
use std::collections::HashMap;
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
const ID_HAND: i32 = 210;
const ID_JA: i32 = 204;
const ID_REDO: i32 = 205;
const ID_COPY_TR: i32 = 206;
const ID_BACK: i32 = 207;
const ID_NEXT: i32 = 208;
const ID_HIDE: i32 = 209;
/// the panel of a frame, in DIPs
const PANEL: i32 = 212;

/// A frame of the picture, as the panel shows it.
#[derive(Clone)]
pub struct Item {
    pub place: Boxed,
    pub ja: String,
    pub translated: Option<String>,
    /// what to look at; "" for nothing
    pub mark: String,
}

/// What the window shows of a bubble's picture.
pub struct Shown {
    pub key: u64,
    pub original: Picture,
    pub translated: Picture,
    /// translations that had no room
    pub cut: usize,
    pub items: Vec<Item>,
}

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

/// The picture with its translations (by frame), and how many of them had no room.
pub fn translated(seen: &Seen, texts: &[Option<String>]) -> Result<(Picture, usize)> {
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let measure = |t: &str, size: f32, w: f32| {
        let mut m = DWRITE_TEXT_METRICS::default();
        match layout(&dw, t, size, w).and_then(|l| unsafe { l.GetMetrics(&mut m) }) {
            Ok(()) => (m.width, m.height),
            Err(_) => (f32::MAX, f32::MAX),
        }
    };
    let (bare, placed) = overlay::compose(&seen.page, &seen.picture, texts, &measure);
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
            if p.cut {
                let orange = rt.CreateSolidColorBrush(&color(0xE07000), None)?;
                let r = D2D_RECT_F {
                    left: p.x - 2.0,
                    top: p.y - 2.0,
                    right: p.x + p.w + 2.0,
                    bottom: p.y + p.h + 2.0,
                };
                rt.DrawRectangle(&r, &orange, (p.size / 10.0).max(2.0), None);
                continue;
            }
            let ink = rt.CreateSolidColorBrush(&color(p.ink), None)?;
            let at = windows_numerics::Vector2 { X: p.x, Y: p.y };
            let l = layout(dw, &p.text, p.size, p.w)?;
            rt.DrawTextLayout(at, &l, &ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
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
    /// gets the reader for handwriting; hidden once it is there
    hand: HWND,
    show: Shown,
    show_original: bool,
    offered: bool,
    /// the frame in the panel
    chosen: Option<usize>,
    /// texts put right but not translated yet, by frame
    drafts: HashMap<usize, String>,
    panel: Panel,
}

struct Panel {
    mark: HWND,
    ja: HWND,
    tr: HWND,
    /// 訳し直す, copy, back, next, close
    buttons: [HWND; 5],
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
            &self.show.original
        } else {
            &self.show.translated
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
            if self.offered {
                let _ = MoveWindow(self.hand, px(x), px(8), px(130), px(28), true);
                x += 136;
            }
            let _ = ShowWindow(self.hand, if self.offered { SW_SHOW } else { SW_HIDE });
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
            self.place_panel(rc, px);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn place_panel(&self, rc: RECT, px: impl Fn(i32) -> i32) {
        let p = &self.panel;
        let show = if self.chosen.is_some() {
            SW_SHOW
        } else {
            SW_HIDE
        };
        let x = self.panel_left(rc);
        let (w, y) = ((rc.right - x - px(8)).max(0), rc.bottom - px(PANEL));
        unsafe {
            for (h, top, high) in [(p.mark, 6, 20), (p.ja, 28, 68), (p.tr, 100, 68)] {
                let _ = MoveWindow(h, x, y + px(top), w, px(high), true);
                let _ = ShowWindow(h, show);
            }
            let mut at = x;
            for (h, wide) in p.buttons.iter().zip([134, 92, 60, 60, 64]) {
                let _ = MoveWindow(*h, at, y + px(174), px(wide), px(28), true);
                let _ = ShowWindow(*h, show);
                at += px(wide + 6);
            }
        }
    }

    /// Where the texts of the panel begin; left of them is the print.
    fn panel_left(&self, rc: RECT) -> i32 {
        let k = self.scale();
        let texts = (0.6 * rc.right as f32).max(444.0 * k);
        ((rc.right as f32 - texts) as i32).max((8.0 * k) as i32)
    }

    /// Where the picture stands in the window: left, top, and its scale.
    fn stands(&self) -> Option<(i32, i32, f32)> {
        let p = self.shown();
        let k = self.scale();
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let bar = (BAR as f32 * k) as i32;
        let panel = self.chosen.map_or(0, |_| (PANEL as f32 * k) as i32);
        let (w, h) = (rc.right, rc.bottom - bar - panel);
        if w <= 0 || h <= 0 || p.w == 0 || p.h == 0 {
            return None;
        }
        // all of it, never larger than twice
        let k = (w as f32 / p.w as f32).min(h as f32 / p.h as f32).min(2.0);
        let (cw, ch) = ((p.w as f32 * k) as i32, (p.h as f32 * k) as i32);
        Some(((w - cw) / 2, bar + (h - ch) / 2, k))
    }

    /// The frame under a point of the window.
    fn frame_at(&self, x: i32, y: i32) -> Option<usize> {
        let (left, top, k) = self.stands()?;
        let (x, y) = ((x - left) as f32 / k, (y - top) as f32 / k);
        let near = 5.0 / k;
        let over = |b: &Boxed| {
            x >= b.x - near && x <= b.x + b.w + near && y >= b.y - near && y <= b.y + b.h + near
        };
        let all = self.show.items.iter().enumerate();
        let least = |a: &Boxed, b: &Boxed| (a.w * a.h).total_cmp(&(b.w * b.h));
        all.filter(|i| over(&i.1.place))
            .min_by(|a, b| least(&a.1.place, &b.1.place))
            .map(|i| i.0)
    }

    /// Opens the panel with a frame, or closes it.
    fn choose(&mut self, i: Option<usize>) {
        self.keep_draft();
        self.chosen = i.filter(|&i| i < self.show.items.len());
        if let Some(i) = self.chosen {
            let ja = self.drafts.get(&i).unwrap_or(&self.show.items[i].ja);
            unsafe {
                // an edit box wants both signs at the end of a line
                let _ = SetWindowTextW(self.panel.ja, &HSTRING::from(ja.replace('\n', "\r\n")));
            }
            self.refresh();
        }
        self.place();
    }

    /// What was typed into the panel stays when another frame is looked at.
    fn keep_draft(&mut self) {
        let Some(i) = self.chosen else { return };
        let t = super::get_text(self.panel.ja).replace("\r\n", "\n");
        if self.show.items.get(i).is_some_and(|f| f.ja != t) {
            self.drafts.insert(i, t);
        } else {
            self.drafts.remove(&i);
        }
    }

    /// The translation and the marks of the chosen frame.
    fn refresh(&self) {
        let Some(f) = self.chosen.and_then(|i| self.show.items.get(i)) else {
            return;
        };
        let tr = match &f.translated {
            Some(t) => t.replace('\n', "\r\n"),
            None => "（訳していません：数、名前、または途中で止めた枠）".into(),
        };
        let mark = if f.mark.is_empty() {
            "日本語（直せます）と訳".to_string()
        } else {
            format!("⚠ {}", f.mark)
        };
        unsafe {
            let _ = SetWindowTextW(self.panel.tr, &HSTRING::from(tr));
            let _ = SetWindowTextW(self.panel.mark, &HSTRING::from(mark));
        }
    }

    fn say(&self, t: &str) {
        unsafe {
            let _ = SetWindowTextW(self.note, &HSTRING::from(t));
        }
    }

    fn paint(&self, dc: HDC) {
        let Some((x, y, k)) = self.stands() else {
            return;
        };
        let p = self.shown();
        put(
            dc,
            p,
            x,
            y,
            (p.w as f32 * k) as i32,
            (p.h as f32 * k) as i32,
        );
        // the frames to look at in orange, the chosen one in blue; not part of the picture
        for (i, f) in self.show.items.iter().enumerate() {
            let chosen = self.chosen == Some(i);
            if !chosen && f.mark.is_empty() {
                continue;
            }
            let at = |v: f32, from: i32| from + (v * k) as i32;
            let b = &f.place;
            let r = RECT {
                left: at(b.x, x) - 3,
                top: at(b.y, y) - 3,
                right: at(b.x + b.w, x) + 3,
                bottom: at(b.y + b.h, y) + 3,
            };
            frame(dc, r, if chosen { 0x00D0_6000 } else { 0x0000_70E0 });
        }
        // the print of the chosen frame, as large as there is room
        let Some(f) = self.chosen.and_then(|i| self.show.items.get(i)) else {
            return;
        };
        let part = self.show.original.crop(&f.place, 6.0);
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let s = self.scale();
        let gap = (8.0 * s) as i32;
        let top = rc.bottom - (PANEL as f32 * s) as i32 + gap;
        let (w, h) = (self.panel_left(rc) - 2 * gap, rc.bottom - top - gap);
        if w <= 0 || h <= 0 || part.w == 0 || part.h == 0 {
            return;
        }
        let k = (w as f32 / part.w as f32)
            .min(h as f32 / part.h as f32)
            .min(4.0);
        put(
            dc,
            &part,
            gap,
            top,
            (part.w as f32 * k) as i32,
            (part.h as f32 * k) as i32,
        );
    }
}

fn put(dc: HDC, p: &Picture, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        SetStretchBltMode(dc, HALFTONE);
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        StretchDIBits(
            dc,
            x,
            y,
            w,
            h,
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

/// Two pixels wide; the colour as 0x00BBGGRR.
fn frame(dc: HDC, r: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        FrameRect(dc, &r, brush);
        let inner = RECT {
            left: r.left + 1,
            top: r.top + 1,
            right: r.right - 1,
            bottom: r.bottom - 1,
        };
        FrameRect(dc, &inner, brush);
        let _ = DeleteObject(brush.into());
    }
}

/// Shows a picture (in the window that is open already, if there is one). The same picture
/// again, after a frame was put right, keeps the panel and what is typed there.
pub fn show(owner: HWND, font: HFONT, shown: Shown) {
    let marks = shown.items.iter().filter(|i| !i.mark.is_empty()).count();
    let mut note = String::from("枠を押すと、元の字と読み取りを見比べて直せます");
    if marks > 0 {
        note = format!("橙色の枠{marks}か所を確かめてください（押すと直せます）");
    }
    if shown.cut > 0 {
        note += &format!(
            "。訳が入らず元の字のままの所が{}か所（押すと訳の全文が出ます）",
            shown.cut
        );
    }
    let mut new = Some(shown);
    let open = with_view(|v| {
        if let Some(s) = new.take() {
            let same = v.show.key == s.key;
            v.show = s;
            if same {
                v.refresh();
            } else {
                v.chosen = None;
                v.drafts.clear();
                v.switch(false);
            }
            v.place();
        }
        v.say(&note);
        v.hwnd
    });
    let hwnd = match (open, new) {
        (Some(h), _) => h,
        (None, Some(s)) => match create(owner, font, s) {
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

/// The marks of a picture's frames changed (a check came after its translation).
pub fn mark(key: u64, marks: Vec<String>) {
    with_view(|v| {
        if v.show.key == key {
            for (f, m) in v.show.items.iter_mut().zip(marks) {
                f.mark = m;
            }
            v.refresh();
            unsafe {
                let _ = InvalidateRect(Some(v.hwnd), None, false);
            }
        }
    });
}

/// Whether the reader for handwriting can still be had.
pub fn offer(on: bool) {
    with_view(|v| {
        v.offered = on;
        v.place();
    });
}

/// A line beside the buttons.
pub fn say(t: &str) {
    with_view(|v| v.say(t));
}

/// Closes the window and lets go of its pictures.
pub fn close() {
    if let Some(h) = with_view(|v| v.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn create(owner: HWND, font: HFONT, show: Shown) -> Result<HWND> {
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
        let text = WS_BORDER
            | WS_VSCROLL
            | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
        let made = (|| -> Result<_> {
            Ok((
                [
                    child(w!("BUTTON"), w!("元の画像を見る"), WS_TABSTOP, ID_SWITCH)?,
                    child(w!("BUTTON"), w!("コピー"), WS_TABSTOP, ID_COPY)?,
                    child(w!("BUTTON"), w!("保存..."), WS_TABSTOP, ID_SAVE)?,
                ],
                child(w!("STATIC"), w!(""), WINDOW_STYLE(0), 0)?,
                child(w!("BUTTON"), w!("手書き用を入れる"), WS_TABSTOP, ID_HAND)?,
                Panel {
                    mark: child(w!("STATIC"), w!(""), WINDOW_STYLE(0), 0)?,
                    ja: child(w!("EDIT"), w!(""), text | WS_TABSTOP, ID_JA)?,
                    tr: child(
                        w!("EDIT"),
                        w!(""),
                        text | WS_TABSTOP | WINDOW_STYLE(ES_READONLY as u32),
                        0,
                    )?,
                    buttons: [
                        child(w!("BUTTON"), w!("この枠を訳し直す"), WS_TABSTOP, ID_REDO)?,
                        child(w!("BUTTON"), w!("訳をコピー"), WS_TABSTOP, ID_COPY_TR)?,
                        child(w!("BUTTON"), w!("◀ 前"), WS_TABSTOP, ID_BACK)?,
                        child(w!("BUTTON"), w!("次 ▶"), WS_TABSTOP, ID_NEXT)?,
                        child(w!("BUTTON"), w!("閉じる"), WS_TABSTOP, ID_HIDE)?,
                    ],
                },
            ))
        })();
        let (buttons, note, hand, panel) = match made {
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
            hand,
            show,
            show_original: false,
            offered: false,
            chosen: None,
            drafts: HashMap::new(),
            panel,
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
        ID_COPY_TR => {
            let t = with_view(|v| {
                let f = v.chosen.and_then(|i| v.show.items.get(i))?;
                f.translated.clone()
            });
            say(match t.flatten() {
                Some(t) if super::set_clipboard(hwnd, &t) => "この枠の訳をコピーしました",
                Some(_) => "コピーに失敗しました",
                None => "この枠には訳がありません",
            });
        }
        ID_BACK | ID_NEXT => {
            with_view(|v| {
                let n = v.show.items.len();
                let by = if id == ID_NEXT { 1 } else { n - 1 };
                let to = v.chosen.map(|i| (i + by) % n);
                v.choose(to);
            });
        }
        ID_HAND => super::ask_hand_reader(hwnd),
        ID_HIDE => {
            with_view(|v| v.choose(None));
        }
        ID_REDO => {
            let what = with_view(|v| {
                v.keep_draft();
                let i = v.chosen?;
                let t = v.drafts.get(&i).unwrap_or(&v.show.items[i].ja);
                Some((v.show.key, i, t.clone()))
            });
            // the app shows the result in this window: nothing is borrowed here
            if let Some((key, i, t)) = what.flatten() {
                match super::with_app(|a| a.correct_frame(key, i, &t)) {
                    Some(Ok(())) => {
                        with_view(|v| v.drafts.remove(&i));
                    }
                    Some(Err(why)) => say(why),
                    None => say("もう一度押してください"),
                }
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
        WM_LBUTTONUP => {
            let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
            with_view(|v| {
                if let Some(i) = v.frame_at(x, y) {
                    v.choose(Some(i));
                }
            });
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            // room for the buttons and the panel
            let k = unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 };
            let m = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            m.ptMinTrackSize = POINT {
                x: (560.0 * k) as i32,
                y: (460.0 * k) as i32,
            };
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
            let seen = super::super::ocr::read(&bytes, None).unwrap();
            let mut job = crate::paste::Job::new(&seen.page.text(), "ja", "ne");
            while let Some(t) = job.current().map(str::to_string) {
                let n = t.chars().count();
                let word = "बिहानको खानापछि औषधि खुवाउनुहोस् ";
                job.done(&word.repeat(n.div_ceil(12)));
            }
            let texts = seen.page.by_frame(&job.cells());
            let (p, cut) = translated(&seen, &texts).unwrap();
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
