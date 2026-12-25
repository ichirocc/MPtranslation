//! The main window (Win32). All UI state is in one `App` owned by the UI
//! thread; worker threads and the core only queue events (engine::post).
//!
//! Modal dialogs are never shown while `App` is borrowed: a handler returns
//! what to ask, the dialog runs with no borrow held (its message loop may
//! re-enter the window procedure), then the answer is applied.
pub mod chat;
mod ocr;
pub mod picture;

use crate::engine::{self, Event};
use crate::logic;
use crate::models::{self, ModelFile};
use crate::overlay::Seen;
use crate::paste;
use crate::ppocr;
use crate::settings::{log, Settings};
use chat::{Chat, Hit};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = "MagiTranslator Windows";
const WM_APP_EVENTS: u32 = WM_APP + 1;

// control ids
const ID_PAIR: i32 = 101;
const ID_MODELDIR: i32 = 102;
const ID_FONT: i32 = 103;
const ID_LORA: i32 = 104;
const ID_CLEAR: i32 = 105;
const ID_REFINE: i32 = 106;
const ID_STATUS: i32 = 107;
const ID_TEXTDIR: i32 = 108;
const ID_SEND: i32 = 109;
const ID_PASTE: i32 = 110;
const ID_INPUT: i32 = 111;
const ID_MIC_JA: i32 = 112;
const ID_MIC_STOP: i32 = 113;
const ID_MIC_TARGET: i32 = 114;
const ID_PASTE_TR: i32 = 115;
// the input box's menu
const MENU_CUT: usize = 1;
const MENU_COPY: usize = 2;
const MENU_PASTE: usize = 3;
const MENU_PASTE_TR: usize = 4;
const MENU_ALL: usize = 5;

const MAX_INPUT: usize = paste::MAX_PASTE;

struct Controls {
    pair: HWND,
    model_dir: HWND,
    font: HWND,
    lora: HWND,
    clear: HWND,
    refine: HWND,
    status: HWND,
    chat: HWND,
    text_dir: HWND,
    paste: HWND,
    paste_tr: HWND,
    send: HWND,
    input: HWND,
    mic_ja: HWND,
    mic_stop: HWND,
    mic_target: HWND,
    tooltip: HWND,
}

pub struct App {
    hwnd: HWND,
    c: Controls,
    chat: Chat,
    settings: Settings,
    ui_font: HFONT,
    input_font: HFONT,
    mic_font: HFONT,
    /// utterance id -> bubble key
    pending: HashMap<i64, u64>,
    /// typed text by utterance id (given back when it fails)
    raw_texts: HashMap<i64, String>,
    refined: BTreeMap<i64, String>,
    /// the pasted text being translated, sentence by sentence
    batch: Option<Batch>,
    /// the pasted text translated last, while no other translation came after it
    batch_done: Option<Batch>,
    /// the bubble of the pasted picture being read
    reading: Option<u64>,
    /// its text goes into the input box
    reading_to_box: bool,
    /// the last pictures that were read, by bubble, with their translated cells
    pictures: Vec<Kept>,
    /// the reader for handwriting: asked about, on its way
    hand_asked: bool,
    hand_loading: bool,
    /// sentences on their way when their pasted text was stopped
    dropped: HashSet<i64>,
    input_history: Vec<String>,
    history_idx: Option<usize>,
    draft: String,
    target_lang: String,
    active_mic: &'static str,
    text_dir_mode: u8,
    engine_ready: bool,
    initializing: bool,
    lora_busy: bool,
    closing: bool,
    min_valid_id: i64,
    last_latency: String,
    download_cancel: Option<Arc<AtomicBool>>,
    /// The user chose Whisper for Nepali rather than downloading the Nepali
    /// model: not asked again until the next start.
    keep_whisper_for_ne: bool,
    /// The same for Vietnamese and VietASR.
    keep_whisper_for_vi: bool,
    /// Only the earlier Japanese model is there; offer the new one (once per start).
    offer_japanese: bool,
    /// the folder the running init uses and what Validate said
    init_dir: PathBuf,
    init_check: Option<models::ModelCheck>,
    smoke: bool,
    smoke_id: i64,
    exit_code: i32,
}

/// A picture that was read, its translation by frame, and what the checks doubt there.
struct Kept {
    key: u64,
    seen: Seen,
    dst: String,
    translated: Vec<Option<String>>,
    doubts: Vec<String>,
}

impl Kept {
    /// What to look at in each frame.
    fn marks(&self) -> Vec<String> {
        let one = |(i, f): (usize, &crate::page::Frame)| {
            let mut m = Vec::new();
            if f.text.is_empty() {
                m.push("字があるのに読めませんでした。日本語を入れると訳せます".into());
            }
            if !f.doubt.is_empty() {
                m.push(format!("読みの確認：{}", f.doubt.join("、")));
            }
            if f.clipped {
                m.push("最後の行が途中で切れているかもしれません".into());
            }
            if let Some(d) = self.doubts.get(i).filter(|d| !d.is_empty()) {
                m.push(format!("訳の{d}"));
            }
            m.join("／")
        };
        self.seen.page.frames.iter().enumerate().map(one).collect()
    }
}

/// A pasted text on its way through the translator.
struct Batch {
    /// only this frame of the bubble's picture
    frame: Option<usize>,
    job: paste::Job,
    /// its bubble
    key: u64,
    src: String,
    dst: String,
    /// the utterance id of the sentence being translated
    id: i64,
}

/// What the clipboard holds for the translator.
enum Clip {
    Text(String),
    /// the bytes of a picture file
    Picture(Vec<u8>),
    /// a line for the user
    Unusable(&'static str),
}

const SMOKE_TEXT: &str = "お薬の時間です。お水と一緒に飲みましょう。";

/// --smoke writes one result line to the file named by MAGI_SMOKE_OUT.
fn smoke_report(line: &str) {
    log(&format!("smoke: {line}"));
    if let Some(p) = std::env::var_os("MAGI_SMOKE_OUT") {
        let _ = std::fs::write(p, format!("{line}\n"));
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the App, or returns None while it is borrowed (a re-entrant
/// message during a borrow) or not created yet.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_text(h: HWND, s: &str) {
    unsafe {
        let _ = SetWindowTextW(h, &HSTRING::from(s));
    }
}

/// The line ends an input box shows.
fn box_lines(t: &str) -> String {
    t.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn get_text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..got as usize])
    }
}

fn enable(h: HWND, on: bool) {
    unsafe {
        let _ = EnableWindow(h, on);
    }
}

fn message_box(owner: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(text),
            w!("MagiTranslator"),
            flags,
        )
    }
}

