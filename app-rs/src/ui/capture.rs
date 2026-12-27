//! A part of the screen, chosen with the mouse: the screen stands still and darker while one
//! drags over it. Nothing is written anywhere; the part goes to the reader as a pasted picture.
use super::theme::{self, Print};
use std::cell::RefCell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MagiTranslatorCapture");
/// a press without a drag chooses nothing
const LEAST: i32 = 12;

/// A picture in memory that GDI can draw from, 32 bits, its first row on top.
pub struct Sheet {
    pub dc: HDC,
    map: HBITMAP,
    old: HGDIOBJ,
    px: *mut u8,
    len: usize,
}

impl Sheet {
    pub fn new(w: i32, h: i32) -> Result<Sheet> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut px = std::ptr::null_mut();
            let map = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut px, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, map.into());
            Ok(Sheet {
                dc,
                map,
                old,
                px: px as *mut u8,
                len: w as usize * h as usize * 4,
            })
        }
    }

    pub fn pixels(&mut self) -> &mut [u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.px, self.len)
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.map.into());
        }
    }
}

struct View {
    hwnd: HWND,
    owner: HWND,
    /// the windows of the app that made room
    hidden: Vec<HWND>,
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    bright: Sheet,
    dark: Sheet,
    back: Sheet,
    from: Option<POINT>,
    chosen: RECT,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn window() -> Option<HWND> {
    with_view(|v| v.hwnd)
}

impl View {
    /// The part between where the button went down and the mouse; what changes is drawn again.
    fn drag(&mut self, x: i32, y: i32) {
        let Some(a) = self.from else {
            return;
        };
        let (x, y) = (x.clamp(0, self.w), y.clamp(0, self.h));
        let now = RECT {
            left: a.x.min(x),
            top: a.y.min(y),
            right: a.x.max(x),
            bottom: a.y.max(y),
        };
        for r in [std::mem::replace(&mut self.chosen, now), now] {
            let edge = RECT {
                left: r.left - 4,
                top: r.top - 4,
                right: r.right + 4,
                bottom: r.bottom + 4,
            };
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&edge), false);
            }
        }
    }

    fn part(&mut self, r: RECT) -> Vec<u8> {
        let size = (self.w as usize, self.h as usize);
        let at = [r.left, r.top, r.right, r.bottom].map(|v| v.max(0) as usize);
        crate::paste::part_dib(self.bright.pixels(), size, at)
    }

    /// What was dragged over, when it is large enough to have been meant.
    fn dragged(&mut self) -> Option<Vec<u8>> {
        let r = self.chosen;
        (r.right - r.left >= LEAST && r.bottom - r.top >= LEAST).then(|| self.part(r))
    }

    /// The whole screen the mouse is on.
    fn screen(&mut self) -> Vec<u8> {
        let (mut p, mut m) = (POINT::default(), MONITORINFO::default());
        m.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        unsafe {
            let _ = GetCursorPos(&mut p);
            let _ = GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut m);
        }
        let mut r = m.rcMonitor;
        (r.left, r.right) = (r.left - self.left, r.right - self.left);
        (r.top, r.bottom) = (r.top - self.top, r.bottom - self.top);
        self.part(r)
    }

    fn paint(&self, dc: HDC, r: &RECT) {
        let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        let c = self.chosen;
        unsafe {
            let _ = BitBlt(self.back.dc, x, y, w, h, Some(self.dark.dc), x, y, SRCCOPY);
            if c.right > c.left && c.bottom > c.top {
                let edge = RECT {
                    left: c.left - 2,
                    top: c.top - 2,
                    right: c.right + 2,
                    bottom: c.bottom + 2,
                };
                let brush = CreateSolidBrush(theme::gdi(0x6CC3CC));
                FillRect(self.back.dc, &edge, brush);
                let _ = DeleteObject(brush.into());
                let (cw, ch) = (c.right - c.left, c.bottom - c.top);
                let from = Some(self.bright.dc);
                let _ = BitBlt(
                    self.back.dc,
                    c.left,
                    c.top,
                    cw,
                    ch,
                    from,
                    c.left,
                    c.top,
                    SRCCOPY,
                );
            }
            let _ = BitBlt(dc, x, y, w, h, Some(self.back.dc), x, y, SRCCOPY);
        }
    }
}

