//! The conversation view: bubbles drawn with Direct2D and DirectWrite
//! (DirectWrite shapes Devanagari and falls back across fonts by itself).
//! Plain data owned by the UI thread's App; no references between bubbles.
use super::theme::{self, icon, kit, Pen};
use crate::overlay::Picture;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

/// round the conversation, and between two bubbles
const PAD: f32 = 20.0;
const GAP: f32 = 16.0;
/// inside a bubble
const BPAD_X: f32 = 20.0;
const BPAD_Y: f32 = 16.0;
const BTN_H: f32 = 30.0;
/// a button's sign stands under the text's edge; the field to press is wider
const BTN_IN: f32 = 8.0;
/// a line longer than this is hard to follow
const WIDEST: f32 = 760.0;
const TALLEST: f32 = 420.0;
const MAX_BUBBLES: usize = 200;

/// a laid out small text and its height
type Small = (IDWriteTextLayout, f32);

/// The buttons under a bubble.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Large,
    CopyTr,
    CopyOrig,
    Fix,
    Refined,
    Other,
    Back,
}

impl Act {
    fn face(self) -> (char, &'static str) {
        match self {
            Act::Large => (icon::LARGE, "大きく見て直す"),
            Act::CopyTr => (icon::COPY, "訳をコピー"),
            Act::CopyOrig => (icon::COPY, "原文をコピー"),
            Act::Fix => (icon::EDIT, "原文を直す"),
            Act::Refined => (icon::INFO, "聞き直す前"),
            Act::Other => (icon::OTHER, "ほかの言い方"),
            Act::Back => (icon::BACK, "逆翻訳"),
        }
    }
    fn width(self) -> f32 {
        theme::label_width(self.face().1) + 2.0 * BTN_IN
    }
}

/// What was said, its language and the language of the translation.
pub struct Said {
    pub text: String,
    pub src: String,
    pub dst: String,
}

/// Other wordings of a translation, under its buttons.
#[derive(Default)]
pub struct Others {
    /// the line over them
    pub say: String,
    /// each with its Japanese ("" when it is Japanese itself)
    pub rows: Vec<(String, String)>,
    pub(super) say_layout: Option<Small>,
    /// the wording, its Japanese, and the field to press from the bubble's left and top
    pub(super) laid: Vec<(Small, Option<Small>, D2D_RECT_F)>,
    /// 「言葉を選び直す」 under them
    pub(super) word_at: D2D_RECT_F,
}

const WORD: &str = "言葉を選び直す";

/// inside the field of another wording
const ROW_X: f32 = 14.0;
const ROW_Y: f32 = 10.0;

