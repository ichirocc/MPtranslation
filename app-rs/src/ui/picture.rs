//! The window with the translated picture: the translations in the places of the original
//! print; the original, copying and saving with one button each. It holds its own copy of
//! both pictures, so that the conversation can go on. A click on a frame opens its panel:
//! the original print, the Japanese as it was read (to be put right), the translation.
use super::theme::{self, icon, Kind, Look, Pen, Print};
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
use windows::Win32::UI::Controls::{ShowScrollBar, EM_GETLINECOUNT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MagiTranslatorPicture");
const ID_SWITCH: i32 = 201;
const ID_COPY: i32 = 202;
const ID_SAVE: i32 = 203;
const ID_JA: i32 = 204;
const ID_REDO: i32 = 205;
const ID_COPY_TR: i32 = 206;
const ID_BACK: i32 = 207;
const ID_NEXT: i32 = 208;
const ID_HIDE: i32 = 209;
const ID_CLOSE: i32 = 211;
const ID_LARGER: i32 = 212;
const ID_FINE: i32 = 213;
const ID_FIRST: i32 = 214;

/// A frame of the picture, as the panel shows it.
#[derive(Clone)]
pub struct Item {
    pub place: Boxed,
    pub ja: String,
    pub translated: Option<String>,
    /// what to look at; "" for nothing
    pub mark: String,
    /// its row in a table
    pub row: Option<usize>,
    /// the translation has no room in the picture
    pub cut: bool,
    /// how high its letters are, in pixels of the picture
    pub letters: f32,
}

/// What the window shows of a bubble's picture.
pub struct Shown {
    pub key: u64,
    pub original: Picture,
    pub translated: Picture,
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

/// A white picture with ruled lines and these texts (left, middle, size), for the tests.
#[cfg(test)]
pub fn printed(w: usize, h: usize, lines: &[[usize; 4]], texts: &[(&str, f32, f32)]) -> Picture {
    let mut p = Picture {
        w,
        h,
        px: vec![255; 4 * w * h],
    };
    for &[l, t, r, b] in lines {
        for y in t..b {
            p.px[4 * (y * w + l)..4 * (y * w + r)].fill(150);
        }
    }
    let placed: Vec<Placed> = texts
        .iter()
        .map(|&(t, x, y)| Placed {
            frame: 0,
            text: t.into(),
            x,
            y,
            w: 900.0,
            h: 30.0,
            size: 24.0,
            ink: 0x202020,
            cut: false,
            tiny: false,
        })
        .collect();
    let dw = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
    draw(&dw, &p, &placed).unwrap()
}

/// The picture with its translations.
pub struct Drawn {
    /// the original, larger and with the blank rows that long translations needed; None: as it was
    pub roomier: Option<Seen>,
    pub picture: Picture,
    /// the frames whose translation is very small or had no room even so
    pub cut: Vec<usize>,
}

/// `texts`: by frame.
pub fn translated(seen: &Seen, texts: &[Option<String>]) -> Result<Drawn> {
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let measure = |t: &str, size: f32, w: f32| {
        let mut m = DWRITE_TEXT_METRICS::default();
        match layout(&dw, t, size, w).and_then(|l| unsafe { l.GetMetrics(&mut m) }) {
            Ok(()) => (m.width, m.height),
            Err(_) => (f32::MAX, f32::MAX),
        }
    };
    let larger = seen.larger();
    let roomier = larger.as_ref().unwrap_or(seen).roomier(texts, &measure);
    let roomier = roomier.or(larger);
    let seen = roomier.as_ref().unwrap_or(seen);
    let (bare, placed) = overlay::compose(&seen.page, &seen.picture, texts, &measure);
    let cut = placed
        .iter()
        .filter(|p| p.cut || p.tiny)
        .map(|p| p.frame)
        .collect();
    Ok(Drawn {
        picture: draw(&dw, &bare, &placed)?,
        roomier,
        cut,
    })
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
        let base = theme::bitmap(&rt, bare)?;
        rt.DrawBitmap(
            &base,
            None,
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );
        for p in placed {
            if p.cut || p.tiny {
                let orange = rt.CreateSolidColorBrush(&color(0xE07000), None)?;
                let r = D2D_RECT_F {
                    left: p.x - 2.0,
                    top: p.y - 2.0,
                    right: p.x + p.w + 2.0,
                    bottom: p.y + p.h + 2.0,
                };
                rt.DrawRectangle(&r, &orange, (p.size / 10.0).max(2.0), None);
            }
            if p.cut {
                continue;
            }
            let ink = rt.CreateSolidColorBrush(&color(p.ink), None)?;
            let at = windows_numerics::Vector2 { X: p.x, Y: p.y };
            let l = layout(dw, &p.text, p.size, p.w)?;
            rt.DrawTextLayout(at, &l, &ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        rt.EndDraw(None, None)?;
        let _ = GdiFlush();
        // 32 bits a pixel: no gaps between the rows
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

/// The picture beside its translation, in the place of the conversation: wide windows show
/// both, others one of them. What is chosen on one side shines on the other, and is put right
/// in the card below.
struct View {
    hwnd: HWND,
    /// back to the conversation, larger, the other picture, copy, save
    buttons: [HWND; 5],
    show: Shown,
    show_original: bool,
    /// the frame in the panel
    chosen: Option<usize>,
    /// texts put right but not translated yet, by frame
    drafts: HashMap<usize, String>,
    panel: Panel,
    /// 1: all of the picture; what then stands in the middle, in its pixels
    zoom: f32,
    /// nobody chose the zoom yet: small letters are shown larger from the start
    own_zoom: bool,
    /// what the user chose last with the button; the next picture opens so
    fit: Fit,
    middle: (f32, f32),
    /// the button is down since here; true once it moved
    drag: Option<(i32, i32, bool)>,
    /// the original and the translated picture as large as they are shown
    ready: RefCell<[Option<Picture>; 2]>,
    /// how high the buttons above the pictures are
    top: f32,
    /// where the button back to the conversation ends
    after_back: f32,
    open: bool,
}

/// How large a picture is shown.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    /// all of it
    Screen,
    /// its width
    Width,
    /// so that its letters can be read
    Letters,
}

struct Panel {
    ja: HWND,
    tr: HWND,
    /// 直して訳す, このままでよい, copy, back, next, close
    buttons: [HWND; 6],
    /// 確かめる, while no frame is chosen
    first: HWND,
}

const PAD: f32 = 20.0;
/// both pictures side by side from this width on
const WIDE: f32 = 860.0;
/// the card of a chosen frame, and the line that stands there otherwise
const PANEL: f32 = 164.0;
const HINT: f32 = 48.0;
/// how much 拡大 enlarges, and the most the wheel does
const LARGER: f32 = 2.5;
const LARGEST: f32 = 8.0;
/// letters lower than this (in DIPs) cannot be read; they are then shown this high
const READABLE: (f32, f32) = (13.0, 18.0);

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

fn show_if(h: HWND, on: bool) {
    unsafe {
        let _ = ShowWindow(h, if on { SW_SHOWNA } else { SW_HIDE });
    }
}

impl View {
    /// What copy and save take: the translated picture, or the one that is looked at.
    fn shown(&self) -> &Picture {
        if self.show_original && !self.wide() {
            &self.show.original
        } else {
            &self.show.translated
        }
    }

    fn scale(&self) -> f32 {
        theme::scale(self.hwnd)
    }

    /// Width and height in DIPs.
    fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let k = self.scale();
        (rc.right as f32 / k, rc.bottom as f32 / k)
    }

    fn wide(&self) -> bool {
        self.size().0 >= WIDE
    }

    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn marks(&self) -> usize {
        self.show
            .items
            .iter()
            .filter(|i| !i.mark.is_empty())
            .count()
    }

    /// The card at the bottom.
    fn card(&self) -> D2D_RECT_F {
        let (w, h) = self.size();
        let high = match self.chosen {
            Some(_) => PANEL + self.mark(w).2,
            None => HINT,
        };
        theme::rect(PAD, h - high - 2.0, w - 2.0 * PAD, high)
    }

    /// What to look at in the chosen frame, its colour, and how much higher the card is for it:
    /// it is never cut, and stands on lines of its own when the buttons leave it no room.
    fn mark(&self, w: f32) -> (String, u32, f32) {
        let c = theme::colors();
        let mark = self.chosen.and_then(|i| self.show.items.get(i));
        let mark = mark.map_or("", |f| f.mark.as_str());
        let (t, rgb) = if mark.is_empty() {
            ("日本語（直せます）と訳".to_string(), c.sub)
        } else {
            (format!("⚠ {mark}"), c.warn)
        };
        let [.., back, next, hide] = self.panel.buttons;
        let own = |h: HWND| theme::wants(Kind::Quiet, &super::get_text(h));
        let all = w - 2.0 * PAD - 32.0;
        let room = all - own(back) - own(next) - own(hide);
        let more = if theme::text_width(&t, 14.0, false) <= room {
            0.0
        } else {
            let lay = |k: &theme::Kit| Ok(k.lay(&t, &k.format(14.0, false, false)?, all)?.2 + 6.0);
            theme::kit(lay).unwrap_or(0.0)
        };
        (t, rgb, more)
    }

    /// The cards with the pictures; true for the original.
    fn sides(&self) -> Vec<(D2D_RECT_F, bool)> {
        let (w, _) = self.size();
        let high = (self.card().top - 12.0 - self.top).max(20.0);
        if self.wide() {
            let half = (w - 2.0 * PAD - 16.0) / 2.0;
            vec![
                (theme::rect(PAD, self.top, half, high), true),
                (theme::rect(PAD + half + 16.0, self.top, half, high), false),
            ]
        } else {
            let all = theme::rect(PAD, self.top, w - 2.0 * PAD, high);
            vec![(all, self.show_original)]
        }
    }

    /// Where a picture stands in its card: left, top, and its scale; in DIPs. Both pictures
    /// are of one size and stand alike.
    fn stands(&self, card: &D2D_RECT_F) -> (f32, f32, f32) {
        let p = &self.show.original;
        let (w, h) = (card.right - card.left - 16.0, card.bottom - card.top - 16.0);
        let (pw, ph) = (p.w.max(1) as f32, p.h.max(1) as f32);
        // all of it, never larger than twice
        let k = (w / pw).min(h / ph).clamp(0.01, 2.0) * self.zoom;
        let at = |from: f32, room: f32, size: f32, middle: f32| {
            if size <= room {
                from + (room - size) / 2.0
            } else {
                from - (middle * k - room / 2.0).clamp(0.0, size - room)
            }
        };
        let left = at(card.left + 8.0, w, pw * k, self.middle.0);
        let top = at(card.top + 8.0, h, ph * k, self.middle.1);
        (left, top, k)
    }

    /// A point of the window (in its pixels) as a point of the picture.
    fn on_picture(&self, x: i32, y: i32) -> Option<(f32, f32, f32)> {
        let s = self.scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let (card, _) = self.sides().into_iter().find(|c| inside(&c.0))?;
        let (left, top, k) = self.stands(&card);
        Some(((x - left) / k, (y - top) / k, k))
    }

    /// The frame under a point of the window.
    fn frame_at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y, k) = self.on_picture(x, y)?;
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

    /// The zoom at which the usual letters of the picture can be read; 1 when all of it can.
    fn readable(&self) -> f32 {
        let mut high: Vec<f32> = self.show.items.iter().map(|i| i.letters).collect();
        high.retain(|h| *h > 0.0);
        high.sort_by(f32::total_cmp);
        let Some(h) = high.get(high.len() / 2) else {
            return 1.0;
        };
        let all = self.stands(&self.sides()[0].0).2 / self.zoom * h;
        if all >= READABLE.0 {
            1.0
        } else {
            (READABLE.1 / all).clamp(1.0, LARGEST)
        }
    }

    /// Larger or smaller, with what is at `at` (of the picture) in the middle.
    fn enlarge(&mut self, zoom: f32, at: (f32, f32)) {
        self.zoom = zoom.clamp(1.0, LARGEST);
        self.middle = at;
        self.settle_middle();
        *self.ready.borrow_mut() = [None, None];
        let (sign, t) = match self.next() {
            Fit::Screen => (icon::SMALLER, "画面に合わせる"),
            Fit::Width => (icon::LARGER, "幅に合わせる"),
            Fit::Letters => (icon::LARGER, "拡大"),
        };
        theme::change(self.buttons[1], Kind::Quiet, Some(sign), t);
        self.place();
    }

    /// The zoom at which the picture is as wide as its card.
    fn as_wide(&self) -> f32 {
        let (card, _) = self.sides()[0];
        let p = &self.show.original;
        let (w, h) = (card.right - card.left - 16.0, card.bottom - card.top - 16.0);
        let (pw, ph) = (p.w.max(1) as f32, p.h.max(1) as f32);
        let whole = (w / pw).min(h / ph).clamp(0.01, 2.0);
        ((w / pw).min(2.0) / whole).clamp(1.0, LARGEST)
    }

    /// What the button does now: from large to the whole picture, from there to its width (where
    /// that is another size), then large again.
    fn next(&self) -> Fit {
        let wide = self.as_wide();
        let other = wide > 1.1;
        if self.zoom <= 1.02 {
            match other {
                true => Fit::Width,
                false => Fit::Letters,
            }
        } else if other && (self.zoom / wide - 1.0).abs() < 0.02 {
            Fit::Letters
        } else {
            Fit::Screen
        }
    }

    /// The zoom of a picture nobody chose one for: as the last one was left.
    fn usual(&self) -> f32 {
        match self.fit {
            Fit::Screen => 1.0,
            Fit::Width => self.as_wide(),
            Fit::Letters => self.readable(),
        }
    }

    /// Past the edge there is nothing: turning back has to show at once.
    fn settle_middle(&mut self) {
        let (card, _) = self.sides()[0];
        let k = self.stands(&card).2;
        let p = &self.show.original;
        let fit = |v: f32, room: f32, size: usize| {
            let half = (room / 2.0 / k).min(size as f32 / 2.0);
            v.clamp(half, size as f32 - half)
        };
        self.middle = (
            fit(self.middle.0, card.right - card.left - 16.0, p.w),
            fit(self.middle.1, card.bottom - card.top - 16.0, p.h),
        );
    }

    fn middle_of(&self, i: Option<usize>) -> (f32, f32) {
        let p = &self.show.original;
        match i.and_then(|i| self.show.items.get(i)) {
            Some(f) => (f.place.x + f.place.w / 2.0, f.place.y + f.place.h / 2.0),
            None => (p.w as f32 / 2.0, p.h as f32 / 2.0),
        }
    }

    /// Every button and box where it belongs.
    fn place(&mut self) {
        let k = self.scale();
        let px = |v: f32| (v * k).round() as i32;
        let mv = |h: HWND, r: D2D_RECT_F| {
            let (x, y) = (px(r.left), px(r.top));
            theme::put(h, x, y, px(r.right) - x, px(r.bottom) - y);
        };
        let quiet = |h: HWND| theme::wants(Kind::Quiet, &super::get_text(h));
        let (w, _) = self.size();
        let wide = self.wide();
        let [back, larger, switch, copy, save] = self.buttons;
        show_if(switch, !wide);
        self.top = 44.0;
        if wide {
            // over their pictures
            let half = (w - 2.0 * PAD - 16.0) / 2.0;
            let own = quiet(back);
            mv(back, theme::rect(PAD - 8.0, 6.0, own, 34.0));
            self.after_back = PAD + own + 4.0;
            let ends: [(f32, &[HWND]); 2] = [(PAD + half, &[larger]), (w - PAD, &[save, copy])];
            for (end, all) in ends {
                let mut x = end + 8.0;
                for &h in all {
                    let own = quiet(h);
                    x -= own;
                    mv(h, theme::rect(x, 6.0, own, 34.0));
                }
            }
        } else {
            let (mut x, mut y) = (PAD - 8.0, 6.0);
            for h in [back, switch, larger, copy, save] {
                let own = quiet(h);
                if x + own > w - PAD + 8.0 && x > PAD {
                    (x, y) = (PAD - 8.0, y + 34.0);
                }
                mv(h, theme::rect(x, y, own, 34.0));
                x += own;
            }
            self.top = y + 38.0;
        }
        let p = &self.panel;
        let c = self.card();
        let on = self.chosen.is_some();
        let [redo, fine, copy, back, next, hide] = p.buttons;
        for h in [p.ja, p.tr, redo, copy, back, next, hide] {
            show_if(h, on);
        }
        let marked = self.chosen.and_then(|i| self.show.items.get(i));
        show_if(fine, marked.is_some_and(|f| !f.mark.is_empty()));
        show_if(p.first, !on && self.marks() > 0);
        let soft = |h: HWND| theme::wants(Kind::Soft, &super::get_text(h));
        if on {
            let mut x = c.right - 6.0;
            for h in [hide, next, back] {
                let own = quiet(h);
                x -= own;
                mv(h, theme::rect(x, c.top + 5.0, own, 30.0));
            }
            for (h, r) in [(p.ja, self.boxes().1), (p.tr, self.boxes().2)] {
                let inner = theme::rect(
                    r.left + 10.0,
                    r.top + 6.0,
                    r.right - r.left - 14.0,
                    r.bottom - r.top - 12.0,
                );
                mv(h, inner);
                unsafe {
                    let lines = SendMessageW(h, EM_GETLINECOUNT, None, None).0;
                    let _ = ShowScrollBar(h, SB_VERT, lines > 3);
                }
            }
            let y = c.bottom - 42.0;
            let own = quiet(copy);
            mv(copy, theme::rect(c.left + 8.0, y, own, 32.0));
            let mut x = c.right - 14.0;
            for h in [redo, fine] {
                let own = soft(h);
                x -= own;
                mv(h, theme::rect(x, y, own, 32.0));
                x -= 10.0;
            }
        } else {
            let own = soft(p.first);
            let x = c.right - 10.0 - own;
            mv(p.first, theme::rect(x, c.top + 8.0, own, 32.0));
        }
        self.redraw();
    }

    /// In the card of a frame: its print, the Japanese, the translation.
    fn boxes(&self) -> (D2D_RECT_F, D2D_RECT_F, D2D_RECT_F) {
        let c = self.card();
        let (l, w) = (c.left + 14.0, c.right - c.left - 28.0);
        let print = if self.wide() { 0.28 * w } else { 0.0 };
        let gap = 12.0;
        let first = l + print + if print > 0.0 { gap } else { 0.0 };
        let own = (l + w - first - gap) / 2.0;
        let at = |x: f32, w: f32| theme::rect(x, c.bottom - 124.0, w, 76.0);
        (at(l, print), at(first, own), at(first + own + gap, own))
    }

    /// Opens the panel with a frame, or closes it.
    fn choose(&mut self, i: Option<usize>) {
        self.keep_draft();
        let had = self.panel_has_focus();
        let first = unsafe { GetFocus() } == self.panel.first;
        self.chosen = i.filter(|&i| i < self.show.items.len());
        if let Some(i) = self.chosen {
            let ja = self.drafts.get(&i).unwrap_or(&self.show.items[i].ja);
            unsafe {
                // an edit box wants both signs at the end of a line
                let _ = SetWindowTextW(self.panel.ja, &HSTRING::from(ja.replace('\n', "\r\n")));
            }
            self.refresh();
            if self.zoom > 1.0 {
                self.middle = self.middle_of(Some(i));
                self.settle_middle();
            }
        }
        *self.ready.borrow_mut() = [None, None];
        self.place();
        // what had it may be gone now
        let to = match self.chosen {
            None if had => self.buttons[0],
            Some(_) if first => self.panel.ja,
            _ => return,
        };
        unsafe {
            let _ = SetFocus(Some(to));
        }
    }

    fn panel_has_focus(&self) -> bool {
        let f = unsafe { GetFocus() };
        let p = &self.panel;
        f == p.ja || f == p.tr || f == p.first || p.buttons.contains(&f)
    }

    /// The next frame to look at after `from`, round the end.
    fn next_mark(&self, from: Option<usize>) -> Option<usize> {
        let n = self.show.items.len();
        let from = from.map_or(0, |i| i + 1);
        (0..n)
            .map(|i| (from + i) % n)
            .find(|&i| !self.show.items[i].mark.is_empty())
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

    /// The translation of the chosen frame.
    fn refresh(&self) {
        let Some(f) = self.chosen.and_then(|i| self.show.items.get(i)) else {
            return;
        };
        let tr = match &f.translated {
            Some(t) => t.replace('\n', "\r\n"),
            None => "（訳していません：数、名前、または途中で止めた所）".into(),
        };
        unsafe {
            let _ = SetWindowTextW(self.panel.tr, &HSTRING::from(tr));
        }
    }

    fn paint(&self, dc: HDC) -> Result<()> {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let c = theme::colors();
        let s = self.scale();
        theme::on_dc(dc, &rc, s, |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.bg)?;
            let sides = self.sides();
            for (card, original) in &sides {
                if sides.len() > 1 {
                    let t = if *original { "元の画像" } else { "訳" };
                    let head = Print::new(13.0, c.sub).bold();
                    let x = if *original {
                        self.after_back
                    } else {
                        card.left
                    };
                    p.one(t, x + 2.0, 23.0, 160.0, head)?;
                }
                p.card(*card)?;
                self.paint_side(p, card, *original, s)?;
            }
            self.paint_card(p)
        })
    }

    /// One picture, and over it what to look at in orange and what is chosen in the accent.
    fn paint_side(&self, p: &Pen, card: &D2D_RECT_F, original: bool, s: f32) -> Result<()> {
        let c = theme::colors();
        let all = if original {
            &self.show.original
        } else {
            &self.show.translated
        };
        if all.w == 0 || all.h == 0 {
            return Ok(());
        }
        let (left, top, k) = self.stands(card);
        let mut ready = self.ready.borrow_mut();
        let ready = ready[original as usize].get_or_insert_with(|| {
            let size = |v: usize| (v as f32 * k * s).round().max(1.0) as usize;
            all.shrunk(size(all.w), size(all.h))
        });
        // pixels of the ready picture in one DIP, and the part of it that is in sight
        let q = ready.w as f32 / (all.w as f32 * k);
        let room = theme::rect(
            card.left + 8.0,
            card.top + 8.0,
            card.right - card.left - 16.0,
            card.bottom - card.top - 16.0,
        );
        let l = ((room.left - left).max(0.0) * q).floor();
        let t = ((room.top - top).max(0.0) * q).floor();
        let part = ready.crop(
            &Boxed {
                text: String::new(),
                x: l,
                y: t,
                w: ((room.right - room.left) * q + 1.0).min(ready.w as f32 - l),
                h: ((room.bottom - room.top) * q + 1.0).min(ready.h as f32 - t),
            },
            0.0,
        );
        if part.w == 0 || part.h == 0 {
            return Ok(());
        }
        unsafe {
            p.rt.PushAxisAlignedClip(&room, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let drawn = (|| {
            let at = theme::rect(
                left + l / q,
                top + t / q,
                part.w as f32 / q,
                part.h as f32 / q,
            );
            p.picture(&part, at)?;
            let items = &self.show.items;
            let row = self.chosen.and_then(|i| items.get(i)?.row);
            for (i, f) in items.iter().enumerate() {
                let b = &f.place;
                let r = theme::rect(
                    left + b.x * k - 3.0,
                    top + b.y * k - 3.0,
                    b.w * k + 6.0,
                    b.h * k + 6.0,
                );
                if self.chosen == Some(i) {
                    p.fill_a(r, 4.0, theme::ON_PAPER, 0.14)?;
                    p.ring(r, 4.0, theme::ON_PAPER)?;
                } else if !f.mark.is_empty() && !original {
                    // no colour over the letters that are to be read
                    p.ring(r, 4.0, c.look)?;
                } else if !f.mark.is_empty() {
                    p.fill_a(r, 4.0, c.look, 0.26)?;
                } else if row.is_some() && f.row == row {
                    p.fill_a(r, 4.0, theme::ON_PAPER, 0.10)?;
                }
            }
            Ok(())
        })();
        unsafe { p.rt.PopAxisAlignedClip() };
        drawn
    }

    fn paint_card(&self, p: &Pen) -> Result<()> {
        let c = theme::colors();
        let card = self.card();
        p.card(card)?;
        let x = card.left + 16.0;
        let Some(f) = self.chosen.and_then(|i| self.show.items.get(i)) else {
            let n = self.marks();
            let cut = self.show.items.iter().any(|i| i.cut);
            let more = "橙色の枠は、訳の字が小さい所です。押すと大きく読めます";
            let (t, rgb) = if n > 0 {
                let t = format!("⚠ 確かめてほしい所が{n}か所あります");
                let more = format!("{t}。{more}");
                let room = card.right - x - 100.0;
                if cut && theme::text_width(&more, 14.0, false) <= room {
                    (more, c.warn)
                } else {
                    (t, c.warn)
                }
            } else if cut {
                (more.into(), c.sub)
            } else {
                (
                    "画像の字を押すと、日本語と訳をここで見て直せます".into(),
                    c.sub,
                )
            };
            let mid = (card.top + card.bottom) / 2.0;
            let room = card.right - x - if n > 0 { 100.0 } else { 16.0 };
            return p.one(&t, x, mid, room, Print::new(14.0, rgb));
        };
        let (t, rgb, more) = self.mark(self.size().0);
        if more > 0.0 {
            let all = card.right - x - 16.0;
            let l = p.kit.lay(&t, &p.kit.format(14.0, false, false)?, all)?;
            p.text(&l.0, x, card.top + 38.0, rgb)?;
        } else {
            p.one(
                &t,
                x,
                card.top + 20.0,
                card.right - x,
                Print::new(14.0, rgb),
            )?;
        }
        let (print, ja, tr) = self.boxes();
        p.fill(tr, 8.0, c.bg)?;
        p.ring(ja, 8.0, c.accent)?;
        if print.right <= print.left {
            return Ok(());
        }
        // the print of the chosen frame, as large as there is room
        let part = self.show.original.crop(&f.place, 6.0);
        if part.w == 0 || part.h == 0 {
            return Ok(());
        }
        let (w, h) = (print.right - print.left, print.bottom - print.top);
        let k = (w / part.w as f32).min(h / part.h as f32).min(4.0);
        let (pw, ph) = (part.w as f32 * k, part.h as f32 * k);
        let y = print.top + (h - ph) / 2.0;
        p.picture(&part, theme::rect(print.left, y, pw, ph))
    }
}

/// Shows a picture, in the pane that is there already if there is one. The same picture
/// again, after a frame was put right, keeps the panel and what is typed there.
/// The caller lays the main window out.
pub fn show(owner: HWND, font: HFONT, shown: Shown) {
    let mut new = Some(shown);
    with_view(|v| {
        if let Some(s) = new.take() {
            let same = v.show.key == s.key;
            v.show = s;
            v.open = true;
            *v.ready.borrow_mut() = [None, None];
            if same {
                v.refresh();
            } else {
                (v.chosen, v.zoom, v.own_zoom) = (None, 1.0, true);
                v.drafts.clear();
                v.switch(false);
                let all = v.middle_of(None);
                v.enlarge(1.0, all);
            }
        }
    });
    if let Some(s) = new {
        if let Err(e) = create(owner, font, s) {
            log(&format!("picture view: {e}"));
        }
    }
}

/// Puts the pane there (in pixels) when it is open. False: the conversation is shown.
pub fn arrange(x: i32, y: i32, w: i32, h: i32) -> bool {
    let at = with_view(|v| v.open.then_some(v.hwnd)).flatten();
    let Some(hwnd) = at else { return false };
    unsafe {
        let _ = MoveWindow(hwnd, x, y, w, h, true);
    }
    with_view(|v| {
        if v.own_zoom {
            // from the start of the text, or at the chosen frame
            let at = v.chosen.map_or((0.0, 0.0), |i| v.middle_of(Some(i)));
            v.enlarge(v.usual(), at);
        }
        v.settle_middle();
        *v.ready.borrow_mut() = [None, None];
        v.place();
    });
    show_if(hwnd, true);
    true
}

pub fn is_open() -> bool {
    with_view(|v| v.open).unwrap_or(false)
}

/// Whether both pictures stand side by side in a window of this width (in DIPs).
pub fn beside(w: f32) -> bool {
    w >= WIDE
}

/// Back to the conversation. What was typed stays until another picture comes.
/// The caller lays the main window out.
pub fn hide() {
    let h = with_view(|v| {
        v.keep_draft();
        v.open = false;
        v.hwnd
    });
    if let Some(h) = h {
        show_if(h, false);
    }
}

/// Esc: the panel first, then the pane. True: the pane is to be closed.
pub fn escape() -> bool {
    with_view(|v| {
        let panel = v.chosen.is_some();
        if panel {
            v.choose(None);
        }
        v.open && !panel
    })
    .unwrap_or(false)
}

pub fn set_font(font: HFONT) {
    with_view(|v| {
        for h in [v.panel.ja, v.panel.tr] {
            unsafe {
                let (w, l) = (WPARAM(font.0 as usize), LPARAM(1));
                SendMessageW(h, WM_SETFONT, Some(w), Some(l));
            }
        }
    });
}

/// A button that is not there any more had the focus: the keys go on in the pane.
pub fn keep_focus() {
    let lost = unsafe { !IsWindowVisible(GetFocus()).as_bool() };
    let to = with_view(|v| v.buttons[0]).filter(|_| lost);
    if let Some(h) = to {
        unsafe {
            let _ = SetFocus(Some(h));
        }
    }
}

/// How much larger than whole the picture is shown.
#[cfg(test)]
pub fn zoom() -> f32 {
    with_view(|v| v.zoom).unwrap_or(1.0)
}

/// The marks of a picture's frames changed (a check came after its translation).
pub fn mark(key: u64, marks: Vec<String>) {
    with_view(|v| {
        if v.show.key == key {
            for (f, m) in v.show.items.iter_mut().zip(marks) {
                f.mark = m;
            }
            v.place();
        }
    });
}

/// Lets go of the pane and its pictures.
pub fn close() {
    if let Some(h) = with_view(|v| v.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn create(owner: HWND, font: HFONT, show: Shown) -> Result<()> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        // a second registration does nothing
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            // Tab goes on into it
            WS_EX_CONTROLPARENT,
            CLASS,
            w!("訳した画像"),
            WS_CHILD | WS_CLIPCHILDREN,
            0,
            0,
            100,
            100,
            Some(owner),
            None,
            Some(hinst),
            None,
        )?;
        let btn = |id: i32, t: &str, kind: Kind, icon: Option<char>, on_card: bool| {
            let look = Look {
                kind,
                icon,
                on_card,
            };
            theme::button(hwnd, id, t, look)
        };
        let edit = |id: i32, more: WINDOW_STYLE| -> Result<HWND> {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32)
                    | more,
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(id as isize as *mut _)),
                Some(hinst),
                None,
            )?;
            let (w, l) = (WPARAM(font.0 as usize), LPARAM(1));
            SendMessageW(h, WM_SETFONT, Some(w), Some(l));
            Ok(h)
        };
        use Kind::*;
        let made = (|| -> Result<_> {
            // in the order Tab goes through them
            Ok((
                [
                    btn(ID_CLOSE, "会話に戻る", Quiet, Some(icon::BACK), false),
                    btn(ID_LARGER, "拡大", Quiet, Some(icon::LARGER), false),
                    btn(ID_SWITCH, "元の画像", Quiet, Some(icon::OTHER), false),
                    btn(ID_COPY, "コピー", Quiet, Some(icon::COPY), false),
                    btn(ID_SAVE, "保存", Quiet, Some(icon::SAVE), false),
                ],
                Panel {
                    ja: edit(ID_JA, WINDOW_STYLE(0))?,
                    tr: edit(0, WINDOW_STYLE(ES_READONLY as u32))?,
                    buttons: [
                        btn(ID_REDO, "直して訳す", Soft, None, true),
                        btn(ID_FINE, "このままでよい", Soft, None, true),
                        btn(ID_COPY_TR, "訳をコピー", Quiet, Some(icon::COPY), true),
                        btn(ID_BACK, "前", Quiet, Some(icon::UP), true),
                        btn(ID_NEXT, "次", Quiet, Some(icon::DOWN), true),
                        btn(ID_HIDE, "閉じる", Quiet, Some(icon::CLOSE), true),
                    ],
                    first: btn(ID_FIRST, "確かめる", Soft, None, true),
                },
            ))
        })();
        let (buttons, panel) = match made {
            Ok(m) => m,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };
        let mut view = View {
            hwnd,
            buttons,
            show,
            show_original: false,
            chosen: None,
            drafts: HashMap::new(),
            panel,
            zoom: 1.0,
            own_zoom: true,
            fit: Fit::Letters,
            middle: (0.0, 0.0),
            drag: None,
            ready: RefCell::new([None, None]),
            top: 44.0,
            after_back: PAD,
            open: true,
        };
        view.middle = view.middle_of(None);
        VIEW.with(|v| *v.borrow_mut() = Some(view));
        theme::dress(hwnd);
        Ok(())
    }
}

