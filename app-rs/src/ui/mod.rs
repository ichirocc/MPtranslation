//! The main window (Win32). All UI state is in one `App` owned by the UI
//! thread; worker threads and the core only queue events (engine::post).
//!
//! Modal dialogs are never shown while `App` is borrowed: a handler returns
//! what to ask, the dialog runs with no borrow held (its message loop may
//! re-enter the window procedure), then the answer is applied.
mod capture;
pub mod chat;
mod ocr;
mod over;
mod pick;
pub mod picture;
mod picture_in;
pub mod prefs;
pub mod theme;
mod words;

use crate::care;
use crate::engine::{self, Event};
use crate::logfile;
use crate::logic;
use crate::models::{self, ModelFile};
use crate::overlay::Seen;
use crate::paste;
use crate::ppocr;
use crate::settings::{log, Settings};
use chat::{Chat, Hit};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use theme::{icon, Kind, Look};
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

/// the height of the top bar, and of the status line over the input box, in DIPs
const TOP: f32 = 54.0;
const STATUS: f32 = 28.0;

pub const TITLE: &str = "MagiTranslator Windows";
const WM_APP_EVENTS: u32 = WM_APP + 1;
/// the text in the input box changed
const WM_APP_INPUT: u32 = WM_APP + 2;
/// the sign beside the clock was pressed
const WM_APP_TRAY: u32 = WM_APP + 3;
/// the timer while the chosen text is taken from another program
const TIMER_OVER: usize = 7;
const TIMER_MINUTE: usize = 8;

// control ids
const ID_PAIR: i32 = 101;
const ID_PREFS: i32 = 102;
const ID_CLEAR: i32 = 105;
const ID_STATUS: i32 = 107;
const ID_SEND: i32 = 109;
const ID_PASTE: i32 = 110;
const ID_INPUT: i32 = 111;
const ID_MIC_JA: i32 = 112;
const ID_MIC_TARGET: i32 = 114;
const ID_PASTE_TR: i32 = 115;
const ID_CAPTURE: i32 = 116;
// the input box's menu
const MENU_CUT: usize = 1;
const MENU_COPY: usize = 2;
const MENU_PASTE: usize = 3;
const MENU_PASTE_TR: usize = 4;
const MENU_ALL: usize = 5;

const MAX_INPUT: usize = paste::MAX_PASTE;

struct Controls {
    pair: HWND,
    clear: HWND,
    prefs: HWND,
    status: HWND,
    chat: HWND,
    paste: HWND,
    paste_tr: HWND,
    capture: HWND,
    send: HWND,
    input: HWND,
    mic_ja: HWND,
    mic_target: HWND,
    tooltip: HWND,
}