fn set_clipboard(owner: HWND, text: &str) -> bool {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    for _ in 0..5 {
        unsafe {
            if OpenClipboard(Some(owner)).is_ok() {
                let _ = EmptyClipboard();
                let data = wide(text);
                let ok = (|| -> windows::core::Result<()> {
                    let h = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2)?;
                    let p = GlobalLock(h) as *mut u16;
                    if p.is_null() {
                        let _ = GlobalFree(Some(h));
                        return Err(windows::core::Error::from_thread());
                    }
                    std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                    let _ = GlobalUnlock(h);
                    // The clipboard owns the memory only when this succeeds.
                    if let Err(e) =
                        SetClipboardData(13 /* CF_UNICODETEXT */, Some(HANDLE(h.0)))
                    {
                        let _ = GlobalFree(Some(h));
                        return Err(e);
                    }
                    Ok(())
                })()
                .is_ok();
                let _ = CloseClipboard();
                if ok {
                    return true;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    false
}

fn get_clipboard(owner: HWND) -> Option<String> {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    unsafe {
        if IsClipboardFormatAvailable(13).is_err() || OpenClipboard(Some(owner)).is_err() {
            return None;
        }
        let mut out = None;
        if let Ok(h) = GetClipboardData(13) {
            let p = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if !p.is_null() {
                // Up to the terminating NUL, never past the block (another program
                // may have put text there without one).
                let cap = GlobalSize(HGLOBAL(h.0)) / 2;
                let mut n = 0;
                while n < cap && *p.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                let _ = GlobalUnlock(HGLOBAL(h.0));
            }
        }
        let _ = CloseClipboard();
        out
    }
}

/// Text first; then a picture file copied in Explorer; then a picture (Win+Shift+S).
fn get_clip(owner: HWND) -> Clip {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    const CF_DIB: u32 = 8;
    const CF_HDROP: u32 = 15;
    if let Some(t) = get_clipboard(owner).filter(|t| !t.trim().is_empty()) {
        return Clip::Text(t);
    }
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return Clip::Unusable(
                "ほかのアプリがクリップボードを使っています。もう一度押してください",
            );
        }
        let mut file = None;
        let mut dib = Vec::new();
        if let Ok(h) = GetClipboardData(CF_HDROP) {
            let mut buf = [0u16; 1024];
            let n = DragQueryFileW(HDROP(h.0), 0, Some(&mut buf)) as usize;
            file = (n > 0).then(|| String::from_utf16_lossy(&buf[..n]));
        } else if let Ok(h) = GetClipboardData(CF_DIB) {
            let p = GlobalLock(HGLOBAL(h.0)) as *const u8;
            if !p.is_null() {
                dib = std::slice::from_raw_parts(p, GlobalSize(HGLOBAL(h.0))).to_vec();
                let _ = GlobalUnlock(HGLOBAL(h.0));
            }
        }
        let _ = CloseClipboard();
        if let Some(f) = file {
            return match std::fs::read(&f) {
                _ if !paste::is_picture(&f) => {
                    Clip::Unusable("貼り付けられるのは文字と画像だけです")
                }
                Ok(b) => Clip::Picture(b),
                Err(_) => Clip::Unusable("画像のファイルを開けませんでした"),
            };
        }
        if dib.is_empty() {
            return Clip::Unusable("コピーした文字や画像がありません");
        }
        match paste::bmp_file(&dib) {
            Some(b) => Clip::Picture(b),
            None => Clip::Unusable("この画像の形式は読めません"),
        }
    }
}

/// Folder picker (IFileOpenDialog with FOS_PICKFOLDERS).
fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dlg.GetOptions().ok()?;
        dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = dlg.SetTitle(&HSTRING::from(title));
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// File picker for a GGUF LoRA.
fn pick_lora(owner: HWND) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let spec = [COMDLG_FILTERSPEC {
            pszName: w!("GGUF LoRA (*.gguf)"),
            pszSpec: w!("*.gguf"),
        }];
        dlg.SetFileTypes(&spec).ok()?;
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

impl App {
    fn dpi_scale(&self) -> f32 {
        let d = unsafe { GetDpiForWindow(self.hwnd) };
        if d == 0 {
            1.0
        } else {
            d as f32 / 96.0
        }
    }

    fn status(&self, s: &str) {
        set_text(self.c.status, s);
    }

    fn set_controls_enabled(&self, enabled: bool) {
        let can = enabled && !self.initializing && !self.lora_busy;
        for h in [
            self.c.mic_ja,
            self.c.mic_target,
            self.c.mic_stop,
            self.c.send,
            self.c.paste,
            self.c.paste_tr,
            self.c.input,
            self.c.lora,
            self.c.clear,
            self.c.refine,
        ] {
            enable(h, can);
        }
        let idle = !self.initializing && !self.lora_busy;
        enable(self.c.pair, idle);
        enable(self.c.model_dir, idle);
    }

    fn set_tip(&self, h: HWND, text: &str) {
        let mut buf = wide(text);
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: self.hwnd,
            uId: h.0 as usize,
            lpszText: PWSTR(buf.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                self.c.tooltip,
                TTM_DELTOOLW,
                None,
                Some(LPARAM(&ti as *const _ as isize)),
            );
            if !text.is_empty() {
                SendMessageW(
                    self.c.tooltip,
                    TTM_ADDTOOLW,
                    None,
                    Some(LPARAM(&ti as *const _ as isize)),
                );
            }
        }
    }

    fn update_lora_button(&self, active: Option<&str>) {
        let on = active.is_some_and(|p| !p.is_empty() && Path::new(p).is_file());
        set_text(self.c.lora, if on { "LoRA*" } else { "LoRA" });
        let tip = if on {
            let name = Path::new(active.unwrap())
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("適用中: {name}\nクリック: 変更 / 右クリック: 解除")
        } else {
            "クリック: LoRA選択 / 右クリック: LoRA解除".to_string()
        };
        self.set_tip(self.c.lora, &tip);
    }

    fn update_target_labels(&self) {
        set_text(
            self.c.mic_target,
            if self.target_lang == "ne" {
                "ने (相手)"
            } else {
                "Ă (相手)"
            },
        );
        let tag = if self.target_lang == "ne" {
            "ने"
        } else {
            "Vi"
        };
        let t = match self.text_dir_mode {
            1 => format!("日→{tag}"),
            2 => format!("{tag}→日"),
            _ => "自動".into(),
        };
        set_text(self.c.text_dir, &t);
    }

    /// What the partner's microphone still needs, as its tooltip.
    fn update_mic_tip(&self) {
        let tip = if engine::hears(&self.target_lang) {
            String::new()
        } else if self.target_lang == "ne" {
            format!("ネパール語の音声入力には {} が必要です", models::NEPALI)
        } else if self.target_lang == "vi" {
            format!(
                "ベトナム語の音声入力には VietASR のモデル（{} ほか 3 ファイル）が必要です",
                models::VIETNAMESE[0]
            )
        } else {
            format!(
                "ベトナム語の音声入力には {}、{} と {} が必要です",
                models::W_ENC,
                models::W_DEC,
                models::W_VOCAB
            )
        };
        self.set_tip(self.c.mic_target, &tip);
    }

    fn set_mic_highlight(&mut self, active: &'static str) {
        self.active_mic = active;
        unsafe {
            let _ = InvalidateRect(Some(self.c.mic_ja), None, true);
            let _ = InvalidateRect(Some(self.c.mic_target), None, true);
        }
    }

    fn layout(&mut self) {
        let k = self.dpi_scale();
        let px = |v: f32| (v * k).round() as i32;
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let (w, h) = (rc.right, rc.bottom);
        let mv = |hw: HWND, x: i32, y: i32, cx: i32, cy: i32| unsafe {
            let _ = MoveWindow(hw, x, y, cx, cy, true);
        };
        // top bar: one row of controls (wraps to two rows when narrow), then the status line
        let (pad, bh) = (px(10.0), px(28.0));
        let items: [(HWND, f32); 6] = [
            (self.c.pair, 170.0),
            (self.c.model_dir, 60.0),
            (self.c.font, 60.0),
            (self.c.lora, 60.0),
            (self.c.clear, 76.0),
            (self.c.refine, 86.0),
        ];
        let (mut x, mut y) = (pad, px(8.0));
        for (hw, wd) in items {
            let cx = px(wd);
            if x + cx > w - pad && x > pad {
                x = pad;
                y += bh + px(4.0);
            }
            mv(hw, x, y, cx, if hw == self.c.pair { px(200.0) } else { bh });
            x += cx + px(5.0);
        }
        y += bh + px(6.0);
        mv(self.c.status, pad + px(2.0), y, w - 2 * pad, px(18.0));
        let top = y + px(18.0) + px(8.0);
        // bottom: input row, then the three microphone buttons
        let mic_h = px(56.0);
        let input_h = px(56.0);
        let bottom_h = px(12.0) + input_h + px(10.0) + mic_h + px(12.0);
        let chat_h = (h - top - bottom_h).max(px(60.0));
        mv(self.c.chat, 0, top, w, chat_h);
        let by = top + chat_h + px(12.0);
        let ix = px(12.0);
        mv(self.c.text_dir, ix, by, px(68.0), input_h);
        mv(self.c.send, w - ix - px(64.0), by, px(64.0), input_h);
        // the two paste buttons, one above the other
        let (pw, ph) = (px(82.0), (input_h - px(4.0)) / 2);
        let paste_x = w - ix - px(64.0) - px(6.0) - pw;
        mv(self.c.paste, paste_x, by, pw, ph);
        mv(self.c.paste_tr, paste_x, by + input_h - ph, pw, ph);
        let in_x = ix + px(68.0) + px(6.0);
        let in_w = (paste_x - px(6.0)) - in_x;
        mv(self.c.input, in_x, by, in_w.max(px(40.0)), input_h);
        let my = by + input_h + px(10.0);
        let cw = (w - 2 * ix) / 3;
        mv(
            self.c.mic_ja,
            ix + px(4.0),
            my,
            cw - px(8.0),
            mic_h - px(8.0),
        );
        mv(
            self.c.mic_stop,
            ix + cw + px(4.0),
            my,
            cw - px(8.0),
            mic_h - px(8.0),
        );
        mv(
            self.c.mic_target,
            ix + 2 * cw + px(4.0),
            my,
            cw - px(8.0),
            mic_h - px(8.0),
        );
        self.chat.resized();
    }

    fn new_bubble(&mut self, original: &str, translated: &str, is_final: bool, is_ja: bool) -> u64 {
        self.chat.add(original, translated, is_final, is_ja)
    }

    // ---- core events ----

    fn on_event(&mut self, e: Event) -> Option<Ask> {
        if self.closing {
            return None;
        }
        match e {
            Event::Partial {
                id,
                text,
                lang,
                is_final,
            } => {
                if id <= self.min_valid_id {
                    return None;
                }
                if is_final && text.trim().is_empty() {
                    // Rejected short/silent utterance: remove its temporary bubble.
                    if let Some(k) = self.pending.remove(&id) {
                        self.chat.remove(k);
                        self.chat.redraw();
                    }
                    return None;
                }
                if !is_final {
                    if let Some(&k) = self.pending.get(&id) {
                        if let Some(b) = self.chat.get(k) {
                            if !b.is_final {
                                b.original = text;
                                b.invalidate();
                            }
                        }
                        self.chat.redraw();
                    } else {
                        let k = self.new_bubble(&text, "認識中...", false, lang == "ja");
                        self.pending.insert(id, k);
                        self.chat.scroll_to_bottom();
                    }
                }
            }
            Event::Refined {
                id,
                refined,
                original,
            } => {
                // Conversation text is not logged (care records are personal data).
                log(&format!(
                    "ASR refined #{id}: {} -> {} chars",
                    original.chars().count(),
                    refined.chars().count()
                ));
                if id > self.min_valid_id {
                    self.refined.insert(id, original);
                    while self.refined.len() > 64 {
                        self.refined.pop_first();
                    }
                }
            }
            Event::Asr { id, text, lang, ms } => {
                if id <= self.min_valid_id {
                    return None;
                }
                let k = match self.pending.get(&id) {
                    Some(&k) => k,
                    None => {
                        let k = self.new_bubble(&text, "翻訳中...", true, lang == "ja");
                        self.pending.insert(id, k);
                        k
                    }
                };
                let refined = self.refined.remove(&id);
                if let Some(b) = self.chat.get(k) {
                    b.original = text;
                    b.is_final = true;
                    b.translated = "翻訳中...".into();
                    if let Some(o) = refined {
                        b.refined_from = o;
                    }
                    b.invalidate();
                }
                self.chat.scroll_to_bottom();
                self.status(&format!("認識 ({ms:.0}ms)"));
            }
            Event::Trans {
                id,
                src,
                tr,
                pair,
                ms,
            } => self.on_trans(id, src, tr, pair, ms),
            Event::Status(st) => self.on_status(&st),
            Event::PictureRead { key, page } => return self.on_picture(key, page),
            Event::HandReader(r) => self.on_hand_reader(r),
            Event::InitDone { rc } => return self.on_init_done(rc),
            Event::DownloadProgress(s) => self.status(&s),
            Event::DownloadDone(r) => return self.on_download_done(r),
            Event::LoraDone { rc, path } => self.on_lora_done(rc, path),
        }
        None
    }

    fn restore_input(&self, text: &str) {
        if get_text(self.c.input).trim().is_empty() && !text.trim().is_empty() {
            set_text(self.c.input, &box_lines(text));
            unsafe {
                SendMessageW(
                    self.c.input,
                    EM_SETSEL,
                    Some(WPARAM(usize::MAX)),
                    Some(LPARAM(-1)),
                );
            }
        }
    }

    fn on_trans(&mut self, id: i64, src: String, tr: String, pair: String, ms: f64) {
        if self.smoke && id == self.smoke_id {
            let ok = !tr.trim().is_empty() && pair != "queue_drop";
            smoke_report(&format!(
                "{} ja->vi nepali={} vietnamese={} whisper={} {} => {}",
                if ok { "OK" } else { "FAIL" },
                engine::has_nepali() as i32,
                engine::has_vietnamese() as i32,
                engine::has_whisper() as i32,
                src,
                tr
            ));
            self.exit_code = if ok { 0 } else { 5 };
            self.close();
            return;
        }
        let raw = self.raw_texts.remove(&id);
        if self.dropped.remove(&id) || id <= self.min_valid_id {
            return;
        }
        if self.batch.as_ref().is_some_and(|b| b.id == id) {
            self.batch_next(&tr, pair == "queue_drop");
            return;
        }
        self.batch_done = None;
        let is_ja = pair.starts_with("ja->");
        if pair == "queue_drop" {
            if let Some(k) = self.pending.remove(&id) {
                if let Some(b) = self.chat.get(k) {
                    b.is_final = true;
                    b.translated = "(スキップ)".into();
                    b.invalidate();
                }
            }
            if let Some(r) = &raw {
                self.restore_input(r);
            }
            self.status("処理混雑のため一部スキップ");
            self.chat.redraw();
            return;
        }
        let err = "翻訳エラー（長文または推論失敗）";
        if let Some(k) = self.pending.remove(&id) {
            if tr.trim().is_empty() && raw.as_deref().is_some_and(|r| !r.is_empty()) {
                // Typed text that failed: remove its bubble and give the text back.
                self.chat.remove(k);
                self.restore_input(raw.as_deref().unwrap());
                self.status(err);
            } else if let Some(b) = self.chat.get(k) {
                b.is_final = true;
                if tr.trim().is_empty() {
                    b.translated = "(スキップ)".into();
                    b.invalidate();
                    self.status("翻訳スキップ");
                } else {
                    b.translated = tr;
                    b.invalidate();
                    self.last_latency = format!("{ms:.0}ms");
                    self.status(&format!("完了 ({})", self.last_latency));
                }
            }
        } else if !tr.trim().is_empty() {
            self.last_latency = format!("{ms:.0}ms");
            self.new_bubble(&src, &tr, true, is_ja);
            self.status(&format!("完了 ({})", self.last_latency));
        } else {
            let restore = raw.filter(|r| !r.is_empty()).unwrap_or(src);
            self.restore_input(&restore);
            self.status(err);
        }
        self.chat.scroll_to_bottom();
    }

    fn on_status(&mut self, st: &str) {
        if st == "ja_refined" {
            log("Japanese ASR candidate refined using 3-min context + acoustic score");
            return;
        }
        if st == "decode_error" {
            log("LLM decode/tokenize error");
        }
        if st.starts_with("check_meaning:") {
            log(&format!("translation check: {st}")); // issue kinds only, no text
        }
        if st == "mic_disconnected" {
            self.set_mic_highlight("none");
        }
        if self.batch_status(st) {
            return;
        }
        self.status(&logic::status_label(st, &self.last_latency));
    }

    // ---- start-up: model check, download, engine init ----

    /// First step of starting the engine in `dir`; may ask the user.
    fn begin_init(&mut self, dir: PathBuf) -> Option<Ask> {
        self.stop_batch();
        if self.lora_busy || self.closing {
            return None;
        }
        self.initializing = true;
        self.engine_ready = false;
        self.pending.clear();
        self.raw_texts.clear();
        self.set_controls_enabled(false);
        self.set_mic_highlight("none");
        self.status("モデル検証中...");
        let _ = std::fs::create_dir_all(&dir);
        for f in models::remove_obsolete(&dir) {
            log(&format!("Removed obsolete model file: {f}"));
        }
        if let Err(e) = models::write_whisper_tokens_if_possible(&dir) {
            log(&format!("whisper_tokens.txt not written: {e}"));
        }
        let check = models::validate(
            &dir,
            self.settings.lora_path.as_deref(),
            self.settings.lora_disabled,
        );
        if check.missing_override_lora {
            log(&format!(
                "Selected LoRA missing: {:?}",
                self.settings.lora_path
            ));
            self.settings.lora_path = None;
            self.settings.save();
        }
        self.init_dir = dir.clone();
        if !check.is_ready {
            self.status("モデル不足");
            let missing: Vec<String> = check
                .missing_required
                .iter()
                .map(|s| s.to_string())
                .collect();
            self.init_check = Some(check);
            if self.smoke {
                self.finish_init(false);
                return None;
            }
            let to_get = models::missing_files(&dir, &models::ALL_GROUPS);
            return Some(Ask::MissingModels {
                dir,
                missing,
                to_get,
            });
        }
        let paths = check.paths.clone();
        self.offer_japanese = check.old_japanese;
        self.init_check = Some(check);
        self.status("モデル読込中...");
        let refine = self.settings.ja_refine_enabled;
        std::thread::spawn(move || {
            engine::shutdown();
            let rc = engine::init(&paths, refine);
            engine::post(Event::InitDone { rc });
        });
        None
    }

    fn finish_init(&mut self, ready: bool) {
        self.engine_ready = ready;
        self.initializing = false;
        if !self.closing {
            self.set_controls_enabled(ready);
        }
        if self.smoke {
            // --smoke: report and close (installer smoke test)
            let models_present = self.init_dir.join(models::PLAMO).is_file();
            self.exit_code = if ready || !models_present { 0 } else { 2 };
            smoke_report(if models_present {
                "FAIL init"
            } else {
                "OK no models bundled"
            });
            self.close();
        } else if ready {
            unsafe {
                let _ = SetFocus(Some(self.c.input));
            }
        }
    }

    fn on_init_done(&mut self, rc: i32) -> Option<Ask> {
        if self.closing {
            if rc == 0 {
                engine::shutdown();
            }
            return None;
        }
        let check = self.init_check.take();
        if rc != 0 {
            log(&format!(
                "magi_init failed (rc={rc}) for dir={}",
                self.init_dir.display()
            ));
            self.status("初期化エラー");
            self.update_lora_button(None);
            self.finish_init(false);
            return None;
        }
        let nepali_ok = engine::has_nepali();
        let whisper_ok = engine::has_whisper();
        let whisper_unsupported = engine::has_whisper_unsupported();
        let lora_err = engine::has_lora_error();
        let lora = check.as_ref().and_then(|c| c.paths.lora.clone());
        if lora_err {
            log(&format!(
                "LoRA load failed during init: {lora:?}; disabling broken LoRA."
            ));
            self.settings.lora_path = None;
            self.settings.lora_disabled = true;
            self.settings.save();
        }
        self.update_lora_button(if lora_err { None } else { lora.as_deref() });
        self.update_mic_tip();
        let nepali_failed = check.as_ref().is_some_and(|c| c.has_nepali) && !nepali_ok;
        let vietnamese_failed =
            check.as_ref().is_some_and(|c| c.has_vietnamese) && !engine::has_vietnamese();
        let has_whisper_files = check.as_ref().is_some_and(|c| c.has_whisper);
        let st = if lora_err {
            "準備完了 (LoRA読込失敗・解除済み)"
        } else if check.as_ref().is_some_and(|c| c.missing_override_lora) {
            "準備完了 (旧LoRA不在)"
        } else if nepali_failed {
            log(&format!("{} could not be loaded", models::NEPALI));
            "準備完了 (ネパール語の音声モデル読込失敗)"
        } else if vietnamese_failed {
            log("VietASR could not be loaded");
            "準備完了 (ベトナム語の音声モデル読込失敗)"
        } else if whisper_unsupported || (has_whisper_files && !whisper_ok) {
            "準備完了 (Whisper非対応)"
        } else if self.settings.model_dir_fallback_used {
            self.settings.model_dir_fallback_used = false;
            "準備完了 (既定フォルダ)"
        } else {
            "準備完了"
        };
        self.status(st);
        if self.smoke {
            // --smoke: the partner's speech models must load when their files
            // are there, then translate one sentence.
            if nepali_failed {
                smoke_report("FAIL Nepali model present but not loaded");
                self.exit_code = 3;
                self.close();
                return None;
            }
            if vietnamese_failed {
                smoke_report("FAIL VietASR present but not loaded");
                self.exit_code = 3;
                self.close();
                return None;
            }
            if has_whisper_files && !whisper_ok {
                smoke_report(&format!(
                    "FAIL whisper files present but not loaded (unsupported={whisper_unsupported})"
                ));
                self.exit_code = 3;
                self.close();
                return None;
            }
            self.engine_ready = true;
            self.initializing = false;
            let id = engine::translate(SMOKE_TEXT, "ja", "vi");
            if id <= 0 {
                smoke_report("FAIL translate not accepted");
                self.exit_code = 4;
                self.close();
            } else {
                self.smoke_id = id;
            }
            return None;
        }
        self.finish_init(true);
        None
    }

    fn close(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    /// Starts a download of `groups` into `dir` (or a writable copy of it).
    fn begin_download(&mut self, dir: PathBuf, groups: Vec<&'static str>) {
        self.initializing = true;
        self.set_controls_enabled(false);
        let target = models::writable_model_dir(&dir);
        let cancel = Arc::new(AtomicBool::new(false));
        self.download_cancel = Some(cancel.clone());
        if target != dir {
            self.status("既存のモデルをコピー中...");
            log(&format!(
                "Model folder not writable ({}); using {}",
                dir.display(),
                target.display()
            ));
        }
        std::thread::spawn(move || {
            if target != dir {
                // Copy what the read-only folder already has, so only missing files are downloaded.
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let dst = target.join(e.file_name());
                        if e.path().is_file() && !dst.exists() {
                            let _ = std::fs::copy(e.path(), dst);
                        }
                    }
                }
            }
            let files = models::missing_files(&target, &groups);
            if !models::has_free_space(&target, models::total_bytes(&files)) {
                engine::post(Event::DownloadDone(Err(
                    "ディスクの空き容量が不足しています".into(),
                )));
                return;
            }
            let report = |p: models::Progress| {
                let pct = if p.total > 0 {
                    100.0 * p.done as f64 / p.total as f64
                } else {
                    0.0
                };
                engine::post(Event::DownloadProgress(format!(
                    "モデルをダウンロード中 ({}/{} ファイル完了) {pct:.0}% ({} / {} MB)",
                    p.finished,
                    p.count,
                    p.done / 1_048_576,
                    p.total / 1_048_576
                )));
            };
            let r = match models::download(&target, &files, &cancel, &report) {
                Ok(()) => Ok(target),
                Err(models::DlError::Cancelled) => Err(String::new()),
                Err(models::DlError::Failed(m)) => {
                    log(&format!("Model download failed: {m}"));
                    Err(format!("モデルのダウンロードに失敗しました: {m}"))
                }
            };
            engine::post(Event::DownloadDone(r));
        });
    }

    fn on_download_done(&mut self, r: Result<PathBuf, String>) -> Option<Ask> {
        self.download_cancel = None;
        self.initializing = false;
        match r {
            Ok(dir) => {
                self.settings.model_dir = dir.to_string_lossy().into_owned();
                self.settings.save();
                self.begin_init(dir)
            }
            Err(m) => {
                if !m.is_empty() {
                    self.status(&m);
                }
                self.update_lora_button(None);
                self.set_controls_enabled(self.engine_ready);
                None
            }
        }
    }

    // ---- user actions ----

    fn mic_ja(&mut self) -> Option<Ask> {
        if !self.engine_ready {
            return None;
        }
        if std::mem::take(&mut self.offer_japanese) {
            let dir = PathBuf::from(&self.settings.model_dir);
            let group = models::GROUP_ASR_JA;
            let to_get = models::missing_files(&dir, &[group]);
            if !to_get.is_empty() {
                return Some(Ask::SpeechDownload {
                    dir,
                    group,
                    bytes: models::total_bytes(&to_get),
                });
            }
        }
        if engine::start_listening("ja", &self.target_lang) == 0 {
            self.set_mic_highlight("ja");
        } else {
            self.set_mic_highlight("none");
            self.status("マイク開始失敗（接続・権限を確認）");
        }
        None
    }

    fn mic_target(&mut self) -> Option<Ask> {
        if !self.engine_ready {
            return None;
        }
        let nepali = self.target_lang == "ne";
        let vietnamese = self.target_lang == "vi";
        let hears = engine::hears(&self.target_lang);
        // The language's own model is offered even when Whisper could hear it.
        let own_missing = (nepali && !engine::has_nepali() && !self.keep_whisper_for_ne)
            || (vietnamese && !engine::has_vietnamese() && !self.keep_whisper_for_vi);
        if !hears || own_missing {
            let group = if nepali {
                models::GROUP_ASR_NE
            } else if vietnamese {
                models::GROUP_ASR_VI
            } else {
                models::GROUP_WHISPER
            };
            let dir = PathBuf::from(&self.settings.model_dir);
            let to_get = models::missing_files(&dir, &[group]);
            if !hears {
                // The staff microphone may still be on: leave its highlight as it is.
                self.status("相手の音声認識モデルが必要です");
            }
            if !to_get.is_empty() {
                return Some(Ask::SpeechDownload {
                    dir,
                    group,
                    bytes: models::total_bytes(&to_get),
                });
            }
            if !hears {
                return None; // files present but not loadable: keep the message
            }
        }
        if engine::start_listening(&self.target_lang, "ja") == 0 {
            self.set_mic_highlight("target");
        } else {
            self.set_mic_highlight("none");
            self.status("マイク開始失敗（接続・権限を確認）");
        }
        None
    }

    fn send_text(&mut self) {
        let t = get_text(self.c.input).trim().to_string();
        if t.is_empty() || !self.engine_ready {
            return;
        }
        let (src, dst) = logic::resolve_text_pair(&t, self.text_dir_mode, &self.target_lang);
        // a text of several pieces goes the way of 貼って訳す: one text, one translation,
        // whichever button was pressed
        let long = paste::pieces(&t, &src, &dst).len() > 1;
        if long && self.busy_pasting() {
            // the text stays in the box
            self.status("前の文章を訳しています。終わってから「翻訳」を押してください");
            return;
        }
        if long {
            self.start_batch(&t, src, dst, None);
            self.sent(t);
            return;
        }
        let id = engine::translate(&t, &src, &dst);
        if id > 0 {
            self.raw_texts.insert(id, t.clone());
            // Show the sent text at once; the translation fills in when ready.
            let k = self.new_bubble(&t, "翻訳中...", true, src == "ja");
            self.pending.insert(id, k);
            self.chat.scroll_to_bottom();
            self.sent(t);
        } else {
            self.status("翻訳受付失敗");
        }
        unsafe {
            let _ = SetFocus(Some(self.c.input));
        }
    }

    /// The typed text was taken: the input box is free again.
    fn sent(&mut self, t: String) {
        self.input_history.push(t);
        if self.input_history.len() > 100 {
            self.input_history.remove(0);
        }
        self.history_idx = None;
        self.draft.clear();
        set_text(self.c.input, "");
        unsafe {
            let _ = SetFocus(Some(self.c.input));
        }
    }

    // ---- pasted texts and pictures ----

    fn busy_pasting(&self) -> bool {
        self.batch.is_some() || self.reading.is_some()
    }

    fn update_paste_button(&self) {
        let t = if self.busy_pasting() {
            "翻訳を中止"
        } else {
            "貼って訳す"
        };
        set_text(self.c.paste_tr, t);
    }

    /// The button 貼って訳す: the clipboard's text or picture at once; 翻訳を中止 while one is running.
    fn paste_translate(&mut self) {
        if !self.engine_ready {
            return;
        }
        if self.busy_pasting() {
            self.stop_batch();
            return;
        }
        match get_clip(self.hwnd) {
            Clip::Text(t) => self.translate_text(&t),
            Clip::Picture(b) => self.read_picture(b, false),
            Clip::Unusable(why) => self.status(why),
        }
    }

    fn translate_text(&mut self, t: &str) {
        let t = t.trim();
        let n = t.chars().count();
        if n > paste::MAX_PASTE {
            self.status(&format!(
                "文章が長すぎます（{n}文字）。{}文字までに分けてください",
                paste::MAX_PASTE
            ));
            return;
        }
        let (src, dst) = logic::resolve_text_pair(t, self.text_dir_mode, &self.target_lang);
        self.start_batch(t, src, dst, None);
    }

    /// `to_box`: what is read goes into the input box; else it is translated at once.
    fn read_picture(&mut self, bytes: Vec<u8>, to_box: bool) {
        self.reading_to_box = to_box;
        let key = self.new_bubble("（画像）", logic::READING, true, true);
        self.reading = Some(key);
        self.update_paste_button();
        self.status(logic::READING);
        self.chat.scroll_to_bottom();
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        std::thread::spawn(move || {
            let page = ocr::read(&bytes, hand_reader(&dir).as_deref());
            engine::post(Event::PictureRead { key, page });
        });
    }

    fn on_picture(&mut self, key: u64, page: Result<Seen, String>) -> Option<Ask> {
        if self.reading != Some(key) {
            return None; // stopped
        }
        self.reading = None;
        let mut ask = None;
        match page {
            Ok(seen) if self.reading_to_box => {
                self.chat.remove(key);
                self.chat.redraw();
                let p = &seen.page;
                if self.insert(&p.text()) {
                    let head = picture_head(p).replace('\n', " ");
                    self.status(&format!("{head} 直して「翻訳」を押してください"));
                }
            }
            Ok(seen) => {
                let p = &seen.page;
                let t: String = p.text().chars().take(paste::MAX_PASTE).collect();
                if let Some(b) = self.chat.get(key) {
                    b.head = picture_head(p);
                    b.fixable = true;
                }
                self.keep_picture(key, seen);
                self.start_batch(&t, "ja".into(), self.target_lang.clone(), Some(key));
            }
            Err(why) => {
                self.chat.remove(key);
                self.chat.redraw();
                self.status(&why);
                // handwriting, perhaps: asked once
                if self.can_get_hand_reader() && !std::mem::replace(&mut self.hand_asked, true) {
                    ask = Some(Ask::HandReader);
                }
            }
        }
        self.update_paste_button();
        ask
    }

    fn can_get_hand_reader(&self) -> bool {
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        !self.hand_loading && !models::missing_files(&dir, &[models::GROUP_HAND]).is_empty()
    }

    /// Gets the reader for handwriting while the app goes on working.
    fn get_hand_reader(&mut self) {
        if !self.can_get_hand_reader() {
            return;
        }
        self.hand_loading = true;
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        self.status("手書き用の読み取りをダウンロード中...");
        picture::say("手書き用の読み取りをダウンロード中...");
        std::thread::spawn(move || {
            let files = models::missing_files(&dir, &[models::GROUP_HAND]);
            let r = if !models::has_free_space(&dir, models::total_bytes(&files)) {
                Err("ディスクの空き容量が不足しています".into())
            } else {
                match models::download(&dir, &files, &AtomicBool::new(false), &|_| ()) {
                    Ok(()) => Ok(()),
                    Err(models::DlError::Cancelled) => Err("中止しました".into()),
                    Err(models::DlError::Failed(m)) => {
                        log(&format!("reader for handwriting: {m}"));
                        Err("手書き用の読み取りをダウンロードできませんでした".to_string())
                    }
                }
            };
            engine::post(Event::HandReader(r));
        });
    }

    fn on_hand_reader(&mut self, r: Result<(), String>) {
        self.hand_loading = false;
        let t = match r {
            Ok(()) => "手書き用の読み取りが入りました。画像をもう一度貼ると、両方で読みます".into(),
            Err(e) => e,
        };
        self.status(&t);
        picture::offer(self.can_get_hand_reader());
        picture::say(&t);
    }

    /// `bubble`: that of the picture the text was read from.
    /// Keeps a picture that was read; the older ones let go of theirs (each takes up to 30 MB).
    fn keep_picture(&mut self, key: u64, seen: Seen) {
        const KEPT: usize = 3;
        while self.pictures.len() >= KEPT {
            let old = self.pictures.remove(0).key;
            if let Some(b) = self.chat.get(old) {
                b.picture = false;
                b.invalidate();
            }
        }
        self.pictures.push(Kept {
            key,
            seen,
            dst: self.target_lang.clone(),
            translated: Vec::new(),
            doubts: Vec::new(),
        });
    }

    /// The translated picture of a bubble, in its own window.
    fn show_picture(&mut self, key: u64) {
        let Some(p) = self.pictures.iter().find(|p| p.key == key) else {
            return self.status("この画像はもう残っていません。もう一度貼ってください");
        };
        match picture::translated(&p.seen, &p.translated) {
            Ok((t, cut)) => {
                let item = |((i, f), mark): ((usize, &crate::page::Frame), String)| picture::Item {
                    place: f.place.clone(),
                    ja: f.text.clone(),
                    translated: p.translated.get(i).cloned().flatten(),
                    mark,
                };
                let frames = p.seen.page.frames.iter().enumerate();
                let shown = picture::Shown {
                    key,
                    original: p.seen.picture.clone(),
                    translated: t,
                    cut,
                    items: frames.zip(p.marks()).map(item).collect(),
                };
                picture::show(self.hwnd, self.ui_font, shown);
                picture::offer(self.can_get_hand_reader());
            }
            Err(e) => {
                log(&format!("picture not drawn: {e}"));
                self.status("訳を画像に書けませんでした。訳は吹き出しにあります");
            }
        }
    }

    /// A picture's text (or one frame of it) is translated, or as much of it as there was
    /// time for. True: it has a picture to show.
    fn picture_ready(&mut self, b: &Batch) -> bool {
        let Some(p) = self.pictures.iter_mut().find(|p| p.key == b.key) else {
            return false;
        };
        let cells = b.job.cells();
        if let Some(i) = b.frame {
            let whole: Option<Vec<String>> = cells.into_iter().collect();
            let whole = whole.map(|v| v.join("\n")).filter(|t| !t.is_empty());
            if let Some(t) = p.translated.get_mut(i) {
                *t = whole;
            }
        } else {
            if cells.iter().all(Option::is_none) {
                return false;
            }
            p.translated = p.seen.page.by_frame(&cells);
        }
        let (ja, tr) = (p.seen.page.text(), p.seen.page.text_with(&p.translated));
        let head = picture_head(&p.seen.page);
        self.picture_doubts(b);
        if let Some(bubble) = self.chat.get(b.key) {
            bubble.picture = true;
            if b.frame.is_some() {
                (bubble.original, bubble.translated, bubble.head) = (ja, tr, head);
            }
            bubble.invalidate();
        }
        self.chat.redraw();
        true
    }

    /// What the checks doubt, to the frames of the picture.
    fn picture_doubts(&mut self, b: &Batch) {
        let Some(p) = self.pictures.iter_mut().find(|p| p.key == b.key) else {
            return;
        };
        let page = &p.seen.page;
        p.doubts.resize(page.frames.len(), String::new());
        for (i, d) in p.doubts.iter_mut().enumerate() {
            let own = match b.frame {
                Some(f) if f == i => 0..usize::MAX,
                Some(_) => continue,
                None => page.cells_of(i),
            };
            let what: BTreeSet<&str> = b
                .job
                .doubts()
                .filter(|d| own.contains(&d.0))
                .map(|d| d.1)
                .collect();
            *d = what.into_iter().collect::<Vec<_>>().join("・");
        }
        // the lines under the bubble say the same after a frame was put right
        if b.frame.is_some() {
            let ja = |i: usize| page.frames[i].text.chars().take(40).collect::<String>();
            let all = p.doubts.iter().enumerate().filter(|d| !d.1.is_empty());
            let l: Vec<String> = all
                .map(|(i, d)| format!("⚠ {d}を確認：{}", ja(i)))
                .take(5)
                .collect();
            if let Some(bubble) = self.chat.get(b.key) {
                bubble.note = l.join("\n");
                bubble.invalidate();
            }
        }
        picture::mark(b.key, p.marks());
    }

    /// The user put the Japanese of one frame right: only that frame is translated again.
    fn correct_frame(&mut self, key: u64, i: usize, text: &str) -> Result<(), &'static str> {
        if text.trim().is_empty() {
            return Err("日本語が空です");
        }
        if !self.engine_ready {
            return Err("翻訳の準備ができていません");
        }
        if self.busy_pasting() {
            return Err("ほかの翻訳が終わってから押してください");
        }
        let Some(p) = self.pictures.iter_mut().find(|p| p.key == key) else {
            return Err("この画像はもう残っていません。もう一度貼ってください");
        };
        p.seen.page.correct(i, text);
        p.translated.resize(p.seen.page.frames.len(), None);
        // until the new one is there: never the old translation beside the new text
        p.translated[i] = None;
        let page = &p.seen.page;
        let dst = p.dst.clone();
        self.batch_done = None;
        self.batch = Some(Batch {
            frame: Some(i),
            job: paste::Job::of_cells(&page.text(), page.cells_of(i), "ja", &dst),
            key,
            src: "ja".into(),
            dst,
            id: 0,
        });
        picture::say("この枠を訳しています...");
        self.batch_send();
        Ok(())
    }

    fn start_batch(&mut self, t: &str, src: String, dst: String, bubble: Option<u64>) {
        let key = match bubble {
            Some(k) => k,
            None => self.new_bubble("", "", true, src == "ja"),
        };
        if let Some(b) = self.chat.get(key) {
            b.original = t.to_string();
            b.translated = "翻訳中...".into();
            b.invalidate();
        }
        self.batch_done = None;
        self.batch = Some(Batch {
            frame: None,
            job: paste::Job::new(t, &src, &dst),
            key,
            src,
            dst,
            id: 0,
        });
        self.chat.scroll_to_bottom();
        self.batch_send();
    }

    /// Sends the sentence whose turn it is, or ends the pasted text.
    fn batch_send(&mut self) {
        let Some(b) = &mut self.batch else { return };
        if let Some(t) = b.job.current() {
            b.id = engine::translate(t, &b.src, &b.dst);
            if b.id > 0 {
                let s = format!("翻訳中... {}/{}文", b.job.position() + 1, b.job.total());
                self.update_paste_button();
                self.status(&s);
                self.show_batch(false);
            } else {
                self.stop_batch();
                self.status("翻訳受付失敗");
            }
            return;
        }
        self.show_batch(false);
        self.batch_done = self.batch.take();
        if let Some(b) = self.batch_done.take() {
            self.status(&b.job.summary());
            if self.picture_ready(&b) {
                self.show_picture(b.key);
            }
            self.batch_done = Some(b);
        }
        self.update_paste_button();
    }

    /// The bubble of the pasted text (running, or done last) as it stands now.
    fn show_batch(&mut self, stopped: bool) {
        let Some(b) = self.batch.as_ref().or(self.batch_done.as_ref()) else {
            return;
        };
        if b.frame.is_some() {
            return; // the picture's window shows it when it is done
        }
        let j = &b.job;
        let follow = self.chat.at_bottom();
        if let Some(bubble) = self.chat.get(b.key) {
            if !j.out.is_empty() {
                bubble.translated.clone_from(&j.out);
            } else if stopped {
                bubble.translated = "(中止)".into();
            }
            bubble.note = j.note(stopped, b.src == "ja");
            bubble.partial = j
                .current()
                .map(|_| format!("{}/{}文", j.position(), j.total()));
            bubble.invalidate();
        }
        if follow {
            self.chat.scroll_to_bottom();
        } else {
            self.chat.redraw();
        }
    }

    /// The text read from a picture goes into the input box, to be put right and sent.
    fn fix_original(&mut self, t: &str) {
        if !get_text(self.c.input).trim().is_empty() {
            self.status("入力欄に文字が残っています。消してから「直す」を押してください");
        } else if t.encode_utf16().count() > MAX_INPUT {
            self.status(&format!(
                "{MAX_INPUT}文字を超えるので入力欄に入りません。「原文」でコピーして直してください"
            ));
        } else {
            self.restore_input(t);
            self.status("原文を入力欄に入れました。直して「翻訳」を押してください");
            unsafe {
                let _ = SetFocus(Some(self.c.input));
            }
        }
    }

    fn batch_next(&mut self, tr: &str, not_taken: bool) {
        let Some(b) = &mut self.batch else { return };
        if !not_taken {
            b.job.done(tr);
        }
        // a sentence pushed out of the full queue by speech goes again
        self.batch_send();
    }

    fn stop_batch(&mut self) {
        if let Some(key) = self.reading.take() {
            self.chat.remove(key);
            self.status("中止しました");
        }
        if self.batch.is_some() {
            self.show_batch(true);
        }
        if let Some(b) = self.batch.take() {
            if b.id > 0 {
                self.dropped.insert(b.id);
            }
            self.status(&format!(
                "中止しました（{}/{}文まで）",
                b.job.position(),
                b.job.total()
            ));
            if self.picture_ready(&b) && b.frame.is_some() {
                self.show_picture(b.key);
            }
        }
        self.chat.redraw();
        self.update_paste_button();
    }

    /// The core's status while a pasted text is translated, or just was: its progress and
    /// doubts are shown together. A doubt comes right after its translation.
    fn batch_status(&mut self, st: &str) -> bool {
        let running = self.batch.is_some();
        let Some(b) = self.batch.as_mut().or(self.batch_done.as_mut()) else {
            return false;
        };
        let doubt = logic::doubt_kinds(st);
        if let Some(what) = &doubt {
            b.job.doubted(what);
        }
        let summary = b.job.summary();
        if doubt.is_some() {
            self.show_batch(false);
        }
        if doubt.is_some() && !running {
            if let Some(b) = self.batch_done.take() {
                self.picture_doubts(&b);
                self.batch_done = Some(b);
            }
        }
        if running {
            return doubt.is_some() || matches!(st, "translating" | "idle" | "listening");
        }
        if doubt.is_some() || matches!(st, "idle" | "listening") {
            self.status(&summary);
            return true;
        }
        false
    }

    /// Up/Down in a one-line input walk through the sent texts.
    fn history_key(&mut self, up: bool) -> bool {
        let lines = unsafe { SendMessageW(self.c.input, EM_GETLINECOUNT, None, None).0 };
        if lines > 1 || self.input_history.is_empty() {
            return false;
        }
        let n = self.input_history.len();
        if up {
            let i = match self.history_idx {
                None => {
                    self.draft = get_text(self.c.input);
                    n.saturating_sub(1)
                }
                Some(i) => i.saturating_sub(1),
            };
            self.history_idx = Some(i);
            set_text(self.c.input, &self.input_history[i]);
        } else {
            let Some(i) = self.history_idx else {
                return false;
            };
            if i + 1 < n {
                self.history_idx = Some(i + 1);
                set_text(self.c.input, &self.input_history[i + 1]);
            } else {
                self.history_idx = None;
                set_text(self.c.input, &self.draft.clone());
            }
        }
        unsafe {
            SendMessageW(
                self.c.input,
                EM_SETSEL,
                Some(WPARAM(usize::MAX)),
                Some(LPARAM(-1)),
            );
        }
        true
    }

    /// The clipboard's text, or the text read from its picture, into the input box. Nothing
    /// is translated yet: that is 貼って訳す.
    fn paste(&mut self) {
        let clip = match get_clip(self.hwnd) {
            Clip::Text(t) => t,
            Clip::Picture(b) => {
                if self.busy_pasting() {
                    self.status("前の貼り付けを訳しています。終わってからもう一度押してください");
                } else if self.engine_ready {
                    self.read_picture(b, true);
                }
                return;
            }
            Clip::Unusable(why) => {
                self.status(why);
                return;
            }
        };
        self.insert(&clip);
    }

    /// Puts a text into the input box where the cursor is; false when it is too long.
    fn insert(&mut self, clip: &str) -> bool {
        let clip = box_lines(clip);
        let (mut a, mut b) = (0u32, 0u32);
        unsafe {
            SendMessageW(
                self.c.input,
                EM_GETSEL,
                Some(WPARAM(&mut a as *mut u32 as usize)),
                Some(LPARAM(&mut b as *mut u32 as isize)),
            );
        }
        let have = get_text(self.c.input).encode_utf16().count();
        let avail = MAX_INPUT.saturating_sub(have.saturating_sub((b.saturating_sub(a)) as usize));
        if clip.encode_utf16().count() > avail {
            // never cut without a word
            self.status(&format!(
                "文章が長すぎます。{MAX_INPUT}文字までに分けてください"
            ));
            return false;
        }
        let w = wide(&clip);
        unsafe {
            SendMessageW(
                self.c.input,
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(w.as_ptr() as isize)),
            );
            let _ = SetFocus(Some(self.c.input));
        }
        true
    }

    fn clear_history(&mut self) {
        self.stop_batch();
        self.batch_done = None;
        self.chat.clear();
        self.pictures.clear();
        picture::close();
        self.pending.clear();
        self.raw_texts.clear();
        if self.engine_ready {
            self.min_valid_id = engine::clear_history();
        }
        self.chat.scroll_to_bottom();
        self.status("履歴を消去しました");
    }

    fn toggle_font(&mut self) {
        let f = self.settings.font_scale;
        self.settings.font_scale = if f >= 1.7 {
            1.0
        } else {
            ((f + 0.25) * 100.0).round() / 100.0
        };
        self.settings.save();
        self.chat.font_scale = self.settings.font_scale as f32;
        for b in &mut self.chat.bubbles {
            b.invalidate();
        }
        self.chat.resized();
    }

    fn pair_changed(&mut self) {
        let i = unsafe { SendMessageW(self.c.pair, CB_GETCURSEL, None, None).0 };
        let tag = if i == 1 { "vi" } else { "ne" };
        self.target_lang = tag.into();
        self.settings.target_lang = tag.into();
        self.settings.save();
        self.update_target_labels();
        if !self.engine_ready {
            return;
        }
        self.update_mic_tip();
        if self.active_mic == "ja" {
            if engine::start_listening("ja", &self.target_lang) != 0 {
                self.set_mic_highlight("none");
                self.status("マイク開始失敗（接続・権限を確認）");
            }
        } else if self.active_mic == "target" {
            if !engine::hears(&self.target_lang) {
                engine::stop_listening();
                self.set_mic_highlight("none");
                self.status("相手の音声認識モデルが必要です");
            } else if engine::start_listening(&self.target_lang, "ja") != 0 {
                self.set_mic_highlight("none");
                self.status("マイク開始失敗（接続・権限を確認）");
            }
        }
    }

    fn refine_changed(&mut self) {
        let on = unsafe { SendMessageW(self.c.refine, BM_GETCHECK, None, None).0 }
            == BST_CHECKED.0 as isize;
        self.settings.ja_refine_enabled = on;
        self.settings.save();
        if self.engine_ready {
            engine::set_refine(on);
        }
        self.status(if on {
            "文脈校正 (N-best音響照合): ON"
        } else {
            "文脈校正: OFF (低遅延)"
        });
    }

    fn start_lora(&mut self, path: String) {
        if !self.engine_ready || self.initializing || self.lora_busy {
            return;
        }
        self.lora_busy = true;
        self.set_controls_enabled(false);
        self.status(if path.is_empty() {
            "LoRA解除中..."
        } else {
            "LoRA読込中..."
        });
        std::thread::spawn(move || {
            let rc = engine::load_lora(&path);
            engine::post(Event::LoraDone {
                rc,
                path: (!path.is_empty()).then_some(path),
            });
        });
    }

    fn on_lora_done(&mut self, rc: i32, path: Option<String>) {
        self.lora_busy = false;
        self.set_controls_enabled(self.engine_ready);
        match (rc == 0, &path) {
            (true, Some(p)) => {
                self.settings.lora_path = Some(p.clone());
                self.settings.lora_disabled = false;
                self.settings.save();
                self.update_lora_button(Some(p));
                self.status("LoRA適用完了");
            }
            (true, None) => {
                self.settings.lora_path = None;
                self.settings.lora_disabled = true;
                self.settings.save();
                self.update_lora_button(None);
                self.status("LoRA解除（ベースモデル）");
            }
            (false, Some(_)) => self.status("LoRA読込失敗（旧LoRAを維持）"),
            (false, None) => self.status("LoRA解除失敗"),
        }
    }

    fn on_chat_click(&mut self, x: i32, y: i32) {
        let msg = match self.chat.hit(x, y) {
            Some(Hit::CopyOriginal(t)) if !t.is_empty() => {
                if set_clipboard(self.hwnd, t) {
                    "原文をコピーしました".to_string()
                } else {
                    "コピーに失敗しました".to_string()
                }
            }
            Some(&Hit::Picture(key)) => {
                self.show_picture(key);
                return;
            }
            Some(Hit::Fix(t)) => {
                let t = t.clone();
                self.fix_original(&t);
                return;
            }
            Some(Hit::CopyTranslated(t, partial)) => {
                if set_clipboard(self.hwnd, t) {
                    if let Some(p) = partial {
                        self.status(&format!("⚠ コピーした訳は途中まで（{p}）です"));
                        return;
                    }
                    "翻訳結果をコピーしました".to_string()
                } else {
                    "コピーに失敗しました".to_string()
                }
            }
            Some(Hit::Refined(o)) => format!("元の認識: {o}"),
            _ => return,
        };
        self.status(&msg);
    }
}

