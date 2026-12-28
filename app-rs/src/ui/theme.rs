//! How the app looks: its colours, its print and its buttons. The buttons are real buttons of
//! Windows (keyboard, screen readers), drawn here with Direct2D.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, Result, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{InvalidateRect, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// 0xRRGGBB. One colour (blue-green) for what can be done; orange only for what has to be
/// checked, red only for the recording.
pub struct Colors {
    pub bg: u32,
    pub card: u32,
    pub ink: u32,
    pub sub: u32,
    pub hint: u32,
    pub line: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub tint: u32,
    pub warn: u32,
    /// under what is to be checked, over a picture
    pub look: u32,
    pub red: u32,
    pub off: u32,
    pub off_ink: u32,
    pub shadow: u32,
}

const LIGHT: Colors = Colors {
    bg: 0xF3F6F7,
    card: 0xFFFFFF,
    ink: 0x1D2B36,
    sub: 0x5A6874,
    hint: 0x6B7882,
    line: 0xE3E8EC,
    accent: 0x175E69,
    on_accent: 0xFFFFFF,
    tint: 0xE2EFF0,
    warn: 0x8F4A00,
    look: 0xF5A000,
    red: 0xB53A32,
    off: 0xE9EDEF,
    off_ink: 0x8A959D,
    shadow: 0x174654,
};

const DARK: Colors = Colors {
    bg: 0x12191D,
    card: 0x1D282E,
    ink: 0xE6EDF0,
    sub: 0xA9B7BE,
    hint: 0x93A2AA,
    line: 0x2F3C43,
    accent: 0x6CC3CC,
    on_accent: 0x0A2024,
    tint: 0x1E3B40,
    warn: 0xF0B45A,
    look: 0xF5A000,
    red: 0xF08A80,
    off: 0x263238,
    off_ink: 0x74838B,
    shadow: 0x000000,
};

static IS_DARK: AtomicBool = AtomicBool::new(false);

pub fn colors() -> &'static Colors {
    if IS_DARK.load(Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

/// The accent for what stands on a picture, which is paper in both looks.
pub const ON_PAPER: u32 = LIGHT.accent;

/// "light", "dark", or as Windows has it for its apps. True when that is another look.
pub fn choose(look: &str) -> bool {
    let dark = match look {
        "light" => false,
        "dark" => true,
        _ => windows_is_dark(),
    };
    IS_DARK.swap(dark, Ordering::Relaxed) != dark
}

fn windows_is_dark() -> bool {
    use windows::Win32::System::Registry::*;
    let (mut light, mut size) = (1u32, 4u32);
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok() && light == 0
}

/// The caption and the scroll bars of a window and all in it, which Windows draws, in the look
/// of today; and everything is drawn again.
pub fn dress(top: HWND) {
    use windows::Win32::Graphics::Dwm::*;
    extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
        let dark = IS_DARK.load(Ordering::Relaxed);
        unsafe {
            let own = w!("DarkMode_Explorer");
            let own = if dark { own } else { PCWSTR::null() };
            let _ = SetWindowTheme(h, own, None);
            let _ = InvalidateRect(Some(h), None, true);
        }
        true.into()
    }
    let caption = gdi(colors().card);
    let dark = BOOL::from(IS_DARK.load(Ordering::Relaxed));
    unsafe {
        let own = DWMWA_USE_IMMERSIVE_DARK_MODE;
        let _ = DwmSetWindowAttribute(top, own, &dark as *const _ as _, 4);
        // Windows 11; before it nothing happens
        let own = DWMWA_CAPTION_COLOR;
        let _ = DwmSetWindowAttribute(top, own, &caption as *const _ as _, 4);
        let _ = each(top, LPARAM(0));
        let _ = EnumChildWindows(Some(top), Some(each), LPARAM(0));
    }
}

/// For GDI, which has the bytes the other way round.
pub fn gdi(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16)
}

pub fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let part = |s: u32| (rgb >> s & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F {
        r: part(16),
        g: part(8),
        b: part(0),
        a,
    }
}

/// The corner of every bubble, card and button.
pub const RADIUS: f32 = 10.0;