pub struct App {
    hwnd: HWND,
    c: Controls,
    chat: Chat,
    settings: Settings,
    ui_font: HFONT,
    small_font: HFONT,
    input_font: HFONT,
    /// the card round the input box, in DIPs
    card: (f32, f32, f32, f32),
    /// rows of the input box, and whether it was empty at the last look
    rows: i32,
    empty: bool,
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
    voices_loading: bool,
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
    /// the LoRA in use
    lora: Option<String>,
    /// Its size and the start of its SHA-256, once read.
    lora_mark: String,
    /// the search for other wordings: its id and its bubble
    others: Option<(i64, u64)>,
    /// the translation being put back into its first language: the id and the bubble
    going_back: Option<(i64, u64)>,
    /// the bubble translated last: a doubt comes right after its translation
    last_done: Option<u64>,
    /// the last translations and their bubbles (`take_back`)
    spoken: std::collections::VecDeque<(i64, u64)>,
    closing: bool,
    /// × ends the app although it would wait beside the clock
    quitting: bool,
    min_valid_id: i64,
    last_latency: String,
    /// the settings last written into the log (log_times)
    logged_set_up: String,
    download_cancel: Option<Arc<AtomicBool>>,
    /// the daily look for a new version runs (update.rs)
    update_started: bool,
    /// the models that are still missing come in behind the conversation; its stop
    parts: Option<Arc<AtomicBool>>,
    /// that was tried since the start
    parts_tried: bool,
    /// models came since the engine was started
    parts_new: bool,
    /// that failed: when
    parts_failed: Option<std::time::Instant>,
    /// the build whose waiting setup was told on the main window
    new_told: u64,
    /// The user chose Whisper for Nepali rather than downloading the Nepali
    /// model: not asked again until the next start.
    keep_whisper_for_ne: bool,
    /// The same for Vietnamese and VietASR.
    keep_whisper_for_vi: bool,
    /// Only the earlier Japanese model is there; offer the new one (once per start).
    offer_japanese: bool,
    /// The same for the earlier Vietnamese model.
    offer_vietnamese: bool,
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
    /// the frames whose translation failed: their Japanese stays, with a mark
    lost: Vec<bool>,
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
            if self.lost.get(i) == Some(&true) {
                m.push("訳せませんでした。日本語を直すと、もう一度訳します".into());
            }
            if !f.doubt.is_empty() {
                m.push(format!("読みの確認：{}", f.doubt.join("、")));
            }
            if f.clipped {
                m.push("文の端が切れているようです。広めに切り取ると全部訳せます".into());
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
    /// its text was read from a picture
    picture: bool,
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

const CAPTURE: &str = "切り取って訳す";
const NOT_OPENED: &str = "画像のファイルを開けませんでした";

/// The files dropped on the window.
fn dropped_files(wp: WPARAM) -> Vec<String> {
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
    let d = HDROP(wp.0 as *mut _);
    unsafe {
        let n = DragQueryFileW(d, u32::MAX, None);
        let one = |i| {
            let mut buf = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
            let n = DragQueryFileW(d, i, Some(&mut buf)) as usize;
            String::from_utf16_lossy(&buf[..n])
        };
        let all = (0..n).map(one).collect();
        DragFinish(d);
        all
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
            if !paste::is_picture(&f) {
                return Clip::Unusable("貼り付けられるのは文字と画像だけです");
            }
            return match std::fs::read(&f) {
                Ok(b) => Clip::Picture(b),
                Err(_) => Clip::Unusable(NOT_OPENED),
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
    pick_file(owner, w!("LoRA か、その鍵"), w!("*.gguf;*.tsv;*.txt"))
}

fn pick_file(owner: HWND, name: PCWSTR, files: PCWSTR) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let spec = [COMDLG_FILTERSPEC {
            pszName: name,
            pszSpec: files,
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
        prefs::say(s);
    }

    /// Typing can begin before the models are there: only sending has to wait.
    fn set_controls_enabled(&self, enabled: bool) {
        let can = enabled && !self.initializing && !self.lora_busy;
        for h in [
            self.c.mic_ja,
            self.c.mic_target,
            self.c.send,
            self.c.paste,
            self.c.paste_tr,
            self.c.capture,
            self.c.clear,
        ] {
            enable(h, can);
        }
        let idle = !self.initializing && !self.lora_busy;
        enable(self.c.pair, idle);
        self.show_prefs();
    }

    /// How things stand, for the settings window.
    fn prefs_state(&self) -> prefs::State {
        let s = &self.settings;
        prefs::State {
            lang: self.target_lang.clone(),
            font: s.font_scale,
            look: s.look.clone(),
            over: s.over_apps,
            auto_update: s.auto_update,
            new: crate::update::now_state(),
            models_say: self.models_say(),
            over_key: s.over_key,
            refine: s.ja_refine_enabled,
            tone: s.ja_tone,
            end_at_sentence: s.end_at_sentence,
            speaker_split: s.speaker_split,
            noise: s.noise_reducer,
            voices: if self.voices_loading {
                prefs::Hand::Coming
            } else if self.has_voices() {
                prefs::Hand::There
            } else {
                prefs::Hand::Missing
            },
            words_by_sound: s.words_by_sound,
            model_dir: s.model_dir.clone(),
            lora: self
                .lora
                .clone()
                .or_else(|| s.lora_last.clone())
                .unwrap_or_default(),
            lora_on: self.lora.is_some(),
            lora_mark: self.lora_mark.clone(),
            hand: if self.hand_loading {
                prefs::Hand::Coming
            } else if self.can_get_hand_reader() {
                prefs::Hand::Missing
            } else {
                prefs::Hand::There
            },
            log: s.log_rules(),
            words: crate::words::count(&crate::words::dir()),
            models: models::downloaded(Path::new(&s.model_dir))
                .iter()
                .filter_map(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
                .sum(),
            idle: !self.initializing && !self.lora_busy,
            ready: self.engine_ready,
        }
    }

    /// Tells the settings window, when it is open.
    fn show_prefs(&self) {
        if prefs::window().is_some() {
            prefs::update(self.prefs_state());
        }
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

    /// The LoRA in use from now on; the last one is remembered, to be switched on again.
    fn lora_in_use(&mut self, active: Option<&str>) {
        self.lora = active
            .filter(|p| !p.is_empty() && Path::new(p).is_file())
            .map(str::to_string);
        if self.lora.is_some() && self.settings.lora_last != self.lora {
            self.settings.lora_last = self.lora.clone();
            self.settings.save();
        }
        self.lora_mark.clear();
        if let Some(path) = self.lora.clone() {
            // only to be shown: any file is used, known or not
            std::thread::spawn(move || {
                if let Ok(mark) = models::file_mark(Path::new(&path)) {
                    log(&format!("LoRA in use: {mark}"));
                    engine::post(Event::LoraMark { path, mark });
                }
            });
        }
        self.show_prefs();
    }

    fn partner(&self) -> &'static str {
        if self.target_lang == "ne" {
            "ネパール語"
        } else {
            "ベトナム語"
        }
    }

    /// The languages, and the direction when it is not found out by itself.
    fn pair_text(&self) -> String {
        let p = self.partner();
        match self.text_dir_mode {
            1 => format!("日本語 → {p}"),
            2 => format!("{p} → 日本語"),
            _ => format!("日本語 と {p}"),
        }
    }

    fn update_target_labels(&mut self) {
        theme::change(self.c.pair, Kind::Title, None, &self.pair_text());
        self.update_mics();
        self.layout();
    }

    /// The two microphone buttons: the one that is on stops it.
    fn update_mics(&self) {
        for (h, name, lang) in [
            (self.c.mic_ja, "ja", "日本語"),
            (self.c.mic_target, "target", self.partner()),
        ] {
            if self.active_mic == name {
                theme::change(h, Kind::Recording, Some(icon::STOP), "録音を止める");
            } else {
                let t = format!("{lang}で話す");
                theme::change(h, Kind::Mic(name == "ja"), Some(icon::MIC), &t);
            }
        }
    }

    /// What the partner's microphone still needs, as its tooltip.
    fn update_mic_tip(&self) {
        let tip = if engine::hears(&self.target_lang) {
            String::new()
        } else if self.target_lang == "ne" {
            format!("ネパール語の音声入力には {} が必要です", models::NEPALI)
        } else if self.target_lang == "vi" {
            format!("ベトナム語の音声入力には {} が必要です", models::VIETNAMESE)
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
        self.update_mics();
    }

    fn layout(&mut self) {
        self.place();
        // another width breaks the text in the box into another number of rows
        let rows = self.input_rows();
        if rows != self.rows {
            self.rows = rows;
            self.place();
        }
    }

    /// Rows of the input box, as many as it may show.
    fn input_rows(&self) -> i32 {
        if picture::is_open() {
            // one line there; the number is taken up again with the conversation
            return self.rows;
        }
        let n = unsafe { SendMessageW(self.c.input, EM_GETLINECOUNT, None, None).0 };
        n.clamp(2, 7) as i32
    }

    fn place(&mut self) {
        const PAD: f32 = 20.0;
        let k = self.dpi_scale();
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let (w, h) = (rc.right as f32 / k, rc.bottom as f32 / k);
        let px = |v: f32| (v * k).round() as i32;
        let mv = |hw: HWND, x: f32, y: f32, cx: f32, cy: f32| {
            let (l, t) = (px(x), px(y));
            theme::put(hw, l, t, px(x + cx) - l, px(y + cy) - t);
        };
        let wants = |h: HWND, kind: Kind| theme::wants(kind, &get_text(h));
        // the top: the languages on the left, two quiet buttons on the right
        let (bh, by) = (34.0, (TOP - 34.0) / 2.0);
        let quiet = wants(self.c.prefs, Kind::Quiet);
        let mut x = w - PAD + 8.0 - quiet;
        mv(self.c.prefs, x, by, quiet, bh);
        let quiet = wants(self.c.clear, Kind::Quiet);
        x -= quiet;
        mv(self.c.clear, x, by, quiet, bh);
        let pair = wants(self.c.pair, Kind::Title).min(x - PAD);
        mv(self.c.pair, PAD - 8.0, by, pair, bh);
        // from the bottom: the microphones, the card with the input box, the status line
        let (mic_h, gap) = (54.0, 12.0);
        let my = h - PAD - mic_h;
        let c = &self.c;
        // beside a picture there is room for one line, or for the microphones alone
        let picture = picture::is_open();
        let line = picture && self.wide();
        for h in [c.input, c.send] {
            show_if(h, !picture || line);
        }
        for h in [c.paste, c.paste_tr, c.capture] {
            show_if(h, !picture);
        }
        show_if(c.chat, !picture);
        if picture {
            let mut end = w - PAD;
            if line {
                for h in [c.mic_target, c.mic_ja] {
                    let own = theme::wants(Kind::Mic(false), "ネパール語で話す") + 36.0;
                    mv(h, end - own, my, own, mic_h);
                    end -= own + gap;
                }
                self.card = (PAD, my, end - PAD, mic_h);
                let main = wants(c.send, Kind::Main);
                mv(c.send, end - 7.0 - main, my + 7.0, main, 40.0);
                mv(
                    c.input,
                    PAD + 18.0,
                    my + 15.0,
                    end - PAD - main - 40.0,
                    26.0,
                );
            } else {
                let half = (w - 2.0 * PAD - gap) / 2.0;
                mv(c.mic_ja, PAD, my, half, mic_h);
                mv(c.mic_target, PAD + half + gap, my, half, mic_h);
                self.card = (0.0, 0.0, 0.0, 0.0);
            }
            mv(c.status, PAD + 2.0, my - 24.0, w - 2.0 * PAD - 4.0, 18.0);
            let (y, low) = (px(TOP + 1.0), px(my - STATUS));
            picture::arrange(0, y, rc.right, (low - y).max(40));
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            return;
        }
        let half = (w - 2.0 * PAD - gap) / 2.0;
        mv(self.c.mic_ja, PAD, my, half, mic_h);
        mv(self.c.mic_target, PAD + half + gap, my, half, mic_h);
        // the box grows with its text as long as the conversation keeps some room
        let row = 26.0;
        let around = 14.0 + 6.0 + 40.0 + 14.0;
        let room = my - gap - TOP - STATUS - 130.0 - around;
        let input_h = (self.rows as f32 * row).min(room).max(row);
        let card_h = around + input_h;
        let cy = my - gap - card_h;
        self.card = (PAD, cy, w - 2.0 * PAD, card_h);
        mv(
            self.c.input,
            PAD + 18.0,
            cy + 14.0,
            w - 2.0 * PAD - 28.0,
            input_h,
        );
        let ay = cy + card_h - 54.0;
        let mut x = PAD + 12.0;
        let main = wants(self.c.send, Kind::Main);
        // in the smallest window even two of the buttons need shorter words
        let full = theme::wants(Kind::Quiet, CAPTURE);
        let two = wants(self.c.paste_tr, Kind::Quiet) + full;
        let t = if x + two <= w - PAD - 14.0 - main {
            CAPTURE
        } else {
            "切り取る"
        };
        theme::change(self.c.capture, Kind::Quiet, Some(icon::CUT_OUT), t);
        let quiet = [self.c.paste, self.c.paste_tr, self.c.capture];
        let quiet = quiet.map(|h| (h, wants(h, Kind::Quiet)));
        let all: f32 = quiet.iter().map(|q| q.1).sum();
        // a narrow window leaves out what Ctrl+V and the menu of the box do as well
        let all_fit = x + all <= w - PAD - 14.0 - main;
        show_if(self.c.paste, all_fit);
        for (h, own) in quiet.into_iter().skip(!all_fit as usize) {
            mv(h, x, ay + 3.0, own, 34.0);
            x += own;
        }
        mv(self.c.send, w - PAD - 14.0 - main, ay, main, 40.0);
        mv(
            self.c.status,
            PAD + 2.0,
            cy - STATUS + 6.0,
            w - 2.0 * PAD - 4.0,
            18.0,
        );
        mv(
            self.c.chat,
            0.0,
            TOP + 1.0,
            w,
            (cy - STATUS - TOP - 1.0).max(40.0),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        self.chat.resized();
    }

    /// The top bar and the card under the input box; everything else is a window of its own.
    fn paint(&self, dc: HDC) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let c = theme::colors();
        let r = theme::on_dc(dc, &rc, self.dpi_scale(), |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.bg)?;
            p.fill(theme::rect(0.0, 0.0, w, TOP), 0.0, c.card)?;
            p.fill(theme::rect(0.0, TOP, w, 1.0), 0.0, c.line)?;
            let (x, y, cw, ch) = self.card;
            if cw > 0.0 {
                p.card(theme::rect(x, y, cw, ch))?;
            }
            Ok(())
        });
        if let Err(e) = r {
            log(&format!("window not drawn: {e}"));
        }
    }

    /// The input box has another number of rows, or is empty now, or not any more.
    fn input_changed(&mut self) {
        let empty = unsafe { GetWindowTextLengthW(self.c.input) } == 0;
        if empty != self.empty {
            self.empty = empty;
            unsafe {
                let _ = InvalidateRect(Some(self.c.input), None, true);
            }
        }
        if self.input_rows() != self.rows {
            self.layout();
        }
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
                logfile::sentence(&format!("refined #{id}"), &[&original, &refined]);
                if id > self.min_valid_id {
                    self.refined.insert(id, original);
                    while self.refined.len() > 64 {
                        self.refined.pop_first();
                    }
                }
            }
            Event::Asr { id, text, lang, ms } => {
                let waiting = engine::waiting();
                logfile::sentence(&format!("asr {lang} #{id} {ms:.0}ms, {waiting}"), &[&text]);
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
            } => {
                self.on_trans(id, src, tr, pair, ms);
                self.log_times(id);
            }
            Event::TransDraft { id, so_far } => self.on_draft(id, &so_far),
            Event::Status(st) => self.on_status(&st),
            Event::Alternative {
                id,
                found,
                kept,
                over,
            } => {
                pick::on_result(id, found.clone(), kept, over);
                self.on_alternative(id, found, over)
            }
            Event::PictureRead { key, page } => return self.on_picture(key, page),
            Event::HandReader(r) => self.on_hand_reader(r),
            Event::VoiceModel(r) => self.on_voice_model(r),
            Event::InitDone { rc } => return self.on_init_done(rc),
            Event::DownloadProgress(s) => self.status(&s),
            Event::DownloadDone(r) => return self.on_download_done(r),
            Event::PartsDone(r) => return self.on_parts_done(r),
            Event::TryModels => {
                if !self.engine_ready && !self.initializing && !self.closing {
                    return self.begin_init(PathBuf::from(&self.settings.model_dir));
                }
            }
            Event::LoraMark { path, mark } => {
                if self.lora.as_deref() == Some(&path) {
                    self.lora_mark = mark;
                    self.show_prefs();
                }
            }
            Event::CareDone(r) => self.on_care_done(r),
            Event::LoraDone { rc, path } => self.on_lora_done(rc, path),
            Event::ModelsDeleted(left) => return Some(Ask::ModelsDeleted(left)),
            Event::LookedForNew => self.show_prefs(),
            Event::Minute => return self.on_minute(),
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

    /// The translation as far as it is written. It is only shown: the log, the copy buttons and
    /// the pictures wait for the finished one.
    fn on_draft(&mut self, id: i64, so_far: &str) {
        if id <= self.min_valid_id || self.dropped.contains(&id) || so_far.trim().is_empty() {
            return;
        }
        self.in_progress(id, |b| b.set_draft(so_far));
    }

    /// A translation takes longer than it should: the reader is told, and it goes on.
    fn on_slow(&mut self, id: i64) {
        if id > self.min_valid_id && !self.dropped.contains(&id) {
            self.in_progress(id, |b| b.set_slow());
        }
    }

    /// Changes the bubble whose translation is being written.
    fn in_progress(&mut self, id: i64, change: impl FnOnce(&mut chat::Bubble)) {
        let key = match &self.batch {
            Some(b) if b.id == id && b.frame.is_some() => return,
            Some(b) if b.id == id => Some(b.key),
            _ => self.pending.get(&id).copied(),
        };
        let follow = self.chat.at_bottom();
        let Some(b) = key.and_then(|k| self.chat.get(k)) else {
            return;
        };
        change(b);
        if follow {
            self.chat.scroll_to_bottom();
        } else {
            self.chat.redraw();
        }
    }

    /// 「ほかの言い方」 under a bubble: looks for them, or puts them away.
    fn show_others(&mut self, key: u64) {
        let open = self.chat.get(key).is_some_and(|b| b.others.is_some());
        self.close_others();
        if open {
            return;
        }
        let Some(b) = self.chat.get(key) else { return };
        let Some(s) = &b.said else { return };
        let id = engine::find_alternatives(&s.text, &s.src, &s.dst, &b.translated);
        if id <= 0 {
            self.status("いまは、ほかの言い方を探せません（モデルの準備が要ります）");
            return;
        }
        b.others = Some(chat::Others {
            say: "ほかの言い方を探しています。数秒かかります…".into(),
            ..Default::default()
        });
        b.invalidate();
        self.others = Some((id, key));
        self.chat.show_end_of(key);
    }

    /// 「逆翻訳」 under a bubble: its translation in the language it was made from, or away with it.
    fn show_back(&mut self, key: u64) {
        let open = self.chat.get(key).is_some_and(|b| !b.back.is_empty());
        self.close_others();
        let Some(b) = self.chat.get(key) else { return };
        if open {
            b.back.clear();
            b.invalidate();
            self.chat.redraw();
            return;
        }
        let Some(s) = &b.said else { return };
        let id = engine::translate_back(&b.translated, &s.dst, &s.src);
        if id <= 0 {
            self.status("いまは、逆翻訳できません（モデルの準備が要ります）");
            return;
        }
        b.back = "逆翻訳しています…".into();
        b.invalidate();
        self.going_back = Some((id, key));
        self.chat.show_end_of(key);
    }

    fn on_back(&mut self, key: u64, found: Option<(String, String)>, over: bool) {
        self.going_back = None;
        let Some(b) = self.chat.get(key) else { return };
        match found {
            Some((t, _)) => {
                let lang = b
                    .said
                    .as_ref()
                    .map_or("元の言葉", |s| match s.src.as_str() {
                        "ja" => "日本語",
                        "ne" => "ネパール語",
                        "vi" => "ベトナム語",
                        _ => "元の言葉",
                    });
                b.back = format!("逆翻訳（{lang}に戻した目安）：{t}");
            }
            // a second press asks again
            None => {
                b.back.clear();
                self.status(if over {
                    "逆翻訳できませんでした"
                } else {
                    "話し声か、ほかの訳が入ったので、逆翻訳をやめました。もう一度押すと試せます"
                });
            }
        }
        if let Some(b) = self.chat.get(key) {
            b.invalidate();
        }
        self.chat.show_end_of(key);
    }

    /// 「言葉を選び直す」 under the other wordings: a window for one word of the sentence.
    fn show_word(&mut self, key: u64) -> Option<pick::Asked> {
        self.close_others();
        let s = self.chat.get(key)?.said.as_ref()?;
        Some(pick::Asked {
            key,
            text: s.text.trim().to_string(),
            src: s.src.clone(),
            dst: s.dst.clone(),
        })
    }

    /// Another translation takes the place of a bubble's; the conversation the model is given
    /// stays as it was. False: the bubble is gone.
    fn take_wording(&mut self, key: u64, new: &str) -> bool {
        let Some(b) = self.chat.get(key) else {
            return false;
        };
        b.translated = new.to_string();
        b.back.clear();
        b.invalidate();
        // one still on its way is of the words that went
        if self.going_back.is_some_and(|g| g.1 == key) {
            engine::stop_alternatives();
            self.going_back = None;
        }
        self.chat.redraw();
        true
    }

    fn close_others(&mut self) {
        engine::stop_alternatives();
        pick::cut();
        self.others = None;
        if let Some(b) = self.going_back.take().and_then(|g| self.chat.get(g.1)) {
            b.back.clear();
            b.invalidate();
        }
        for b in &mut self.chat.bubbles {
            if b.others.take().is_some() {
                b.invalidate();
            }
        }
        self.chat.redraw();
    }

    fn on_alternative(&mut self, id: i64, found: Option<(String, String)>, over: bool) {
        if let Some((_, key)) = self.going_back.filter(|g| g.0 == id) {
            return self.on_back(key, found, over);
        }
        let Some((_, key)) = self.others.filter(|o| o.0 == id) else {
            return;
        };
        let Some(b) = self.chat.get(key) else { return };
        let Some(o) = &mut b.others else { return };
        if let Some(f) = found {
            o.rows.push(f);
        } else {
            o.say = match (o.rows.is_empty(), over) {
                (false, _) => "押すと、訳の表示とコピーが入れ替わります。",
                (true, true) => "ほかの言い方は見つかりませんでした。",
                (true, false) => {
                    "話し声か、ほかの訳が入ったので、探すのをやめました。もう一度押すと探せます。"
                }
            }
            .into();
        }
        b.invalidate();
        self.chat.show_end_of(key);
    }

    /// The chosen wording takes the place of the translation; the conversation the model is
    /// given stays as it was.
    fn choose_other(&mut self, key: u64, i: usize) {
        let new = self.chat.get(key).and_then(|b| {
            let o = b.others.as_ref()?;
            o.rows.get(i).map(|r| r.0.clone())
        });
        let Some(new) = new else { return };
        self.close_others();
        self.take_wording(key, &new);
        self.status("選んだ言い方に入れ替えました");
    }

    /// How long each step took, on a line of its own without anybody's words. Before the first
    /// one, and when a setting that matters was changed: with which settings.
    fn log_times(&mut self, id: i64) {
        let Some(t) = engine::take_times(id) else {
            return;
        };
        let now = self.set_up();
        if self.logged_set_up != now {
            log(&format!("settings {now}"));
            self.logged_set_up = now;
        }
        log(&format!("times {t}"));
    }

    /// What the speed and the wording depend on besides the PC.
    fn set_up(&self) -> String {
        let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
        let s = &self.settings;
        let lora = self.lora.as_ref().map_or(0, |l| size(Path::new(l)));
        logic::set_up(&[
            ("commit", env!("MAGI_COMMIT").into()),
            (
                "model",
                size(&self.init_dir.join(models::PLAMO)).to_string(),
            ),
            ("lora", lora.to_string()),
            (
                "old_speech_model",
                (!self.init_dir.join(models::JAPANESE).is_file()).to_string(),
            ),
            ("lang", self.target_lang.clone()),
            ("refine", s.ja_refine_enabled.to_string()),
            ("tone", s.ja_tone.to_string()),
            ("words", s.word_table.to_string()),
            ("end_at_sentence", s.end_at_sentence.to_string()),
            ("speaker_split", s.speaker_split.to_string()),
            ("words_by_sound", s.words_by_sound.to_string()),
            ("noise_reducer", s.noise_reducer.to_string()),
        ])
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
        let waiting = engine::waiting();
        logfile::sentence(
            &format!("trans {pair} #{id} {ms:.0}ms, {waiting}"),
            &[&src, &tr],
        );
        let raw = self.raw_texts.remove(&id);
        if self.dropped.remove(&id) || id <= self.min_valid_id {
            return;
        }
        if self.batch.as_ref().is_some_and(|b| b.id == id) {
            self.batch_next(&tr, pair == "queue_drop");
            return;
        }
        self.batch_done = None;
        self.last_done = None;
        if let Some(b) = self.pending.get(&id).and_then(|&k| self.chat.get(k)) {
            b.set_draft("");
        }
        let is_ja = pair.starts_with("ja->");
        if let Some(secs) = pair.strip_prefix("asr_drop:") {
            // more than an hour of voice waited: the oldest was not heard (the phone app's rule)
            let note = format!("（約 {secs} 秒の声を聞き取れませんでした）");
            match self.pending.remove(&id).and_then(|k| self.chat.get(k)) {
                Some(b) => {
                    b.original = note;
                    b.translated = String::new();
                    b.is_final = true;
                    b.invalidate();
                }
                None => {
                    self.new_bubble(&note, "", true, tr == "ja");
                }
            }
            self.status("混雑のため、古い声を聞き取れませんでした");
            self.chat.scroll_to_bottom();
            self.chat.redraw();
            return;
        }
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
        let said = pair.split_once("->").map(|(s, d)| chat::Said {
            text: src.clone(),
            src: s.into(),
            dst: d.into(),
        });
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
                    b.said = said;
                    b.invalidate();
                    self.last_done = Some(k);
                    self.spoken.push_back((id, k));
                    if self.spoken.len() > 8 {
                        self.spoken.pop_front();
                    }
                    self.last_latency = format!("{ms:.0}ms");
                    self.status(&format!("完了 ({})", self.last_latency));
                }
            }
        } else if !tr.trim().is_empty() {
            self.last_latency = format!("{ms:.0}ms");
            let k = self.new_bubble(&src, &tr, true, is_ja);
            if let Some(b) = self.chat.get(k) {
                b.said = said;
                b.invalidate();
            }
            self.last_done = Some(k);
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
        if st.starts_with("noise_reducer:")
            || st.starts_with("mic: ")
            || st.starts_with("voice_level: ")
            || st.starts_with("heard: ")
        {
            log(st); // what was done and how fast, no text
            return;
        }
        if let Some(id) = st.strip_prefix("taken_back:").and_then(|s| s.parse().ok()) {
            log(&format!(
                "translation #{id} taken back: its denial came after"
            ));
            self.take_back(id);
            return;
        }
        if let Some(lang) = st.strip_prefix("model_released:") {
            log(&format!("little memory: recognition model {lang} let go"));
            return;
        }
        if let Some(id) = st.strip_prefix("trans_slow:").and_then(|s| s.parse().ok()) {
            log(&format!("translation #{id} is slow, {}", engine::waiting()));
            self.on_slow(id);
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
        if logic::doubt_kinds(st).is_some() && !st.starts_with("check_meaning:") {
            log(&format!("translation check: {st}"));
        }
        if self.batch_status(st) {
            return;
        }
        self.doubt_in_bubble(st);
        self.status(&logic::status_label(st, &self.last_latency));
    }

    /// The end of the sentence was cut off and turned its meaning round: what stands there is not
    /// true, and the whole sentence comes in the next bubble.
    fn take_back(&mut self, id: i64) {
        let done = self.spoken.iter().find(|d| d.0 == id).map(|d| d.1);
        let Some(b) = self
            .pending
            .remove(&id)
            .or(done)
            .and_then(|k| self.chat.get(k))
        else {
            return;
        };
        let to = b.said.as_ref().map_or("", |s| s.dst.as_str());
        b.translated = logic::taken_back(to).into();
        b.set_draft("");
        b.said = None;
        b.back.clear();
        b.note.clear();
        b.is_final = true;
        b.invalidate();
        self.chat.redraw();
    }

    /// What is doubted stays under the translation: a line that goes away is not read.
    fn doubt_in_bubble(&mut self, st: &str) {
        let Some(what) = logic::doubt_kinds(st) else {
            return;
        };
        let follow = self.chat.at_bottom();
        let Some(b) = self.last_done.and_then(|k| self.chat.get(k)) else {
            return;
        };
        let line = match st {
            "phrase_draft" => logic::DRAFT.to_string(),
            _ => format!("⚠ {what}を確かめてください"),
        };
        if !b.note.contains(&line) {
            if !b.note.is_empty() {
                b.note.push('\n');
            }
            b.note += &line;
            b.invalidate();
        }
        if follow {
            self.chat.scroll_to_bottom();
        } else {
            self.chat.redraw();
        }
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
        self.parts_new = false;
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
            if self.fetches_alone() {
                // what the conversation needs first; the rest follows behind it
                let theirs = match self.target_lang.as_str() {
                    "vi" => models::GROUP_ASR_VI,
                    _ => models::GROUP_ASR_NE,
                };
                self.begin_download(
                    dir,
                    vec![models::GROUP_TRANSLATION, models::GROUP_ASR_JA, theirs],
                );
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
        self.offer_vietnamese = check.old_vietnamese;
        self.init_check = Some(check);
        self.status("モデル読込中...");
        let refine = self.settings.ja_refine_enabled;
        let hearing = self.hearing();
        log(&format!(
            "trials of the hearing: end at sentence {}, words by sound {}, voices {}, noise reducer {}",
            hearing.end_at_sentence,
            hearing.words_by_sound,
            hearing.voices.is_some(),
            hearing.noise_reducer
        ));
        std::thread::spawn(move || {
            engine::shutdown();
            engine::set_hearing(&hearing);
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
        } else {
            if !self.update_started {
                self.update_started = true;
                crate::update::start();
            }
            if ready {
                unsafe {
                    let _ = SetFocus(Some(self.c.input));
                }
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
            self.lora_in_use(None);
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
        self.lora_in_use(if lora_err { None } else { lora.as_deref() });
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
        self.log_start();
        self.settings.models_deleted = false;
        self.settings.save();
        self.begin_parts();
        None
    }

    /// What a later look at the log has to know: this PC, the models.
    fn log_start(&self) {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut m);
        }
        let n = std::thread::available_parallelism().map_or(0, |n| n.get());
        log(&format!(
            "start {} threads={n} memory={}MB free={}MB lang={} refine={}",
            env!("CARGO_PKG_VERSION"),
            m.ullTotalPhys >> 20,
            m.ullAvailPhys >> 20,
            self.target_lang,
            self.settings.ja_refine_enabled
        ));
        let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
        let plamo = self.init_dir.join(models::PLAMO);
        log(&format!(
            "models {} {} bytes; speech ne={} vi={} whisper={}",
            models::PLAMO,
            size(&plamo),
            engine::has_nepali(),
            engine::has_vietnamese(),
            engine::has_whisper()
        ));
        if let Some(l) = self.lora.clone() {
            // read while nobody waits for it
            std::thread::spawn(move || {
                use sha2::{Digest, Sha256};
                let p = Path::new(&l);
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if let Ok(b) = std::fs::read(p) {
                    let h: String = Sha256::digest(&b)[..6]
                        .iter()
                        .map(|x| format!("{x:02x}"))
                        .collect();
                    log(&format!("LoRA {name} {} bytes sha256 {h}", b.len()));
                }
            });
        }
    }

    /// Really: not only until the key is pressed.
    fn close(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(1), LPARAM(0));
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

    /// Models are fetched without a question (the user's wish, 2026-12-30): with 新しい版を自動で入れる,
    /// on a line that is not paid by the amount, and not after the user deleted them.
    fn fetches_alone(&self) -> bool {
        self.settings.auto_update && !self.settings.models_deleted && !line_is_paid()
    }

    /// Once after the start: whatever is missing or came with a new version of the app, behind the
    /// conversation. The finer reader of pictures first: it is small.
    fn begin_parts(&mut self) {
        if self.parts_tried || self.smoke || self.closing || !self.fetches_alone() {
            return;
        }
        self.parts_tried = true;
        self.parts_failed = None;
        let dir = PathBuf::from(&self.settings.model_dir);
        let to = models::writable_model_dir(&dir);
        let hand = models::missing_files(&to, &[models::GROUP_HAND]);
        // a folder that cannot be written to keeps its speech models: a copy of all of it is
        // made only when one is needed
        let speech = match to == dir {
            true => models::missing_files(&dir, &models::ALL_GROUPS),
            false => Vec::new(),
        };
        // a new version of what was learned about care work; used from the next start
        let care = to == dir
            && !self.settings.lora_disabled
            && care::has_key()
            && models::care_to_fetch(&dir).is_some();
        if hand.is_empty() && speech.is_empty() && !care {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.parts = Some(stop.clone());
        self.hand_asked = true;
        self.hand_loading = !hand.is_empty();
        std::thread::spawn(move || {
            let mut got = Ok(());
            for (files, of_speech) in [(hand, false), (speech, true)] {
                if files.is_empty() || got.is_err() {
                    continue;
                }
                got = match models::has_free_space(&to, models::total_bytes(&files)) {
                    true => models::download(&to, &files, &stop, &|_| ()).map_err(|e| match e {
                        models::DlError::Cancelled => String::new(),
                        models::DlError::Failed(m) => m,
                    }),
                    false => Err("no space left".into()),
                };
                if !of_speech {
                    engine::post(Event::HandReader(got.clone()));
                }
            }
            if care && got.is_ok() {
                // the conversation goes on with the version before it
                got = match care::fetch(&to, &stop) {
                    Ok(_) => Ok(()),
                    Err(care::CareError::Cancelled) => Err(String::new()),
                    Err(e) => Err(format!("LoRA: {e:?}")),
                };
            }
            engine::post(Event::PartsDone(got));
        });
    }

    fn on_parts_done(&mut self, r: Result<(), String>) -> Option<Ask> {
        self.parts = None;
        self.hand_loading = false;
        self.parts_new |= r.is_ok();
        self.show_prefs();
        if let Err(e) = r {
            if !e.is_empty() {
                log(&format!("models not fetched, tried again in an hour: {e}"));
                self.parts_failed = Some(std::time::Instant::now());
                self.show_prefs();
            }
            return None;
        }
        log("models fetched behind the conversation");
        // not while somebody may be speaking: then with the partner's button (`mic_target`)
        let idle = self.active_mic == "none" && self.may_start_again();
        if idle && !engine::hears(&self.target_lang) {
            // the partner can be heard only now
            return self.begin_init(PathBuf::from(&self.settings.model_dir));
        }
        None
    }

    /// Once a minute: what is missing is fetched (again), and what has come is put to use while
    /// nobody uses the PC, so that an app that is never closed does not stay as it was.
    fn on_minute(&mut self) -> Option<Ask> {
        if self.smoke || self.closing || self.initializing || self.lora_busy {
            return None;
        }
        let again = |t: std::time::Instant| t.elapsed().as_secs() >= 3600;
        if self.parts_failed.is_some_and(again) {
            self.parts_tried = false;
        }
        if self.engine_ready && self.parts.is_none() {
            // (nothing when it was tried; at the start the line may have been one paid by amount)
            self.begin_parts();
        }
        let visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        let s = crate::update::Standing {
            untouched: untouched_secs(),
            busy: self.active_mic != "none"
                || !self.may_start_again()
                || self.parts.is_some()
                || self.hand_loading
                || self.voices_loading,
            hidden: !visible,
            holds: !self.chat.bubbles.is_empty()
                || !get_text(self.c.input).trim().is_empty()
                || words::window().is_some()
                || pick::window().is_some(),
        };
        if self.settings.auto_update && crate::update::may_install_now(s) {
            self.close();
            return None;
        }
        // the conversation on the screen stays when the engine starts again
        if self.parts_new && !s.busy && s.untouched >= crate::update::IDLE_SECS {
            log("the models that came are put to use, nobody uses the PC");
            return self.begin_init(PathBuf::from(&self.settings.model_dir));
        }
        if let crate::update::Now::Ready(b) = crate::update::now_state() {
            if !s.busy && std::mem::replace(&mut self.new_told, b) != b {
                self.status(&format!(
                    "新しい版 b{b} の用意ができました。設定の「今すぐ入れる」で入ります"
                ));
                self.show_prefs();
            }
        }
        None
    }

    /// How the models stand, for the settings.
    fn models_say(&self) -> &'static str {
        let s = &self.settings;
        let dir = Path::new(&s.model_dir);
        if self.parts.is_some() || self.download_cancel.is_some() {
            return "足りないモデルを取り込んでいます...";
        }
        if self.parts_new {
            return "新しいモデルを取り込みました。使っていない間に入れ替えます";
        }
        let care = !s.lora_disabled && care::has_key() && models::care_to_fetch(dir).is_some();
        if !care && models::missing_files(dir, &models::ALL_GROUPS).is_empty() {
            return "この版で使うモデルは、すべて最新です";
        }
        if !s.auto_update {
            "まだ入っていないモデルがあります。上のスイッチを入れると取り込みます"
        } else if s.models_deleted {
            "消したので、使うときに取り込みます"
        } else if line_is_paid() {
            "まだ入っていないモデルがあります。従量制の回線なので待っています"
        } else if self.parts_failed.is_some() {
            "取り込めませんでした。1時間ごとにやり直します"
        } else {
            "まだ入っていないモデルがあります"
        }
    }

    /// Nothing is on its way that a new start of the engine would lose.
    fn may_start_again(&self) -> bool {
        !self.busy_pasting() && self.pending.is_empty() && !self.initializing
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
                self.lora_in_use(None);
                self.set_controls_enabled(self.engine_ready);
                if !m.is_empty() && !self.engine_ready && !self.closing && self.fetches_alone() {
                    self.status(&format!("{m}（1 分後に続きから取り込みます）"));
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_secs(60));
                        engine::post(Event::TryModels);
                    });
                }
                // a new version may be what helps
                if !self.update_started && !self.smoke {
                    self.update_started = true;
                    crate::update::start();
                }
                None
            }
        }
    }

