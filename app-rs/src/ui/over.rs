//! Translating over other programs: a key takes the text chosen there (by the program's own
//! Ctrl+C, after which the clipboard is as it was) and a small window beside the mouse shows
//! the translation. The other program keeps the keyboard. Off until it is switched on.
use super::theme::{self, icon, Kind, Look, Print};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The keys to choose from.
pub const KEYS: [(&str, HOT_KEY_MODIFIERS, VIRTUAL_KEY); 3] = [
    ("Ctrl+Alt+T", HOT_KEY_MODIFIERS(3), VK_T),
    ("Ctrl+Alt+Y", HOT_KEY_MODIFIERS(3), VK_Y),
    ("Ctrl+Shift+F9", HOT_KEY_MODIFIERS(6), VK_F9),
];

const NOT_READ: &str = "選んだ文を読めませんでした。文を選んでから、もう一度キーを押してください。選べないソフトでは、「切り取って訳す」を使ってください。";
const CONSOLE: &str =
    "この窓では、キーで文を取り出せません（動いている作業を止めるおそれがあるため）。文をコピーして、「貼ってすぐ訳す」を使ってください。";

// ---------------- the text chosen in the other program

/// The formats of the clipboard and what they hold.
type Kept = Vec<(u32, Vec<u8>)>;

struct Grab {
    front: HWND,
    since: Instant,
    /// the clipboard as it was, once Ctrl+C is sent, and its number then
    before: Option<(Kept, u32)>,
    /// the clipboard's number at the last look: a program may write it in several steps
    last: u32,
}

thread_local! {
    static GRAB: RefCell<Option<Grab>> = const { RefCell::new(None) };
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

/// The key was pressed. True when there is something to wait for: `tick` has to be called
/// every few hundredths of a second then.
pub fn begin() -> bool {
    if GRAB.with(|g| g.borrow().is_some()) {
        return false;
    }
    let front = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    if front.is_invalid() || pid == std::process::id() {
        return false;
    }
    // there Ctrl+C stops what is running
    let class = class_of(front);
    if [
        "ConsoleWindowClass",
        "CASCADIA_HOSTING_WINDOW_CLASS",
        "mintty",
    ]
    .contains(&&*class)
    {
        say(CONSOLE);
        return false;
    }
    let g = Grab {
        front,
        since: Instant::now(),
        before: None,
        last: 0,
    };
    GRAB.with(|x| *x.borrow_mut() = Some(g));
    true
}

pub enum Step {
    Wait,
    /// given up, or the user went elsewhere
    Over,
    Text(String),
}

pub fn tick(owner: HWND) -> Step {
    let Some(mut g) = GRAB.with(|g| g.borrow_mut().take()) else {
        return Step::Over;
    };
    let front = unsafe { GetForegroundWindow() } == g.front;
    let number = unsafe { GetClipboardSequenceNumber() };
    let late = |s: u64| g.since.elapsed() > Duration::from_millis(s);
    match &g.before {
        // the keys that were pressed would make another command of Ctrl+C
        None if any_down() => {
            if late(3000) {
                return Step::Over;
            }
        }
        None if !front => return Step::Over,
        None => {
            let Some(kept) = keep(owner) else {
                say("ほかのソフトがクリップボードを使っています。もう一度キーを押してください。");
                return Step::Over;
            };
            let number = unsafe { GetClipboardSequenceNumber() };
            g.before = Some((kept, number));
            g.last = number;
            g.since = Instant::now();
            with_control(VK_C);
        }
        Some((kept, before)) if number != *before => {
            if number == g.last {
                let t = super::get_clipboard(owner).unwrap_or_default();
                put_back(owner, kept);
                if t.trim().is_empty() {
                    say(NOT_READ);
                    return Step::Over;
                }
                return Step::Text(t);
            }
            g.last = number;
        }
        Some(_) if late(1200) => {
            say(NOT_READ);
            return Step::Over;
        }
        Some(_) => {}
    }
    GRAB.with(|x| *x.borrow_mut() = Some(g));
    Step::Wait
}

fn any_down() -> bool {
    let held = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    let own = KEYS.iter().map(|k| k.2);
    held.into_iter()
        .chain(own)
        .any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}

/// Ctrl and a key, to the window in front.
fn with_control(letter: VIRTUAL_KEY) {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    };
    let all = [
        key(VK_CONTROL, false),
        key(letter, false),
        key(letter, true),
        key(VK_CONTROL, true),
    ];
    unsafe {
        SendInput(&all, std::mem::size_of::<INPUT>() as i32);
    }
}