/// The reader for handwriting, loaded once, when a picture comes and its files are there.
fn hand_reader(dir: &Path) -> Option<Arc<ppocr::Reader>> {
    static LOADED: Mutex<Option<Arc<ppocr::Reader>>> = Mutex::new(None);
    let mut l = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if l.is_none() && models::missing_files(dir, &[models::GROUP_HAND]).is_empty() {
        match ppocr::Reader::load(dir) {
            Ok(r) => *l = Some(Arc::new(r)),
            Err(e) => log(&format!("reader for handwriting not loaded: {e}")),
        }
    }
    l.clone()
}

/// Nothing of App is borrowed while the question is open.
fn ask_hand_reader(hwnd: HWND) {
    let q = "手書きの字を読みやすくする読み取り（PP-OCR、約 21 MB）をダウンロードしますか？\n\n\
             ・このパソコンの中だけで動き、画像は外へ出ません\n\
             ・入れると、Windows の読み取りと両方で読み、数字が食い違った所に印を付けます\n\
             ・1 枚に 1 秒ほど長くかかります";
    if message_box(hwnd, q, MB_YESNO | MB_ICONQUESTION) == IDYES {
        with_app(|a| a.get_hand_reader());
    }
}

/// The lines over the text of a picture.
fn picture_head(p: &crate::page::Page) -> String {
    const SHOWN: usize = 12;
    let mut head = String::from("画像から読んだ文字です。数字と薬の名前を確かめてください。");
    let d = p.doubts();
    if !d.is_empty() {
        let more = if d.len() > SHOWN { " など" } else { "" };
        let d: Vec<&str> = d.into_iter().take(SHOWN).collect();
        head += &format!("\n⚠ 読みを確認：{}{more}", d.join("、"));
    }
    if p.unread() > 0 {
        head += &format!("\n⚠ 読めなかった所が{}か所（「画像」で確認）", p.unread());
    }
    head
}