/// Signs of the font that comes with Windows.
pub mod icon {
    pub const COPY: char = '\u{E8C8}';
    pub const DELETE: char = '\u{E74D}';
    pub const SETTINGS: char = '\u{E713}';
    pub const PASTE: char = '\u{E77F}';
    pub const AT_ONCE: char = '\u{E945}';
    pub const MIC: char = '\u{E720}';
    pub const CUT_OUT: char = '\u{E7A8}';
    pub const STOP: char = '\u{E71A}';
    pub const DOWN: char = '\u{E70D}';
    pub const LARGE: char = '\u{E740}';
    pub const EDIT: char = '\u{E70F}';
    pub const INFO: char = '\u{E946}';
    pub const BACK: char = '\u{E72B}';
    pub const UP: char = '\u{E70E}';
    pub const CLOSE: char = '\u{E711}';
    pub const SAVE: char = '\u{E74E}';
    pub const LARGER: char = '\u{E8A3}';
    pub const SMALLER: char = '\u{E71F}';
    pub const OTHER: char = '\u{E8AB}';
}

/// Direct2D and DirectWrite, once for the whole window thread.
pub struct Kit {
    pub d2d: ID2D1Factory,
    pub dw: IDWriteFactory,
    dc: ID2D1DCRenderTarget,
    text: HSTRING,
    icons: HSTRING,
    formats: RefCell<HashMap<(u32, bool, bool), IDWriteTextFormat>>,
}

impl Kit {
    fn new() -> Result<Kit> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let dc = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                ..Default::default()
            })?;
            let mut fonts = None;
            dw.GetSystemFontCollection(&mut fonts, false)?;
            let first = |names: &[PCWSTR]| {
                let there = |n: &PCWSTR| {
                    let (mut at, mut yes) = (0, BOOL(0));
                    fonts
                        .as_ref()
                        .is_some_and(|f| f.FindFamilyName(*n, &mut at, &mut yes).is_ok())
                        && yes.as_bool()
                };
                let n = names.iter().find(|n| there(n)).or(names.last());
                n.and_then(|n| n.to_hstring().into()).unwrap_or_default()
            };
            Ok(Kit {
                // comes with a Japanese Windows; Devanagari is taken from Nirmala UI by itself
                text: first(&[w!("BIZ UDPGothic"), w!("Yu Gothic UI")]),
                icons: first(&[w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")]),
                d2d,
                dw,
                dc,
                formats: RefCell::new(HashMap::new()),
            })
        }
    }

    /// `size` in DIPs; `icon`: the font of signs.
    pub fn format(&self, size: f32, bold: bool, icon: bool) -> Result<IDWriteTextFormat> {
        let key = ((size * 10.0) as u32, bold, icon);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            self.dw.CreateTextFormat(
                if icon { &self.icons } else { &self.text },
                None,
                if bold {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("ja-jp"),
            )?
        };
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }

    /// Text laid out in `width`, with its own width and height.
    pub fn lay(&self, t: &str, f: &IDWriteTextFormat, width: f32) -> Result<Laid> {
        let t: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            let l = self.dw.CreateTextLayout(&t, f, width.max(10.0), 1e5)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.widthIncludingTrailingWhitespace, m.height))
        }
    }

    pub fn family(&self) -> &HSTRING {
        &self.text
    }
}

pub type Laid = (IDWriteTextLayout, f32, f32);

thread_local! {
    static KIT: RefCell<Option<Kit>> = const { RefCell::new(None) };
    static LOOKS: RefCell<HashMap<isize, Look>> = RefCell::new(HashMap::new());
    /// the button under the pointer
    static HOT: Cell<isize> = const { Cell::new(0) };
}

/// Runs `f` with the kit, made at the first call.
pub fn kit<R>(f: impl FnOnce(&Kit) -> Result<R>) -> Result<R> {
    KIT.with(|k| {
        if k.borrow().is_none() {
            let new = Kit::new()?;
            *k.borrow_mut() = Some(new);
        }
        let k = k.borrow();
        f(k.as_ref().expect("made above"))
    })
}

/// Lets the kit go while COM and its libraries are still there: left to the end of the
/// program, it was released after them and the exe ended with 0xC000000D.
pub fn close() {
    KIT.with(|k| k.borrow_mut().take());
}

