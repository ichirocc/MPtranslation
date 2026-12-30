//! The window of the user's own words: a list, two boxes and three buttons. The files are
//! crate::words; the engine reads them again after every change.
use super::prefs::fit;
use super::theme::{self, colors, Kind, Look, Print};
use crate::words::{self, Book, Incoming, Row, Shared, LISTS};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MagiTranslatorWords");
const ID_WHICH: i32 = 401;
const ID_LIST: i32 = 402;
const ID_LEFT: i32 = 403;
const ID_RIGHT: i32 = 404;
const ID_ADD: i32 = 405;
const ID_CHANGE: i32 = 406;
const ID_REMOVE: i32 = 407;
const ID_TAKE: i32 = 408;
const ID_GIVE: i32 = 409;
/// the last two boxes of the word table, and its switch
const ID_THIRD: i32 = 410;
const ID_FOURTH: i32 = 411;
const ID_USE: i32 = 412;

const WIDTH: f32 = 620.0;
const HEIGHT: f32 = 620.0;
const PAD: f32 = 20.0;
const LIST_TOP: f32 = 118.0;
/// labels, one row of boxes, buttons and the line under the list
const FORM: f32 = 172.0;
/// a second row of boxes with its labels
const MORE: f32 = 62.0;
const ROW: f32 = 34.0;
const BOX: f32 = 36.0;
/// from the buttons to the bottom
const FORM_FOOT: f32 = FORM - 78.0;
const USE: &str = "用語集の訳を使う";

struct View {
    hwnd: HWND,
    which: usize,
    /// None: the file cannot be read, and is left alone
    book: Option<Book>,
    rows: Vec<Row>,
    /// the row chosen in the list
    chosen: Option<usize>,
    font: HFONT,
    menu: HWND,
    list: HWND,
    boxes: [HWND; 4],
    add: HWND,
    change: HWND,
    remove: HWND,
    /// from and to a file of the Android app
    take: HWND,
    give: HWND,
    /// whether the word table is used
    used: HWND,
    say: String,
    /// the line says what is wrong
    wrong: bool,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

impl View {
    fn open(&mut self, which: usize) {
        self.which = which;
        (self.say, self.wrong) = (String::new(), false);
        self.book = match Book::open(&words::dir(), which) {
            Ok(b) => Some(b),
            Err(e) => {
                crate::settings::log(&format!("{} not read: {e}", LISTS[which].file));
                (self.say, self.wrong) = ("この一覧のファイルを読めませんでした".into(), true);
                None
            }
        };
        theme::change(self.menu, Kind::Menu, None, LISTS[which].title);
        self.switch();
        self.fill(None);
        self.empty_boxes();
        self.place();
    }

    /// The switch as the setting is.
    fn switch(&self) {
        let on = words::TABLE_ON.load(Ordering::SeqCst);
        let t = format!("{USE}：{}", if on { "入" } else { "切" });
        theme::change(self.used, Kind::Switch(on), None, &t);
    }