/// A question for the user, asked with no borrow of App held.
enum Ask {
    /// the reader for handwriting could be downloaded
    HandReader,
    MissingModels {
        dir: PathBuf,
        missing: Vec<String>,
        to_get: Vec<ModelFile>,
    },
    /// the model for the partner's speech (`group`) is not there
    SpeechDownload {
        dir: PathBuf,
        group: &'static str,
        bytes: u64,
    },
}

/// Asks, then applies the answer (which may ask again).
fn run_ask(hwnd: HWND, mut ask: Option<Ask>) {
    while let Some(a) = ask.take() {
        ask = match a {
            Ask::MissingModels {
                dir,
                missing,
                to_get,
            } => {
                let list = missing.join("\n・");
                let choice = if !to_get.is_empty() {
                    let msg = format!(
                        "必要なモデルが見つかりません:\n・{list}\n\nインターネットから自動ダウンロードしますか？（約 {:.1} GB）\n\n「はい」: 自動ダウンロード\n「いいえ」: モデルフォルダを選択",
                        models::total_bytes(&to_get) as f64 / 1e9
                    );
                    message_box(hwnd, &msg, MB_YESNOCANCEL | MB_ICONQUESTION)
                } else {
                    let msg = format!(
                        "必要なモデルが見つかりません:\n・{list}\n\nフォルダを選択しますか？"
                    );
                    if message_box(hwnd, &msg, MB_YESNO | MB_ICONQUESTION) == IDYES {
                        IDNO
                    } else {
                        IDCANCEL
                    }
                };
                if choice == IDYES {
                    with_app(|a| a.begin_download(dir, models::ALL_GROUPS.to_vec()));
                    None
                } else if choice == IDNO {
                    match pick_folder(hwnd, "モデルフォルダを選択") {
                        Some(p) => with_app(|a| {
                            a.settings.model_dir = p.to_string_lossy().into_owned();
                            a.settings.save();
                            a.initializing = false;
                            a.begin_init(p)
                        })
                        .flatten(),
                        None => {
                            with_app(|a| {
                                a.update_lora_button(None);
                                a.finish_init(false);
                            });
                            None
                        }
                    }
                } else {
                    with_app(|a| {
                        a.update_lora_button(None);
                        a.finish_init(false);
                    });
                    None
                }
            }
            Ask::HandReader => {
                ask_hand_reader(hwnd);
                None
            }
            Ask::SpeechDownload { dir, group, bytes } => {
                let nepali = group == models::GROUP_ASR_NE;
                let vietnamese = group == models::GROUP_ASR_VI;
                let japanese = group == models::GROUP_ASR_JA;
                // With Whisper there, Nepali and Vietnamese work without the
                // download, less accurately.
                let instead = (nepali || vietnamese) && engine::has_whisper();
                let q = format!(
                    "{}の音声入力に使うモデルを自動ダウンロードしますか？（約 {:.2} GB）{}",
                    if japanese {
                        "日本語"
                    } else if nepali {
                        "ネパール語"
                    } else {
                        "ベトナム語"
                    },
                    bytes as f64 / 1e9,
                    if japanese {
                        "\n\n介護の用語を聞き取りやすい新しいモデルです。\n「いいえ」: 今回は今のモデルで聞き取ります"
                    } else if instead {
                        "\n\n「いいえ」: 今回は Whisper で聞き取ります（正確さは下がります）"
                    } else {
                        ""
                    }
                );
                if message_box(hwnd, &q, MB_YESNO | MB_ICONQUESTION) == IDYES {
                    with_app(|a| {
                        if !a.initializing && !a.lora_busy && !a.closing {
                            a.begin_download(dir, vec![group]);
                        }
                    });
                    None
                } else if japanese {
                    with_app(|a| a.mic_ja()).flatten()
                } else if instead {
                    with_app(|a| {
                        if nepali {
                            a.keep_whisper_for_ne = true;
                        } else {
                            a.keep_whisper_for_vi = true;
                        }
                        a.mic_target()
                    })
                    .flatten()
                } else {
                    None
                }
            }
        };
    }
}