pub struct Bubble {
    pub key: u64,
    pub original: String,
    pub translated: String,
    /// the translation being written: shown pale and marked, never copied or kept, as the
    /// finished one may have other numbers or a negation
    draft: String,
    /// it takes longer than it should
    slow: bool,
    pub is_final: bool,
    pub is_ja: bool,
    /// The greedy recognition when context refine replaced it.
    pub refined_from: String,
    /// small lines over the original and under the translation (never copied)
    pub head: String,
    /// when it was said, as the phone shows it ("9:02"); "" when the clock cannot be read
    pub made: String,
    pub note: String,
    /// the translation is not all of it yet: "3/12文"
    pub partial: Option<String>,
    /// a picture's text: 直す puts it into the input box
    pub fixable: bool,
    /// its translated picture can be shown
    pub picture: bool,
    /// the translated picture itself, as large as it is shown here
    pub thumb: Option<Picture>,
    /// the picture says it all: the texts are not shown beside it
    pub only_picture: bool,
    /// 「逆翻訳」 under the translation: the translation in the language it was made from, or
    /// what is said about it ("": not asked for); never copied
    pub back: String,
    /// other wordings can be asked for
    pub said: Option<Said>,
    pub others: Option<Others>,
    // layout cache
    width_at: f32,
    font_at: f32,
    h: f32,
    w: f32,
    orig_layout: Option<IDWriteTextLayout>,
    tr_layout: Option<IDWriteTextLayout>,
    draft_layout: Option<IDWriteTextLayout>,
    /// head and note with their heights
    head_layout: Option<Small>,
    note_layout: Option<Small>,
    back_layout: Option<Small>,
    /// where the picture goes, from the bubble's left and top, and its size
    thumb_at: Option<D2D_RECT_F>,
    thumb_bitmap: Option<ID2D1Bitmap>,
    /// the buttons, from the bubble's left and top
    acts: Vec<(Act, D2D_RECT_F)>,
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
            draft: String::new(),
            slow: false,
            is_final,
            is_ja,
            refined_from: String::new(),
            head: String::new(),
            made: crate::settings::clock(),
            note: String::new(),
            partial: None,
            fixable: false,
            picture: false,
            thumb: None,
            only_picture: false,
            back: String::new(),
            said: None,
            others: None,
            width_at: -1.0,
            font_at: -1.0,
            h: 0.0,
            w: 0.0,
            orig_layout: None,
            tr_layout: None,
            draft_layout: None,
            head_layout: None,
            note_layout: None,
            back_layout: None,
            thumb_at: None,
            thumb_bitmap: None,
            acts: Vec::new(),
        }
    }
    pub fn can_copy(&self) -> bool {
        self.is_final
            && !self.translated.trim().is_empty()
            && !crate::logic::is_placeholder(&self.translated)
    }
    /// The translation as far as it is written; "" when it is finished or given up.
    pub fn set_draft(&mut self, so_far: &str) {
        self.draft = so_far.trim().to_string();
        self.slow &= !self.draft.is_empty();
        self.invalidate();
    }
    /// Marks the draft, if there is one; gone with it.
    pub fn set_slow(&mut self) {
        self.slow = !self.draft.is_empty();
        self.invalidate();
    }
    pub fn invalidate(&mut self) {
        self.width_at = -1.0;
        self.thumb_bitmap = None;
    }

    fn acts(&self) -> Vec<Act> {
        let mut a = Vec::new();
        if self.picture {
            a.push(Act::Large);
        }
        if self.can_copy() {
            a.push(Act::CopyTr);
        }
        if self.is_final && !self.original.trim().is_empty() {
            a.push(Act::CopyOrig);
        }
        // a picture is put right in its own window
        if self.fixable && !self.picture {
            a.push(Act::Fix);
        }
        if !self.refined_from.is_empty() {
            a.push(Act::Refined);
        }
        if self.has_others() {
            a.push(Act::Other);
        }
        if self.can_go_back() {
            a.push(Act::Back);
        }
        a
    }

    /// Other wordings of its translation can be looked for.
    pub fn has_others(&self) -> bool {
        let asked = |s: &Said| magi_core::alternatives::offered(&s.src, &s.dst, &s.text);
        self.can_copy() && self.partial.is_none() && self.said.as_ref().is_some_and(asked)
    }

    /// Its translation can be put back into the language it was made from.
    pub fn can_go_back(&self) -> bool {
        self.can_copy()
            && self.partial.is_none()
            && !self.only_picture
            && self.said.as_ref().is_some_and(|s| s.src != s.dst)
    }

    fn hit(&self, a: Act) -> Hit {
        match a {
            Act::Large => Hit::Picture(self.key),
            Act::CopyTr => Hit::CopyTranslated(self.translated.clone(), self.partial.clone()),
            Act::CopyOrig => Hit::CopyOriginal(self.original.clone()),
            Act::Fix => Hit::Fix(self.original.clone()),
            Act::Refined => Hit::Refined(self.refined_from.clone()),
            Act::Other => Hit::Others(self.key),
            Act::Back => Hit::Back(self.key),
        }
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
    /// other wordings of this bubble's translation: shown, or put away
    Others(u64),
    /// this bubble's translation in the language it was made from: shown, or put away
    Back(u64),
    /// one of them takes the translation's place
    Choose(u64, usize),
    /// one word of it gets another translation
    Word(u64),
}