    /// The rows as they are now, the one in `line` chosen.
    fn fill(&mut self, line: Option<usize>) {
        self.rows = self.book.as_ref().map(Book::rows).unwrap_or_default();
        self.chosen = line.and_then(|l| self.rows.iter().position(|r| r.line == l));
        let send = |m: u32, w: usize, l: isize| unsafe {
            SendMessageW(self.list, m, Some(WPARAM(w)), Some(LPARAM(l)));
        };
        send(WM_SETREDRAW, 0, 0);
        send(LB_RESETCONTENT, 0, 0);
        for r in &self.rows {
            // the text is drawn below; a screen reader reads this
            let (left, right) = r.sides();
            let t = super::wide(&format!("{left}\t{right}"));
            send(LB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        if let Some(i) = self.chosen {
            send(LB_SETCURSEL, i, 0);
        }
        send(WM_SETREDRAW, 1, 0);
        if self.say.is_empty() {
            self.say = match self.rows.len() {
                0 => "まだありません。下に入れて「足す」を押してください".into(),
                n => format!("{n}件"),
            };
        }
        self.enable();
        unsafe {
            let _ = InvalidateRect(Some(self.list), None, true);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn enable(&self) {
        let (any, one) = (self.book.is_some(), self.chosen.is_some());
        let share = self.book.as_ref().is_some_and(Book::can_share) && !self.rows.is_empty();
        for (h, on) in [
            (self.add, any),
            (self.change, one),
            (self.remove, one),
            (self.give, share),
        ] {
            unsafe {
                let _ = EnableWindow(h, on);
            }
        }
    }

    fn empty_boxes(&self) {
        for b in self.boxes {
            super::set_text(b, "");
        }
    }

    fn choose(&mut self) {
        let i = unsafe { SendMessageW(self.list, LB_GETCURSEL, None, None) }.0;
        self.chosen = usize::try_from(i).ok().filter(|&i| i < self.rows.len());
        if let Some(r) = self.chosen.map(|i| &self.rows[i]) {
            for (b, t) in self.boxes.iter().zip(&r.cells) {
                super::set_text(*b, t);
            }
        }
        self.enable();
    }

    /// Adds the words in the boxes, or puts them into the chosen row.
    fn put(&mut self, change: bool) {
        let at = self.chosen.map(|i| self.rows[i].line).filter(|_| change);
        if change && at.is_none() {
            return;
        }
        let cells = self.boxes.map(super::get_text);
        let cells = cells.each_ref().map(String::as_str);
        let Some(b) = &mut self.book else { return };
        match b.put(at, &cells) {
            Ok(line) => {
                let done = if change {
                    "直しました"
                } else {
                    "足しました"
                };
                self.changed(done, change.then_some(line));
                if !change {
                    self.empty_boxes();
                    let last = self.rows.len().saturating_sub(1);
                    unsafe {
                        let to = Some(WPARAM(last));
                        SendMessageW(self.list, LB_SETTOPINDEX, to, None);
                    }
                }
            }
            Err(why) => self.refuse(why),
        }
    }

    fn remove(&mut self) {
        let Some(line) = self.chosen.map(|i| self.rows[i].line) else {
            return;
        };
        let Some(b) = &mut self.book else { return };
        // its words stay in the boxes: 足す takes it back
        match b.remove(line) {
            Ok(()) => self.changed("消しました", None),
            Err(why) => self.refuse(why),
        }
    }

    fn changed(&mut self, done: &str, line: Option<usize>) {
        (self.say, self.wrong) = (format!("{done}。次の文から使います"), false);
        self.fill(line);
        // it waits for a sentence being translated
        std::thread::spawn(crate::engine::load_words);
    }

    fn merge(&mut self, new: &Incoming, replace: bool) {
        let Some(b) = &mut self.book else { return };
        match b.merge(new, replace) {
            Ok(m) => self.changed(&m.say(), None),
            Err(why) => self.refuse(why),
        }
    }

    fn refuse(&mut self, why: String) {
        self.tell(why, true);
    }

    fn tell(&mut self, t: String, wrong: bool) {
        (self.say, self.wrong) = (t, wrong);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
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

    /// The boxes with their frames, in DIPs.
    fn boxes(&self, w: f32, h: f32) -> Vec<(HWND, &'static str, D2D_RECT_F)> {
        let y = h - self.form() + 26.0;
        let cells = LISTS[self.which].cells;
        let all = w - 2.0 * PAD;
        let wide = if cells.len() > 1 {
            (all - 12.0) / 2.0
        } else {
            all
        };
        let one = |(i, &label): (usize, &&'static str)| {
            let x = PAD + (i % 2) as f32 * (wide + 12.0);
            let at = theme::rect(x, y + (i / 2) as f32 * MORE, wide, BOX);
            (self.boxes[i], label, at)
        };
        cells.iter().enumerate().map(one).collect()
    }

    /// The height of what is under the list.
    fn form(&self) -> f32 {
        let more = LISTS[self.which].cells.len() > 2;
        FORM + if more { MORE } else { 0.0 }
    }

    fn place(&self) {
        let (w, h, k) = self.size();
        let put = |win: HWND, r: D2D_RECT_F| {
            let px = |v: f32| (v * k).round() as i32;
            let (x, y) = (px(r.left), px(r.top));
            theme::put(win, x, y, px(r.right) - x, px(r.bottom) - y);
        };
        let which = theme::wants(Kind::Menu, LISTS[self.which].title);
        put(self.menu, theme::rect(PAD, 16.0, which, 34.0));
        let mut right = w - PAD;
        for b in [self.give, self.take] {
            let wide = theme::wants(Kind::Soft, &super::get_text(b));
            put(b, theme::rect(right - wide, 16.0, wide, 34.0));
            right -= wide + 8.0;
        }
        let list = theme::rect(
            PAD + 4.0,
            LIST_TOP + 4.0,
            w - 2.0 * PAD - 8.0,
            h - self.form() - LIST_TOP - 8.0,
        );
        put(self.list, list);
        let boxes = self.boxes(w, h);
        for (win, _, r) in &boxes {
            let inner = theme::rect(
                r.left + 10.0,
                r.top + 7.0,
                r.right - r.left - 20.0,
                BOX - 12.0,
            );
            put(*win, inner);
        }
        let y = h - FORM_FOOT + 4.0;
        put(self.used, theme::rect(w - PAD - 48.0, y, 48.0, 30.0));
        let mut x = PAD;
        for b in [self.add, self.change, self.remove] {
            let kind = if b == self.add {
                Kind::Main
            } else {
                Kind::Soft
            };
            let wide = theme::wants(kind, &super::get_text(b)).max(76.0);
            put(b, theme::rect(x, h - FORM_FOOT, wide, 38.0));
            x += wide + 10.0;
        }
        unsafe {
            let see = |yes: bool| if yes { SW_SHOW } else { SW_HIDE };
            for (i, b) in self.boxes.iter().enumerate() {
                let _ = ShowWindow(*b, see(i < boxes.len()));
            }
            let _ = ShowWindow(self.used, see(self.which == words::TABLE));
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    /// The letters of the boxes and the height of a row, for this screen.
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
            let high = Some(LPARAM((ROW * k) as isize));
            SendMessageW(self.list, LB_SETITEMHEIGHT, Some(WPARAM(0)), high);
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
        let boxes = self.boxes(w, h);
        theme::on_dc(dc, &rc, k, |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.bg)?;
            let small = p.kit.format(12.0, false, false)?;
            let hint = p
                .kit
                .lay(LISTS[self.which].hint, &small, w - 2.0 * PAD - 16.0)?;
            p.text(&hint.0, PAD + 8.0, 62.0, c.sub)?;
            let high = h - self.form() - LIST_TOP;
            p.card(theme::rect(PAD, LIST_TOP, w - 2.0 * PAD, high))?;
            for (_, label, r) in &boxes {
                let print = Print::new(12.0, c.sub);
                p.one(label, r.left + 2.0, r.top - 11.0, r.right - r.left, print)?;
                p.card(*r)?;
            }
            if self.which == words::TABLE {
                let wide = theme::text_width(USE, 13.0, false) + 2.0;
                let (x, y) = (w - PAD - 58.0 - wide, h - FORM_FOOT + 19.0);
                p.one(USE, x, y, wide, Print::new(13.0, c.ink))?;
            }
            let rgb = if self.wrong { c.warn } else { c.sub };
            let y = h - 28.0;
            p.one(
                &self.say,
                PAD + 2.0,
                y,
                w - 2.0 * PAD,
                Print::new(13.0, rgb),
            )
        })
    }
}

/// One row, from the list's own text: the window may be at work on the list just now.
fn draw_row(d: &DRAWITEMSTRUCT) {
    if d.itemID == u32::MAX {
        return;
    }
    let at = Some(WPARAM(d.itemID as usize));
    let text = unsafe {
        let n = SendMessageW(d.hwndItem, LB_GETTEXTLEN, at, None).0;
        let mut buf = vec![0u16; usize::try_from(n).unwrap_or(0) + 1];
        let to = Some(LPARAM(buf.as_mut_ptr() as isize));
        let got = SendMessageW(d.hwndItem, LB_GETTEXT, at, to).0;
        String::from_utf16_lossy(&buf[..usize::try_from(got).unwrap_or(0).min(buf.len())])
    };
    let state = |s: windows::Win32::UI::Controls::ODS_FLAGS| d.itemState.0 & s.0 != 0;
    let c = colors();
    let r = theme::on_dc(d.hDC, &d.rcItem, theme::scale(d.hwndItem), |p, w, h| {
        p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.card)?;
        if state(ODS_SELECTED) {
            p.fill(theme::rect(2.0, 1.0, w - 4.0, h - 2.0), 7.0, c.tint)?;
        }
        if state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT) {
            p.ring(theme::rect(2.0, 1.0, w - 4.0, h - 2.0), 7.0, c.accent)?;
        }
        let (left, right) = text.split_once('\t').unwrap_or((&text, ""));
        let print = Print::new(15.0, c.ink);
        if right.is_empty() {
            return p.one(left, 12.0, h / 2.0, w - 24.0, print);
        }
        p.one(left, 12.0, h / 2.0, w / 2.0 - 24.0, print)?;
        p.one(right, w / 2.0, h / 2.0, w / 2.0 - 12.0, print)
    });
    if let Err(e) = r {
        crate::settings::log(&format!("words not drawn: {e}"));
    }
}

/// The window, when it is open.
pub fn window() -> Option<HWND> {
    with_view(|v| v.hwnd)
}

/// The lists were changed from outside (deleted).
pub fn reopen() {
    with_view(|v| v.open(v.which));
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

pub fn show(owner: HWND) {
    let hwnd = window().or_else(|| {
        create(owner)
            .map_err(|e| crate::settings::log(&format!("words window: {e}")))
            .ok()
    });
    if let Some(h) = hwnd {
        unsafe {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
        }
    }
}

fn create(owner: HWND) -> Result<HWND> {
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
            w!("言葉"),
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
        let child = |class: PCWSTR, id: i32, style: i32| {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                None,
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
        let list = LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT;
        // in the order Tab goes through them
        let mut v = View {
            hwnd,
            which: words::NAMES,
            book: None,
            rows: Vec::new(),
            chosen: None,
            font: HFONT::default(),
            menu: button(ID_WHICH, LISTS[words::NAMES].title, Kind::Menu),
            list: child(w!("LISTBOX"), ID_LIST, list | WS_VSCROLL.0 as i32)?,
            boxes: [
                child(w!("RICHEDIT50W"), ID_LEFT, ES_AUTOHSCROLL)?,
                child(w!("RICHEDIT50W"), ID_RIGHT, ES_AUTOHSCROLL)?,
                child(w!("RICHEDIT50W"), ID_THIRD, ES_AUTOHSCROLL)?,
                child(w!("RICHEDIT50W"), ID_FOURTH, ES_AUTOHSCROLL)?,
            ],
            add: button(ID_ADD, "足す", Kind::Main),
            change: button(ID_CHANGE, "直す", Kind::Soft),
            remove: button(ID_REMOVE, "消す", Kind::Soft),
            take: button(ID_TAKE, "取り込む", Kind::Soft),
            give: button(ID_GIVE, "書き出す", Kind::Soft),
            used: button(ID_USE, USE, Kind::Switch(true)),
            say: String::new(),
            wrong: false,
        };
        for h in v.boxes {
            // Devanagari and Japanese each in a font that has them
            let fonts = Some(LPARAM((IMF_AUTOFONT | IMF_DUALFONT | IMF_UIFONTS) as isize));
            SendMessageW(h, EM_SETLANGOPTIONS, None, fonts);
            SendMessageW(h, EM_EXLIMITTEXT, None, Some(LPARAM(400)));
        }
        v.fonts();
        VIEW.with(|x| *x.borrow_mut() = Some(v));
        fit(hwnd, owner, WIDTH, HEIGHT);
        with_view(|v| v.open(words::NAMES));
        dress();
        Ok(hwnd)
    }
}

/// Adds the words of a file from the Android app, or uses what a model has learned.
fn take(hwnd: HWND) {
    let (kind, files) = (w!("スマホ版の辞書と学習データ"), w!("*.tsv;*.txt;*.gguf"));
    let Some(path) = super::pick_file(hwnd, kind, files) else {
        return;
    };
    if let Some(key) = crate::care::read_key(std::path::Path::new(&path)) {
        super::with_app(|a| a.take_care_key(&key));
        with_view(|v| v.tell("鍵のファイルです。結果は設定に出ます".into(), false));
        return;
    }
    let new = match words::read_shared(std::path::Path::new(&path)) {
        Ok(Shared::Words(new)) => new,
        Ok(Shared::Learned) => {
            // the same as choosing it in the settings
            let ready = super::with_app(|a| {
                let ready = a.engine_ready && !a.initializing && !a.lora_busy;
                a.start_lora(path);
                ready
            });
            let t = if ready == Some(true) {
                "学習データを読み込みます。結果は設定に出ます。ファイルは動かさないでください"
            } else {
                "いまは読み込めません。モデルの準備ができてから、もう一度選んでください"
            };
            with_view(|v| v.tell(t.into(), ready != Some(true)));
            return;
        }
        Err(why) => {
            with_view(|v| v.tell(why, true));
            return;
        }
    };
    let clashes = with_view(|v| {
        v.open(new.list);
        v.book.as_ref().map(|b| b.clashes(&new))
    });
    // the file of the list cannot be read: the line under it says so
    let Some(Some(n)) = clashes else { return };
    let mut replace = false;
    if n > 0 {
        let t = format!(
            "同じ言葉で、中身のちがう行が{n}件あります。取り込む方に置きかえますか？\n\n\
             「いいえ」を押すと、今の行を残して、ほかの行だけを足します。"
        );
        match super::message_box(hwnd, &t, MB_YESNOCANCEL | MB_ICONQUESTION) {
            IDYES => replace = true,
            IDNO => {}
            _ => return,
        }
    }
    with_view(|v| v.merge(&new, replace));
}

/// Writes the list to a file for the Android app.
fn give(hwnd: HWND) {
    let list = with_view(|v| Some((v.book.as_ref()?.shared()?, LISTS[v.which].file)));
    let Some(Some((text, file))) = list else {
        return;
    };
    let (kind, files, ending) = if file.ends_with(".txt") {
        (w!("辞書ファイル (*.txt)"), w!("*.txt"), w!("txt"))
    } else {
        (w!("辞書ファイル (*.tsv)"), w!("*.tsv"), w!("tsv"))
    };
    let name = HSTRING::from(file);
    let to = super::picture::save_as(hwnd, (kind, files), ending, PCWSTR(name.as_ptr()));
    let Some(to) = to else { return };
    let (t, wrong) = match std::fs::write(&to, text) {
        Ok(()) => (
            "書き出しました。スマホ版の「辞書ファイルを読み込む」で選べます",
            false,
        ),
        Err(e) => {
            crate::settings::log(&format!("words not written out: {e}"));
            ("書き出せませんでした", true)
        }
    };
    with_view(|v| v.tell(t.into(), wrong));
}

fn command(hwnd: HWND, id: i32) {
    match id {
        ID_WHICH => {
            let Some((button, now)) = with_view(|v| (v.menu, v.which)) else {
                return;
            };
            let row = |(i, l): (usize, &words::List)| (l.title.to_string(), i == now);
            let names: Vec<_> = LISTS.iter().enumerate().map(row).collect();
            if let Some((_, i)) = super::menu_under(hwnd, button, &[&names]) {
                with_view(|v| v.open(i));
            }
        }
        ID_ADD => drop(with_view(|v| v.put(false))),
        ID_CHANGE => drop(with_view(|v| v.put(true))),
        ID_REMOVE => drop(with_view(|v| v.remove())),
        ID_TAKE => take(hwnd),
        ID_GIVE => give(hwnd),
        ID_USE => {
            let on = !words::TABLE_ON.load(Ordering::SeqCst);
            super::with_app(|a| a.set_word_table(on));
            with_view(|v| v.switch());
            return;
        }
        // Enter in a box
        i if i == IDOK.0 => drop(with_view(|v| v.put(v.chosen.is_some()))),
        _ => return,
    }
    if id != ID_WHICH {
        // the button may be off now: the keyboard goes on in the box
        if let Some(h) = with_view(|v| v.boxes[0]) {
            unsafe {
                let _ = SetFocus(Some(h));
            }
        }
        super::with_app(|a| a.show_prefs());
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(Err(e)) = with_view(|v| v.paint(dc)) {
                    crate::settings::log(&format!("words not drawn: {e}"));
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DRAWITEM => {
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            if d.CtlID == ID_LIST as u32 {
                draw_row(d);
            } else {
                theme::draw(d);
            }
            LRESULT(1)
        }
        WM_CTLCOLORLISTBOX => unsafe {
            SetDCBrushColor(HDC(wp.0 as *mut _), theme::gdi(colors().card));
            LRESULT(GetStockObject(DC_BRUSH).0 as isize)
        },
        WM_COMMAND => {
            let (id, code) = ((wp.0 & 0xFFFF) as i32, (wp.0 >> 16 & 0xFFFF) as u32);
            if id == IDCANCEL.0 {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            } else if id == ID_LIST {
                if code == LBN_SELCHANGE {
                    with_view(|v| v.choose());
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

/// Fills the window with made-up words, to be looked at.
#[cfg(test)]
pub fn sample() {
    with_view(|v| {
        let dir = std::env::temp_dir().join(format!("magi_words_look_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        v.open(2);
        let mut b = Book::open(&dir, 2).unwrap();
        for (l, r) in [
            ("ナースコール", "नर्स कल"),
            ("車椅子", "ह्वीलचेयर"),
            ("申し送り", "जिम्मा हस्तान्तरण"),
        ] {
            b.put(None, &[l, r]).unwrap();
        }
        assert!(b.put(None, &["車椅子", "कुर्सी"]).is_err());
        v.book = Some(b);
        v.say.clear();
        v.fill(Some(1));
        assert_eq!(v.chosen, Some(1));
        v.choose();
        assert_eq!(super::get_text(v.boxes[0]), "車椅子");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// The same with the word table.
#[cfg(test)]
pub fn sample_table() {
    with_view(|v| {
        let dir = std::env::temp_dir().join(format!("magi_table_look_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        v.open(words::TABLE);
        let mut b = Book::open(&dir, words::TABLE).unwrap();
        for row in [
            ["朝の会", "あさのかい", "बिहानको भेला", "họp sáng"],
            [
                "ひだまりの間",
                "ひだまりのま",
                "हिदामारी कोठा",
                "phòng Hidamari",
            ],
            ["家族会", "", "", "buổi họp gia đình"],
        ] {
            b.put(None, &row).unwrap();
        }
        v.book = Some(b);
        v.say.clear();
        v.fill(Some(1));
        v.choose();
        assert_eq!(super::get_text(v.boxes[3]), "họp sáng");
        let _ = std::fs::remove_dir_all(&dir);
    });
}
