//! The conversation view: bubbles drawn with Direct2D and DirectWrite
//! (DirectWrite shapes Devanagari and falls back across fonts by itself).
//! Plain data owned by the UI thread's App; no references between bubbles.
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

const PAD: f32 = 14.0; // list padding
const SIDE: f32 = 44.0; // margin on the far side of a bubble
const VGAP: f32 = 6.0;
const BPAD_X: f32 = 14.0;
const BPAD_Y: f32 = 10.0;
const BTN_H: f32 = 22.0;
const MAX_BUBBLES: usize = 200;

/// a laid out small text and its height
type Small = (IDWriteTextLayout, f32);

pub struct Bubble {
    pub key: u64,
    pub original: String,
    pub translated: String,
    pub is_final: bool,
    pub is_ja: bool,
    /// The greedy recognition when context refine replaced it.
    pub refined_from: String,
    /// small lines over the original and under the translation (never copied)
    pub head: String,
    pub note: String,
    /// the translation is not all of it yet: "3/12文"
    pub partial: Option<String>,
    /// a picture's text: 直す puts it into the input box
    pub fixable: bool,
    /// its translated picture can be shown
    pub picture: bool,
    // layout cache
    width_at: f32,
    font_at: f32,
    h: f32,
    w: f32,
    orig_layout: Option<IDWriteTextLayout>,
    tr_layout: Option<IDWriteTextLayout>,
    /// head and note with their heights
    head_layout: Option<Small>,
    note_layout: Option<Small>,
}

impl Bubble {
    pub fn new(
        key: u64,
        original: String,
        translated: String,
        is_final: bool,
        is_ja: bool,
    ) -> Self {
        Bubble {
            key,
            original,
            translated,
            is_final,
            is_ja,
            refined_from: String::new(),
            head: String::new(),
            note: String::new(),
            partial: None,
            fixable: false,
            picture: false,
            width_at: -1.0,
            font_at: -1.0,
            h: 0.0,
            w: 0.0,
            orig_layout: None,
            tr_layout: None,
            head_layout: None,
            note_layout: None,
        }
    }
    pub fn can_copy(&self) -> bool {
        self.is_final
            && !self.translated.trim().is_empty()
            && !crate::logic::is_placeholder(&self.translated)
    }
    pub fn invalidate(&mut self) {
        self.width_at = -1.0;
    }
}

/// What a click in the view hit.
pub enum Hit {
    /// the translated picture of this bubble
    Picture(u64),
    CopyOriginal(String),
    /// the translation, and how far it goes when it is not all of it
    CopyTranslated(String, Option<String>),
    /// the text of a picture, to be put right in the input box
    Fix(String),
    Refined(String),
}

pub struct Chat {
    pub hwnd: HWND,
    pub bubbles: Vec<Bubble>,
    next_key: u64,
    pub font_scale: f32,
    scroll: f32,
    total: f32,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    sub_fmt: Option<(f32, IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat)>,
    /// (y top, bubble rect + button rects) from the last layout, for hit tests.
    hits: Vec<(D2D_RECT_F, Hit)>,
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

impl Chat {
    pub fn new(hwnd: HWND) -> Result<Chat> {
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Chat {
            hwnd,
            bubbles: Vec::new(),
            next_key: 1,
            font_scale: 1.25,
            scroll: 0.0,
            total: 0.0,
            d2d,
            dw,
            rt: None,
            sub_fmt: None,
            hits: Vec::new(),
        })
    }

    /// Adds a bubble (the oldest go beyond 200) and returns its key.
    pub fn add(&mut self, original: &str, translated: &str, is_final: bool, is_ja: bool) -> u64 {
        let key = self.next_key;
        self.next_key += 1;
        self.bubbles.push(Bubble::new(
            key,
            original.into(),
            translated.into(),
            is_final,
            is_ja,
        ));
        while self.bubbles.len() > MAX_BUBBLES {
            self.bubbles.remove(0);
        }
        key
    }

    pub fn get(&mut self, key: u64) -> Option<&mut Bubble> {
        self.bubbles.iter_mut().find(|b| b.key == key)
    }

    pub fn remove(&mut self, key: u64) {
        self.bubbles.retain(|b| b.key != key);
    }

