//! One word of a sentence and the translation wanted for it: the sentence is written again
//! around it and shown here before it takes the place of the translation (the Android app's
//! WordChoiceDialog). On request the word is kept in the word table. What is typed here is
//! never logged.
use super::prefs::fit;
use super::theme::{self, colors, Kind, Look, Print};
use crate::words::{self, Book};
use magi_core::alternatives::{table_row, word_problem, WordProblem};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, NMHDR};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MagiTranslatorPick");
const ID_SENTENCE: i32 = 501;
const ID_WORD: i32 = 502;
const ID_CHOSEN: i32 = 503;
const ID_WRITE: i32 = 504;
const ID_KEEP: i32 = 505;
const ID_TAKE: i32 = 506;
const ID_CLOSE: i32 = 507;

const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 576.0;
const PAD: f32 = 20.0;
const BOX: f32 = 36.0;
const KEEP: &str = "用語集にも残す（次からこの訳を使う）";
const LABELS: [&str; 2] = ["元の文の言葉", "使いたい訳"];
/// the tops of the parts under each other
const SENTENCE: f32 = 38.0;
const SENTENCE_HIGH: f32 = 92.0;
const BOXES: f32 = SENTENCE + SENTENCE_HIGH + 34.0;
const WRITE: f32 = BOXES + BOX + 14.0;
const SAY: f32 = WRITE + 60.0;
const RESULT: f32 = SAY + 22.0;
const FOOT: f32 = 58.0;

/// The bubble the word is of.
#[derive(Clone)]
pub struct Asked {
    pub key: u64,
    pub text: String,
    pub src: String,
    pub dst: String,
}

/// The sentence written again.
struct Written {
    text: String,
    back: String,
    /// it seems to say what the sentence says
    kept: bool,
    /// the word it was written for
    word: String,
    chosen: String,
}