pub fn text_width(t: &str, size: f32, bold: bool) -> f32 {
    kit(|k| Ok(k.lay(t, &k.format(size, bold, false)?, 1e5)?.1))
        .unwrap_or(t.chars().count() as f32 * size)
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

pub fn bitmap(rt: &ID2D1RenderTarget, p: &crate::overlay::Picture) -> Result<ID2D1Bitmap> {
    let size = D2D_SIZE_U {
        width: p.w as u32,
        height: p.h as u32,
    };
    let how = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe { rt.CreateBitmap(size, Some(p.px.as_ptr() as *const _), 4 * p.w as u32, &how) }
}

/// Draws on any target, in DIPs.
pub struct Pen<'a> {
    pub rt: &'a ID2D1RenderTarget,
    pub kit: &'a Kit,
}

impl Pen<'_> {
    fn brush(&self, rgb: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&color(rgb, a), None) }
    }

    pub fn fill(&self, r: D2D_RECT_F, radius: f32, rgb: u32) -> Result<()> {
        self.fill_a(r, radius, rgb, 1.0)
    }

    pub fn fill_a(&self, rect: D2D_RECT_F, radius: f32, rgb: u32, a: f32) -> Result<()> {
        let b = self.brush(rgb, a)?;
        let r = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.rt.FillRoundedRectangle(&r, &b) };
        Ok(())
    }

    pub fn picture(&self, p: &crate::overlay::Picture, at: D2D_RECT_F) -> Result<()> {
        let b = bitmap(self.rt, p)?;
        let how = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
        unsafe { self.rt.DrawBitmap(&b, Some(&at), 1.0, how, None) };
        Ok(())
    }

    /// A card with a shadow that is hardly there.
    pub fn card(&self, r: D2D_RECT_F) -> Result<()> {
        let c = colors();
        for (out, a) in [(2.0, 0.03), (1.0, 0.04), (0.0, 0.05)] {
            let s = D2D_RECT_F {
                left: r.left - out,
                top: r.top + 1.0 - out,
                right: r.right + out,
                bottom: r.bottom + 1.0 + out,
            };
            self.fill_a(s, RADIUS + out, c.shadow, a)?;
        }
        self.fill(r, RADIUS, c.card)
    }

    pub fn ring(&self, rect: D2D_RECT_F, radius: f32, rgb: u32) -> Result<()> {
        let b = self.brush(rgb, 1.0)?;
        let r = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.rt.DrawRoundedRectangle(&r, &b, 2.0, None) };
        Ok(())
    }

    pub fn text(&self, l: &IDWriteTextLayout, x: f32, y: f32, rgb: u32) -> Result<()> {
        let b = self.brush(rgb, 1.0)?;
        let at = windows_numerics::Vector2 { X: x, Y: y };
        unsafe {
            self.rt
                .DrawTextLayout(at, l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE)
        };
        Ok(())
    }

    /// One line, its middle at `y`; what has no room ends in "…". A path keeps its end.
    pub fn one(&self, t: &str, x: f32, y: f32, w: f32, print: Print) -> Result<()> {
        let f = self.kit.format(print.size, print.bold, print.icon)?;
        let (l, _, h) = match self.kit.lay(t, &f, w) {
            // a PC without the font of signs still shows every word
            Err(_) if print.icon => return Ok(()),
            l => l?,
        };
        unsafe {
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let path = t.contains('\\');
            let how = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: if path { '\\' as u32 } else { 0 },
                delimiterCount: if path { 2 } else { 0 },
            };
            let sign = self.kit.dw.CreateEllipsisTrimmingSign(&f)?;
            l.SetTrimming(&how, &sign)?;
        }
        // without wrapping there is one line
        let h = if h > 2.2 * print.size {
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { l.GetMetrics(&mut m)? };
            m.height
        } else {
            h
        };
        self.text(&l, x, y - h / 2.0, print.rgb)
    }

    /// A sign and a label beside it, as on a quiet button. Returns nothing drawn over `w`.
    pub fn label(&self, icon: char, t: &str, x: f32, y: f32, rgb: u32) -> Result<()> {
        let sign = Print::new(ICON, rgb).icon();
        self.one(&icon.to_string(), x, y, 40.0, sign)?;
        self.one(t, x + ICON + GAP, y, 1e4, Print::new(SMALL, rgb))
    }
}

/// the size of a sign, and between it and its label
pub const ICON: f32 = 16.0;
pub const GAP: f32 = 6.0;
pub const SMALL: f32 = 13.0;