fn open_clipboard(owner: HWND) -> bool {
    for _ in 0..8 {
        if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// All of the clipboard that is plain memory; what Windows makes of it by itself, or what
/// belongs to a program that is running, is left out.
fn keep(owner: HWND) -> Option<Kept> {
    const MOST: usize = 128 << 20;
    if !open_clipboard(owner) {
        return None;
    }
    let mut out: Kept = Vec::new();
    unsafe {
        let own = [w!("DataObject"), w!("Ole Private Data")].map(|n| RegisterClipboardFormatW(n));
        let mut f = EnumClipboardFormats(0);
        while f != 0 {
            // bitmaps, palettes and metafiles are handles of GDI; a DIB stands beside them
            let gdi = matches!(f, 2 | 3 | 9 | 14 | 0x80..=0x8E | 0x200..=0x3FF);
            if !gdi && !own.contains(&f) {
                if let Ok(h) = GetClipboardData(f) {
                    let h = HGLOBAL(h.0);
                    let n = GlobalSize(h);
                    let p = if n > 0 {
                        GlobalLock(h)
                    } else {
                        std::ptr::null_mut()
                    };
                    let all: usize = out.iter().map(|o| o.1.len()).sum();
                    if !p.is_null() {
                        if all + n <= MOST {
                            let d = std::slice::from_raw_parts(p as *const u8, n);
                            out.push((f, d.to_vec()));
                        }
                        let _ = GlobalUnlock(h);
                    }
                }
            }
            f = EnumClipboardFormats(f);
        }
        let _ = CloseClipboard();
    }
    Some(out)
}

fn put_back(owner: HWND, kept: &[(u32, Vec<u8>)]) {
    if !open_clipboard(owner) {
        return;
    }
    unsafe {
        let _ = EmptyClipboard();
        // it was there before: not once more in the clipboard's history
        let hush = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let hush = (hush, vec![0u8; 4]);
        for (f, d) in kept.iter().chain(std::iter::once(&hush)) {
            let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, d.len()) else {
                continue;
            };
            let p = GlobalLock(h) as *mut u8;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
                let _ = GlobalUnlock(h);
            }
            // the clipboard owns the memory only when this succeeds
            if p.is_null() || SetClipboardData(*f, Some(HANDLE(h.0))).is_err() {
                let _ = GlobalFree(Some(h));
            }
        }
        let _ = CloseClipboard();
    }
}

// ---------------- the small window

const CLASS: PCWSTR = w!("MagiTranslatorOver");
const ID_COPY: i32 = 401;
const ID_OPEN: i32 = 402;
const ID_OTHER: i32 = 403;
const WIDE: f32 = 470.0;
const PAD: f32 = 20.0;
const FOOT: f32 = 48.0;

#[derive(Default, PartialEq, Clone)]
pub struct Shown {
    pub original: String,
    pub text: String,
    pub note: String,
    /// all of it is there
    pub done: bool,
    /// other wordings can be looked for
    pub other: bool,
}

struct View {
    hwnd: HWND,
    /// copy, other wordings, open, close
    buttons: [HWND; 4],
    /// the bubble it follows; none for a mere word to the user
    key: Option<u64>,
    shown: Shown,
    /// size of the letters of the translation
    size: f32,
    /// where the mouse was
    at: POINT,
    scroll: f32,
    /// all the text, and the part of it that has room
    high: f32,
    room: f32,
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn key() -> Option<u64> {
    with_view(|v| v.key).flatten()
}

#[cfg(test)]
pub fn window() -> Option<HWND> {
    with_view(|v| v.hwnd)
}

pub fn close() {
    if let Some(v) = VIEW.with(|v| v.try_borrow_mut().ok()?.take()) {
        unsafe {
            let _ = DestroyWindow(v.hwnd);
        }
    }
}

/// A word to the user where the text was chosen.
pub fn say(t: &str) {
    let shown = Shown {
        note: t.into(),
        done: true,
        ..Default::default()
    };
    show(None, shown, 20.0);
}

/// Follows a bubble of the conversation; `update` brings its text.
pub fn show(key: Option<u64>, shown: Shown, size: f32) {
    if with_view(|_| ()).is_none() {
        if let Err(e) = create() {
            crate::settings::log(&format!("small window: {e}"));
            return;
        }
    }
    with_view(|v| {
        (v.key, v.shown, v.size, v.scroll) = (key, shown, size, 0.0);
        unsafe {
            let _ = GetCursorPos(&mut v.at);
        }
        v.place();
    });
}

pub fn update(shown: Shown) {
    with_view(|v| {
        if v.shown != shown {
            v.shown = shown;
            v.place();
        }
    });
}

impl View {
    /// The pieces from top to bottom: text, its size, colour, and the space after it.
    fn pieces(&self) -> Vec<(&str, f32, bool, u32, f32)> {
        let c = theme::colors();
        let s = &self.shown;
        let ink = if s.done { c.ink } else { c.hint };
        let all = [
            (&*s.original, 13.0, false, c.sub, 8.0),
            (&*s.text, self.size, s.done, ink, 8.0),
            (
                &*s.note,
                13.0,
                false,
                if s.done { c.warn } else { c.sub },
                8.0,
            ),
        ];
        all.into_iter().filter(|p| !p.0.is_empty()).collect()
    }