pub struct Chat {
    pub hwnd: HWND,
    pub bubbles: Vec<Bubble>,
    next_key: u64,
    pub font_scale: f32,
    scroll: f32,
    total: f32,
    rt: Option<ID2D1HwndRenderTarget>,
    /// (y top, bubble rect + button rects) from the last layout, for hit tests.
    hits: Vec<(D2D_RECT_F, Hit)>,
    /// the height of the view when it was laid out last
    high: f32,
    /// the pointer, in DIPs
    hot: Option<(f32, f32)>,
}

const EMPTY: &str = "文を入力するか、文字や画像を貼り付けると、ここに訳が出ます。\n下のボタンを押すと、話した言葉も訳せます。";

fn moved(r: &D2D_RECT_F, x: f32, y: f32) -> D2D_RECT_F {
    theme::rect(r.left + x, r.top + y, r.right - r.left, r.bottom - r.top)
}

fn inside(r: &D2D_RECT_F, (x, y): (f32, f32)) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

impl Bubble {
    fn paint(&mut self, p: &Pen, x: f32, y: f32, hot: Option<(f32, f32)>) -> Result<()> {
        let c = theme::colors();
        let all = theme::rect(x, y, self.w, self.h);
        if self.is_ja {
            p.fill(all, theme::RADIUS, c.tint)?;
        } else {
            p.card(all)?;
        }
        let left = x + BPAD_X;
        let mut at = y + BPAD_Y;
        if let Some((l, h)) = &self.head_layout {
            let doubt = self.head.contains('⚠');
            p.text(l, left, at, if doubt { c.warn } else { c.sub })?;
            at += h + 6.0;
        }
        let mut draw = |l: &Option<IDWriteTextLayout>, rgb: u32, after: f32| -> Result<()> {
            if let Some(l) = l {
                p.text(l, left, at, rgb)?;
                let mut m = DWRITE_TEXT_METRICS::default();
                unsafe { l.GetMetrics(&mut m)? };
                at += m.height + after;
            }
            Ok(())
        };
        draw(&self.orig_layout, c.sub, 4.0)?;
        let done = self.is_final && !crate::logic::is_placeholder(&self.translated);
        draw(&self.tr_layout, if done { c.ink } else { c.hint }, 0.0)?;
        draw(&self.draft_layout, c.hint, 0.0)?;
        if let (Some(r), Some(t)) = (self.thumb_at, &self.thumb) {
            let r = moved(&r, x, y);
            if self.thumb_bitmap.is_none() {
                self.thumb_bitmap = Some(theme::bitmap(p.rt, t)?);
            }
            unsafe {
                p.rt.DrawBitmap(
                    self.thumb_bitmap.as_ref().expect("made above"),
                    Some(&r),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                )
            };
            at = r.bottom;
        }
        if let Some((l, h)) = &self.back_layout {
            p.text(l, left, at + 8.0, c.sub)?;
            at += 8.0 + h;
        }
        if let Some((l, _)) = &self.note_layout {
            p.text(l, left, at + 8.0, c.warn)?;
        }
        for (a, r) in &self.acts {
            let r = moved(r, x, y);
            let on = hot.is_some_and(|h| inside(&r, h));
            if on {
                let under = if self.is_ja { c.card } else { c.tint };
                p.fill(r, theme::RADIUS, under)?;
            }
            let (sign, t) = a.face();
            let rgb = if on { c.accent } else { c.sub };
            p.label(sign, t, r.left + BTN_IN, (r.top + r.bottom) / 2.0, rgb)?;
        }
        if let Some(o) = &self.others {
            for ((l, h), back, r) in &o.laid {
                let r = moved(r, x, y);
                let on = hot.is_some_and(|h| inside(&r, h));
                p.fill(r, theme::RADIUS, if self.is_ja { c.card } else { c.tint })?;
                if on {
                    p.ring(r, theme::RADIUS, c.accent)?;
                }
                p.text(l, r.left + ROW_X, r.top + ROW_Y, c.ink)?;
                if let Some((l, _)) = back {
                    p.text(l, r.left + ROW_X, r.top + ROW_Y + h + 2.0, c.sub)?;
                }
            }
            let r = moved(&o.word_at, x, y);
            let on = hot.is_some_and(|h| inside(&r, h));
            if on {
                p.fill(r, theme::RADIUS, if self.is_ja { c.card } else { c.tint })?;
            }
            let rgb = if on { c.accent } else { c.sub };
            p.label(
                icon::EDIT,
                WORD,
                r.left + BTN_IN,
                (r.top + r.bottom) / 2.0,
                rgb,
            )?;
            if let Some((l, h)) = &o.say_layout {
                let top = o
                    .laid
                    .first()
                    .map_or(y + o.word_at.top - 8.0, |f| y + f.2.top - 8.0);
                p.text(l, left, top - h, c.sub)?;
            }
        }
        Ok(())
    }
}