pub fn label_width(t: &str) -> f32 {
    ICON + GAP + text_width(t, SMALL, false)
}

#[derive(Clone, Copy)]
pub struct Print {
    pub size: f32,
    pub rgb: u32,
    bold: bool,
    icon: bool,
}

impl Print {
    pub fn new(size: f32, rgb: u32) -> Print {
        Print {
            size,
            rgb,
            bold: false,
            icon: false,
        }
    }
    pub fn bold(self) -> Print {
        Print { bold: true, ..self }
    }
    pub fn icon(self) -> Print {
        Print { icon: true, ..self }
    }
}

pub fn scale(h: HWND) -> f32 {
    unsafe { GetDpiForWindow(h).max(96) as f32 / 96.0 }
}

/// Draws on a window's DC; `rc` in pixels. `f` gets the size in DIPs.
pub fn on_dc(
    dc: HDC,
    rc: &RECT,
    k: f32,
    f: impl FnOnce(&Pen, f32, f32) -> Result<()>,
) -> Result<()> {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return Ok(());
    }
    let done = kit(|kit| unsafe {
        kit.dc.BindDC(dc, rc)?;
        kit.dc.SetDpi(96.0 * k, 96.0 * k);
        kit.dc
            .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        kit.dc.BeginDraw();
        let pen = Pen { rt: &kit.dc, kit };
        let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
        let drawn = f(&pen, w / k, h / k);
        kit.dc.EndDraw(None, None)?;
        drawn
    });
    if done
        .as_ref()
        .is_err_and(|e| e.code() == D2DERR_RECREATE_TARGET)
    {
        KIT.with(|k| {
            if let Ok(mut k) = k.try_borrow_mut() {
                *k = None;
            }
        });
    }
    done
}

// ---------------- buttons ----------------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// a sign and a word, nothing round them
    Quiet,
    /// the languages, with an arrow for its menu
    Title,
    /// the one thing to press
    Main,
    /// speaking; true: in the light blue-green of the Japanese side
    Mic(bool),
    /// the microphone that is on
    Recording,
    /// in the settings
    Soft,
    /// with an arrow for its menu
    Menu,
    Switch(bool),
    /// one of several
    Choice(bool),
}

#[derive(Clone, Copy)]
pub struct Look {
    pub kind: Kind,
    pub icon: Option<char>,
    /// on a card (white), else on the background
    pub on_card: bool,
}

/// How wide the button wants to be, in DIPs.
pub fn wants(kind: Kind, t: &str) -> f32 {
    match kind {
        Kind::Quiet => label_width(t) + 16.0,
        Kind::Title => text_width(t, 16.0, true) + 16.0 + 24.0,
        Kind::Main => (text_width(t, 16.0, true) + 40.0).max(100.0),
        Kind::Mic(_) | Kind::Recording => text_width(t, 16.0, true) + 50.0,
        Kind::Soft | Kind::Choice(_) => text_width(t, SMALL, false) + 28.0,
        Kind::Menu => text_width(t, SMALL, false) + 46.0,
        Kind::Switch(_) => 48.0,
    }
}

pub fn button(parent: HWND, id: i32, t: &str, look: Look) -> HWND {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let h = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            &HSTRING::from(t),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((BS_OWNERDRAW | BS_NOTIFY) as u32),
            0,
            0,
            10,
            10,
            Some(parent),
            Some(HMENU(id as isize as *mut _)),
            Some(hinst),
            None,
        )
        .unwrap_or_default();
        LOOKS.with(|l| l.borrow_mut().insert(h.0 as isize, look));
        let _ = SetWindowSubclass(h, Some(button_proc), 9, 0);
        h
    }
}

/// A button or box to its place. It is drawn anew there, not moved with what it shows: places
/// change faster than buttons are drawn, and pieces of their neighbours were moved with them.
pub fn put(h: HWND, x: i32, y: i32, w: i32, high: i32) {
    unsafe {
        let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
        let _ = SetWindowPos(h, None, x, y, w, high, how);
        let _ = InvalidateRect(Some(h), None, false);
    }
}