struct View {
    hwnd: HWND,
    of: Asked,
    /// the sentence, then the two boxes
    boxes: [HWND; 3],
    write: HWND,
    keep: HWND,
    keeps: bool,
    take: HWND,
    close: HWND,
    font: HFONT,
    /// the search that is on, with its words
    search: Option<(i64, String, String)>,
    written: Option<Written>,
    say: String,
    wrong: bool,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

fn typed(h: HWND) -> String {
    let t = super::get_text(h);
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl View {
    fn tell(&mut self, t: &str, wrong: bool) {
        (self.say, self.wrong) = (t.to_string(), wrong);
        unsafe {
            let _ = EnableWindow(self.write, self.search.is_none());
            let _ = EnableWindow(self.take, self.written.is_some());
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn ask(&mut self) {
        if self.search.is_some() {
            return;
        }
        let (word, chosen) = (typed(self.boxes[1]), typed(self.boxes[2]));
        let of = &self.of;
        let why = word_problem(&of.text, &of.dst, &word, &chosen).map(|p| match p {
            WordProblem::Empty => "両方の欄を書いてください。",
            WordProblem::NotInSentence => {
                "元の文に、その言葉がありません。文と同じ形で書いてください。"
            }
            WordProblem::WrongScript => "使いたい訳に、ほかの言葉の文字が入っています。",
        });
        if let Some(why) = why {
            return self.tell(why, true);
        }
        let id = crate::engine::write_with_word(&of.text, &of.src, &of.dst, &word, &chosen);
        if id <= 0 {
            return self.tell("いまは書き直せません（モデルの準備が要ります）。", true);
        }
        self.search = Some((id, word, chosen));
        self.written = None;
        self.tell("書き直しています。数秒かかります…", false);
    }

    fn on_result(&mut self, id: i64, found: Option<(String, String)>, kept: bool, over: bool) {
        if self.search.as_ref().is_none_or(|s| s.0 != id) {
            return;
        }
        if let Some((text, back)) = found {
            if let Some((_, word, chosen)) = self.search.clone() {
                self.written = Some(Written {
                    text,
                    back,
                    kept,
                    word,
                    chosen,
                });
            }
            return;
        }
        self.search = None;
        match (&self.written, over) {
            (Some(w), _) if w.kept => self.tell("訳を確かめてから、入れ替えてください。", false),
            (Some(_), _) => self.tell(
                "注意：否定、お願い、数などの意味が、元の文と変わっているかもしれません。",
                true,
            ),
            (None, true) => self.tell(
                "この訳では書き直せませんでした。別の訳か、短い言葉で試してください。",
                true,
            ),
            (None, false) => self.tell(CUT, true),
        }
    }

    fn size(&self) -> (f32, f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let k = theme::scale(self.hwnd);
        (rc.right as f32 / k, rc.bottom as f32 / k, k)
    }

    /// The frames of the sentence and the boxes.
    fn frames(w: f32) -> [D2D_RECT_F; 3] {
        let wide = (w - 2.0 * PAD - 12.0) / 2.0;
        [
            theme::rect(PAD, SENTENCE, w - 2.0 * PAD, SENTENCE_HIGH),
            theme::rect(PAD, BOXES, wide, BOX),
            theme::rect(PAD + wide + 12.0, BOXES, wide, BOX),
        ]
    }

    fn place(&self) {
        let (w, h, k) = self.size();
        let put = |win: HWND, r: D2D_RECT_F| {
            let px = |v: f32| (v * k).round() as i32;
            let (x, y) = (px(r.left), px(r.top));
            unsafe {
                let _ = MoveWindow(win, x, y, px(r.right) - x, px(r.bottom) - y, true);
            }
        };
        for (win, r) in self.boxes.iter().zip(Self::frames(w)) {
            let (wide, high) = (r.right - r.left, r.bottom - r.top);
            let inner = theme::rect(r.left + 10.0, r.top + 7.0, wide - 20.0, high - 12.0);
            put(*win, inner);
        }
        let wide = |b: HWND, kind: Kind| theme::wants(kind, &super::get_text(b)).max(90.0);
        let main = wide(self.write, Kind::Main);
        put(self.write, theme::rect(PAD, WRITE, main, 38.0));
        put(
            self.keep,
            theme::rect(w - PAD - 48.0, WRITE + 4.0, 48.0, 30.0),
        );
        let take = wide(self.take, Kind::Main);
        put(self.take, theme::rect(PAD, h - FOOT + 6.0, take, 38.0));
        let close = wide(self.close, Kind::Soft);
        let at = theme::rect(w - PAD - close, h - FOOT + 6.0, close, 38.0);
        put(self.close, at);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn fonts(&mut self) {
        let k = theme::scale(self.hwnd);
        unsafe {
            let new = CreateFontW(
                -(16.0 * k) as i32,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Yu Gothic UI"),
            );
            for h in self.boxes {
                let (font, now) = (Some(WPARAM(new.0 as usize)), Some(LPARAM(1)));
                SendMessageW(h, WM_SETFONT, font, now);
            }
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
            self.font = new;
        }
    }

    fn paint(&self, dc: HDC) -> Result<()> {
        let c = colors();
        let (w, h, k) = self.size();
        let rc = RECT {
            right: (w * k).round() as i32,
            bottom: (h * k).round() as i32,
            ..Default::default()
        };
        theme::on_dc(dc, &rc, k, |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.bg)?;
            let small = Print::new(12.0, c.sub);
            let all = w - 2.0 * PAD;
            let top = "元の文（言葉をなぞると、下の欄に入ります）";
            p.one(top, PAD + 2.0, SENTENCE - 14.0, all, small)?;
            let frames = Self::frames(w);
            for (label, r) in LABELS.iter().zip(&frames[1..]) {
                let small = Print::new(12.0, c.sub);
                p.one(label, r.left + 2.0, r.top - 11.0, r.right - r.left, small)?;
            }
            for r in frames {
                p.card(r)?;
            }
            let wide = theme::text_width(KEEP, 13.0, false) + 2.0;
            let x = w - PAD - 58.0 - wide;
            p.one(KEEP, x, WRITE + 19.0, wide, Print::new(13.0, c.ink))?;
            let rgb = if self.wrong { c.warn } else { c.sub };
            p.one(&self.say, PAD + 2.0, SAY, all, Print::new(13.0, rgb))?;
            let card = theme::rect(PAD, RESULT, all, h - FOOT - 8.0 - RESULT);
            p.card(card)?;
            let (x, y, inner) = (PAD + 14.0, RESULT + 12.0, all - 28.0);
            let Some(t) = &self.written else {
                let hint = p.kit.format(13.0, false, false)?;
                let l = p.kit.lay("書き直した文が、ここに出ます", &hint, inner)?;
                return p.text(&l.0, x, y, c.hint);
            };
            let l = p
                .kit
                .lay(&t.text, &p.kit.format(18.0, true, false)?, inner)?;
            p.text(&l.0, x, y, c.ink)?;
            if !t.back.is_empty() {
                let back = format!("日本語に戻した目安：{}", t.back);
                let f = p.kit.format(13.0, false, false)?;
                let b = p.kit.lay(&back, &f, inner)?;
                p.text(&b.0, x, y + l.2 + 6.0, c.sub)?;
            }
            Ok(())
        })
    }
}

const CUT: &str = "話し声か、ほかの訳が入ったので、書き直すのをやめました。もう一度押せます。";

/// The window, when it is open.
pub fn window() -> Option<HWND> {
    with_view(|v| v.hwnd)
}

/// In the look of today.
pub fn dress() {
    let Some((h, boxes)) = with_view(|v| (v.hwnd, v.boxes)) else {
        return;
    };
    for b in boxes {
        super::dress_box(b);
    }
    theme::dress(h);
}

/// A result of the engine; those of other searches are left alone.
pub fn on_result(id: i64, found: Option<(String, String)>, kept: bool, over: bool) {
    with_view(|v| v.on_result(id, found, kept, over));
}

/// The engine was asked for something else, or to stop: no result will come.
pub fn cut() {
    with_view(|v| {
        if v.search.take().is_some() {
            v.tell(CUT, true);
        }
    });
}

pub fn show(owner: HWND, of: Asked) {
    // one that is open is of another sentence
    if let Some(h) = window() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    match create(owner, of) {
        Ok(h) => unsafe {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
            if let Some(b) = with_view(|v| v.boxes[1]) {
                let _ = SetFocus(Some(b));
            }
        },
        Err(e) => crate::settings::log(&format!("word window: {e}")),
    }
}

fn create(owner: HWND, of: Asked) -> Result<HWND> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        // a second registration does nothing
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("言葉を選び直す"),
            WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
            0,
            0,
            100,
            100,
            Some(owner),
            None,
            Some(hinst),
            None,
        )?;
        let button = |id: i32, t: &str, kind: Kind| {
            let look = Look {
                kind,
                icon: None,
                on_card: false,
            };
            theme::button(hwnd, id, t, look)
        };
        let field = |id: i32, style: i32, t: &str| {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("RICHEDIT50W"),
                &HSTRING::from(t),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style as u32),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(id as isize as *mut _)),
                Some(hinst),
                None,
            )
        };
        let read = ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | WS_VSCROLL.0 as i32;
        // in the order Tab goes through them
        let mut v = View {
            hwnd,
            boxes: [
                field(ID_SENTENCE, read, "")?,
                field(ID_WORD, ES_AUTOHSCROLL, "")?,
                field(ID_CHOSEN, ES_AUTOHSCROLL, "")?,
            ],
            write: button(ID_WRITE, "書き直す", Kind::Main),
            keep: button(ID_KEEP, KEEP, Kind::Switch(false)),
            keeps: false,
            take: button(ID_TAKE, "この文に替える", Kind::Main),
            close: button(ID_CLOSE, "閉じる", Kind::Soft),
            font: HFONT::default(),
            search: None,
            written: None,
            say: String::new(),
            wrong: false,
            of,
        };
        for h in v.boxes {
            // Devanagari and Japanese each in a font that has them
            let fonts = Some(LPARAM((IMF_AUTOFONT | IMF_DUALFONT | IMF_UIFONTS) as isize));
            SendMessageW(h, EM_SETLANGOPTIONS, None, fonts);
            SendMessageW(h, EM_EXLIMITTEXT, None, Some(LPARAM(400)));
        }
        v.fonts();
        super::set_text(v.boxes[0], &v.of.text);
        let mask = Some(LPARAM(ENM_SELCHANGE as isize));
        SendMessageW(v.boxes[0], EM_SETEVENTMASK, None, mask);
        v.tell("", false);
        VIEW.with(|x| *x.borrow_mut() = Some(v));
        fit(hwnd, owner, WIDTH, HEIGHT);
        with_view(|v| v.place());
        dress();
        Ok(hwnd)
    }
}