/// Hides the app, takes the screen as it is and lets the user choose a part of it.
/// Nothing of App may be borrowed: windows come and go here.
pub fn start(owner: HWND) {
    if window().is_some() {
        return;
    }
    let mut hidden = vec![owner];
    hidden.extend(super::prefs::window());
    hidden.extend(super::words::window());
    unsafe {
        hidden.retain(|h| IsWindowVisible(*h).as_bool());
        for h in &hidden {
            let _ = ShowWindow(*h, SW_HIDE);
        }
        // until what was under the app is drawn
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if let Err(e) = open(owner, &hidden) {
        crate::settings::log(&format!("screen not taken: {e}"));
        back(owner, &hidden);
        super::with_app(|a| a.status("画面を切り取れませんでした"));
    }
}

fn open(owner: HWND, hidden: &[HWND]) -> Result<()> {
    unsafe {
        let [left, top, w, h] = [
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        .map(|m| GetSystemMetrics(m));
        let (mut bright, mut dark) = (Sheet::new(w, h)?, Sheet::new(w, h)?);
        let screen = GetDC(None);
        let how = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
        let taken = BitBlt(bright.dc, 0, 0, w, h, Some(screen), left, top, how);
        ReleaseDC(None, screen);
        taken?;
        for (d, s) in dark.pixels().iter_mut().zip(bright.pixels().iter()) {
            *d = (*s as u32 * 9 / 20) as u8;
        }
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        // a second registration does nothing
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS,
            w!("訳したい所を囲む"),
            WS_POPUP,
            left,
            top,
            w,
            h,
            None,
            None,
            Some(hinst),
            None,
        )?;
        // what to do, on the main screen, which stands at (0, 0)
        let k = theme::scale(owner);
        let wide = GetSystemMetrics(SM_CXSCREEN);
        let (hw, hh) = ((620.0 * k) as i32, (44.0 * k) as i32);
        let x = (wide - hw) / 2 - left;
        let y = (24.0 * k) as i32 - top;
        let at = RECT {
            left: x,
            top: y,
            right: x + hw,
            bottom: y + hh,
        };
        let told = theme::on_dc(dark.dc, &at, k, |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, 0x12191D)?;
            let t = "訳したい所を囲んでください　　Enter 画面全体　　Esc やめる";
            let x = (w - theme::text_width(t, 16.0, false)) / 2.0;
            p.one(
                t,
                x.max(12.0),
                h / 2.0,
                w - 12.0,
                Print::new(16.0, 0xFFFFFF),
            )
        });
        if let Err(e) = told {
            crate::settings::log(&format!("capture hint not drawn: {e}"));
        }
        let view = View {
            hwnd,
            owner,
            hidden: hidden.to_vec(),
            left,
            top,
            w,
            h,
            bright,
            dark,
            back: match Sheet::new(w, h) {
                Ok(s) => s,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            },
            from: None,
            chosen: RECT::default(),
        };
        VIEW.with(|v| *v.borrow_mut() = Some(view));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        Ok(())
    }
}

fn back(owner: HWND, hidden: &[HWND]) {
    unsafe {
        for h in hidden {
            let _ = ShowWindow(*h, SW_SHOW);
        }
        let _ = SetForegroundWindow(owner);
    }
}

/// The screen as it was; `dib` goes to the reader.
fn finish(dib: Option<Vec<u8>>) {
    let Some(v) = VIEW.with(|v| v.try_borrow_mut().ok()?.take()) else {
        return;
    };
    unsafe {
        let _ = ReleaseCapture();
    }
    // first the app, so that no other program comes to the front in between
    back(v.owner, &v.hidden);
    unsafe {
        let _ = DestroyWindow(v.hwnd);
    }
    if let Some(b) = dib.and_then(|d| crate::paste::bmp_file(&d)) {
        super::with_app(|a| a.take_picture(b));
    }
}

#[cfg(test)]
pub fn chosen() -> Option<Vec<u8>> {
    with_view(|v| v.dragged()).flatten()
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_LBUTTONDOWN => {
            with_view(|v| v.from = Some(POINT { x: at.0, y: at.1 }));
            unsafe {
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            with_view(|v| v.drag(at.0, at.1));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let part = with_view(|v| {
                v.drag(at.0, at.1);
                let part = v.dragged();
                if part.is_none() {
                    // a mere press: once more
                    v.drag(at.0, at.1);
                    v.from = None;
                    v.chosen = RECT::default();
                }
                part
            });
            unsafe {
                let _ = ReleaseCapture();
            }
            if let Some(Some(p)) = part {
                finish(Some(p));
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            finish(None);
            LRESULT(0)
        }
        // the loop of the app makes these of Enter and Esc
        WM_COMMAND if wp.0 & 0xFFFF == IDOK.0 as usize => {
            let all = with_view(|v| v.screen());
            finish(all);
            LRESULT(0)
        }
        WM_COMMAND if wp.0 & 0xFFFF == IDCANCEL.0 as usize => {
            finish(None);
            LRESULT(0)
        }
        WM_CLOSE => {
            finish(None);
            LRESULT(0)
        }
        // another program came to the front: nothing may stay over it
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        // it covers screens of several scales and keeps its size
        WM_DPICHANGED => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                with_view(|v| v.paint(dc, &ps.rcPaint));
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