    // ---- user actions ----

    fn mic_ja(&mut self) -> Option<Ask> {
        // what comes is in the conversation
        self.leave_picture();
        if !self.engine_ready {
            return None;
        }
        // (a new model that is on its way is used from the next start)
        if self.parts.is_none() && std::mem::take(&mut self.offer_japanese) {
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
        // what comes is in the conversation
        self.leave_picture();
        if !self.engine_ready {
            return None;
        }
        let nepali = self.target_lang == "ne";
        let vietnamese = self.target_lang == "vi";
        let hears = engine::hears(&self.target_lang);
        // The language's own model is offered even when Whisper could hear it.
        let own_missing = (nepali && !engine::has_nepali() && !self.keep_whisper_for_ne)
            || (vietnamese && !engine::has_vietnamese() && !self.keep_whisper_for_vi)
            || (vietnamese && std::mem::take(&mut self.offer_vietnamese));
        // one that is on its way is used from the next start
        let own_missing = own_missing && self.parts.is_none();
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
            if !hears && self.parts.is_some() {
                self.status("相手の声を聞き取る部品を取り込んでいます。終わると使えます");
                return None;
            }
            if !hears && to_get.is_empty() && self.parts_new {
                if self.may_start_again() {
                    return self.begin_init(dir);
                }
                self.status("いまの訳が終わってから、もう一度押してください");
                return None;
            }
            if !hears && !to_get.is_empty() && self.fetches_alone() {
                self.begin_download(dir, vec![group]);
                return None;
            }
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
        // Enter does not send either while the button is off
        let off = unsafe { !IsWindowEnabled(self.c.send).as_bool() };
        if t.is_empty() || !self.engine_ready || off {
            return;
        }
        // what comes is in the conversation
        self.leave_picture();
        let (src, dst) = logic::resolve_text_pair(&t, self.text_dir_mode, &self.target_lang);
        // a text of several pieces goes the way of 貼って訳す: one text, one translation,
        // whichever button was pressed
        let long = paste::pieces(&t, &src, &dst).len() > 1;
        if long && self.busy_pasting() {
            // the text stays in the box
            self.status("前の文章を訳しています。終わってから「訳す」を押してください");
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
        let (sign, t) = if self.busy_pasting() {
            (icon::STOP, "翻訳を中止")
        } else {
            (icon::AT_ONCE, "貼ってすぐ訳す")
        };
        theme::change(self.c.paste_tr, Kind::Quiet, Some(sign), t);
    }

    /// The button 貼ってすぐ訳す: the clipboard's text or picture at once; 翻訳を中止 while one is running.
    fn paste_translate(&mut self) {
        // what comes is in the conversation
        self.leave_picture();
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

    /// A picture that was cut out of the screen, or dropped.
    fn take_picture(&mut self, bytes: Vec<u8>) {
        if self.can_take_picture() {
            self.leave_picture();
            self.read_picture(bytes, false);
        }
    }

    /// Says why, when it cannot.
    fn can_take_picture(&self) -> bool {
        if !self.engine_ready || self.initializing || self.lora_busy {
            self.status("準備中です。終わってからもう一度お試しください");
        } else if self.busy_pasting() {
            self.status("前の画像や文章を訳しています。終わってからもう一度お試しください");
        } else {
            return true;
        }
        false
    }

    /// Files dropped on the window: one picture or text file at a time.
    fn take_files(&mut self, files: &[String]) {
        if !self.can_take_picture() {
            return;
        }
        let mut usable = files
            .iter()
            .filter(|f| paste::is_picture(f) || picture_in::is_text(f));
        let (Some(f), more) = (usable.next(), usable.next()) else {
            self.status("ここに落として訳せるのは、画像とテキストのファイルだけです");
            return;
        };
        if more.is_some() {
            self.status("ファイルは1つずつ落としてください");
            return;
        }
        match std::fs::read(f) {
            Ok(b) if paste::is_picture(f) => self.take_picture(b),
            Ok(b) => match picture_in::text_of(&b) {
                Some(t) if !t.trim().is_empty() => self.translate_text(&t),
                Some(_) => self.status("ファイルに文字がありません"),
                None => {
                    self.status("このテキストのファイルは読めませんでした（文字コードが違います）")
                }
            },
            Err(_) => self.status(NOT_OPENED),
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
        // the finer reader comes with the first picture (the user's choice, 2026-12-30); without
        // a network this picture is read by Windows alone, and the next start tries again
        let get = self.can_get_hand_reader() && !std::mem::replace(&mut self.hand_asked, true);
        if get {
            self.hand_loading = true;
        }
        // it is on its way behind the conversation: this picture waits for it a little
        let wait = !get && self.hand_loading;
        self.status(match get || wait {
            true => "細かい読み取り（約 21 MB）を一度だけ取り込んでから読みます...",
            false => logic::READING,
        });
        self.chat.scroll_to_bottom();
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        std::thread::spawn(move || {
            if get {
                let (done, wait) = std::sync::mpsc::channel();
                let to = dir.clone();
                std::thread::spawn(move || {
                    let r = fetch(&to, models::GROUP_HAND, FINE);
                    let _ = done.send(());
                    engine::post(Event::HandReader(r));
                });
                // a slow line does not keep the user from this picture
                let _ = wait.recv_timeout(std::time::Duration::from_secs(40));
            }
            for _ in 0..200 {
                if !wait || models::missing_files(&dir, &[models::GROUP_HAND]).is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            let _held = ocr::Com::hold();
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
                    self.status(&format!("{head} 直して「訳す」を押してください"));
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

    fn has_voices(&self) -> bool {
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        models::voices(&dir).is_some()
    }

    fn hearing(&self) -> engine::Hearing {
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        engine::Hearing {
            end_at_sentence: self.settings.end_at_sentence,
            words_by_sound: self.settings.words_by_sound,
            voices: models::voices(&dir).filter(|_| self.settings.speaker_split),
            noise_reducer: self.settings.noise_reducer,
        }
    }

    /// After one of the trials of the hearing was switched; counts from the next recording.
    fn hearing_changed(&mut self) {
        self.settings.save();
        engine::set_hearing(&self.hearing());
        self.show_prefs();
    }

    fn set_noise_reducer(&mut self, on: bool) {
        self.settings.noise_reducer = on;
        self.hearing_changed();
    }

    fn set_end_at_sentence(&mut self, on: bool) {
        self.settings.end_at_sentence = on;
        self.hearing_changed();
    }

    fn set_words_by_sound(&mut self, on: bool) {
        let new = self.settings.words_by_sound != on;
        self.settings.words_by_sound = on;
        self.hearing_changed();
        if new {
            // it waits for a sentence being translated
            std::thread::spawn(engine::load_words);
        }
    }

    /// On without the voice model: it is downloaded first (the user was asked).
    fn set_speaker_split(&mut self, on: bool) {
        if on && !self.has_voices() {
            return self.get_voices();
        }
        self.settings.speaker_split = on;
        self.hearing_changed();
    }

    fn get_voices(&mut self) {
        if self.voices_loading || self.closing {
            return;
        }
        self.voices_loading = true;
        self.show_prefs();
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        self.status("声を聞き分けるモデルをダウンロード中...");
        std::thread::spawn(move || {
            engine::post(Event::VoiceModel(fetch(
                &dir,
                models::GROUP_VOICES,
                "声を聞き分けるモデル",
            )));
        });
    }

    fn on_voice_model(&mut self, r: Result<(), String>) {
        self.voices_loading = false;
        match r {
            Ok(()) if self.has_voices() => {
                self.set_speaker_split(true);
                self.status("次の録音から、話す人ごとに分けます");
            }
            Ok(()) => self.show_prefs(),
            Err(e) => {
                self.status(&e);
                self.show_prefs();
            }
        }
    }

    /// Gets the reader for handwriting while the app goes on working.
    fn get_hand_reader(&mut self) {
        if !self.can_get_hand_reader() {
            return;
        }
        self.hand_loading = true;
        self.show_prefs();
        let dir = models::writable_model_dir(Path::new(&self.settings.model_dir));
        self.status(&format!("{FINE}をダウンロード中..."));
        std::thread::spawn(move || {
            engine::post(Event::HandReader(fetch(&dir, models::GROUP_HAND, FINE)));
        });
    }

    fn on_hand_reader(&mut self, r: Result<(), String>) {
        self.hand_loading = false;
        // while a picture is read or translated, that has the line of the status
        if self.parts.is_none() && self.reading.is_none() && self.batch.is_none() {
            self.status(&match r {
                Ok(()) => format!("{FINE}が入りました。画像をもう一度貼ると、両方で読みます"),
                Err(e) => e,
            });
        }
        self.show_prefs();
    }

    /// `bubble`: that of the picture the text was read from.
    /// Keeps a picture that was read; the older ones let go of theirs (each takes up to 30 MB).
    fn keep_picture(&mut self, key: u64, seen: Seen) {
        const KEPT: usize = 3;
        while self.pictures.len() >= KEPT {
            let old = self.pictures.remove(0).key;
            if let Some(b) = self.chat.get(old) {
                (b.picture, b.thumb, b.only_picture) = (false, None, false);
                b.invalidate();
            }
        }
        self.pictures.push(Kept {
            key,
            seen,
            dst: self.target_lang.clone(),
            translated: Vec::new(),
            lost: Vec::new(),
            doubts: Vec::new(),
        });
    }

    /// The translated picture of a bubble, in its own window.
    fn show_picture(&mut self, key: u64) {
        let Some(p) = self.pictures.iter().find(|p| p.key == key) else {
            return self.status("この画像はもう残っていません。もう一度貼ってください");
        };
        match picture::translated(&p.seen, &p.translated) {
            Ok(d) => {
                let seen = d.roomier.as_ref().unwrap_or(&p.seen);
                let item = |((i, f), mark): ((usize, &crate::page::Frame), String)| picture::Item {
                    place: f.place.clone(),
                    ja: f.text.clone(),
                    translated: p.translated.get(i).cloned().flatten(),
                    mark,
                    row: f.cell.map(|c| c.0),
                    cut: d.cut.contains(&i),
                    // the sides of a line change when it is written from top to bottom
                    letters: f.parts.iter().map(|p| p.h.min(p.w)).fold(0.0, f32::max),
                };
                let frames = seen.page.frames.iter().enumerate();
                let items = frames.zip(p.marks()).map(item).collect();
                let shown = picture::Shown {
                    key,
                    original: seen.picture.clone(),
                    translated: d.picture,
                    items,
                };
                picture::show(self.hwnd, self.ui_font, shown);
                self.layout();
                picture::keep_focus();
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
        let kept = b.job.kept();
        p.lost.resize(p.seen.page.frames.len(), false);
        if let Some(i) = b.frame {
            let whole = p.seen.page.of_frame(i, &cells, &kept);
            if let Some(l) = p.lost.get_mut(i) {
                *l = whole.is_none() && kept.contains(&false);
            }
            if let Some(t) = p.translated.get_mut(i) {
                *t = whole;
            }
        } else {
            if cells.iter().all(Option::is_none) {
                return false;
            }
            p.translated = p.seen.page.by_frame(&cells, &kept);
            for (i, l) in p.lost.iter_mut().enumerate() {
                let own = kept.get(p.seen.page.cells_of(i)).unwrap_or(&[]);
                *l = p.translated[i].is_none() && own.contains(&false);
            }
        }
        let (ja, tr) = (p.seen.page.text(), p.seen.page.text_with(&p.translated));
        let head = picture_head(&p.seen.page);
        let thumb = match picture::translated(&p.seen, &p.translated) {
            Ok(d) => {
                let (w, h) = self.chat.thumb_room();
                Some((d.picture.shrunk(w, h), d.cut.len()))
            }
            Err(e) => {
                log(&format!("picture not drawn: {e}"));
                None
            }
        };
        self.picture_doubts(b);
        if let Some(bubble) = self.chat.get(b.key) {
            bubble.picture = true;
            // the texts stay beside a picture that does not show all of them
            let cut = thumb.as_ref().map(|t| t.1);
            bubble.only_picture = b.job.current().is_none() && cut == Some(0);
            bubble.thumb = thumb.map(|t| t.0);
            if b.frame.is_some() {
                (bubble.original, bubble.translated, bubble.head) = (ja, tr, head);
            }
            if let Some(n) = cut.filter(|n| *n > 0) {
                bubble.head += &format!(
                    "\n⚠ 訳が長くて字がとても小さい所が{n}か所（オレンジの枠）。訳の全文は画像の上にあります"
                );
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
    /// The user looked at a frame and found it right.
    fn accept_frame(&mut self, key: u64, i: usize) {
        let Some(p) = self.pictures.iter_mut().find(|p| p.key == key) else {
            return;
        };
        if let Some(f) = p.seen.page.frames.get_mut(i) {
            f.doubt.clear();
            f.clipped = false;
        }
        if let Some(d) = p.doubts.get_mut(i) {
            d.clear();
        }
        picture::mark(key, p.marks());
        let head = picture_head(&p.seen.page);
        if let Some(b) = self.chat.get(key) {
            b.head = head;
            b.invalidate();
        }
        self.chat.redraw();
    }

    /// For the next start.
    fn keep_window(&mut self) {
        let mut p = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if self.smoke || unsafe { GetWindowPlacement(self.hwnd, &mut p) }.is_err() {
            return;
        }
        let r = p.rcNormalPosition;
        let at = Some([r.left, r.top, r.right, r.bottom]);
        let full = p.showCmd == SW_SHOWMAXIMIZED.0 as u32;
        if self.settings.window != at || self.settings.window_full != full {
            self.settings.window = at;
            self.settings.window_full = full;
            self.settings.save();
        }
    }

    /// Back to the conversation.
    fn leave_picture(&mut self) {
        if picture::is_open() {
            picture::hide();
            self.layout();
            self.chat.scroll_to_bottom();
            unsafe {
                let _ = SetFocus(Some(self.c.input));
            }
        }
    }

    /// The picture opens by itself where both have room, but not over what is being said, and
    /// one put right shows there when it is still looked at. It is in its bubble anyway.
    fn shows_picture(&self, b: &Batch) -> bool {
        picture::is_open() || b.frame.is_none() && self.wide() && self.active_mic == "none"
    }

    /// Both pictures have room beside each other.
    fn wide(&self) -> bool {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        picture::beside(rc.right as f32 / self.dpi_scale())
    }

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
            picture: true,
            job: paste::Job::of_cells(&page.text(), page.cells_of(i), "ja", &dst),
            key,
            src: "ja".into(),
            dst,
            id: 0,
        });
        self.status("ここを訳し直しています...");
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
            picture: bubble.is_some(),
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
            // a number the reader was not sure of must not come out as another one
            let t = match b.picture && b.src == "ja" {
                true => crate::amount::to_translate(t),
                false => t.to_string(),
            };
            b.id = match b.picture {
                true => engine::translate_cell(&t, &b.src, &b.dst),
                false => engine::translate(&t, &b.src, &b.dst),
            };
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
            if let Some(bubble) = self.chat.get(b.key).filter(|x| !x.picture) {
                bubble.said = Some(chat::Said {
                    text: bubble.original.clone(),
                    src: b.src.clone(),
                    dst: b.dst.clone(),
                });
                bubble.invalidate();
            }
            if self.picture_ready(&b) && self.shows_picture(&b) {
                self.show_picture(b.key);
            }
            self.chat.scroll_to_bottom();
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
            bubble.set_draft("");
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
            self.status("入力欄に文字が残っています。消してから「原文を直す」を押してください");
        } else if t.encode_utf16().count() > MAX_INPUT {
            self.status(&format!(
                "{MAX_INPUT}文字を超えるので入力欄に入りません。「原文をコピー」で写して直してください"
            ));
        } else {
            self.restore_input(t);
            self.status("原文を入力欄に入れました。直して「訳す」を押してください");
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
            if self.picture_ready(&b) && self.shows_picture(&b) {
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
        if !self.wide() {
            // the box to put it into is there
            self.leave_picture();
        }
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
        self.close_others();
        self.chat.clear();
        self.pictures.clear();
        picture::close();
        self.layout();
        self.pending.clear();
        self.raw_texts.clear();
        if self.engine_ready {
            self.min_valid_id = engine::clear_history();
        }
        self.chat.scroll_to_bottom();
        self.last_done = None;
        self.status("会話を消しました");
    }

    fn set_font(&mut self, size: f64) {
        self.settings.font_scale = size;
        self.settings.save();
        self.chat.font_scale = size as f32;
        for b in &mut self.chat.bubbles {
            b.invalidate();
        }
        self.chat.resized();
        self.show_prefs();
    }

    /// Translating over other programs, with one of the keys.
    fn set_over(&mut self, on: bool, key: usize) {
        self.settings.over_apps = on;
        self.settings.over_key = key;
        self.arm_over();
        self.settings.save();
        self.show_prefs();
    }

    /// The key and the sign beside the clock as the settings say.
    fn arm_over(&mut self) {
        let s = &mut self.settings;
        s.over_key = s.over_key.min(over::KEYS.len() - 1);
        let (name, mods, vk) = over::KEYS[s.over_key];
        unsafe {
            let _ = UnregisterHotKey(Some(self.hwnd), 1);
            if s.over_apps {
                let mods = mods | MOD_NOREPEAT;
                if RegisterHotKey(Some(self.hwnd), 1, mods, vk.0 as u32).is_err() {
                    s.over_apps = false;
                    let t =
                        format!("{name} はほかのソフトが使っています。別のキーを選んでください");
                    self.status(&t);
                    prefs::say(&t);
                }
            }
        }
        tray(self.hwnd, self.settings.over_apps);
        if !self.settings.over_apps {
            over::close();
        }
    }

    /// The text chosen in another program: into the conversation, whose bubble the small
    /// window follows. Else why not.
    fn translate_over(&mut self, t: &str) -> Result<(u64, f32), String> {
        if !self.can_take_picture() {
            return Err(get_text(self.c.status));
        }
        self.translate_text(t);
        match &self.batch {
            Some(b) => Ok((b.key, 16.0 * self.settings.font_scale as f32)),
            None => Err(get_text(self.c.status)),
        }
    }

    /// The bubble as the small window shows it; None when it is gone.
    fn over_text(&mut self, key: u64) -> Option<over::Shown> {
        let job = self.batch.as_ref().filter(|b| b.key == key);
        let (done, long) = (job.is_none(), job.is_some_and(|b| b.job.total() > 1));
        let b = self.chat.get(key)?;
        let waits = logic::is_placeholder(&b.translated);
        let note = match &b.partial {
            Some(p) if long => format!("翻訳中... {p}"),
            _ if !done => String::new(),
            _ => b.note.clone(),
        };
        Some(over::Shown {
            original: b.original.clone(),
            text: b.translated.clone(),
            note,
            done: done && !waits,
            other: b.has_others(),
        })
    }

    /// Closed with ×, but it waits beside the clock for the key.
    fn wait_beside_clock(&mut self) {
        self.keep_window();
        self.settings.save();
        // nobody may be heard by a window that is not there
        engine::stop_listening();
        self.set_mic_highlight("none");
        if !std::mem::replace(&mut self.settings.tray_told, true) {
            self.settings.save();
            let key = over::KEYS[self.settings.over_key].0;
            tray_say(
                self.hwnd,
                &format!("時計の横で待っています。文を選んで {key} を押すと訳します。終わるときは、このアイコンを右クリックしてください。"),
            );
        }
    }

    fn set_look(&mut self, look: &str) {
        self.settings.look = look.into();
        self.settings.save();
        self.look_again();
        self.show_prefs();
    }

    /// The look that is chosen, or that Windows has now.
    fn look_again(&self) {
        if theme::choose(&self.settings.look) {
            self.dress();
        }
    }

    fn dress(&self) {
        dress_box(self.c.input);
        for h in [Some(self.hwnd), prefs::window()].into_iter().flatten() {
            theme::dress(h);
        }
        words::dress();
        pick::dress();
    }

    fn set_log(&mut self, r: logfile::Rules) {
        let s = &mut self.settings;
        (s.log_on, s.log_texts, s.log_days) = (r.on, r.texts, r.days);
        s.save();
        logfile::set(s.log_rules());
        self.show_prefs();
    }

    fn set_direction(&mut self, mode: u8) {
        self.text_dir_mode = mode;
        self.update_target_labels();
    }

    fn set_partner(&mut self, tag: &str) {
        if self.target_lang == tag || self.initializing || self.lora_busy {
            return;
        }
        self.target_lang = tag.into();
        self.settings.target_lang = tag.into();
        self.settings.save();
        self.update_target_labels();
        self.show_prefs();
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

    /// All but where the models are.
    fn reset_settings(&mut self) {
        let new = Settings::default();
        self.set_direction(0);
        self.set_partner(&new.target_lang);
        self.set_refine(new.ja_refine_enabled);
        self.set_word_table(new.word_table);
        self.set_tone(new.ja_tone);
        self.set_noise_reducer(new.noise_reducer);
        self.set_end_at_sentence(new.end_at_sentence);
        self.set_speaker_split(new.speaker_split);
        self.set_words_by_sound(new.words_by_sound);
        self.set_font(new.font_scale);
        self.set_log(new.log_rules());
        self.set_look(&new.look);
        self.set_over(new.over_apps, new.over_key);
        self.status("設定をはじめの状態に戻しました");
    }

    /// Lets go of the downloaded models and deletes them; then the app closes.
    fn delete_models(&mut self) {
        let loading = self.hand_loading || self.voices_loading;
        if let Some(stop) = &self.parts {
            stop.store(true, Ordering::SeqCst);
            self.status("モデルの取り込みを止めました。少し待って、もう一度押してください");
            return;
        }
        if self.initializing || self.lora_busy || loading || self.closing {
            return;
        }
        self.settings.models_deleted = true;
        self.settings.save();
        self.stop_batch();
        engine::stop_listening();
        self.set_mic_highlight("none");
        self.initializing = true;
        self.engine_ready = false;
        self.set_controls_enabled(false);
        self.status("モデルを消しています...");
        let dir = PathBuf::from(&self.settings.model_dir);
        std::thread::spawn(move || {
            engine::set_hearing(&engine::Hearing::default());
            engine::unload();
            let mut left = Vec::new();
            for p in models::downloaded(&dir) {
                if let Err(e) = std::fs::remove_file(&p) {
                    let name = p.file_name().unwrap_or_default().to_string_lossy();
                    log(&format!("{name} not deleted: {e}"));
                    left.push(name.into_owned());
                }
            }
            engine::post(Event::ModelsDeleted(left));
        });
    }

    fn set_auto_update(&mut self, on: bool) {
        self.settings.auto_update = on;
        self.settings.save();
        self.show_prefs();
    }

    /// The button beside this version: a look for a newer one, or the one that is ready goes in now
    /// (the app closes, the setup starts it again).
    fn new_version(&mut self, now: crate::update::Now) {
        if let crate::update::Now::Ready(_) = now {
            crate::update::ask_install();
            self.close();
            return;
        }
        crate::update::look_now(|| engine::post(Event::LookedForNew));
        self.show_prefs();
    }

    fn set_tone(&mut self, on: bool) {
        self.settings.ja_tone = on;
        self.settings.save();
        engine::set_tone(on);
        self.show_prefs();
    }

    fn set_word_table(&mut self, on: bool) {
        self.settings.word_table = on;
        self.settings.save();
        // it waits for a sentence being translated
        if crate::words::TABLE_ON.swap(on, std::sync::atomic::Ordering::SeqCst) != on {
            std::thread::spawn(engine::load_words);
        }
    }

    fn set_refine(&mut self, on: bool) {
        self.settings.ja_refine_enabled = on;
        self.settings.save();
        if self.engine_ready {
            engine::set_refine(on);
        }
        self.status(if on {
            "聞き取った日本語を前後の話から直します"
        } else {
            "聞き取った日本語はそのまま訳します"
        });
        self.show_prefs();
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

    /// The user chose a file for the LoRA: the LoRA itself, or the key of the one the app fetches.
    fn take_lora(&mut self, path: String) {
        match care::read_key(Path::new(&path)) {
            Some(key) => self.take_care_key(&key),
            None if path.to_lowercase().ends_with(".gguf") => self.start_lora(path),
            None => self.status("鍵のファイルではありません"),
        }
    }

    fn take_care_key(&mut self, key: &care::Key) {
        if !self.engine_ready || self.initializing || self.lora_busy {
            self.status("モデルの準備ができてから、もう一度選んでください");
            return;
        }
        if !care::keep_key(key) {
            self.status("鍵を保存できませんでした");
            return;
        }
        // the same file must not be fetched twice at once
        if self.parts.is_some() {
            self.status("鍵を保存しました。いまの取り込みが終わってから、もう一度選んでください");
            return;
        }
        // where the models of this start are: only there it is found at the next one
        let dir = self.init_dir.clone();
        if models::writable_model_dir(&dir) != dir {
            self.status("モデルのフォルダに書き込めないため、追加学習を入れられません");
            return;
        }
        self.lora_busy = true;
        self.set_controls_enabled(false);
        self.status("介護用の追加学習をダウンロード中（約 30 MB）...");
        std::thread::spawn(move || {
            let r = care::fetch(&dir, &AtomicBool::new(false)).map_err(|e| match e {
                care::CareError::Key => {
                    care::forget_key();
                    "この鍵では開けません。鍵のファイルを確かめてください".to_string()
                }
                e => {
                    log(&format!("LoRA not fetched: {e:?}"));
                    "追加学習を取り込めませんでした。次の起動でもう一度試します".to_string()
                }
            });
            engine::post(Event::CareDone(r));
        });
    }

    fn on_care_done(&mut self, r: Result<PathBuf, String>) {
        self.lora_busy = false;
        self.set_controls_enabled(self.engine_ready);
        match r {
            Ok(p) => self.start_lora(p.to_string_lossy().into_owned()),
            Err(m) => {
                // the next start tries again only with the LoRA switched on
                if care::has_key() && self.settings.lora_disabled {
                    self.settings.lora_disabled = false;
                    self.settings.save();
                }
                self.status(&m);
            }
        }
    }

    fn on_lora_done(&mut self, rc: i32, path: Option<String>) {
        self.lora_busy = false;
        self.set_controls_enabled(self.engine_ready);
        match (rc == 0, &path) {
            (true, Some(p)) => {
                self.settings.lora_path = Some(p.clone());
                self.settings.lora_disabled = false;
                self.settings.save();
                self.lora_in_use(Some(p));
                self.status("LoRA適用完了");
            }
            (true, None) => {
                self.settings.lora_path = None;
                self.settings.lora_disabled = true;
                self.settings.save();
                self.lora_in_use(None);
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
            Some(&Hit::Others(key)) => {
                self.show_others(key);
                return;
            }
            Some(&Hit::Back(key)) => {
                self.show_back(key);
                return;
            }
            Some(&Hit::Choose(key, i)) => {
                self.choose_other(key, i);
                return;
            }
            // has its own window (the caller)
            Some(Hit::Word(_)) => return,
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

/// What the reader for handwriting and small print is called on the screen.
const FINE: &str = "細かい読み取り";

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

/// Seconds since the mouse or the keyboard was last touched, in any program.
fn untouched_secs() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    let mut i = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if !unsafe { GetLastInputInfo(&mut i) }.as_bool() {
        return 0;
    }
    // (both turn over after 49 days)
    u64::from(unsafe { GetTickCount() }.wrapping_sub(i.dwTime)) / 1000
}

/// The line to the internet is paid by the amount (a phone's).
fn line_is_paid() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let cost = NetworkInformation::GetInternetConnectionProfile()
        .and_then(|p| p.GetConnectionCost())
        .and_then(|c| c.NetworkCostType());
    matches!(cost, Ok(NetworkCostType::Fixed | NetworkCostType::Variable))
}

/// Downloads what is missing of a group; the error is a line for the user.
fn fetch(dir: &Path, group: &str, what: &str) -> Result<(), String> {
    let files = models::missing_files(dir, &[group]);
    if !models::has_free_space(dir, models::total_bytes(&files)) {
        return Err("ディスクの空き容量が不足しています".into());
    }
    match models::download(dir, &files, &AtomicBool::new(false), &|_| ()) {
        Ok(()) => Ok(()),
        Err(models::DlError::Cancelled) => Err("中止しました".into()),
        Err(models::DlError::Failed(m)) => {
            log(&format!("{group}: {m}"));
            Err(format!("{what}をダウンロードできませんでした"))
        }
    }
}

/// Nothing of App is borrowed while the question is open.
fn ask_voices(hwnd: HWND) {
    let q = "声の違いを聞き分けるモデル（CAM++、約 28 MB）をダウンロードしますか？\n\n\
             ・このパソコンの中だけで動きます\n\
             ・声の特徴は保存も送信もせず、だれの声かも決めません";
    if message_box(hwnd, q, MB_YESNO | MB_ICONQUESTION) == IDYES {
        with_app(|a| a.set_speaker_split(true));
    }
}

/// Nothing of App is borrowed while the question is open.
fn ask_hand_reader(hwnd: HWND) {
    let q = "手書きの字と小さい字を読みやすくする読み取り（PP-OCR、約 21 MB）をダウンロードしますか？\n\n\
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
        head += &format!(
            "\n⚠ 読めなかった所が{}か所（「大きく見て直す」で確認）",
            p.unread()
        );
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
    /// the app closes after this; the files that are still there
    ModelsDeleted(Vec<String>),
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
                                a.lora_in_use(None);
                                a.finish_init(false);
                            });
                            None
                        }
                    }
                } else {
                    with_app(|a| {
                        a.lora_in_use(None);
                        a.finish_init(false);
                    });
                    None
                }
            }
            Ask::ModelsDeleted(left) => {
                if left.is_empty() {
                    message_box(hwnd, "モデルを消しました。アプリを閉じます。", MB_OK);
                } else {
                    let t = format!(
                        "消せなかったファイルがあります。アプリを入れたときの権限（管理者）が要るかもしれません。\n・{}\n\nアプリを閉じます。",
                        left.join("\n・")
                    );
                    message_box(hwnd, &t, MB_OK | MB_ICONWARNING);
                }
                with_app(|a| a.close());
                None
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
                // the earlier model goes on
                let earlier = vietnamese && engine::has_vietnamese();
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
                    } else if earlier {
                        "\n\n医療の会話を聞き取りやすい新しいモデルです。\n「いいえ」: 今回は今のモデルで聞き取ります"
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
                } else if earlier {
                    with_app(|a| a.mic_target()).flatten()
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
            tell_over();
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
                    y: ((540.0 * k) as i32).min(GetSystemMetrics(SM_CYSCREEN) * 4 / 5),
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
            theme::draw(dis);
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wp.0 as *mut _);
            unsafe {
                let c = theme::colors();
                SetTextColor(hdc, theme::gdi(c.sub));
                SetBkColor(hdc, theme::gdi(c.bg));
                SetDCBrushColor(hdc, theme::gdi(c.bg));
                LRESULT(GetStockObject(DC_BRUSH).0 as isize)
            }
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                with_app(|a| a.paint(dc));
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if capture::window().is_none() && over::begin() {
                unsafe {
                    SetTimer(Some(hwnd), TIMER_OVER, 30, None);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_MINUTE => {
            engine::post(Event::Minute);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_OVER => {
            let step = over::tick(hwnd);
            if !matches!(step, over::Step::Wait) {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_OVER);
                }
            }
            if let over::Step::Text(t) = step {
                match with_app(|a| a.translate_over(&t)) {
                    Some(Ok((key, size))) => {
                        over::show(Some(key), Default::default(), size);
                        tell_over();
                    }
                    Some(Err(why)) => over::say(&why),
                    None => {}
                }
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            match (lp.0 & 0xFFFF) as u32 {
                WM_LBUTTONUP => come_back(),
                WM_RBUTTONUP => tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        // Windows ends, or the installer wants the app closed
        WM_QUERYENDSESSION => {
            with_app(|a| a.quitting = true);
            LRESULT(1)
        }
        WM_CLOSE
            if wp.0 == 0 && with_app(|a| a.settings.over_apps && !a.quitting).unwrap_or(false) =>
        {
            with_app(|a| a.wait_beside_clock());
            for h in [prefs::window(), words::window(), pick::window()]
                .into_iter()
                .flatten()
            {
                unsafe {
                    SendMessageW(h, WM_CLOSE, None, None);
                }
            }
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            let files = dropped_files(wp);
            with_app(|a| a.take_files(&files));
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            LRESULT(0)
        }
        // Windows turned light or dark
        WM_SETTINGCHANGE => {
            with_app(|a| a.look_again());
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_APP_INPUT => {
            with_app(|a| a.input_changed());
            LRESULT(0)
        }
        WM_CLOSE => {
            let cancel = with_app(|a| {
                a.keep_window();
                a.closing = true;
                a.set_controls_enabled(false);
                if let Some(stop) = &a.parts {
                    stop.store(true, Ordering::SeqCst);
                }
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
            over::close();
            tray(hwnd, false);
            engine::shutdown();
            let code = with_app(|a| a.exit_code).unwrap_or(0);
            unsafe { PostQuitMessage(code) };
            LRESULT(0)
        }
        // Explorer started again, and the sign beside the clock is gone
        m if m == taskbar_created() => {
            if with_app(|a| a.settings.over_apps).unwrap_or(false) {
                tray(hwnd, true);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn taskbar_created() -> u32 {
    thread_local! {
        static M: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    }
    M.with(|m| *m)
}

/// Where the window was the last time, if a screen is still there.
fn put_back(hwnd: HWND, [left, top, right, bottom]: [i32; 4]) {
    let r = RECT {
        left,
        top,
        right,
        bottom,
    };
    unsafe {
        if right <= left || bottom <= top || MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid()
        {
            return;
        }
        let p = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: SW_HIDE.0 as u32,
            rcNormalPosition: r,
            ..Default::default()
        };
        let _ = SetWindowPlacement(hwnd, &p);
    }
}

fn show_if(h: HWND, on: bool) {
    unsafe {
        let _ = ShowWindow(h, if on { SW_SHOWNA } else { SW_HIDE });
    }
}

/// A menu under a button, its groups apart from each other: the group and the place in it.
/// Nothing of App is borrowed while it is open.
fn menu_under(hwnd: HWND, button: HWND, groups: &[&[(String, bool)]]) -> Option<(usize, usize)> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (g, items) in groups.iter().enumerate() {
            if g > 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            for (i, (t, on)) in items.iter().enumerate() {
                let check = if *on { MF_CHECKED } else { MF_UNCHECKED };
                let id = g * 100 + i + 1;
                let _ = AppendMenuW(menu, MF_STRING | check, id, &HSTRING::from(t.as_str()));
            }
        }
        let mut rc = RECT::default();
        let _ = GetWindowRect(button, &mut rc);
        let how = TPM_RETURNCMD | TPM_NONOTIFY;
        let id = TrackPopupMenu(menu, how, rc.left, rc.bottom, None, hwnd, None);
        let _ = DestroyMenu(menu);
        let id = (id.0 as usize).checked_sub(1)?;
        Some((id / 100, id % 100))
    }
}

fn pair_menu(hwnd: HWND) {
    let Some((button, lang, mode, partner)) = with_app(|a| {
        (
            a.c.pair,
            a.target_lang.clone(),
            a.text_dir_mode,
            a.partner(),
        )
    }) else {
        return;
    };
    let langs = [
        ("日本語 と ネパール語".to_string(), lang == "ne"),
        ("日本語 と ベトナム語".to_string(), lang == "vi"),
    ];
    let ways = [
        ("訳す向き：文字を見て自動で決める".to_string(), mode == 0),
        (format!("訳す向き：いつも日本語 → {partner}"), mode == 1),
        (format!("訳す向き：いつも{partner} → 日本語"), mode == 2),
    ];
    match menu_under(hwnd, button, &[&langs, &ways]) {
        Some((0, i)) => {
            with_app(|a| a.set_partner(if i == 1 { "vi" } else { "ne" }));
        }
        Some((_, i)) => {
            with_app(|a| a.set_direction(i as u8));
        }
        None => {}
    }
}

/// `owner`: the window the question belongs to.
fn choose_model_dir(owner: HWND) {
    let busy = || with_app(|a| a.initializing || a.lora_busy).unwrap_or(true);
    if busy() {
        return;
    }
    let Some(p) = pick_folder(owner, "モデルフォルダを選択") else {
        return;
    };
    // something may have begun while the question was open
    if busy() {
        return;
    }
    let ask = with_app(|a| {
        a.settings.model_dir = p.to_string_lossy().into_owned();
        a.settings.model_dir_fallback_used = false;
        a.settings.save();
        (a.hwnd, a.begin_init(p))
    });
    if let Some((hwnd, ask)) = ask {
        run_ask(hwnd, ask);
    }
}

fn choose_lora(owner: HWND) {
    let ok = with_app(|a| a.engine_ready && !a.initializing && !a.lora_busy).unwrap_or(false);
    if ok {
        if let Some(p) = pick_lora(owner) {
            with_app(|a| a.take_lora(p));
        }
    }
}

/// A microphone button: the one that is on stops it.
fn mic(name: &str) -> Option<Ask> {
    if with_app(|a| a.active_mic == name).unwrap_or(false) {
        with_app(|a| a.set_mic_highlight("none"));
        engine::stop_listening();
        return None;
    }
    with_app(|a| {
        if name == "ja" {
            a.mic_ja()
        } else {
            a.mic_target()
        }
    })
    .flatten()
}

/// The colours of a box to type in.
fn dress_box(h: HWND) {
    let c = theme::colors();
    let ink = CHARFORMATW {
        cbSize: std::mem::size_of::<CHARFORMATW>() as u32,
        dwMask: CFM_COLOR,
        crTextColor: theme::gdi(c.ink),
        ..Default::default()
    };
    let back = LPARAM(theme::gdi(c.card).0 as isize);
    unsafe {
        SendMessageW(h, EM_SETBKGNDCOLOR, Some(WPARAM(0)), Some(back));
        for who in [SCF_DEFAULT, SCF_ALL] {
            let ink = Some(LPARAM(&ink as *const _ as isize));
            SendMessageW(h, EM_SETCHARFORMAT, Some(WPARAM(who as usize)), ink);
        }
    }
}

/// The small window shows what its bubble shows.
fn tell_over() {
    let Some(key) = over::key() else { return };
    match with_app(|a| a.over_text(key)) {
        Some(Some(s)) => over::update(s),
        // the conversation was cleared
        Some(None) => over::close(),
        None => {}
    }
}

/// The window as it was, in front.
fn come_back() {
    let Some(h) = with_app(|a| {
        a.leave_picture();
        a.chat.scroll_to_bottom();
        a.hwnd
    }) else {
        return;
    };
    unsafe {
        let _ = ShowWindow(
            h,
            if IsIconic(h).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(h);
    }
}

fn tray_data(hwnd: HWND) -> windows::Win32::UI::Shell::NOTIFYICONDATAW {
    use windows::Win32::UI::Shell::*;
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        ..Default::default()
    };
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        d.hIcon = LoadIconW(Some(hinst), PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
    }
    for (to, u) in d.szTip.iter_mut().zip(wide(TITLE)) {
        *to = u;
    }
    d
}

/// The sign beside the clock.
fn tray(hwnd: HWND, on: bool) {
    use windows::Win32::UI::Shell::*;
    let d = tray_data(hwnd);
    unsafe {
        // there already, or not there: both are fine
        let _ = Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &d);
    }
}

fn tray_say(hwnd: HWND, t: &str) {
    use windows::Win32::UI::Shell::*;
    let mut d = tray_data(hwnd);
    d.uFlags |= NIF_INFO;
    let last = d.szInfo.len() - 1;
    for (to, u) in d.szInfo[..last].iter_mut().zip(wide(t)) {
        *to = u;
    }
    for (to, u) in d.szInfoTitle.iter_mut().zip(wide(TITLE)) {
        *to = u;
    }
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

fn tray_menu(hwnd: HWND) {
    let id = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (id, t) in [(1, w!("開く")), (2, w!("終了"))] {
            let _ = AppendMenuW(menu, MF_STRING, id, t);
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // without it the menu stays when one presses elsewhere
        let _ = SetForegroundWindow(hwnd);
        let how = TPM_RETURNCMD | TPM_NONOTIFY;
        let id = TrackPopupMenu(menu, how, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        id.0
    };
    match id {
        1 => come_back(),
        2 => {
            with_app(|a| a.close());
        }
        _ => {}
    }
}

/// 切り取って訳す
fn capture_screen(hwnd: HWND) {
    if with_app(|a| a.can_take_picture()).unwrap_or(false) {
        capture::start(hwnd);
    }
}

fn on_command(hwnd: HWND, id: i32, code: u32) {
    if id == ID_INPUT {
        if code == EN_CHANGE {
            // it may come while App is at work on the box itself
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_INPUT, WPARAM(0), LPARAM(0));
            }
        }
        return;
    }
    if code != BN_CLICKED {
        return;
    }
    let ask = match id {
        ID_MIC_JA => mic("ja"),
        ID_MIC_TARGET => mic("target"),
        ID_PAIR => {
            pair_menu(hwnd);
            None
        }
        ID_PREFS => {
            if let Some(s) = with_app(|a| a.prefs_state()) {
                prefs::show(hwnd, s);
            }
            None
        }
        ID_SEND => with_app(|a| a.send_text()).and(None),
        ID_PASTE => with_app(|a| a.paste()).and(None),
        ID_PASTE_TR => with_app(|a| a.paste_translate()).and(None),
        ID_CAPTURE => {
            picture_in::menu(hwnd);
            None
        }
        // Esc
        id if id == IDCANCEL.0 => {
            if picture::escape() {
                with_app(|a| a.leave_picture());
            }
            None
        }
        ID_CLEAR => {
            let any = with_app(|a| !a.chat.bubbles.is_empty()).unwrap_or(false);
            let q = "会話をすべて消しますか？\n消すと、元に戻せません。";
            let how = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
            if any && message_box(hwnd, q, how) == IDYES {
                with_app(|a| a.clear_history());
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
        WM_MOUSEMOVE => {
            let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
            let on = with_app(|a| a.chat.hover(Some((x, y)))).unwrap_or(false);
            unsafe {
                let sign = if on { IDC_HAND } else { IDC_ARROW };
                SetCursor(LoadCursorW(None, sign).ok());
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_app(|a| a.chat.hover(None));
            LRESULT(0)
        }
        // the cursor is set where the pointer moves
        WM_SETCURSOR if lp.0 as u32 & 0xFFFF == HTCLIENT => LRESULT(1),
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            // its window opens once the app is free again
            let word = with_app(|a| match a.chat.hit(x, y) {
                Some(&Hit::Word(key)) => Some(a.show_word(key)),
                _ => {
                    a.on_chat_click(x, y);
                    None
                }
            });
            if let Some(Some(Some(of))) = word {
                pick::show(unsafe { GetAncestor(hwnd, GA_ROOT) }, of);
            }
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
            (
                MENU_PASTE_TR,
                w!("貼ってすぐ訳す(&R)\tCtrl+Shift+V"),
                on(free),
            ),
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
    match msg {
        WM_IME_STARTCOMPOSITION => COMPOSING.set(true),
        WM_IME_ENDCOMPOSITION => COMPOSING.set(false),
        WM_PAINT => {
            let r = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            if !COMPOSING.get() && unsafe { GetWindowTextLengthW(hwnd) } == 0 {
                input_hint(hwnd);
            }
            return r;
        }
        _ => {}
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

thread_local! {
    /// a word is being typed that is not in the box yet
    static COMPOSING: Cell<bool> = const { Cell::new(false) };
    /// the font of the input box: this kind of box does not give back the one it was given
    static HINT_FONT: Cell<HFONT> = Cell::new(HFONT::default());
}

/// What the empty box is for.
fn input_hint(hwnd: HWND) {
    unsafe {
        let dc = GetDC(Some(hwnd));
        let old = SelectObject(dc, HINT_FONT.get().into());
        // over what is there already: letters drawn twice get rough edges
        SetBkMode(dc, OPAQUE);
        SetBkColor(dc, theme::gdi(theme::colors().card));
        SetTextColor(dc, theme::gdi(theme::colors().hint));
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        // beside the caret, not under it
        rc.left += (3.0 * theme::scale(hwnd)) as i32;
        let mut t: Vec<u16> = "文を入力、または文字や画像を貼り付け"
            .encode_utf16()
            .collect();
        DrawTextW(
            dc,
            &mut t,
            &mut rc,
            DT_LEFT | DT_TOP | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        ReleaseDC(Some(hwnd), dc);
    }
}

impl App {
    fn recreate_fonts(&mut self) {
        let k = self.dpi_scale();
        let family =
            theme::kit(|k| Ok(k.family().clone())).unwrap_or_else(|_| "Yu Gothic UI".into());
        let mk = |size: f32| unsafe {
            CreateFontW(
                -(size * k).round() as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
                &family,
            )
        };
        let old = [self.ui_font, self.small_font, self.input_font];
        // the picture's window has buttons of Windows still
        self.ui_font = mk(14.0);
        self.small_font = mk(12.0);
        self.input_font = mk(16.0);
        let set = |h: HWND, f: HFONT| unsafe {
            SendMessageW(h, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
        };
        set(self.c.status, self.small_font);
        set(self.c.input, self.input_font);
        HINT_FONT.set(self.input_font);
        picture::set_font(self.ui_font);
        for f in old.into_iter().filter(|f| !f.is_invalid()) {
            unsafe {
                let _ = DeleteObject(f.into());
            }
        }
    }
}

/// Creates the window and runs the message loop; returns the exit code.
pub fn run(smoke: bool) -> i32 {
    let Some(hwnd) = create(smoke) else { return 1 };
    // --smoke always tests the models installed next to the exe.
    let dir = with_app(|a| {
        if smoke {
            crate::settings::bundled_model_dir()
        } else {
            PathBuf::from(&a.settings.model_dir)
        }
    });
    let ask = with_app(|a| a.begin_init(dir.unwrap_or_default())).flatten();
    run_ask(hwnd, ask);
    let code = message_loop();
    APP.with(|a| {
        if let Ok(mut g) = a.try_borrow_mut() {
            *g = None;
        }
    });
    theme::close();
    unsafe { windows::Win32::System::Com::CoUninitialize() };
    code
}

fn message_loop() -> i32 {
    unsafe {
        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 == 0 {
                return msg.wParam.0 as i32;
            }
            if r.0 == -1 {
                return 0;
            }
            dispatch(&msg);
        }
    }
}

fn dispatch(msg: &MSG) {
    unsafe {
        if msg.message == WM_KEYDOWN && capture::window().is_none() {
            let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            let both = down(VK_CONTROL) && down(VK_SHIFT) && !down(VK_MENU);
            if both && msg.wParam.0 == VK_X.0 as usize {
                if let Some(h) = with_app(|a| a.hwnd) {
                    capture_screen(h);
                }
                return;
            }
            if both && msg.wParam.0 == VK_V.0 as usize {
                // held down or pressed twice, it does not stop what it started
                with_app(|a| {
                    if !a.busy_pasting() {
                        a.paste_translate();
                    }
                });
                return;
            }
        }
        // Tab and Enter work in every window of the app
        let window = GetAncestor(msg.hwnd, GA_ROOT);
        if window.is_invalid() || !IsDialogMessageW(window, msg).as_bool() {
            let _ = TranslateMessage(msg);
            DispatchMessageW(msg);
        }
    }
}

/// The window with everything in it.
fn create(smoke: bool) -> Option<HWND> {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES | ICC_TAB_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let _ = LoadLibraryW(w!("Msftedit.dll"));
        let settings = Settings::load();
        logfile::start(crate::settings::log_dir(), settings.log_rules());
        engine::set_tone(settings.ja_tone);
        crate::words::TABLE_ON.store(settings.word_table, std::sync::atomic::Ordering::SeqCst);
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
                return None;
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
        let full = !smoke && settings.window_full;
        if let Some(r) = settings.window.filter(|_| !smoke) {
            put_back(hwnd, r);
        }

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
        let btn = |id: i32, t: &str, kind: Kind, icon: Option<char>, on_card: bool| {
            let look = Look {
                kind,
                icon,
                on_card,
            };
            theme::button(hwnd, id, t, look)
        };
        use Kind::*;
        // in the order Tab goes through them
        let c = Controls {
            input: child(
                w!("RICHEDIT50W"),
                "",
                WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32)
                    | WS_VSCROLL
                    | WS_TABSTOP,
                WINDOW_EX_STYLE::default(),
                ID_INPUT,
            ),
            paste: btn(ID_PASTE, "貼り付け", Quiet, Some(icon::PASTE), true),
            paste_tr: btn(
                ID_PASTE_TR,
                "貼ってすぐ訳す",
                Quiet,
                Some(icon::AT_ONCE),
                true,
            ),
            capture: btn(ID_CAPTURE, CAPTURE, Quiet, Some(icon::CUT_OUT), true),
            send: btn(ID_SEND, "訳す", Main, None, true),
            mic_ja: btn(ID_MIC_JA, "日本語で話す", Mic(true), Some(icon::MIC), false),
            mic_target: btn(ID_MIC_TARGET, "", Mic(false), Some(icon::MIC), false),
            pair: btn(ID_PAIR, "", Title, None, true),
            clear: btn(ID_CLEAR, "会話を消す", Quiet, Some(icon::DELETE), true),
            prefs: btn(ID_PREFS, "設定", Quiet, Some(icon::SETTINGS), true),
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
        SendMessageW(
            c.input,
            EM_SETEVENTMASK,
            None,
            Some(LPARAM(ENM_CHANGE as isize)),
        );

        let chat = match Chat::new(c.chat) {
            Ok(ch) => ch,
            Err(e) => {
                log(&format!("Direct2D/DirectWrite unavailable: {e}"));
                return None;
            }
        };
        let mut app = App {
            hwnd,
            c,
            chat,
            settings,
            ui_font: HFONT::default(),
            input_font: HFONT::default(),
            small_font: HFONT::default(),
            card: (0.0, 0.0, 0.0, 0.0),
            rows: 2,
            empty: true,
            pending: HashMap::new(),
            raw_texts: HashMap::new(),
            refined: BTreeMap::new(),
            batch: None,
            batch_done: None,
            pictures: Vec::new(),
            hand_asked: false,
            hand_loading: false,
            voices_loading: false,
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
            lora: None,
            lora_mark: String::new(),
            others: None,
            going_back: None,
            last_done: None,
            spoken: Default::default(),
            closing: false,
            quitting: false,
            min_valid_id: 0,
            last_latency: String::new(),
            logged_set_up: String::new(),
            keep_whisper_for_ne: false,
            keep_whisper_for_vi: false,
            offer_japanese: false,
            offer_vietnamese: false,
            download_cancel: None,
            update_started: false,
            parts: None,
            parts_tried: false,
            parts_new: false,
            parts_failed: None,
            new_told: 0,
            init_dir: PathBuf::new(),
            init_check: None,
            smoke,
            smoke_id: 0,
            exit_code: 0,
        };
        app.target_lang = app.settings.target_lang.clone();
        app.chat.font_scale = app.settings.font_scale as f32;
        app.recreate_fonts();
        app.update_target_labels();
        app.set_tip(app.c.paste, "コピーした文字を入力欄に入れます（Ctrl+V）");
        app.set_tip(
            app.c.paste_tr,
            "コピーした文章を1文ずつ、日本語の画像は文字を読み取って訳します（Ctrl+Shift+V）",
        );
        app.set_tip(
            app.c.capture,
            "画面の訳したい所をマウスで囲みます。窓に画像のファイルを落としても訳せます（Ctrl+Shift+X）",
        );
        app.set_controls_enabled(false);
        theme::choose(&app.settings.look);
        app.dress();
        // a box that takes files itself would put them into the text
        let _ = windows::Win32::System::Ole::RevokeDragDrop(app.c.input);
        windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
        if app.settings.over_apps && !smoke {
            app.arm_over();
        }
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
        if !smoke {
            SetTimer(Some(hwnd), TIMER_MINUTE, 60_000, None);
            // a new version went in while the app waited beside the clock: it waits there again
            let waited = crate::update::stays_hidden();
            if waited && with_app(|a| a.settings.over_apps).unwrap_or(false) {
                return Some(hwnd);
            }
        }
        let _ = ShowWindow(
            hwnd,
            if smoke {
                SW_SHOWMINNOACTIVE
            } else if full {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWDEFAULT
            },
        );
        let _ = UpdateWindow(hwnd);
        Some(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lets the windows draw themselves.
    fn settle(ms: u64) {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let mut msg = MSG::default();
        while std::time::Instant::now() < end {
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    dispatch(&msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The window as it stands on the screen, to MAGI_SCREENS as .bmp.
    fn shoot(hwnd: HWND, name: &str) {
        unsafe {
            // over the taskbar and whatever else is open
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, how).unwrap();
        }
        settle(700);
        let mut rc = RECT::default();
        let px = unsafe {
            let _ = GetWindowRect(hwnd, &mut rc);
            let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(dc, bmp.into());
            BitBlt(dc, 0, 0, w, h, Some(screen), rc.left, rc.top, SRCCOPY).unwrap();
            SelectObject(dc, old);
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, h);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut px = vec![0u8; (4 * w * h) as usize];
            let to = Some(px.as_mut_ptr() as *mut _);
            GetDIBits(dc, bmp, 0, h as u32, to, &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            // the header of the file, then the one of the picture
            let mut f = b"BM".to_vec();
            for v in [54 + px.len() as u32, 0, 54, 40, w as u32, h as u32] {
                f.extend(v.to_le_bytes());
            }
            f.extend([1u8, 0, 32, 0]);
            f.extend([0u8; 24]);
            f.extend(&px);
            f
        };
        let to = PathBuf::from(std::env::var("MAGI_SCREENS").unwrap());
        std::fs::write(to.join(format!("{name}.bmp")), &px).unwrap();
        // a window that drew nothing has one colour
        let body = &px[54..];
        assert!(body.chunks_exact(4).any(|p| p[..3] != body[..3]), "{name}");
        println!(
            "SCREEN {name} {}x{}",
            rc.right - rc.left,
            rc.bottom - rc.top
        );
    }

    /// How many of a window and what stands on it wait to be drawn.
    fn undrawn(hwnd: HWND) -> usize {
        let mut n = 0;
        let mut next = Some(hwnd);
        while let Some(h) = next {
            unsafe {
                n += (IsWindowVisible(h).as_bool() && GetUpdateRect(h, None, false).as_bool())
                    as usize;
                next = match h == hwnd {
                    true => GetWindow(hwnd, GW_CHILD).ok(),
                    false => GetWindow(h, GW_HWNDNEXT).ok(),
                };
            }
        }
        n
    }

    /// The window looks as it does when all of it is drawn anew: no pieces of buttons that were
    /// moved.
    fn clean(hwnd: HWND, name: &str) {
        let anew = format!("{name}_anew");
        shoot(hwnd, name);
        unsafe {
            let all = RDW_INVALIDATE | RDW_ALLCHILDREN;
            let _ = RedrawWindow(Some(hwnd), None, None, all);
        }
        shoot(hwnd, &anew);
        let to = PathBuf::from(std::env::var("MAGI_SCREENS").unwrap());
        let file = |n: &str| std::fs::read(to.join(format!("{n}.bmp"))).unwrap();
        assert!(file(name) == file(&anew), "{name}");
    }

    fn size(hwnd: HWND, w: f32, h: f32) {
        let k = theme::scale(hwnd);
        unsafe {
            let how = SWP_NOZORDER;
            let (w, h) = ((w * k) as i32, (h * k) as i32);
            SetWindowPos(hwnd, None, 0, 0, w, h, how).unwrap();
        }
    }

    /// No button lies over another one or outside the window.
    fn apart(hwnd: HWND) {
        let all = with_app(|a| {
            let c = &a.c;
            let top = [c.pair, c.clear, c.prefs, c.paste, c.paste_tr, c.send];
            let rest = [c.capture, c.input, c.status, c.chat, c.mic_ja, c.mic_target];
            [&top[..], &rest[..]].concat()
        })
        .unwrap();
        let mut own = RECT::default();
        let places: Vec<RECT> = unsafe {
            let _ = GetWindowRect(hwnd, &mut own);
            let of = |h: &HWND| {
                let mut r = RECT::default();
                let _ = GetWindowRect(*h, &mut r);
                r
            };
            let shown = all.iter().filter(|h| IsWindowVisible(**h).as_bool());
            shown.map(of).collect()
        };
        for (i, a) in places.iter().enumerate() {
            assert!(a.left >= own.left && a.right <= own.right, "{i} {a:?}");
            assert!(a.bottom <= own.bottom && a.bottom > a.top, "{i} {a:?}");
            for (j, b) in places.iter().enumerate().skip(i + 1) {
                let over = a.left < b.right && b.left < a.right;
                let over = over && a.top < b.bottom && b.top < a.bottom;
                assert!(!over, "{i} over {j}: {a:?} {b:?}");
            }
        }
    }

    /// A made-up record with a misread time and a translation that has no room.
    fn picture_views(hwnd: HWND) {
        let rows = [
            ("時間", "内容", "समय", "विवरण"),
            ("10:00", "検温。36.5度。", "", "तापक्रम जाँच। ३६.५ डिग्री।"),
            (
                "13|15",
                "昼食の前に手を洗われた。",
                "",
                "खानाअघि हात धुनुभयो।",
            ),
            ("12:30", "昼食は8割。", "", "दिउँसोको खाना ८०%।"),
            ("21:00", "今夜は服用せず。", "", "आज राति औषधि खानुभएन। "),
        ];
        let long = rows[4].3.repeat(14);
        let (mut frames, mut texts, mut tr) = (Vec::new(), Vec::new(), Vec::new());
        let mut lines = vec![[20, 20, 22, 422], [180, 20, 182, 422], [878, 20, 880, 422]];
        for (r, row) in rows.iter().enumerate() {
            lines.push([20, 20 + 80 * r, 880, 22 + 80 * r]);
            for (c, (ja, t)) in [(row.0, row.2), (row.1, row.3)].into_iter().enumerate() {
                let (x, y) = ([36.0, 196.0][c], 44.0 + 80.0 * r as f32);
                texts.push((ja, x, y));
                let place = paste::Boxed {
                    text: ja.into(),
                    x,
                    y: y + 4.0,
                    w: 24.0 * ja.chars().count() as f32,
                    h: 26.0,
                };
                frames.push(crate::page::Frame {
                    text: ja.into(),
                    parts: vec![place.clone()],
                    place,
                    cell: Some((r, c)),
                    doubt: if r == 2 && c == 0 {
                        vec![ja.into()]
                    } else {
                        vec![]
                    },
                    clipped: false,
                });
                let t = if r == 4 && c == 1 { &long } else { t };
                tr.push((!t.is_empty()).then(|| t.to_string()));
            }
        }
        lines.push([20, 420, 880, 422]);
        let picture = picture::printed(900, 440, &lines, &texts);
        let page = crate::page::Page { frames, tilt: 0.0 };
        let key = with_app(|a| {
            set_text(a.c.input, "");
            a.set_mic_highlight("none");
            let key = a.chat.add("表", "तालिका", true, true);
            a.pictures.push(Kept {
                key,
                seen: Seen { page, picture },
                dst: "ne".into(),
                translated: tr,
                lost: Vec::new(),
                doubts: Vec::new(),
            });
            a.show_picture(key);
            key
        })
        .unwrap();
        size(hwnd, 1010.0, 700.0);
        shoot(hwnd, "7_beside");
        // the first place to look at, in the card below
        picture::press(214);
        shoot(hwnd, "8_put_right");
        size(hwnd, 100.0, 100.0);
        assert!(picture::zoom() > 1.0, "too small to read");
        shoot(hwnd, "9_beside_small");
        size(hwnd, 700.0, 760.0);
        assert_eq!(picture::zoom(), 1.0);
        picture::press(212);
        shoot(hwnd, "10_larger");
        // found right: nothing is left to look at, and the conversation says so
        picture::press(213);
        with_app(|a| {
            assert!(!a.chat.get(key).unwrap().head.contains("13|15"));
            assert!(a
                .pictures
                .last()
                .unwrap()
                .marks()
                .iter()
                .all(String::is_empty));
            assert!(picture::is_open());
            a.leave_picture();
        });
        assert!(!picture::is_open());
        apart(hwnd);
    }

    /// Part of the screen, dragged over with the mouse; then given up.
    fn screen_part(hwnd: HWND) {
        let shown = |h: HWND| unsafe { IsWindowVisible(h).as_bool() };
        assert!(shown(hwnd));
        capture_screen(hwnd);
        let over = capture::window().expect("the screen stands still");
        assert!(!shown(hwnd) && shown(over));
        let send = |msg: u32, x: isize, y: isize| unsafe {
            SendMessageW(over, msg, Some(WPARAM(0)), Some(LPARAM(y << 16 | x)));
        };
        // a mere press chooses nothing
        send(WM_LBUTTONDOWN, 90, 90);
        send(WM_LBUTTONUP, 92, 91);
        assert!(capture::window().is_some());
        // from the lower right to the upper left
        send(WM_LBUTTONDOWN, 460, 380);
        // the mouse itself, too: its own messages come in between while the picture is taken
        unsafe { SetCursorPos(120, 160).unwrap() };
        send(WM_MOUSEMOVE, 120, 160);
        let part = capture::chosen().unwrap();
        let of = |i: usize| i32::from_le_bytes(part[i..i + 4].try_into().unwrap());
        assert_eq!((of(4), of(8)), (340, 220));
        assert!(paste::bmp_file(&part).is_some());
        shoot(over, "14_screen_part");
        // Esc
        let esc = WPARAM(IDCANCEL.0 as usize);
        unsafe { SendMessageW(over, WM_COMMAND, Some(esc), None) };
        assert!(capture::window().is_none() && shown(hwnd));
        // Enter takes the whole screen; what is read of it does not matter here, but the
        // reader is at work still when this thread ends, as when the app is closed
        capture_screen(hwnd);
        let over = capture::window().unwrap();
        let enter = WPARAM(IDOK.0 as usize);
        unsafe { SendMessageW(over, WM_COMMAND, Some(enter), None) };
        assert!(capture::window().is_none() && shown(hwnd));
        with_app(|a| {
            assert!(a.reading.is_some());
            a.stop_batch();
        });
    }

    /// The key takes the chosen text of another window, the clipboard stays, and the small
    /// window shows it; × only hides the app then.
    fn over_other_programs(hwnd: HWND) {
        over::tests::the_clipboard_is_as_it_was();
        let shown = |h: HWND| unsafe { IsWindowVisible(h).as_bool() };
        with_app(|a| {
            a.set_look("light");
            a.set_over(true, 0);
            println!("KEY free: {}", a.settings.over_apps);
            a.settings.over_apps = true;
            a.settings.tray_told = true;
        });
        // × hides it, the sign brings it back
        unsafe { SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), None) };
        assert!(!shown(hwnd));
        // another program with a text in it
        let ja = "昨夜は2回トイレに起きられた。食後の薬は、お茶ではなく水で飲んでいただく。";
        let file = std::env::temp_dir().join("magi_over.txt");
        std::fs::write(&file, format!("\u{feff}{ja}")).unwrap();
        let mut notepad = std::process::Command::new("notepad.exe")
            .arg(&file)
            .spawn()
            .unwrap();
        let front = || unsafe { GetForegroundWindow() };
        let mut other = HWND::default();
        for _ in 0..50 {
            settle(200);
            other = unsafe { FindWindowW(w!("Notepad"), None) }.unwrap_or_default();
            if !other.is_invalid() {
                break;
            }
        }
        assert!(!other.is_invalid(), "notepad did not open");
        settle(1500);
        unsafe {
            let _ = SetForegroundWindow(other);
            SetCursorPos(260, 160).unwrap();
        }
        settle(300);
        assert_eq!(front(), other);
        over::tests::choose_all();
        settle(300);
        assert!(set_clipboard(hwnd, "前にコピーした文"));
        unsafe { SendMessageW(hwnd, WM_HOTKEY, Some(WPARAM(1)), None) };
        for _ in 0..20 {
            settle(200);
            println!("OVER {}", over::tests::state());
            if over::window().is_some() {
                break;
            }
        }
        // without a model nothing is translated; the text did arrive
        let got = with_app(|a| a.chat.bubbles.last().unwrap().original.clone()).unwrap();
        assert_eq!(got, ja);
        assert_eq!(get_clipboard(hwnd).as_deref(), Some("前にコピーした文"));
        let small = over::window().expect("the small window says something");
        assert!(shown(small) && !shown(hwnd));
        assert_eq!(front(), other, "it keeps the keyboard");
        let key = with_app(|a| {
            let b = a.chat.bubbles.last_mut().unwrap();
            b.translated =
                "हिजो राति २ पटक शौचालय जान उठ्नुभयो। खानापछिको औषधि चियाले होइन, पानीले खुवाउनुहोस्।"
                    .into();
            b.said = Some(chat::Said {
                text: ja.into(),
                src: "ja".into(),
                dst: "ne".into(),
            });
            b.is_final = true;
            // stopped without a model
            assert!(!b.has_others());
            b.partial = None;
            assert!(b.has_others());
            b.key
        });
        over::show(key, Default::default(), 20.0);
        tell_over();
        shoot(small, "18_over");
        // a long one keeps to the screen and can be turned
        let s = over::Shown {
            original: ja.into(),
            text: "खानापछिको औषधि चियाले होइन, पानीले खुवाउनुहोस्। ".repeat(30),
            note: "⚠ 否定を確かめてください".into(),
            done: true,
            other: true,
        };
        over::update(s);
        shoot(small, "19_over_long");
        unsafe {
            SendMessageW(
                small,
                WM_MOUSEWHEEL,
                Some(WPARAM((-1200i16 as u16 as usize) << 16)),
                None,
            )
        };
        shoot(small, "20_over_end");
        // ほかの言い方, in the large window; without a model it says so
        unsafe { SendMessageW(small, WM_COMMAND, Some(WPARAM(403)), None) };
        assert!(over::window().is_none() && shown(hwnd));
        // nothing chosen: a word about it, and the clipboard as it was
        unsafe {
            let _ = SetForegroundWindow(other);
        }
        settle(300);
        assert_eq!(front(), other);
        over::tests::choose_nothing();
        settle(200);
        unsafe { SendMessageW(hwnd, WM_HOTKEY, Some(WPARAM(1)), None) };
        settle(1700);
        assert!(over::window().is_some() && over::key().is_none());
        assert_eq!(get_clipboard(hwnd).as_deref(), Some("前にコピーした文"));
        over::close();
        unsafe {
            let _ = PostMessageW(Some(other), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        settle(500);
        let _ = notepad.kill();
        let _ = notepad.wait();
        let _ = std::fs::remove_file(&file);
        with_app(|a| a.set_over(false, 0));
    }

    /// WM_DROPFILES as Explorer sends it.
    fn files_dropped(hwnd: HWND) {
        use windows::Win32::System::Memory::*;
        let drop = |names: &[&str]| unsafe {
            let list: String = names.iter().map(|n| format!("{n}\0")).collect();
            let mut d = vec![0u8; 20];
            d[0] = 20; // where the names begin
            d[16] = 1; // in UTF-16
            d.extend(wide(&list).iter().flat_map(|u| u.to_le_bytes()));
            let h = GlobalAlloc(GMEM_MOVEABLE, d.len()).unwrap();
            std::ptr::copy_nonoverlapping(d.as_ptr(), GlobalLock(h) as *mut u8, d.len());
            let _ = GlobalUnlock(h);
            SendMessageW(hwnd, WM_DROPFILES, Some(WPARAM(h.0 as usize)), None);
            with_app(|a| get_text(a.c.status)).unwrap()
        };
        let say = drop(&["C:\\a.docx"]);
        assert!(say.contains("画像とテキストのファイルだけ"), "{say}");
        let say = drop(&["C:\\a.png", "C:\\b.txt"]);
        assert!(say.contains("1つずつ"), "{say}");
        let say = drop(&["C:\\記録\\ありません.png"]);
        assert_eq!(say, NOT_OPENED);
    }

    /// The real window with a made-up conversation, to be looked at.
    #[test]
    #[ignore = "opens windows; needs MAGI_SCREENS"]
    fn screens() {
        let hwnd = create(false).unwrap();
        size(hwnd, 700.0, 760.0);
        shoot(hwnd, "1_empty");
        apart(hwnd);
        // pulled larger and smaller quickly
        for by in [12.0, 30.0, 55.0, 25.0, 40.0] {
            size(hwnd, 700.0 + by, 760.0 - by);
            settle(12);
        }
        clean(hwnd, "23_pulled");
        size(hwnd, 700.0, 760.0);
        with_app(|a| {
            a.engine_ready = true;
            a.set_controls_enabled(true);
            a.chat.add(
                "昼食の後に、薬を飲ませてください。",
                "खाजा पछि औषधि खुवाउनुहोस्।",
                true,
                true,
            );
            a.chat.add(
                "उहाँलाई अलि टाउको दुखेको छ।",
                "少し頭が痛いそうです。",
                true,
                false,
            );
            let k = a.chat.add(
                "血圧は118/71でした。お風呂には入れないでください。",
                "रक्तचाप ११८/७१ थियो। नुहाइदिनुहोस्।",
                true,
                true,
            );
            a.last_done = Some(k);
            a.on_status("check_meaning:NEGATION_LOST");
            let (w, h) = (900, 420);
            let px = (0..w * h).flat_map(|i| {
                let line = i / w % 60 < 2 || i % w % 180 < 2;
                [if line { 120 } else { 250 }; 4]
            });
            let k = a.chat.add("表", "तालिका", true, true);
            let (tw, th) = a.chat.thumb_room();
            let b = a.chat.get(k).unwrap();
            let p = crate::overlay::Picture {
                w,
                h,
                px: px.collect(),
            };
            b.thumb = Some(p.shrunk(tw, th));
            (b.picture, b.only_picture) = (true, true);
            b.head = "画像から読んだ文字です。数字と薬の名前を確かめてください。\n⚠ 読みを確認：10:15、36.1".into();
            b.invalidate();
            a.chat.scroll_to_bottom();
            a.status("待機中");
        });
        shoot(hwnd, "2_talk");
        apart(hwnd);
        // a translation while it is written, then the finished one in its place
        with_app(|a| {
            // the end of this one was cut off
            let k = a.new_bubble("昨日から便が出ています。", "翻訳中...", true, true);
            a.pending.insert(6, k);
            a.on_event(Event::Trans {
                id: 6,
                src: "昨日から便が出ています。".into(),
                tr: "हिजोदेखि दिसा भइरहेको छ।".into(),
                pair: "ja->ne".into(),
                ms: 900.0,
            });
            a.on_status("taken_back:6");
            let b = a.chat.get(k).unwrap();
            assert!(b.translated == logic::taken_back("ne") && !b.can_copy());
            a.chat.remove(k);
            let k = a.new_bubble("夕食の後に2錠飲ませてください。", "翻訳中...", true, true);
            a.pending.insert(7, k);
            a.on_event(Event::TransDraft {
                id: 7,
                so_far: "बेलुकाको खाना पछि २".into(),
            });
            assert!(!a.chat.get(k).unwrap().can_copy());
            a.on_event(Event::Status("trans_slow:7".into()));
        });
        shoot(hwnd, "2_talk_draft");
        with_app(|a| {
            a.on_event(Event::Trans {
                id: 7,
                src: "夕食の後に2錠飲ませてください。".into(),
                tr: "बेलुकाको खाना पछि २ चक्की खुवाउनुहोस्।".into(),
                pair: "ja->ne".into(),
                ms: 900.0,
            });
            // one that comes late changes nothing
            a.on_event(Event::TransDraft {
                id: 7,
                so_far: "२".into(),
            });
            let b = a.chat.bubbles.last().unwrap();
            assert!(b.can_copy() && b.translated.ends_with("खुवाउनुहोस्।"));
            a.on_status("idle");
        });
        // other wordings under the last bubble, as the engine sends them; then one is chosen
        let key = with_app(|a| {
            let b = a.chat.bubbles.last_mut().unwrap();
            assert!(b.said.is_some());
            b.others = Some(chat::Others::default());
            let key = b.key;
            a.others = Some((3, key));
            let mut tell = |id: i64, t: &str, ja: &str| {
                a.on_event(Event::Alternative {
                    id,
                    found: (!t.is_empty()).then(|| (t.into(), ja.into())),
                    kept: true,
                    over: true,
                })
            };
            // of a search that was given up
            tell(2, "x", "y");
            let after = "夕食の後に2錠飲ませてください。";
            tell(3, "बेलुकाको खानापछि २ चक्की औषधि खुवाउनुहोस्।", after);
            tell(3, "कृपया बेलुकाको खाना खाएपछि २ चक्की खुवाइदिनुहोस्।", after);
            tell(3, "", "");
            assert_eq!(
                a.chat.get(key).unwrap().others.as_ref().unwrap().rows.len(),
                2
            );
            key
        })
        .unwrap();
        shoot(hwnd, "21_others");
        apart(hwnd);
        let of = pick::Asked {
            key,
            text: "夕食の後に薬を2錠飲ませてください。".into(),
            src: "ja".into(),
            dst: "ne".into(),
        };
        pick::sample(hwnd, of);
        shoot(pick::window().unwrap(), "22_word");
        unsafe { DestroyWindow(pick::window().unwrap()).unwrap() };
        with_app(|a| {
            a.choose_other(key, 0);
            let b = a.chat.get(key).unwrap();
            assert!(b.others.is_none() && b.translated.starts_with("बेलुकाको खानापछि"));
            assert!(a.others.is_none());
        });
        // the translation back in Japanese, under the same bubble
        with_app(|a| {
            assert!(a.chat.get(key).unwrap().can_go_back());
            a.going_back = Some((4, key));
            a.on_event(Event::Alternative {
                id: 4,
                found: Some(("夕食の後に薬を2錠飲ませてください。".into(), String::new())),
                kept: true,
                over: false,
            });
            // the end of it, and one that was given up, change nothing
            for id in [4, 3] {
                a.on_event(Event::Alternative {
                    id,
                    found: None,
                    kept: true,
                    over: true,
                });
            }
            assert!(a.chat.get(key).unwrap().back.contains("2錠"));
            // other words took the place of the translation: what comes back late is of the old ones
            a.going_back = Some((5, key));
            let now = a.chat.get(key).unwrap().translated.clone();
            assert!(a.take_wording(key, &now));
            a.on_event(Event::Alternative {
                id: 5,
                found: Some(("前の訳".into(), String::new())),
                kept: true,
                over: false,
            });
            assert!(a.chat.get(key).unwrap().back.is_empty());
            a.chat.get(key).unwrap().back =
                "逆翻訳（日本語に戻した目安）：夕食の後に薬を2錠飲ませてください。".into();
        });
        shoot(hwnd, "23_back");
        apart(hwnd);
        with_app(|a| {
            set_text(
                a.c.input,
                &"朝の体操のあとに水分をとってもらいました。".repeat(6),
            );
            a.input_changed();
            a.set_mic_highlight("ja");
        });
        shoot(hwnd, "3_typing");
        apart(hwnd);
        // the smallest there is, with the largest letters
        with_app(|a| a.set_font(1.75));
        size(hwnd, 100.0, 100.0);
        shoot(hwnd, "4_small");
        apart(hwnd);
        with_app(|a| a.set_font(1.25));
        size(hwnd, 1010.0, 700.0);
        shoot(hwnd, "5_wide");
        apart(hwnd);
        picture_views(hwnd);
        size(hwnd, 700.0, 760.0);
        // the trials of the hearing: one that is on, and the one that needs its model first
        let state = with_app(|a| {
            a.set_end_at_sentence(true);
            let mut on = a.prefs_state();
            assert!(on.end_at_sentence && a.hearing().end_at_sentence);
            assert!(a.hearing().voices.is_none());
            a.set_end_at_sentence(false);
            on.lora = "models/personal_lora.gguf".into();
            on.lora_on = true;
            on.lora_mark = "29.6 MB・54f86031".into();
            on.new = crate::update::Now::Ready(310);
            on
        })
        .unwrap();
        prefs::show(hwnd, state);
        let set = prefs::window().unwrap();
        shoot(set, "6_settings");
        // a wheel turned quickly leaves no pieces of the buttons behind
        for by in [-120i16, -120, 120, -120, -120] {
            let turn = WPARAM((by as u16 as usize) << 16);
            unsafe { SendMessageW(set, WM_MOUSEWHEEL, Some(turn), None) };
            settle(12);
        }
        // and nothing on the page comes after it: all is drawn when the wheel is done with
        let t = std::time::Instant::now();
        for by in [120i16, 120, -120, -120] {
            let turn = WPARAM((by as u16 as usize) << 16);
            unsafe { SendMessageW(set, WM_MOUSEWHEEL, Some(turn), None) };
            assert_eq!(undrawn(set), 0, "still to be drawn after the wheel");
        }
        println!("SCREEN the wheel took {} ms", t.elapsed().as_millis() / 4);
        clean(set, "21_settings_wheel");
        prefs::to_end();
        shoot(prefs::window().unwrap(), "15_settings_end");
        words::show(hwnd);
        words::sample();
        shoot(words::window().unwrap(), "16_words");
        words::sample_table();
        shoot(words::window().unwrap(), "18_word_table");
        words::sample();
        // dark: the settings, the conversation, a picture
        with_app(|a| {
            a.settings.look = "dark".into();
            a.look_again();
            a.show_prefs();
        });
        shoot(prefs::window().unwrap(), "11_dark_settings");
        shoot(words::window().unwrap(), "17_dark_words");
        unsafe {
            DestroyWindow(words::window().unwrap()).unwrap();
            DestroyWindow(prefs::window().unwrap()).unwrap();
        }
        with_app(|a| a.set_mic_highlight("none"));
        shoot(hwnd, "12_dark_talk");
        with_app(|a| {
            let key = a.pictures.last().unwrap().key;
            a.show_picture(key);
        });
        size(hwnd, 1010.0, 700.0);
        picture::press(214);
        shoot(hwnd, "13_dark_beside");
        with_app(|a| a.leave_picture());
        screen_part(hwnd);
        files_dropped(hwnd);
        over_other_programs(hwnd);
    }
}