impl View {
    fn switch(&mut self, original: bool) {
        self.show_original = original;
        let label = if original {
            "訳した画像"
        } else {
            "元の画像"
        };
        theme::change(self.buttons[2], Kind::Quiet, Some(icon::OTHER), label);
        self.place();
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

fn ask_file(owner: HWND) -> Option<std::path::PathBuf> {
    let (kind, files) = (w!("画像 (*.png)"), w!("*.png"));
    save_as(owner, (kind, files), w!("png"), w!("訳した画像.png"))
}

/// Where to save; None when the user cancels.
pub fn save_as(
    owner: HWND,
    (kind, files): (PCWSTR, PCWSTR),
    ending: PCWSTR,
    name: PCWSTR,
) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let kind = [COMDLG_FILTERSPEC {
            pszName: kind,
            pszSpec: files,
        }];
        dlg.SetFileTypes(&kind).ok()?;
        dlg.SetDefaultExtension(ending).ok()?;
        dlg.SetFileName(name).ok()?;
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

/// A button of the pane pressed, for the tests.
#[cfg(test)]
pub fn press(id: i32) {
    let h = with_view(|v| v.hwnd).expect("a picture is open");
    command(h, id);
}

fn say(t: &str) {
    super::with_app(|a| a.status(t));
}

fn command(hwnd: HWND, id: i32) {
    match id {
        ID_CLOSE => {
            super::with_app(|a| a.leave_picture());
        }
        ID_LARGER => {
            with_view(|v| {
                let to = v.next();
                let zoom = match to {
                    Fit::Screen => 1.0,
                    Fit::Width => v.as_wide(),
                    Fit::Letters => LARGER.max(v.readable()),
                };
                // fitted: it stays so when the window changes, and for the next picture
                v.fit = to;
                v.own_zoom = to != Fit::Letters;
                let mut at = v.middle_of(v.chosen);
                if to == Fit::Width && v.chosen.is_none() {
                    at.1 = 0.0; // read from the top
                }
                v.enlarge(zoom, at);
            });
        }
        ID_SWITCH => {
            with_view(|v| v.switch(!v.show_original));
        }
        ID_COPY => {
            let ok = with_view(|v| copy(hwnd, v.shown())).unwrap_or(false);
            say(if ok {
                "画像をコピーしました"
            } else {
                "コピーに失敗しました"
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
                match done {
                    Ok(()) => say("保存しました"),
                    Err(e) => {
                        log(&format!("picture not saved: {e}"));
                        say("保存できませんでした")
                    }
                }
            }
        }
        ID_COPY_TR => {
            let t = with_view(|v| {
                let f = v.chosen.and_then(|i| v.show.items.get(i))?;
                f.translated.clone()
            });
            say(match t.flatten() {
                Some(t) if super::set_clipboard(hwnd, &t) => "ここの訳をコピーしました",
                Some(_) => "コピーに失敗しました",
                None => "ここには訳がありません",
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
        ID_FIRST => {
            with_view(|v| {
                let to = v.next_mark(None);
                v.choose(to);
            });
        }
        ID_FINE => {
            // as it was read, not as it was typed since
            let what = with_view(|v| v.chosen.map(|i| (v.show.key, i))).flatten();
            if let Some((key, i)) = what {
                super::with_app(|a| a.accept_frame(key, i));
                with_view(|v| {
                    let to = v.next_mark(Some(i));
                    v.choose(to);
                });
            }
        }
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
    let at = || (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(Err(e)) = with_view(|v| v.paint(dc)) {
                    log(&format!("picture view not drawn: {e}"));
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DRAWITEM => {
            theme::draw(unsafe { &*(lp.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT) });
            LRESULT(1)
        }
        // the Japanese to type in; the translation, which only can be read
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let c = theme::colors();
            let rgb = if msg == WM_CTLCOLOREDIT { c.card } else { c.bg };
            let dc = HDC(wp.0 as *mut _);
            unsafe {
                SetTextColor(dc, theme::gdi(c.ink));
                SetBkColor(dc, theme::gdi(rgb));
                SetDCBrushColor(dc, theme::gdi(rgb));
                LRESULT(GetStockObject(DC_BRUSH).0 as isize)
            }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = at();
            with_view(|v| v.drag = v.on_picture(x, y).map(|_| (x, y, false)));
            unsafe {
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = at();
            with_view(|v| {
                let Some((x0, y0, moved)) = v.drag else {
                    return;
                };
                if v.zoom <= 1.0 || !moved && (x - x0).abs() + (y - y0).abs() < 6 {
                    return;
                }
                let k = v.stands(&v.sides()[0].0).2 * v.scale();
                v.middle.0 -= (x - x0) as f32 / k;
                v.middle.1 -= (y - y0) as f32 / k;
                v.drag = Some((x, y, true));
                v.settle_middle();
                v.redraw();
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = at();
            unsafe {
                let _ = ReleaseCapture();
            }
            with_view(|v| {
                if let Some((_, _, false)) = v.drag.take() {
                    if let Some(i) = v.frame_at(x, y) {
                        v.choose(Some(i));
                    }
                }
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // while a button lets go of it itself, the view is not borrowed
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let by = ((wp.0 >> 16) as u16 as i16) as f32 / 120.0;
            let mut p = POINT {
                x: at().0,
                y: at().1,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            const SHIFT: usize = 4;
            const CTRL: usize = 8;
            with_view(|v| {
                if wp.0 & CTRL != 0 {
                    let to = v.on_picture(p.x, p.y).map_or(v.middle, |p| (p.0, p.1));
                    v.own_zoom = false;
                    v.enlarge(v.zoom * 1.25f32.powf(by), to);
                } else if v.zoom > 1.0 {
                    let step = by * 60.0 / v.stands(&v.sides()[0].0).2;
                    if wp.0 & SHIFT != 0 {
                        v.middle.0 -= step;
                    } else {
                        v.middle.1 -= step;
                    }
                    v.settle_middle();
                    v.redraw();
                }
            });
            LRESULT(0)
        }
        WM_COMMAND => {
            if (wp.0 >> 16 & 0xFFFF) as u32 == BN_CLICKED {
                command(hwnd, (wp.0 & 0xFFFF) as i32);
            }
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
        for name in [
            "table",
            "screen",
            "columns",
            "vertical",
            "record_cut_150",
            "record_long",
            "record_long_150",
            "record_desk",
            "record_desk_150",
            "cell_alone",
            "strip",
        ] {
            let dir = std::env::var("MAGI_LAYOUTS").unwrap();
            let bytes = std::fs::read(format!("{dir}/{name}.png")).unwrap();
            let seen = super::super::ocr::read(&bytes, None).unwrap();
            let mut job = crate::paste::Job::new(&seen.page.text(), "ja", "ne");
            while let Some(t) = job.current().map(str::to_string) {
                let n = t.chars().count();
                let word = "बिहानको खानापछि औषधि खुवाउनुहोस् ";
                job.done(&word.repeat(n.div_ceil(12)));
            }
            let texts = seen.page.by_frame(&job.cells(), &job.kept());
            let d = translated(&seen, &texts).unwrap();
            let (p, cut) = (d.picture, d.cut);
            let as_was = d.roomier.as_ref().unwrap_or(&seen);
            assert_eq!((p.w, p.h), (as_was.picture.w, as_was.picture.h));
            assert!(p.px != seen.picture.px);
            let f = png(&p).unwrap();
            // what was drawn can be read back
            assert!(f.starts_with(b"\x89PNG"));
            std::fs::write(to.join(format!("{name}.png")), f).unwrap();
            println!(
                "DRAWN {name} {} frames, {} cut, {} rows more",
                seen.page.frames.len(),
                cut.len(),
                p.h as i32 - seen.picture.h as i32
            );
        }
    }
}