/// Another look, and another text when it says something else.
pub fn change(h: HWND, kind: Kind, icon: Option<char>, t: &str) {
    LOOKS.with(|l| {
        if let Some(k) = l.borrow_mut().get_mut(&(h.0 as isize)) {
            (k.kind, k.icon) = (kind, icon);
        }
    });
    if super::get_text(h) != t {
        super::set_text(h, t);
    }
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let key = hwnd.0 as isize;
    let repaint = || unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    };
    match msg {
        WM_MOUSEMOVE if HOT.get() != key => {
            HOT.set(key);
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
            repaint();
        }
        WM_MOUSELEAVE => {
            if HOT.get() == key {
                HOT.set(0);
            }
            repaint();
        }
        // the second of two quick presses is a press like any other
        WM_LBUTTONDBLCLK => {
            return unsafe { SendMessageW(hwnd, WM_LBUTTONDOWN, Some(wp), Some(lp)) };
        }
        // Enter presses the button that has the focus, too
        WM_GETDLGCODE if wp.0 == VK_RETURN.0 as usize => {
            return LRESULT(DLGC_WANTMESSAGE as isize);
        }
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize => {
            unsafe { SendMessageW(hwnd, BM_CLICK, None, None) };
            return LRESULT(0);
        }
        WM_CHAR if wp.0 == 0x0D => return LRESULT(0),
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCDESTROY => {
            LOOKS.with(|l| l.borrow_mut().remove(&key));
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// WM_DRAWITEM
pub fn draw(dis: &DRAWITEMSTRUCT) {
    let key = dis.hwndItem.0 as isize;
    let Some(look) = LOOKS.with(|l| l.borrow().get(&key).copied()) else {
        return;
    };
    let state = |s: ODS_FLAGS| dis.itemState.0 & s.0 != 0;
    let on = !state(ODS_DISABLED);
    let hot = on && HOT.get() == key;
    let down = state(ODS_SELECTED);
    let focus = state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT);
    let text = super::get_text(dis.hwndItem);
    let r = on_dc(
        dis.hDC,
        &dis.rcItem,
        scale(dis.hwndItem),
        |p, w, h| -> Result<()> {
            paint(p, look, &text, (w, h), (on, hot, down))?;
            if focus {
                let r = rect(1.0, 1.0, w - 2.0, h - 2.0);
                let c = colors();
                let ring = match look.kind {
                    Kind::Main | Kind::Recording => c.on_accent,
                    _ => c.accent,
                };
                let inside = if ring == c.on_accent { 3.0 } else { 0.0 };
                let r = D2D_RECT_F {
                    left: r.left + inside,
                    top: r.top + inside,
                    right: r.right - inside,
                    bottom: r.bottom - inside,
                };
                p.ring(r, RADIUS - 1.0 - inside, ring)?;
            }
            Ok(())
        },
    );
    if let Err(e) = r {
        crate::settings::log(&format!("button not drawn: {e}"));
    }
}

fn paint(
    p: &Pen,
    look: Look,
    text: &str,
    (w, h): (f32, f32),
    (on, hot, down): (bool, bool, bool),
) -> Result<()> {
    let c = colors();
    let back = if look.on_card { c.card } else { c.bg };
    unsafe { p.rt.Clear(Some(&color(back, 1.0))) };
    let all = rect(0.0, 0.0, w, h);
    let mid = h / 2.0;
    let near = if down { c.line } else { c.tint };
    let centred = |icon: Option<char>, size: f32, bold: bool, rgb: u32| -> Result<()> {
        let tw = text_width(text, size, bold);
        let iw = if icon.is_some() { size + 14.0 } else { 0.0 };
        let x = ((w - tw - iw) / 2.0).max(4.0);
        if let Some(i) = icon {
            p.one(
                &i.to_string(),
                x,
                mid,
                40.0,
                Print::new(size + 4.0, rgb).icon(),
            )?;
        }
        let print = Print {
            size,
            rgb,
            bold,
            icon: false,
        };
        p.one(text, x + iw, mid, w - x - iw, print)
    };
    match look.kind {
        Kind::Quiet => {
            if hot || down {
                p.fill(all, RADIUS, near)?;
            }
            let rgb = if on { c.sub } else { c.off_ink };
            match look.icon {
                Some(i) => p.label(i, text, 8.0, mid, rgb),
                None => p.one(text, 8.0, mid, w - 12.0, Print::new(SMALL, rgb)),
            }
        }
        Kind::Title => {
            if hot || down {
                p.fill(all, RADIUS, near)?;
            }
            let rgb = if on { c.ink } else { c.off_ink };
            p.one(text, 8.0, mid, w - 34.0, Print::new(16.0, rgb).bold())?;
            let arrow = Print::new(12.0, c.sub).icon();
            p.one(&icon::DOWN.to_string(), w - 20.0, mid, 40.0, arrow)
        }
        Kind::Main | Kind::Recording => {
            let own = if look.kind == Kind::Main {
                c.accent
            } else {
                c.red
            };
            p.fill(all, RADIUS, if on { own } else { c.off })?;
            if hot || down {
                p.fill_a(all, RADIUS, c.shadow, if down { 0.35 } else { 0.18 })?;
            }
            let rgb = if on { c.on_accent } else { c.off_ink };
            centred(look.icon, 16.0, true, rgb)
        }
        Kind::Mic(ja) => {
            if !on {
                p.fill(all, RADIUS, c.off)?;
            } else if ja {
                p.fill(all, RADIUS, c.tint)?;
            } else {
                p.card(rect(2.0, 1.0, w - 4.0, h - 4.0))?;
            }
            if hot || down {
                p.fill_a(all, RADIUS, c.accent, if down { 0.14 } else { 0.07 })?;
            }
            let rgb = match (on, ja) {
                (false, _) => c.off_ink,
                (_, true) => c.accent,
                _ => c.ink,
            };
            centred(look.icon, 16.0, true, rgb)
        }
        Kind::Soft => {
            p.fill(all, RADIUS, if hot || down { near } else { c.bg })?;
            centred(None, SMALL, false, if on { c.ink } else { c.off_ink })
        }
        Kind::Menu => {
            p.fill(all, RADIUS, if hot || down { near } else { c.bg })?;
            let rgb = if on { c.ink } else { c.off_ink };
            p.one(text, 14.0, mid, w - 36.0, Print::new(SMALL, rgb))?;
            let arrow = Print::new(12.0, c.sub).icon();
            p.one(&icon::DOWN.to_string(), w - 26.0, mid, 40.0, arrow)
        }
        Kind::Switch(yes) => {
            let (sw, sh) = (42.0, 24.0);
            let (x, y) = ((w - sw) / 2.0, (h - sh) / 2.0);
            let own = match (on, yes) {
                (false, _) => c.off,
                (_, true) => c.accent,
                _ => c.off_ink,
            };
            p.fill(rect(x, y, sw, sh), sh / 2.0, own)?;
            let at = if yes { x + sw - 21.0 } else { x + 3.0 };
            p.fill(rect(at, y + 3.0, 18.0, 18.0), 9.0, c.card)
        }
        Kind::Choice(yes) => {
            // it stands in a trough of the background's colour, which its window draws
            p.fill(rect(-20.0, -20.0, w + 40.0, h + 40.0), 0.0, c.bg)?;
            if yes {
                p.card(rect(1.0, 1.0, w - 2.0, h - 3.0))?;
            } else if hot {
                p.fill(all, RADIUS - 3.0, near)?;
            }
            let rgb = match (on, yes) {
                (false, _) => c.off_ink,
                (_, true) => c.accent,
                _ => c.sub,
            };
            centred(None, SMALL, yes, rgb)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well one colour can be read on another (WCAG).
    fn contrast(a: u32, b: u32) -> f32 {
        let light = |c: u32| {
            let part = |s: u32| {
                let v = (c >> s & 0xFF) as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn everything_can_be_read_in_both_looks() {
        for (name, c) in [("light", &LIGHT), ("dark", &DARK)] {
            for (n, ink, under) in [
                ("ink on card", c.ink, c.card),
                ("ink on bg", c.ink, c.bg),
                ("ink on tint", c.ink, c.tint),
                ("sub on card", c.sub, c.card),
                ("sub on bg", c.sub, c.bg),
                ("sub on tint", c.sub, c.tint),
                ("hint on card", c.hint, c.card),
                ("accent on card", c.accent, c.card),
                ("accent on tint", c.accent, c.tint),
                ("warn on card", c.warn, c.card),
                ("warn on tint", c.warn, c.tint),
                ("main button", c.on_accent, c.accent),
                ("recording", c.on_accent, c.red),
            ] {
                let k = contrast(ink, under);
                assert!(k >= 4.5, "{name}: {n} {k:.2}");
            }
        }
    }
}