    pub fn clear(&mut self) {
        self.bubbles.clear();
        self.scroll = 0.0;
    }

    fn dpi(&self) -> f32 {
        let d = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd) };
        if d == 0 {
            96.0
        } else {
            d as f32
        }
    }

    /// Client size in DIPs.
    fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let k = 96.0 / self.dpi();
        (
            (rc.right - rc.left) as f32 * k,
            (rc.bottom - rc.top) as f32 * k,
        )
    }

    fn formats(&mut self) -> Result<(IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat)> {
        let fs = self.font_scale;
        if let Some((at, a, b, c)) = &self.sub_fmt {
            if *at == fs {
                return Ok((a.clone(), b.clone(), c.clone()));
            }
        }
        let family = w!("Yu Gothic UI");
        let mk = |size: f32, weight: DWRITE_FONT_WEIGHT| unsafe {
            self.dw.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("ja-jp"),
            )
        };
        let sub = mk(13.0 * fs, DWRITE_FONT_WEIGHT_NORMAL)?;
        let main = mk(18.0 * fs, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let small = mk(12.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            small.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            small.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        }
        self.sub_fmt = Some((fs, sub.clone(), main.clone(), small.clone()));
        Ok((sub, main, small))
    }

    fn layout_text(
        &self,
        text: &str,
        fmt: &IDWriteTextFormat,
        maxw: f32,
    ) -> Result<(IDWriteTextLayout, f32, f32)> {
        let t: Vec<u16> = text.encode_utf16().collect();
        let l = unsafe {
            self.dw
                .CreateTextLayout(&t, fmt, maxw.max(10.0), 100_000.0)?
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.GetMetrics(&mut m)? };
        Ok((l, m.widthIncludingTrailingWhitespace, m.height))
    }

    /// Lays out every bubble for the current width; returns the content height.
    fn layout(&mut self) -> Result<f32> {
        let (w, _) = self.size();
        let (sub, main, _) = self.formats()?;
        let fs = self.font_scale;
        let maxw = (w - 2.0 * PAD - SIDE - 2.0 * BPAD_X).max(40.0);
        let mut y = PAD;
        let mut todo: Vec<usize> = Vec::new();
        for (i, b) in self.bubbles.iter().enumerate() {
            if b.width_at != maxw || b.font_at != fs {
                todo.push(i);
            }
        }
        for i in todo {
            let (ol, ow, oh) = self.layout_text(&self.bubbles[i].original, &sub, maxw)?;
            let (tl, tw, th) = self.layout_text(&self.bubbles[i].translated, &main, maxw)?;
            let buttons = 46.0
                + 6.0
                + 52.0
                + if self.bubbles[i].refined_from.is_empty() {
                    0.0
                } else {
                    40.0
                }
                + if self.bubbles[i].fixable { 46.0 } else { 0.0 }
                + if self.bubbles[i].picture { 58.0 } else { 0.0 };
            // the small lines, 4 apart from the text
            let small = |t: &str| -> Result<(Option<Small>, f32, f32)> {
                if t.is_empty() {
                    return Ok((None, 0.0, 0.0));
                }
                let (l, w, h) = self.layout_text(t, &sub, maxw)?;
                Ok((Some((l, h)), w, h + 4.0))
            };
            let (head, hw, hh) = small(&self.bubbles[i].head)?;
            let (note, nw, nh) = small(&self.bubbles[i].note)?;
            let b = &mut self.bubbles[i];
            b.w = ow.max(tw).max(hw).max(nw).max(buttons).min(maxw) + 2.0 * BPAD_X;
            b.h = BPAD_Y + hh + oh + 4.0 + th + nh + 6.0 + BTN_H + BPAD_Y;
            b.orig_layout = Some(ol);
            b.tr_layout = Some(tl);
            b.head_layout = head;
            b.note_layout = note;
            b.width_at = maxw;
            b.font_at = fs;
        }
        for b in &self.bubbles {
            y += VGAP + b.h + VGAP;
        }
        Ok(y + PAD)
    }

    pub fn scroll_to_bottom(&mut self) {
        if let Ok(t) = self.layout() {
            let (_, h) = self.size();
            self.total = t;
            self.scroll = (t - h).max(0.0);
        }
        self.update_scrollbar();
        self.redraw();
    }

    /// The end is in view (new text is followed only then: who scrolled up is reading).
    pub fn at_bottom(&self) -> bool {
        let (_, h) = self.size();
        self.scroll >= self.total - h - 24.0
    }

    pub fn scroll_by(&mut self, dy: f32) {
        let (_, h) = self.size();
        self.scroll = (self.scroll + dy).clamp(0.0, (self.total - h).max(0.0));
        self.update_scrollbar();
        self.redraw();
    }

    pub fn scroll_to(&mut self, y: f32) {
        self.scroll = 0.0;
        self.scroll_by(y);
    }

    pub fn scroll_pos(&self) -> f32 {
        self.scroll
    }

    fn update_scrollbar(&self) {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let (_, h) = self.size();
        let si = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL,
            nMin: 0,
            nMax: self.total.max(0.0) as i32,
            nPage: h.max(1.0) as u32,
            nPos: self.scroll as i32,
            nTrackPos: 0,
        };
        unsafe {
            windows::Win32::UI::Controls::SetScrollInfo(self.hwnd, SB_VERT, &si, true);
        }
    }

    pub fn redraw(&self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn resized(&mut self) {
        if let Some(rt) = &self.rt {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut rc);
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: rc.right as u32,
                    height: rc.bottom as u32,
                });
            }
        }
        if let Ok(t) = self.layout() {
            self.total = t;
        }
        self.scroll_by(0.0);
    }

    pub fn paint(&mut self) -> Result<()> {
        let total = self.layout()?;
        if total != self.total {
            // Bubbles were added, removed or grew: keep the scroll position valid.
            self.total = total;
            let (_, h) = self.size();
            self.scroll = self.scroll.clamp(0.0, (total - h).max(0.0));
            self.update_scrollbar();
        }
        if self.rt.is_none() {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut rc);
            }
            let dpi = self.dpi();
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            };
            let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: rc.right as u32,
                    height: rc.bottom as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            self.rt = Some(unsafe { self.d2d.CreateHwndRenderTarget(&props, &hp)? });
        }
        let rt = self.rt.clone().unwrap();
        let (w, h) = self.size();
        let (_, _, small) = self.formats()?;
        self.hits.clear();
        unsafe {
            rt.SetDpi(self.dpi(), self.dpi());
            rt.BeginDraw();
            rt.Clear(Some(&color(0xFDFDFE)));
            let blue = rt.CreateSolidColorBrush(&color(0xD6EFFF), None)?;
            let yellow = rt.CreateSolidColorBrush(&color(0xFFF0C2), None)?;
            let ink = rt.CreateSolidColorBrush(&color(0x111111), None)?;
            let ink_final = rt.CreateSolidColorBrush(&color(0x444444), None)?;
            let ink_partial = rt.CreateSolidColorBrush(&color(0x777777), None)?;
            let btn = rt.CreateSolidColorBrush(&color(0xFFFFFF), None)?;
            let btn_edge = rt.CreateSolidColorBrush(&color(0xADADAD), None)?;
            let btn_off = rt.CreateSolidColorBrush(&color(0xA0A0A0), None)?;
            let green_bg = rt.CreateSolidColorBrush(&color(0xE8F5E9), None)?;
            let green_edge = rt.CreateSolidColorBrush(&color(0x81C784), None)?;
            let amber = rt.CreateSolidColorBrush(&color(0x8A4B00), None)?;
            let green = rt.CreateSolidColorBrush(&color(0x2E7D32), None)?;
            let mut y = PAD - self.scroll;
            for b in &self.bubbles {
                y += VGAP;
                let x = if b.is_ja { PAD } else { w - PAD - b.w };
                if y + b.h >= 0.0 && y <= h {
                    let r = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x,
                            top: y,
                            right: x + b.w,
                            bottom: y + b.h,
                        },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    rt.FillRoundedRectangle(&r, if b.is_ja { &blue } else { &yellow });
                    let mut ty = y + BPAD_Y;
                    if let Some((l, h)) = &b.head_layout {
                        let at = windows_numerics::Vector2 {
                            X: x + BPAD_X,
                            Y: ty,
                        };
                        rt.DrawTextLayout(at, l, &amber, D2D1_DRAW_TEXT_OPTIONS_NONE);
                        ty += h + 4.0;
                    }
                    if let Some(l) = &b.orig_layout {
                        rt.DrawTextLayout(
                            windows_numerics::Vector2 {
                                X: x + BPAD_X,
                                Y: ty,
                            },
                            l,
                            if b.is_final { &ink_final } else { &ink_partial },
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        let mut m = DWRITE_TEXT_METRICS::default();
                        l.GetMetrics(&mut m)?;
                        ty += m.height + 4.0;
                    }
                    if let Some(l) = &b.tr_layout {
                        rt.DrawTextLayout(
                            windows_numerics::Vector2 {
                                X: x + BPAD_X,
                                Y: ty,
                            },
                            l,
                            &ink,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        let mut m = DWRITE_TEXT_METRICS::default();
                        l.GetMetrics(&mut m)?;
                        ty += m.height + 4.0;
                    }
                    if let Some((l, _)) = &b.note_layout {
                        let at = windows_numerics::Vector2 {
                            X: x + BPAD_X,
                            Y: ty,
                        };
                        rt.DrawTextLayout(at, l, &amber, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    }
                    // buttons, right-aligned: [直す] [校正] [原文] [コピー]
                    let by = y + b.h - BPAD_Y - BTN_H;
                    let mut bx = x + b.w - BPAD_X;
                    let mut button = |label: &str,
                                      width: f32,
                                      enabled: bool,
                                      hit: Option<Hit>,
                                      is_green: bool| {
                        bx -= width;
                        let rr = D2D_RECT_F {
                            left: bx,
                            top: by,
                            right: bx + width,
                            bottom: by + BTN_H,
                        };
                        let rrr = D2D1_ROUNDED_RECT {
                            rect: rr,
                            radiusX: 4.0,
                            radiusY: 4.0,
                        };
                        rt.FillRoundedRectangle(&rrr, if is_green { &green_bg } else { &btn });
                        rt.DrawRoundedRectangle(
                            &rrr,
                            if is_green { &green_edge } else { &btn_edge },
                            1.0,
                            None,
                        );
                        let t: Vec<u16> = label.encode_utf16().collect();
                        rt.DrawText(
                            &t,
                            &small,
                            &rr,
                            if is_green {
                                &green
                            } else if enabled {
                                &ink
                            } else {
                                &btn_off
                            },
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if enabled {
                            if let Some(hh) = hit {
                                self.hits.push((rr, hh));
                            }
                        }
                        bx -= 6.0;
                    };
                    let can_copy = b.can_copy();
                    button(
                        "コピー",
                        52.0,
                        can_copy,
                        can_copy
                            .then(|| Hit::CopyTranslated(b.translated.clone(), b.partial.clone())),
                        false,
                    );
                    button(
                        "原文",
                        46.0,
                        b.is_final,
                        Some(Hit::CopyOriginal(b.original.clone())),
                        false,
                    );
                    if !b.refined_from.is_empty() {
                        button(
                            "校正",
                            40.0,
                            true,
                            Some(Hit::Refined(b.refined_from.clone())),
                            true,
                        );
                    }
                    if b.fixable {
                        button(
                            "直す",
                            40.0,
                            true,
                            Some(Hit::Fix(b.original.clone())),
                            false,
                        );
                    }
                    if b.picture {
                        button("画像", 52.0, true, Some(Hit::Picture(b.key)), false);
                    }
                }
                y += b.h + VGAP;
            }
            if let Err(e) = rt.EndDraw(None, None) {
                if e.code() == windows::Win32::Foundation::D2DERR_RECREATE_TARGET {
                    self.rt = None;
                }
            }
        }
        self.update_scrollbar();
        Ok(())
    }

    /// What is under a point (in pixels).
    pub fn hit(&self, px: i32, py: i32) -> Option<&Hit> {
        let k = 96.0 / self.dpi();
        let (x, y) = (px as f32 * k, py as f32 * k);
        self.hits
            .iter()
            .find(|(r, _)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)
            .map(|(_, h)| h)
    }
}