/// A part of the sentence was marked: it is the word.
fn marked() {
    let Some((from, to)) = with_view(|v| (v.boxes[0], v.boxes[1])) else {
        return;
    };
    let mut r = CHARRANGE::default();
    unsafe {
        SendMessageW(
            from,
            EM_EXGETSEL,
            None,
            Some(LPARAM(&mut r as *mut _ as isize)),
        );
        let n = usize::try_from(r.cpMax - r.cpMin).unwrap_or(0);
        if r.cpMin < 0 || n == 0 || n > 400 {
            return;
        }
        let mut buf = vec![0u16; n + 1];
        let at = Some(LPARAM(buf.as_mut_ptr() as isize));
        let got = SendMessageW(from, EM_GETSELTEXT, None, at).0;
        let got = usize::try_from(got).unwrap_or(0).min(n);
        let t = String::from_utf16_lossy(&buf[..got]);
        if !t.trim().is_empty() {
            super::set_text(to, t.trim());
        }
    }
}

/// The new sentence takes the place of the translation; the word goes into the table when that
/// is wanted.
fn take(hwnd: HWND) {
    let Some(Some((of, w, keeps))) =
        with_view(|v| v.written.take().map(|w| (v.of.clone(), w, v.keeps)))
    else {
        return;
    };
    let mut done = match super::with_app(|a| a.take_wording(of.key, &w.text)) {
        Some(true) => "書き直した文に入れ替えました",
        _ => "元の文がもう無いので、入れ替えられませんでした",
    }
    .to_string();
    if keeps {
        let row = table_row(&of.src, &of.dst, &w.word, &w.chosen);
        let cells = row.each_ref().map(String::as_str);
        let kept = Book::open(&words::dir(), words::TABLE)
            .map_err(|_| "用語集のファイルを読めませんでした".to_string())
            .and_then(|mut b| b.put(None, &cells));
        done += &match kept {
            Ok(_) if words::TABLE_ON.load(Ordering::SeqCst) => "。用語集にも残しました".into(),
            Ok(_) => "。用語集にも残しました（用語集はいま「切」です）".into(),
            Err(why) => format!("。用語集には残せませんでした：{why}"),
        };
        super::words::reopen();
        // it waits for a sentence being translated
        std::thread::spawn(crate::engine::load_words);
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    super::with_app(|a| {
        a.status(&done);
        if keeps {
            a.show_prefs();
        }
    });
}

fn command(hwnd: HWND, id: i32) {
    match id {
        // Enter in a box
        ID_WRITE => drop(with_view(|v| v.ask())),
        i if i == IDOK.0 => drop(with_view(|v| v.ask())),
        ID_KEEP => {
            with_view(|v| {
                v.keeps = !v.keeps;
                theme::change(v.keep, Kind::Switch(v.keeps), None, KEEP);
            });
        }
        ID_TAKE => take(hwnd),
        ID_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(Err(e)) = with_view(|v| v.paint(dc)) {
                    crate::settings::log(&format!("word window not drawn: {e}"));
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DRAWITEM => {
            theme::draw(unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) });
            LRESULT(1)
        }
        WM_NOTIFY => {
            let n = unsafe { &*(lp.0 as *const NMHDR) };
            if n.code == EN_SELCHANGE && n.idFrom == ID_SENTENCE as usize {
                marked();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let (id, code) = ((wp.0 & 0xFFFF) as i32, (wp.0 >> 16 & 0xFFFF) as u32);
            if id == IDCANCEL.0 {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            } else if code == BN_CLICKED {
                command(hwnd, id);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            with_view(|v| v.place());
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let owner = unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or(hwnd);
            with_view(|v| v.fonts());
            fit(hwnd, owner, WIDTH, HEIGHT);
            with_view(|v| v.place());
            LRESULT(0)
        }
        WM_DESTROY => {
            VIEW.with(|v| {
                if let Some(v) = v.try_borrow_mut().ok().and_then(|mut v| v.take()) {
                    if v.search.is_some() {
                        crate::engine::stop_alternatives();
                    }
                    unsafe {
                        let _ = DeleteObject(v.font.into());
                    }
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// A made-up sentence written again, to be looked at.
#[cfg(test)]
pub fn sample(owner: HWND, of: Asked) {
    show(owner, of);
    let mark = |a: i32, b: i32| {
        let from = with_view(|v| v.boxes[0]).unwrap();
        let r = CHARRANGE { cpMin: a, cpMax: b };
        unsafe {
            let r = Some(LPARAM(&r as *const _ as isize));
            SendMessageW(from, EM_EXSETSEL, None, r);
        }
        marked();
    };
    mark(0, 2);
    with_view(|v| {
        assert_eq!(typed(v.boxes[1]), "夕食");
        // the box is empty: nothing is asked
        v.ask();
        assert!(v.wrong && v.search.is_none());
        super::set_text(v.boxes[2], "बेलुकाको खाना");
        v.search = Some((9, "夕食".into(), "बेलुकाको खाना".into()));
        v.on_result(8, None, true, true);
        assert!(v.search.is_some());
        let new = "बेलुकाको खाना खाएपछि २ चक्की औषधि खुवाउनुहोस्।";
        let ja = "夕食の後に薬を2錠飲ませてください。";
        v.on_result(9, Some((new.into(), ja.into())), true, false);
        v.on_result(9, None, true, true);
        assert!(v.written.is_some() && v.search.is_none() && !v.wrong);
        v.keeps = true;
        theme::change(v.keep, Kind::Switch(true), None, KEEP);
    });
}