impl Chat {
    pub fn new(hwnd: HWND) -> Result<Chat> {
        kit(|_| Ok(()))?;
        Ok(Chat {
            hwnd,
            bubbles: Vec::new(),
            next_key: 1,
            font_scale: 1.25,
            scroll: 0.0,
            total: 0.0,
            rt: None,
            hits: Vec::new(),
            high: 0.0,
            hot: None,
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

    /// The largest picture a bubble shows, in pixels.
    pub fn thumb_room(&self) -> (usize, usize) {
        let k = self.dpi() / 96.0;
        ((WIDEST * k) as usize, (TALLEST * k) as usize)
    }

    /// Lays out every bubble for the current width; returns the content height.
    fn layout(&mut self) -> Result<f32> {
        let (w, _) = self.size();
        let fs = self.font_scale;
        // on the far side some room stays free: who said it shows at a glance
        let side = (0.16 * w).clamp(24.0, 160.0);
        let maxw = (w - 2.0 * PAD - side - 2.0 * BPAD_X).clamp(80.0, WIDEST);
        let k = self.dpi() / 96.0;
        for b in &mut self.bubbles {
            if b.width_at == maxw && b.font_at == fs {
                continue;
            }
            kit(|kit| {
                // the translation is about 1.8 times the original
                let sub = kit.format(11.2 * fs, false, false)?;
                let main = kit.format(20.0 * fs, true, false)?;
                let (mut y, mut wide) = (BPAD_Y, 0f32);
                let small = |t: &str| -> Result<(Option<Small>, f32, f32)> {
                    if t.is_empty() {
                        return Ok((None, 0.0, 0.0));
                    }
                    let (l, w, h) = kit.lay(t, &sub, maxw)?;
                    Ok((Some((l, h)), w, h))
                };
                // the time it was said goes first on the small top line, as on the phone
                let top = match (b.made.is_empty(), b.head.is_empty()) {
                    (true, _) => b.head.clone(),
                    (false, true) => b.made.clone(),
                    (false, false) => format!("{}　{}", b.made, b.head),
                };
                let (l, lw, lh) = small(&top)?;
                b.head_layout = l;
                (y, wide) = (y + lh + if lh > 0.0 { 6.0 } else { 0.0 }, wide.max(lw));
                (b.orig_layout, b.tr_layout, b.draft_layout) = (None, None, None);
                if !b.only_picture {
                    let (l, lw, lh) = kit.lay(&b.original, &sub, maxw)?;
                    b.orig_layout = Some(l);
                    (y, wide) = (y + lh + 4.0, wide.max(lw));
                    // the draft stands where "翻訳中..." was, or after the sentences that are done
                    if b.draft.is_empty() || !crate::logic::is_placeholder(&b.translated) {
                        let (l, lw, lh) = kit.lay(&b.translated, &main, maxw)?;
                        b.tr_layout = Some(l);
                        (y, wide) = (y + lh, wide.max(lw));
                    }
                    if !b.draft.is_empty() {
                        let pale = kit.format(20.0 * fs, false, false)?;
                        let late = if b.slow { "・遅れています" } else { "" };
                        let t = format!("{}…（翻訳中{late}）", b.draft);
                        let (l, lw, lh) = kit.lay(&t, &pale, maxw)?;
                        b.draft_layout = Some(l);
                        (y, wide) = (y + lh, wide.max(lw));
                    }
                }
                b.thumb_at = b.thumb.as_ref().filter(|p| p.w > 0 && p.h > 0).map(|p| {
                    let (pw, ph) = (p.w as f32 / k, p.h as f32 / k);
                    let s = (maxw / pw).min(TALLEST / ph).min(1.0);
                    let top = y + if b.only_picture { 2.0 } else { 10.0 };
                    let r = theme::rect(BPAD_X, top, pw * s, ph * s);
                    (y, wide) = (r.bottom, wide.max(pw * s));
                    r
                });
                let (l, lw, lh) = small(&b.back)?;
                b.back_layout = l;
                (y, wide) = (y + lh + if lh > 0.0 { 8.0 } else { 0.0 }, wide.max(lw));
                let (l, lw, lh) = small(&b.note)?;
                b.note_layout = l;
                (y, wide) = (y + lh + if lh > 0.0 { 8.0 } else { 0.0 }, wide.max(lw));
                // the buttons, in as many rows as they need
                y += 8.0;
                let (mut x, mut any) = (BPAD_X - BTN_IN, false);
                b.acts.clear();
                for a in b.acts() {
                    let aw = a.width();
                    if any && x + aw - BTN_IN > BPAD_X + maxw {
                        (x, y) = (BPAD_X - BTN_IN, y + BTN_H);
                    }
                    b.acts.push((a, theme::rect(x, y, aw, BTN_H)));
                    x += aw;
                    wide = wide.max(x - BTN_IN - BPAD_X);
                    any = true;
                }
                y += if any {
                    BTN_H + BPAD_Y - 6.0
                } else {
                    BPAD_Y - 8.0
                };
                if let Some(o) = &mut b.others {
                    let row = kit.format(16.0 * fs, true, false)?;
                    let (l, lw, lh) = kit.lay(&o.say, &sub, maxw)?;
                    o.say_layout = Some((l, lh));
                    (y, wide) = (y + lh, wide.max(lw));
                    o.laid.clear();
                    for (t, ja) in &o.rows {
                        let inner = maxw - 2.0 * ROW_X;
                        let (l, lw, lh) = kit.lay(t, &row, inner)?;
                        let (mut high, mut rw) = (lh, lw);
                        let mut back = None;
                        if !ja.is_empty() {
                            let t = format!("日本語に戻した目安：{ja}");
                            let (l, lw, lh) = kit.lay(&t, &sub, inner)?;
                            (high, rw) = (high + 2.0 + lh, rw.max(lw));
                            back = Some((l, lh));
                        }
                        let r = theme::rect(BPAD_X, y + 8.0, 0.0, high + 2.0 * ROW_Y);
                        (y, wide) = (r.bottom, wide.max(rw + 2.0 * ROW_X));
                        o.laid.push(((l, lh), back, r));
                    }
                    // all as wide as the bubble
                    for (_, _, r) in &mut o.laid {
                        r.right = BPAD_X + wide.min(maxw);
                    }
                    let word = theme::label_width(WORD) + 2.0 * BTN_IN;
                    o.word_at = theme::rect(BPAD_X - BTN_IN, y + 8.0, word, BTN_H);
                    (y, wide) = (o.word_at.bottom, wide.max(word - 2.0 * BTN_IN));
                    y += BPAD_Y - 6.0;
                }
                (b.w, b.h) = (wide.min(maxw) + 2.0 * BPAD_X, y);
                (b.width_at, b.font_at) = (maxw, fs);
                Ok(())
            })?;
        }
        let all: f32 = self.bubbles.iter().map(|b| b.h + GAP).sum();
        Ok(PAD + all + PAD - GAP)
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

    /// Scrolls down as far as this bubble's end needs, never past its own top.
    pub fn show_end_of(&mut self, key: u64) {
        let Ok(total) = self.layout() else { return };
        self.total = total;
        let (_, h) = self.size();
        let mut top = PAD;
        for b in &self.bubbles {
            if b.key == key {
                let end = (top + b.h + PAD - h).min(top - PAD);
                self.scroll = self.scroll.max(end);
                break;
            }
            top += b.h + GAP;
        }
        self.scroll_by(0.0);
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
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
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
        // who was reading the newest stays with it, whatever changed: the window or the letters
        let newest = self.scroll >= self.total - self.high - 24.0;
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
        self.high = self.size().1;
        self.scroll_by(if newest { self.total } else { 0.0 });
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
            self.rt = Some(kit(|k| unsafe {
                k.d2d.CreateHwndRenderTarget(&props, &hp)
            })?);
            for b in &mut self.bubbles {
                b.thumb_bitmap = None;
            }
        }
        let rt = self.rt.clone().unwrap();
        let (w, h) = self.size();
        let c = theme::colors();
        let (scroll, hot) = (self.scroll, self.hot);
        self.hits.clear();
        unsafe {
            rt.SetDpi(self.dpi(), self.dpi());
            rt.BeginDraw();
            rt.Clear(Some(&theme::color(c.bg, 1.0)));
        }
        let drawn = kit(|kit| {
            let pen = Pen { rt: &rt, kit };
            if self.bubbles.is_empty() {
                let l = kit.lay(EMPTY, &kit.format(14.0, false, false)?, w - 2.0 * PAD)?;
                unsafe { l.0.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
                return pen.text(&l.0, PAD, ((h - l.2) / 2.0).max(PAD), c.hint);
            }
            let mut y = PAD - scroll;
            for b in &mut self.bubbles {
                let x = if b.is_ja { PAD } else { w - PAD - b.w };
                if y + b.h >= 0.0 && y <= h {
                    b.paint(&pen, x, y, hot)?;
                    for (a, r) in &b.acts {
                        self.hits.push((moved(r, x, y), b.hit(*a)));
                    }
                    for (i, (_, _, r)) in b.others.iter().flat_map(|o| &o.laid).enumerate() {
                        self.hits.push((moved(r, x, y), Hit::Choose(b.key, i)));
                    }
                    if let Some(o) = &b.others {
                        self.hits.push((moved(&o.word_at, x, y), Hit::Word(b.key)));
                    }
                    if let Some(r) = b.thumb_at.filter(|_| b.picture) {
                        self.hits.push((moved(&r, x, y), Hit::Picture(b.key)));
                    }
                }
                y += b.h + GAP;
            }
            Ok(())
        });
        if let Err(e) = unsafe { rt.EndDraw(None, None) } {
            if e.code() == windows::Win32::Foundation::D2DERR_RECREATE_TARGET {
                self.rt = None;
                self.redraw();
            }
        }
        self.update_scrollbar();
        drawn
    }

    /// The pointer moved (None: it left): the button under it is shown so. True over a button.
    pub fn hover(&mut self, at: Option<(i32, i32)>) -> bool {
        let k = 96.0 / self.dpi();
        let hot = at.map(|(x, y)| (x as f32 * k, y as f32 * k));
        let under = |p: Option<(f32, f32)>| {
            let p = p?;
            self.hits.iter().position(|(r, _)| inside(r, p))
        };
        let (old, new) = (under(self.hot), under(hot));
        self.hot = hot;
        if old != new {
            self.redraw();
        }
        new.is_some()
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