    /// As high as its text, beside the place of the mouse and all on the screen.
    fn place(&mut self) {
        unsafe {
            let mut m = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let on = MonitorFromPoint(self.at, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(on, &mut m);
            let a = m.rcWork;
            // first there, so that it has the scale of that screen
            let how = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER;
            let _ = SetWindowPos(self.hwnd, None, self.at.x, self.at.y, 0, 0, how);
            let k = theme::scale(self.hwnd);
            let wide = WIDE.min((a.right - a.left) as f32 / k - 16.0);
            let high = theme::kit(|kit| {
                let mut h = 0.0;
                for (t, size, bold, _, after) in self.pieces() {
                    h += kit
                        .lay(t, &kit.format(size, bold, false)?, wide - 2.0 * PAD)?
                        .2
                        + after;
                }
                Ok(h)
            });
            self.high = high.unwrap_or(120.0);
            let most = (a.bottom - a.top) as f32 / k * 0.6 - PAD - FOOT;
            self.room = self.high.min(most);
            self.scroll = self.scroll.clamp(0.0, self.high - self.room);
            let (w, h) = ((wide * k) as i32, ((PAD + self.room + FOOT) * k) as i32);
            let gap = (24.0 * k) as i32;
            let below = self.at.y + gap;
            let y = if below + h <= a.bottom {
                below
            } else {
                self.at.y - gap - h
            };
            let x = (self.at.x - 2 * gap).clamp(a.left, (a.right - w).max(a.left));
            let y = y.clamp(a.top, (a.bottom - h).max(a.top));
            let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, how);
            let [copy, other, open, hide] = self.buttons;
            let followed = self.key.is_some();
            let there = followed && self.shown.done && !self.shown.text.is_empty();
            super::show_if(copy, there);
            // a long text has no room for it beside the word about the wheel
            let others = there && self.shown.other && self.high <= self.room + 1.0;
            super::show_if(other, others);
            super::show_if(open, followed);
            let px = |v: f32| (v * k).round() as i32;
            let mv = |b: HWND, x: f32| {
                let own = theme::wants(Kind::Quiet, &super::get_text(b));
                let top = PAD + self.room + 4.0;
                let _ = MoveWindow(b, px(x), px(top), px(own), px(34.0), true);
                own
            };
            let mut x = PAD - 8.0;
            if there {
                x += mv(copy, x);
            }
            if others {
                x += mv(other, x);
            }
            if followed {
                mv(open, x);
            }
            let own = theme::wants(Kind::Quiet, &super::get_text(hide));
            mv(hide, wide - PAD + 8.0 - own);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn paint(&self, dc: HDC) -> Result<()> {
        let c = theme::colors();
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        theme::on_dc(dc, &rc, theme::scale(self.hwnd), |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.line)?;
            p.fill(theme::rect(1.0, 1.0, w - 2.0, h - 2.0), 0.0, c.card)?;
            let room = theme::rect(0.0, PAD - 4.0, w, self.room + 4.0);
            unsafe {
                p.rt.PushAxisAlignedClip(&room, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
            let drawn = (|| -> Result<()> {
                let mut y = PAD - self.scroll;
                for (t, size, bold, rgb, after) in self.pieces() {
                    let f = p.kit.format(size, bold, false)?;
                    let (l, _, high) = p.kit.lay(t, &f, w - 2.0 * PAD)?;
                    p.text(&l, PAD, y, rgb)?;
                    y += high + after;
                }
                Ok(())
            })();
            unsafe { p.rt.PopAxisAlignedClip() };
            drawn?;
            if self.high > self.room + 1.0 {
                // how far it is, like a scroll bar
                let part = self.room / self.high;
                let at = PAD + self.scroll * part;
                let bar = theme::rect(w - 9.0, at, 4.0, self.room * part);
                p.fill(bar, 2.0, c.hint)?;
                let t = Print::new(12.0, c.sub);
                p.one("ホイールで続き", w - 190.0, h - FOOT + 21.0, 90.0, t)?;
            }
            Ok(())
        })
    }
}

fn create() -> Result<()> {
    use windows::Win32::Graphics::Dwm::*;
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        // a second registration does nothing
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            w!("訳"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(hinst),
            None,
        )?;
        // Windows 11; before it nothing happens
        let round = DWMWCP_ROUND;
        let at = &round as *const _ as _;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, at, 4);
        let btn = |id: i32, t: &str, sign: char| {
            let look = Look {
                kind: Kind::Quiet,
                icon: Some(sign),
                on_card: true,
            };
            theme::button(hwnd, id, t, look)
        };
        let view = View {
            hwnd,
            buttons: [
                btn(ID_COPY, "訳をコピー", icon::COPY),
                btn(ID_OTHER, "ほかの言い方", icon::OTHER),
                btn(ID_OPEN, "大きい窓で開く", icon::LARGE),
                btn(IDCANCEL.0, "閉じる", icon::CLOSE),
            ],
            key: None,
            shown: Shown::default(),
            size: 20.0,
            at: POINT::default(),
            scroll: 0.0,
            high: 0.0,
            room: 0.0,
        };
        VIEW.with(|v| *v.borrow_mut() = Some(view));
        Ok(())
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(Err(e)) = with_view(|v| v.paint(dc)) {
                    crate::settings::log(&format!("small window not drawn: {e}"));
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
        // the other program keeps the keyboard
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // taken anywhere, it can be moved out of the way
        WM_NCHITTEST => LRESULT(HTCAPTION as isize),
        WM_MOUSEWHEEL => {
            let by = ((wp.0 >> 16) as u16 as i16) as f32 / 120.0 * 60.0;
            with_view(|v| {
                v.scroll = (v.scroll - by).clamp(0.0, v.high - v.room);
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            });
            LRESULT(0)
        }
        WM_COMMAND if (wp.0 >> 16 & 0xFFFF) as u32 == BN_CLICKED => {
            match (wp.0 & 0xFFFF) as i32 {
                ID_COPY => {
                    let t = with_view(|v| (v.shown.text.clone(), v.buttons[0]));
                    if let Some((t, b)) = t {
                        let ok = super::set_clipboard(hwnd, &t);
                        let t = if ok {
                            "コピー済み"
                        } else {
                            "もう一度"
                        };
                        theme::change(b, Kind::Quiet, Some(icon::COPY), t);
                    }
                }
                ID_OPEN => {
                    close();
                    super::come_back();
                }
                // they are shown under the bubble, in the large window
                ID_OTHER => {
                    let of = key();
                    close();
                    super::come_back();
                    super::with_app(|a| {
                        let shut = |b: &super::chat::Bubble| b.others.is_none();
                        if let Some(key) = of.filter(|&k| a.chat.get(k).is_some_and(|b| shut(b))) {
                            a.show_others(key);
                        }
                    });
                }
                id if id == IDCANCEL.0 => close(),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn choose_all() {
        with_control(VK_A);
    }

    /// To the start of the text: nothing is chosen any more.
    pub fn choose_nothing() {
        with_control(VK_HOME);
    }

    /// Where the taking of the text is, for the log of the look-check.
    pub fn state() -> String {
        let down: Vec<i32> = (1..255)
            .filter(|k| unsafe { GetAsyncKeyState(*k) } < 0)
            .collect();
        let number = unsafe { GetClipboardSequenceNumber() };
        let grab = GRAB.with(|g| {
            g.borrow()
                .as_ref()
                .map(|g| (g.since.elapsed(), g.before.as_ref().map(|b| b.1), g.last))
        });
        let says = with_view(|v| (v.key, v.shown.note.clone(), v.shown.original.clone()));
        let front = class_of(unsafe { GetForegroundWindow() });
        format!("keys down {down:?}, clipboard {number}, grab {grab:?}, says {says:?}, in front {front}")
    }

    /// What was in the clipboard is there again, texts and a picture alike.
    pub fn the_clipboard_is_as_it_was() {
        let none = HWND::default();
        let dib = crate::paste::part_dib(&[7; 4 * 4 * 4], (4, 4), [0, 0, 4, 4]);
        let text: Vec<u8> = super::super::wide("前の文")
            .iter()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        put_back(none, &[(13, text), (8, dib.clone())]);
        let kept = keep(none).unwrap();
        assert!(super::super::set_clipboard(none, "選んだ文"));
        assert_eq!(
            super::super::get_clipboard(none).as_deref(),
            Some("選んだ文")
        );
        put_back(none, &kept);
        assert_eq!(super::super::get_clipboard(none).as_deref(), Some("前の文"));
        let again = keep(none).unwrap();
        let picture = again.iter().find(|k| k.0 == 8).unwrap();
        assert_eq!(picture.1[..dib.len()], dib);
    }
}