// ---- window procedures ----

extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APP_EVENTS => {
            for e in engine::drain() {
                let ask = with_app(|a| a.on_event(e)).flatten();
                run_ask(hwnd, ask);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            with_app(|a| a.layout());
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = unsafe { &*(lp.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            with_app(|a| {
                a.recreate_fonts();
                a.layout();
            });
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            // in DIPs, so that nothing overlaps on an enlarged screen; the height never more
            // than most of the screen
            unsafe {
                let k = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                mmi.ptMinTrackSize = POINT {
                    x: (420.0 * k) as i32,
                    y: ((480.0 * k) as i32).min(GetSystemMetrics(SM_CYSCREEN) * 4 / 5),
                };
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xFFFF) as i32;
            let code = ((wp.0 >> 16) & 0xFFFF) as u32;
            on_command(hwnd, id, code);
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let dis = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            with_app(|a| a.draw_mic(dis));
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wp.0 as *mut _);
            unsafe {
                SetTextColor(hdc, COLORREF(0x555555));
                SetBkColor(hdc, COLORREF(0xF9F6F4)); // #F4F6F9 as BGR
                LRESULT(bar_brush().0 as isize)
            }
        }
        WM_ERASEBKGND => {
            let hdc = HDC(wp.0 as *mut _);
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
                FillRect(hdc, &rc, bar_brush());
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            let cancel = with_app(|a| {
                a.closing = true;
                a.set_controls_enabled(false);
                a.download_cancel.clone()
            })
            .flatten();
            if let Some(c) = cancel {
                c.store(true, Ordering::SeqCst);
            }
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            engine::shutdown();
            let code = with_app(|a| a.exit_code).unwrap_or(0);
            unsafe { PostQuitMessage(code) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn bar_brush() -> HBRUSH {
    thread_local! {
        static B: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0xF9F6F4)) };
    }
    B.with(|b| *b)
}

fn on_command(hwnd: HWND, id: i32, code: u32) {
    let ask = match id {
        ID_MIC_JA => with_app(|a| a.mic_ja()).flatten(),
        ID_MIC_STOP => {
            with_app(|a| a.set_mic_highlight("none"));
            engine::stop_listening();
            None
        }
        ID_MIC_TARGET => with_app(|a| a.mic_target()).flatten(),
        ID_TEXTDIR => {
            with_app(|a| {
                a.text_dir_mode = (a.text_dir_mode + 1) % 3;
                a.update_target_labels();
            });
            None
        }
        ID_SEND => with_app(|a| a.send_text()).and(None),
        ID_PASTE => with_app(|a| a.paste()).and(None),
        ID_PASTE_TR => with_app(|a| a.paste_translate()).and(None),
        ID_CLEAR => with_app(|a| a.clear_history()).and(None),
        ID_FONT => with_app(|a| a.toggle_font()).and(None),
        ID_PAIR if code == CBN_SELCHANGE => with_app(|a| a.pair_changed()).and(None),
        ID_REFINE if code == BN_CLICKED => with_app(|a| a.refine_changed()).and(None),
        ID_MODELDIR => {
            let busy = with_app(|a| a.initializing || a.lora_busy).unwrap_or(true);
            if busy {
                None
            } else if let Some(p) = pick_folder(hwnd, "モデルフォルダを選択") {
                with_app(|a| {
                    a.settings.model_dir = p.to_string_lossy().into_owned();
                    a.settings.model_dir_fallback_used = false;
                    a.settings.save();
                    a.begin_init(p)
                })
                .flatten()
            } else {
                None
            }
        }
        ID_LORA => {
            let ok =
                with_app(|a| a.engine_ready && !a.initializing && !a.lora_busy).unwrap_or(false);
            if ok {
                if let Some(p) = pick_lora(hwnd) {
                    with_app(|a| a.start_lora(p));
                }
            }
            None
        }
        _ => None,
    };
    run_ask(hwnd, ask);
}

extern "system" fn chat_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(hwnd, &mut ps) };
            with_app(|a| {
                if let Err(e) = a.chat.paint() {
                    log(&format!("chat paint: {e}"));
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|a| a.chat.scroll_by(-delta / 120.0 * 60.0));
            LRESULT(0)
        }
        WM_VSCROLL => {
            let code = (wp.0 & 0xFFFF) as i32;
            with_app(|a| {
                let mut si = SCROLLINFO {
                    cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_ALL,
                    ..Default::default()
                };
                unsafe {
                    let _ = GetScrollInfo(hwnd, SB_VERT, &mut si);
                }
                let page = si.nPage as f32;
                match SCROLLBAR_COMMAND(code) {
                    SB_LINEUP => a.chat.scroll_by(-40.0),
                    SB_LINEDOWN => a.chat.scroll_by(40.0),
                    SB_PAGEUP => a.chat.scroll_by(-page),
                    SB_PAGEDOWN => a.chat.scroll_by(page),
                    SB_THUMBTRACK | SB_THUMBPOSITION => a.chat.scroll_to(si.nTrackPos as f32),
                    SB_TOP => a.chat.scroll_to(0.0),
                    SB_BOTTOM => a.chat.scroll_to_bottom(),
                    _ => {}
                }
                let _ = a.chat.scroll_pos();
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|a| a.on_chat_click(x, y));
            LRESULT(0)
        }
        WM_SIZE => {
            with_app(|a| a.chat.resized());
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Input box: Enter sends, Shift+Enter is a new line, Up/Down walk the history.
/// The input box's right-click menu: cut, copy, paste.
fn input_menu(hwnd: HWND, lp: LPARAM) {
    let (mut a, mut b) = (0u32, 0u32);
    unsafe {
        SendMessageW(
            hwnd,
            EM_GETSEL,
            Some(WPARAM(&mut a as *mut u32 as usize)),
            Some(LPARAM(&mut b as *mut u32 as isize)),
        );
        let Ok(menu) = CreatePopupMenu() else { return };
        let on = |yes: bool| {
            if yes {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            }
        };
        let free = with_app(|a| a.engine_ready && !a.busy_pasting()).unwrap_or(false);
        for (id, name, flags) in [
            (MENU_CUT, w!("切り取り(&T)"), on(b > a)),
            (MENU_COPY, w!("コピー(&C)"), on(b > a)),
            (MENU_PASTE, w!("貼り付け(&P)"), on(true)),
            (MENU_PASTE_TR, w!("貼って訳す(&R)\tCtrl+Shift+V"), on(free)),
            (MENU_ALL, w!("すべて選択(&A)"), on(true)),
        ] {
            let _ = AppendMenuW(menu, flags, id, name);
        }
        let (mut x, mut y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
        if lp.0 == -1 {
            // the menu key: at the box, not at the pointer
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            (x, y) = (rc.left + 8, rc.top + 8);
        }
        let _ = SetFocus(Some(hwnd));
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            x,
            y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        match id.0 as usize {
            MENU_CUT => {
                SendMessageW(hwnd, WM_CUT, None, None);
            }
            MENU_COPY => {
                SendMessageW(hwnd, WM_COPY, None, None);
            }
            MENU_PASTE => {
                with_app(|a| a.paste());
            }
            MENU_PASTE_TR => {
                with_app(|a| a.paste_translate());
            }
            MENU_ALL => {
                SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
            _ => {}
        }
    }
}

extern "system" fn input_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_KEYDOWN {
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let vk = VIRTUAL_KEY(wp.0 as u16);
        if vk == VK_RETURN && !shift && !ctrl {
            with_app(|a| a.send_text());
            return LRESULT(0);
        }
        // Plain text only (the box itself would take fonts and pictures over), and a picture
        // goes to the reader.
        let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
        if vk == VK_V && ctrl && !shift && !alt || vk == VK_INSERT && shift && !ctrl {
            with_app(|a| a.paste());
            return LRESULT(0);
        }
        if (vk == VK_UP || vk == VK_DOWN)
            && !shift
            && !ctrl
            && with_app(|a| a.history_key(vk == VK_UP)).unwrap_or(false)
        {
            return LRESULT(0);
        }
    }
    if msg == WM_PASTE {
        with_app(|a| a.paste());
        return LRESULT(0);
    }
    if msg == WM_CHAR && wp.0 == 0x16 {
        return LRESULT(0); // the Ctrl+V that pasted
    }
    if msg == WM_CONTEXTMENU {
        input_menu(hwnd, lp);
        return LRESULT(0);
    }
    if msg == WM_CHAR && wp.0 == 0x0D && unsafe { GetKeyState(VK_SHIFT.0 as i32) } >= 0 {
        return LRESULT(0); // the Enter that sent the text
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// LoRA button: right click removes the LoRA.
extern "system" fn lora_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_RBUTTONUP {
        with_app(|a| {
            if a.engine_ready && !a.initializing && !a.lora_busy {
                a.start_lora(String::new());
            }
        });
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

impl App {
    fn recreate_fonts(&mut self) {
        let k = self.dpi_scale();
        let mk = |size: f32, weight: i32| unsafe {
            CreateFontW(
                -(size * k).round() as i32,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
                w!("Yu Gothic UI"),
            )
        };
        let (old1, old2, old3) = (self.ui_font, self.input_font, self.mic_font);
        self.ui_font = mk(14.0, 400);
        self.input_font = mk(16.0, 400);
        self.mic_font = mk(16.0, 700);
        let set = |h: HWND, f: HFONT| unsafe {
            SendMessageW(h, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        };
        for h in [
            self.c.pair,
            self.c.model_dir,
            self.c.font,
            self.c.lora,
            self.c.clear,
            self.c.refine,
            self.c.status,
            self.c.text_dir,
            self.c.paste,
            self.c.paste_tr,
            self.c.send,
        ] {
            set(h, self.ui_font);
        }
        set(self.c.input, self.input_font);
        for h in [self.c.mic_ja, self.c.mic_stop, self.c.mic_target] {
            set(h, self.mic_font);
        }
        unsafe {
            for f in [old1, old2, old3] {
                if !f.is_invalid() {
                    let _ = DeleteObject(f.into());
                }
            }
        }
    }

    /// The three microphone buttons, coloured (the active one darker).
    fn draw_mic(&self, dis: &DRAWITEMSTRUCT) {
        let id = dis.CtlID as i32;
        let (base, active) = match id {
            ID_MIC_JA => (0xFFEFD6u32, self.active_mic == "ja"), // BGR of #D6EFFF
            ID_MIC_TARGET => (0xC2F0FF, self.active_mic == "target"), // #FFF0C2
            _ => (0xEBE7E5, false),                              // #E5E7EB
        };
        let fill = if active {
            if id == ID_MIC_JA {
                0xFFC87C
            } else {
                0x66D6FF
            } // #7CC8FF / #FFD666
        } else {
            base
        };
        unsafe {
            let br = CreateSolidBrush(COLORREF(fill));
            FillRect(dis.hDC, &dis.rcItem, br);
            let _ = DeleteObject(br.into());
            let disabled = (dis.itemState.0 & ODS_DISABLED.0) != 0;
            SetBkMode(dis.hDC, TRANSPARENT);
            SetTextColor(
                dis.hDC,
                COLORREF(if disabled { 0x909090 } else { 0x111111 }),
            );
            let old = SelectObject(dis.hDC, self.mic_font.into());
            let mut t: Vec<u16> = get_text(dis.hwndItem).encode_utf16().collect();
            let mut rc = dis.rcItem;
            DrawTextW(
                dis.hDC,
                &mut t,
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(dis.hDC, old);
            if (dis.itemState.0 & ODS_FOCUS.0) != 0 {
                let mut r = dis.rcItem;
                let _ = InflateRect(&mut r, -3, -3);
                let _ = DrawFocusRect(dis.hDC, &r);
            }
        }
    }
}

/// Creates the window and runs the message loop; returns the exit code.
pub fn run(smoke: bool) -> i32 {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES | ICC_TAB_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let _ = LoadLibraryW(w!("Msftedit.dll"));
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(main_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: w!("MagiTranslatorMain"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let wc2 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(chat_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("MagiTranslatorChat"),
            ..Default::default()
        };
        RegisterClassExW(&wc2);

        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("MagiTranslatorMain"),
            &HSTRING::from(TITLE),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            560,
            760,
            None,
            None,
            Some(hinst),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                log(&format!("CreateWindow failed: {e}"));
                return 1;
            }
        };
        // Initial size 560 x 760 DIPs on this monitor.
        let k = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            (560.0 * k) as i32,
            (760.0 * k) as i32,
            SWP_NOMOVE | SWP_NOZORDER,
        );

        let child =
            |class: PCWSTR, text: &str, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, id: i32| {
                CreateWindowExW(
                    ex,
                    class,
                    &HSTRING::from(text),
                    WS_CHILD | WS_VISIBLE | style,
                    0,
                    0,
                    10,
                    10,
                    Some(hwnd),
                    Some(HMENU(id as isize as *mut _)),
                    Some(hinst),
                    None,
                )
                .unwrap_or_default()
            };
        let btn = |text: &str, id: i32| {
            child(
                w!("BUTTON"),
                text,
                WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP,
                WINDOW_EX_STYLE::default(),
                id,
            )
        };
        let mic = |text: &str, id: i32| {
            child(
                w!("BUTTON"),
                text,
                WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP,
                WINDOW_EX_STYLE::default(),
                id,
            )
        };
        let c = Controls {
            pair: child(
                w!("COMBOBOX"),
                "",
                WINDOW_STYLE(CBS_DROPDOWNLIST as u32) | WS_TABSTOP | WS_VSCROLL,
                WINDOW_EX_STYLE::default(),
                ID_PAIR,
            ),
            model_dir: btn("モデル", ID_MODELDIR),
            font: btn("文字大", ID_FONT),
            lora: btn("LoRA", ID_LORA),
            clear: btn("履歴消去", ID_CLEAR),
            refine: child(
                w!("BUTTON"),
                "文脈校正",
                WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
                WINDOW_EX_STYLE::default(),
                ID_REFINE,
            ),
            status: child(
                w!("STATIC"),
                "待機中",
                WINDOW_STYLE(
                    windows::Win32::System::SystemServices::SS_ENDELLIPSIS.0
                        | windows::Win32::System::SystemServices::SS_NOPREFIX.0,
                ),
                WINDOW_EX_STYLE::default(),
                ID_STATUS,
            ),
            chat: child(
                w!("MagiTranslatorChat"),
                "",
                WS_VSCROLL,
                WINDOW_EX_STYLE::default(),
                0,
            ),
            text_dir: btn("自動", ID_TEXTDIR),
            paste: btn("貼付", ID_PASTE),
            paste_tr: btn("貼って訳す", ID_PASTE_TR),
            send: btn("翻訳", ID_SEND),
            input: child(
                w!("RICHEDIT50W"),
                "",
                WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32)
                    | WS_VSCROLL
                    | WS_TABSTOP
                    | WS_BORDER,
                WINDOW_EX_STYLE::default(),
                ID_INPUT,
            ),
            mic_ja: mic("あ (日本語)", ID_MIC_JA),
            mic_stop: mic("マイク停止", ID_MIC_STOP),
            mic_target: mic("ने (相手)", ID_MIC_TARGET),
            tooltip: CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                PCWSTR::null(),
                WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                Some(hwnd),
                None,
                Some(hinst),
                None,
            )
            .unwrap_or_default(),
        };
        SendMessageW(c.tooltip, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(420)));
        for item in ["日本語 ↔ ネパール語", "日本語 ↔ ベトナム語"] {
            let t = wide(item);
            SendMessageW(
                c.pair,
                CB_ADDSTRING,
                None,
                Some(LPARAM(t.as_ptr() as isize)),
            );
        }
        SendMessageW(
            c.input,
            EM_EXLIMITTEXT,
            None,
            Some(LPARAM(MAX_INPUT as isize)),
        );
        // Fonts for Devanagari and Japanese in the input box (RichEdit picks per script).
        SendMessageW(
            c.input,
            EM_SETLANGOPTIONS,
            None,
            Some(LPARAM((IMF_AUTOFONT | IMF_DUALFONT | IMF_UIFONTS) as isize)),
        );
        let _ = SetWindowSubclass(c.input, Some(input_subclass), 1, 0);
        let _ = SetWindowSubclass(c.lora, Some(lora_subclass), 2, 0);

        let settings = Settings::load();
        let chat = match Chat::new(c.chat) {
            Ok(ch) => ch,
            Err(e) => {
                log(&format!("Direct2D/DirectWrite unavailable: {e}"));
                return 1;
            }
        };
        let mut app = App {
            hwnd,
            c,
            chat,
            settings,
            ui_font: HFONT::default(),
            input_font: HFONT::default(),
            mic_font: HFONT::default(),
            pending: HashMap::new(),
            raw_texts: HashMap::new(),
            refined: BTreeMap::new(),
            batch: None,
            batch_done: None,
            pictures: Vec::new(),
            hand_asked: false,
            hand_loading: false,
            reading: None,
            reading_to_box: false,
            dropped: HashSet::new(),
            input_history: Vec::new(),
            history_idx: None,
            draft: String::new(),
            target_lang: "ne".into(),
            active_mic: "none",
            text_dir_mode: 0,
            engine_ready: false,
            initializing: false,
            lora_busy: false,
            closing: false,
            min_valid_id: 0,
            last_latency: String::new(),
            keep_whisper_for_ne: false,
            keep_whisper_for_vi: false,
            offer_japanese: false,
            download_cancel: None,
            init_dir: PathBuf::new(),
            init_check: None,
            smoke,
            smoke_id: 0,
            exit_code: 0,
        };
        app.target_lang = app.settings.target_lang.clone();
        app.chat.font_scale = app.settings.font_scale as f32;
        SendMessageW(
            app.c.pair,
            CB_SETCURSEL,
            Some(WPARAM(if app.target_lang == "vi" { 1 } else { 0 })),
            None,
        );
        SendMessageW(
            app.c.refine,
            BM_SETCHECK,
            Some(WPARAM(if app.settings.ja_refine_enabled {
                BST_CHECKED.0 as usize
            } else {
                0
            })),
            None,
        );
        app.recreate_fonts();
        app.update_target_labels();
        app.set_tip(
            app.c.refine,
            "直近3分の会話と介護用語で、日本語の聞き取りを選び直します。否定・数値は変えません。",
        );
        app.set_tip(app.c.text_dir, "テキスト翻訳の方向");
        app.set_tip(app.c.paste, "コピーした文字を入力欄に入れます（Ctrl+V）");
        app.set_tip(
            app.c.paste_tr,
            "コピーした文章を1文ずつ、日本語の画像は文字を読み取って訳します（Ctrl+Shift+V）",
        );
        app.update_lora_button(None);
        app.set_controls_enabled(false);
        // --smoke always tests the models installed next to the exe.
        let dir = if smoke {
            crate::settings::bundled_model_dir()
        } else {
            PathBuf::from(&app.settings.model_dir)
        };
        APP.with(|a| *a.borrow_mut() = Some(app));

        let hw = hwnd.0 as isize;
        engine::set_waker(Box::new(move || {
            let _ = PostMessageW(
                Some(HWND(hw as *mut _)),
                WM_APP_EVENTS,
                WPARAM(0),
                LPARAM(0),
            );
        }));
        with_app(|a| a.layout());
        let _ = ShowWindow(
            hwnd,
            if smoke {
                SW_SHOWMINNOACTIVE
            } else {
                SW_SHOWDEFAULT
            },
        );
        let _ = UpdateWindow(hwnd);
        let ask = with_app(|a| a.begin_init(dir)).flatten();
        run_ask(hwnd, ask);

        let mut msg = MSG::default();
        let mut code = 0;
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 == 0 {
                code = msg.wParam.0 as i32;
                break;
            }
            if r.0 == -1 {
                break;
            }
            if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_V.0 as usize {
                let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
                if down(VK_CONTROL) && down(VK_SHIFT) && !down(VK_MENU) {
                    // held down or pressed twice, it does not stop what it started
                    with_app(|a| {
                        if !a.busy_pasting() {
                            a.paste_translate();
                        }
                    });
                    continue;
                }
            }
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        APP.with(|a| {
            if let Ok(mut g) = a.try_borrow_mut() {
                *g = None;
            }
        });
        CoUninitialize();
        code
    }
}
