//! The settings window. It keeps nothing itself: the App says how things stand (State), and
//! a press goes back to the App.
use super::over;
use super::theme::{self, colors, Kind, Look, Print};
use crate::logfile::Rules;
use std::cell::RefCell;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{SetScrollInfo, DRAWITEMSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MagiTranslatorSettings");
const ID_NE: i32 = 301;
const ID_VI: i32 = 302;
/// four of them
const ID_SIZE: i32 = 311;
/// three of them
const ID_LOOK: i32 = 316;
const ID_REFINE: i32 = 321;
const ID_OVER: i32 = 322;
const ID_OVER_KEY: i32 = 323;
const ID_TONE: i32 = 324;
const ID_AT_SENTENCE: i32 = 325;
const ID_SPEAKERS: i32 = 326;
const ID_BY_SOUND: i32 = 327;
const ID_NOISE: i32 = 328;
const ID_MODEL: i32 = 331;
const ID_LORA_PICK: i32 = 341;
const ID_LORA_ON: i32 = 342;
const ID_HAND: i32 = 351;
const ID_LOG: i32 = 361;
const ID_TEXTS: i32 = 362;
const ID_DAYS: i32 = 363;
const ID_FOLDER: i32 = 364;
const ID_GIVE: i32 = 365;
const ID_WORDS: i32 = 371;
const ID_DEL_LOG: i32 = 381;
const ID_DEL_WORDS: i32 = 382;
const ID_RESET: i32 = 383;
const ID_DEL_MODELS: i32 = 384;
const ID_UPDATE: i32 = 391;
const ID_NEW: i32 = 392;

pub const SIZES: [(&str, f64); 4] = [("小", 1.0), ("中", 1.25), ("大", 1.5), ("特大", 1.75)];
const LOOKS: [(&str, &str); 3] = [("自動", "auto"), ("明るい", "light"), ("暗い", "dark")];
const DAYS: [u32; 4] = [3, 7, 14, 30];

/// The reader for handwriting, and the model that tells voices apart.
#[derive(Clone, Copy, PartialEq)]
pub enum Hand {
    Missing,
    Coming,
    There,
}

#[derive(Clone)]
pub struct State {
    pub lang: String,
    pub font: f64,
    pub look: String,
    pub over: bool,
    pub over_key: usize,
    /// new versions from GitHub (update.rs)
    pub auto_update: bool,
    pub new: crate::update::Now,
    /// whether the models are there and the newest
    pub models_say: &'static str,
    pub refine: bool,
    pub tone: bool,
    /// the trials of the hearing (engine::Hearing)
    pub end_at_sentence: bool,
    pub speaker_split: bool,
    /// loud noise taken out before the Japanese recognition
    pub noise: bool,
    pub voices: Hand,
    pub words_by_sound: bool,
    pub model_dir: String,
    /// the LoRA in use, or the one used last; "" for none
    pub lora: String,
    pub lora_on: bool,
    /// Size and start of the SHA-256 of the LoRA in use; empty until read.
    pub lora_mark: String,
    pub hand: Hand,
    pub log: Rules,
    /// how many words of the user's own there are
    pub words: usize,
    /// the downloaded models, in bytes
    pub models: u64,
    /// nothing is being loaded
    pub idle: bool,
    pub ready: bool,
}

struct Item {
    title: &'static str,
    sub: String,
    /// its buttons, from left to right; several choices stand in one trough
    ids: Vec<i32>,
}

struct View {
    hwnd: HWND,
    state: State,
    buttons: Vec<(i32, HWND)>,
    say: String,
    scroll: f32,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

const PAD: f32 = 20.0;
const INNER: f32 = 16.0;
const ROW: f32 = 54.0;
const BTN: f32 = 32.0;
const HEAD: f32 = 42.0;
/// for the line at the bottom
const FOOT: f32 = 44.0;
const WIDTH: f32 = 560.0;

fn on_off(on: bool, what: &str) -> String {
    // the switch itself is drawn; this is what a screen reader says
    format!("{what}：{}", if on { "入" } else { "切" })
}

impl View {
    /// How a button looks and what it says.
    fn face(&self, id: i32) -> (Kind, String, bool) {
        let s = &self.state;
        match id {
            ID_NE => (Kind::Choice(s.lang == "ne"), "ネパール語".into(), s.idle),
            ID_VI => (Kind::Choice(s.lang == "vi"), "ベトナム語".into(), s.idle),
            ID_TONE => (
                Kind::Switch(s.tone),
                on_off(s.tone, "日本語の訳に口調を引き継ぐ"),
                true,
            ),
            ID_UPDATE => (
                Kind::Switch(s.auto_update),
                on_off(s.auto_update, "新しい版とモデルを自動で入れる"),
                true,
            ),
            ID_NEW => match s.new {
                crate::update::Now::Ready(_) => (Kind::Soft, "今すぐ入れる".into(), s.idle),
                n => (
                    Kind::Soft,
                    "確かめる".into(),
                    n != crate::update::Now::Looking,
                ),
            },
            ID_NOISE => (
                Kind::Switch(s.noise),
                on_off(s.noise, "騒がしい所では雑音を減らして聞く（日本語）"),
                true,
            ),
            ID_AT_SENTENCE => (
                Kind::Switch(s.end_at_sentence),
                on_off(s.end_at_sentence, "文が終わったらすぐ訳す（日本語）"),
                true,
            ),
            ID_SPEAKERS => {
                let on = s.speaker_split && s.voices == Hand::There;
                (
                    Kind::Switch(on),
                    on_off(on, "話す人ごとに分ける"),
                    s.voices != Hand::Coming,
                )
            }
            ID_BY_SOUND => (
                Kind::Switch(s.words_by_sound),
                on_off(s.words_by_sound, "用語集の読みで聞き取りを直す"),
                true,
            ),
            ID_REFINE => (
                Kind::Switch(s.refine),
                on_off(s.refine, "聞き取った日本語を前後の話から直す"),
                s.ready && s.idle,
            ),
            ID_LOOK..=318 => {
                let (t, look) = LOOKS[(id - ID_LOOK) as usize];
                (Kind::Choice(s.look == look), t.into(), true)
            }
            ID_OVER => (
                Kind::Switch(s.over),
                on_off(s.over, "ほかのソフトの上で訳す"),
                true,
            ),
            ID_OVER_KEY => (Kind::Menu, over::KEYS[s.over_key].0.into(), true),
            ID_MODEL => (Kind::Soft, "変える".into(), s.idle),
            ID_LORA_PICK => (Kind::Soft, "選ぶ".into(), s.ready && s.idle),
            ID_LORA_ON => (
                Kind::Switch(s.lora_on),
                on_off(s.lora_on, "介護用の追加学習（LoRA）"),
                s.ready && s.idle,
            ),
            ID_HAND => (Kind::Soft, "入れる".into(), s.hand == Hand::Missing),
            ID_LOG => (
                Kind::Switch(s.log.on),
                on_off(s.log.on, "このパソコンに記録を残す"),
                true,
            ),
            ID_TEXTS => (
                Kind::Switch(s.log.texts),
                on_off(s.log.texts, "聞き取った文と訳した文も残す"),
                s.log.on,
            ),
            ID_DAYS => (Kind::Menu, format!("{}日たったら", s.log.days), true),
            ID_FOLDER => (Kind::Soft, "開く".into(), true),
            ID_GIVE => (Kind::Soft, "書き出す".into(), true),
            ID_WORDS => (Kind::Soft, "開く".into(), true),
            ID_DEL_LOG => (Kind::Soft, "消す".into(), true),
            ID_DEL_WORDS => (Kind::Soft, "消す".into(), s.words > 0),
            ID_RESET => (Kind::Soft, "戻す".into(), s.idle),
            ID_DEL_MODELS => (
                Kind::Soft,
                "消す".into(),
                s.idle && s.models > 0 && s.hand != Hand::Coming && s.voices != Hand::Coming,
            ),
            _ => {
                let (t, size) = SIZES[(id - ID_SIZE) as usize % SIZES.len()];
                (Kind::Choice((s.font - size).abs() < 0.01), t.into(), true)
            }
        }
    }

    fn groups(&self) -> Vec<(&'static str, Vec<Item>)> {
        let s = &self.state;
        let item = |title, sub: &str, ids: &[i32]| Item {
            title,
            sub: sub.into(),
            ids: ids.into(),
        };
        let lora = match std::path::Path::new(&s.lora).file_name() {
            Some(n) if s.lora_mark.is_empty() => n.to_string_lossy().into_owned(),
            Some(n) => {
                let newest = crate::models::care().is_some_and(|c| n == c.target.as_str());
                let say = if newest { "。最新です" } else { "" };
                format!("{}（{}）{say}", n.to_string_lossy(), s.lora_mark)
            }
            None if crate::care::has_key() => "使っていません".into(),
            None => "選んでいません（スマホ版と同じ鍵のファイルを選ぶと、自動で入ります）".into(),
        };
        let hand = match s.hand {
            Hand::Missing => "まだ入っていません（約21 MB）",
            Hand::Coming => "ダウンロード中...",
            Hand::There => "入っています",
        };
        let speakers = match s.voices {
            Hand::Missing => "はじめに約28 MB を取得。声の特徴は保存も送信もしません",
            Hand::Coming => "ダウンロード中...",
            Hand::There => "声の特徴は保存も送信もしません",
        };
        let hand_ids: &[i32] = if s.hand == Hand::Missing {
            &[ID_HAND]
        } else {
            &[]
        };
        let sizes: Vec<i32> = (0..SIZES.len() as i32).map(|i| ID_SIZE + i).collect();
        let words = match s.words {
            0 => "利用者の名前、薬、決まった文など".into(),
            n => format!("{n}件"),
        };
        let version = {
            use crate::update::Now;
            match s.new {
                Now::ByHand => format!(
                    "{}（手で作った版は自動では替わりません）",
                    env!("CARGO_PKG_VERSION")
                ),
                Now::NotAsked => own_version(),
                Now::Looking => format!("{}。確かめています...", own_version()),
                Now::Newest => format!("{}。いちばん新しい版です", own_version()),
                Now::Failed => format!("{}。確かめられませんでした", own_version()),
                Now::Ready(b) => format!("{}。b{b} を用意しました", own_version()),
            }
        };
        let new_ids: &[i32] = if s.new == crate::update::Now::ByHand {
            &[]
        } else {
            &[ID_NEW]
        };
        let models = match s.models {
            0 => "ありません".into(),
            n => format!(
                "約{:.1} GB。次に使うとき、もう一度取得します",
                n as f64 / 1e9
            ),
        };
        vec![
            (
                "訳し方と見え方",
                vec![
                    item("相手の言葉", "", &[ID_NE, ID_VI]),
                    item("文字の大きさ", "", &sizes),
                    item(
                        "画面の色",
                        "自動は、Windows の明るい・暗いに合わせます",
                        &[ID_LOOK, ID_LOOK + 1, ID_LOOK + 2],
                    ),
                    item(
                        "聞き取った日本語を前後の話から直す",
                        "否定と数字は変えません。少し遅くなります",
                        &[ID_REFINE],
                    ),
                    item(
                        "日本語の訳に口調を引き継ぐ",
                        "「ね」「よ」や、親しい人への話し方を残します",
                        &[ID_TONE],
                    ),
                    item(
                        "ほかのソフトの上で訳す",
                        "文を選んでキーを押す。閉じても待ちます",
                        &[ID_OVER_KEY, ID_OVER],
                    ),
                ],
            ),
            (
                "聞き取り（お試し）",
                vec![
                    item(
                        "騒がしい所では雑音を減らして聞く（日本語）",
                        "静かな所では何も変えません。パソコンが遅いときは元の音で聞きます",
                        &[ID_NOISE],
                    ),
                    item(
                        "文が終わったらすぐ訳す（日本語）",
                        "早く訳が出ます。文が途中で分かれることがあります",
                        &[ID_AT_SENTENCE],
                    ),
                    item("話す人ごとに分ける", speakers, &[ID_SPEAKERS]),
                    item(
                        "用語集の読みで聞き取りを直す",
                        "同じ読みの人が2人いるときは、2人とも用語集に入れます",
                        &[ID_BY_SOUND],
                    ),
                ],
            ),
            (
                "言葉",
                vec![item("聞き取りと訳の言葉を足す", &words, &[ID_WORDS])],
            ),
            (
                "モデル",
                vec![
                    item("モデルの場所", &s.model_dir, &[ID_MODEL]),
                    item(
                        "介護用の追加学習（LoRA）",
                        &lora,
                        &[ID_LORA_PICK, ID_LORA_ON],
                    ),
                    item("細かい読み取り（手書き・小さい字）", hand, hand_ids),
                ],
            ),
            (
                "記録（ログ）",
                vec![
                    item("このパソコンに記録を残す", "外へは送りません", &[ID_LOG]),
                    item("聞き取った文と訳した文も残す", "", &[ID_TEXTS]),
                    item("古い記録を消す", "", &[ID_DAYS]),
                    item(
                        "記録のフォルダ",
                        &crate::logfile::state(),
                        &[ID_GIVE, ID_FOLDER],
                    ),
                ],
            ),
            (
                "版",
                vec![
                    item(
                        "新しい版とモデルを自動で入れる",
                        "3時間ごとに確かめ、使っていない間か、終わったときに入れます",
                        &[ID_UPDATE],
                    ),
                    item("今の版（アプリと辞書）", &version, new_ids),
                    item("モデル", s.models_say, &[]),
                ],
            ),
            (
                "データを消す",
                vec![
                    item("記録をすべて消す", "", &[ID_DEL_LOG]),
                    item("足した言葉をすべて消す", "", &[ID_DEL_WORDS]),
                    item(
                        "設定をはじめの状態に戻す",
                        "モデルの場所と追加学習はそのままです",
                        &[ID_RESET],
                    ),
                    item("取得したモデルを消す", &models, &[ID_DEL_MODELS]),
                ],
            ),
        ]
    }

    fn height(&self) -> f32 {
        let rows: usize = self.groups().iter().map(|g| g.1.len()).sum();
        self.groups().len() as f32 * HEAD + rows as f32 * ROW + FOOT
    }

    /// Every button's place in the window, and the trough of a row of choices; in DIPs.
    fn places(&self, w: f32) -> Vec<(i32, D2D_RECT_F, bool)> {
        let mut out = Vec::new();
        let mut y = -self.scroll;
        for (_, items) in self.groups() {
            y += HEAD;
            for i in items {
                let mut x = w - PAD - INNER;
                let choices = i.ids.len() > 1 && matches!(self.face(i.ids[0]).0, Kind::Choice(_));
                let high = if choices { BTN - 6.0 } else { BTN };
                if choices {
                    x -= 3.0;
                }
                for &id in i.ids.iter().rev() {
                    let (kind, t, _) = self.face(id);
                    let wide = theme::wants(kind, &t);
                    x -= wide;
                    let r = theme::rect(x, y + (ROW - high) / 2.0, wide, high);
                    out.push((id, r, choices));
                    x -= if choices { 0.0 } else { 10.0 };
                }
                y += ROW;
            }
        }
        out
    }

    fn size(&self) -> (f32, f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let k = theme::scale(self.hwnd);
        (rc.right as f32 / k, rc.bottom as f32 / k, k)
    }

    fn place(&mut self) {
        let (_, h, _) = self.size();
        let all = self.height();
        self.scroll = self.scroll.clamp(0.0, (all - h).max(0.0));
        let si = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMax: all as i32,
            nPage: h.max(1.0) as u32 + 1,
            nPos: self.scroll as i32,
            ..Default::default()
        };
        unsafe { SetScrollInfo(self.hwnd, SB_VERT, &si, true) };
        // the scroll bar takes some of the width
        let (w, _, k) = self.size();
        let places = self.places(w);
        // All of them move in one step, and nothing is drawn yet: moved and drawn one after
        // the other they came behind the page under them.
        unsafe {
            let mut all = BeginDeferWindowPos(self.buttons.len() as i32).unwrap_or_default();
            for (id, h) in &self.buttons {
                let still = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW;
                let (at, how) = match places.iter().find(|p| p.0 == *id) {
                    Some((_, r, _)) => {
                        let px = |v: f32| (v * k).round() as i32;
                        let (x, y) = (px(r.left), px(r.top));
                        ([x, y, px(r.right) - x, px(r.bottom) - y], SWP_SHOWWINDOW)
                    }
                    None => ([0; 4], SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW),
                };
                let [x, y, w, high] = at;
                match DeferWindowPos(all, *h, None, x, y, w, high, still | how) {
                    Ok(next) => all = next,
                    Err(_) => {
                        // the whole step is lost then: one by one
                        all = HDWP::default();
                        break;
                    }
                }
            }
            if all.is_invalid() || EndDeferWindowPos(all).is_err() {
                for (id, h) in &self.buttons {
                    let at = places.iter().find(|p| p.0 == *id);
                    if let Some((_, r, _)) = at {
                        let px = |v: f32| (v * k).round() as i32;
                        let (x, y) = (px(r.left), px(r.top));
                        theme::put(*h, x, y, px(r.right) - x, px(r.bottom) - y);
                    }
                    let _ = ShowWindow(*h, if at.is_some() { SW_SHOW } else { SW_HIDE });
                }
            }
        }
        self.repaint();
    }

    /// The page and all that stands on it, at the next turn.
    fn repaint(&self) {
        unsafe {
            let all = RDW_INVALIDATE | RDW_ALLCHILDREN;
            let _ = RedrawWindow(Some(self.hwnd), None, None, all);
        }
    }

    /// The buttons as things stand now.
    fn refresh(&mut self) {
        for (id, h) in &self.buttons {
            let (kind, t, on) = self.face(*id);
            theme::change(*h, kind, None, &t);
            unsafe {
                let _ = EnableWindow(*h, on);
            }
        }
        self.place();
    }

    fn paint(&self, dc: HDC) -> Result<()> {
        let c = colors();
        let (w, h, k) = self.size();
        let rc = RECT {
            right: (w * k).round() as i32,
            bottom: (h * k).round() as i32,
            ..Default::default()
        };
        let places = self.places(w);
        theme::on_dc(dc, &rc, k, |p, w, h| {
            p.fill(theme::rect(0.0, 0.0, w, h), 0.0, c.bg)?;
            let mut y = -self.scroll;
            for (head, items) in self.groups() {
                let small = Print::new(13.0, c.sub).bold();
                p.one(head, PAD + INNER, y + HEAD - 15.0, w, small)?;
                y += HEAD;
                p.card(theme::rect(PAD, y, w - 2.0 * PAD, items.len() as f32 * ROW))?;
                for (n, i) in items.iter().enumerate() {
                    let x = PAD + INNER;
                    let own = places.iter().filter(|p| i.ids.contains(&p.0));
                    let end = own.map(|p| p.1.left).fold(w - PAD - INNER, f32::min);
                    let room = end - x - 12.0;
                    if n > 0 {
                        p.fill(theme::rect(x, y, w - 2.0 * x, 1.0), 0.0, c.line)?;
                    }
                    let mid = y + ROW / 2.0;
                    let title = Print::new(15.0, c.ink);
                    if i.sub.is_empty() {
                        p.one(i.title, x, mid, room, title)?;
                    } else {
                        p.one(i.title, x, mid - 9.0, room, title)?;
                        p.one(&i.sub, x, mid + 12.0, room, Print::new(12.0, c.sub))?;
                    }
                    let of = places.iter().filter(|p| p.2 && i.ids.contains(&p.0));
                    if let Some((_, r, _)) = of.clone().next() {
                        let (l, rt) = of.fold((r.left, r.right), |a, b| {
                            (a.0.min(b.1.left), a.1.max(b.1.right))
                        });
                        let trough =
                            theme::rect(l - 3.0, r.top - 3.0, rt - l + 6.0, r.bottom - r.top + 6.0);
                        p.fill(trough, theme::RADIUS, c.bg)?;
                    }
                    y += ROW;
                }
            }
            let sub = Print::new(12.0, c.sub);
            p.one(&self.say, PAD + INNER, y + FOOT / 2.0, w - 72.0, sub)
        })
    }
}

/// How things stand now.
pub fn update(s: State) {
    with_view(|v| {
        v.state = s;
        v.refresh();
    });
}

/// The line at the bottom.
pub fn say(t: &str) {
    with_view(|v| {
        v.say = t.into();
        v.repaint();
    });
}

/// Shows the last rows, to be looked at.
#[cfg(test)]
pub fn to_end() {
    with_view(|v| {
        for (id, ..) in v.places(WIDTH) {
            let made = v.buttons.iter().any(|b| b.0 == id);
            assert!(made, "button {id} was never made");
        }
        v.scroll = 1e6;
        v.place();
    });
}

/// The window, when it is open.
pub fn window() -> Option<HWND> {
    with_view(|v| v.hwnd)
}

pub fn show(owner: HWND, state: State) {
    let hwnd = window().or_else(|| {
        create(owner, state)
            .map_err(|e| crate::settings::log(&format!("settings window: {e}")))
            .ok()
    });
    if let Some(h) = hwnd {
        unsafe {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
        }
    }
}

fn create(owner: HWND, state: State) -> Result<HWND> {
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
        let style = WS_CAPTION | WS_SYSMENU | WS_VSCROLL | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("設定"),
            style,
            0,
            0,
            100,
            100,
            Some(owner),
            None,
            Some(hinst),
            None,
        )?;
        let mut v = View {
            hwnd,
            state,
            buttons: Vec::new(),
            say: String::new(),
            scroll: 0.0,
        };
        // in the order of the window: Tab goes through them so
        let ids = [ID_NE, ID_VI]
            .into_iter()
            .chain((0..SIZES.len() as i32).map(|i| ID_SIZE + i))
            .chain((0..LOOKS.len() as i32).map(|i| ID_LOOK + i))
            .chain([ID_REFINE, ID_TONE, ID_OVER_KEY, ID_OVER])
            .chain([ID_NOISE, ID_AT_SENTENCE, ID_SPEAKERS, ID_BY_SOUND])
            .chain([ID_WORDS, ID_MODEL, ID_LORA_PICK, ID_LORA_ON])
            .chain([ID_HAND, ID_LOG, ID_TEXTS, ID_DAYS, ID_GIVE, ID_FOLDER])
            .chain([ID_DEL_LOG, ID_DEL_WORDS, ID_RESET, ID_DEL_MODELS])
            .chain([ID_UPDATE, ID_NEW]);
        for id in ids {
            let (kind, t, _) = v.face(id);
            let look = Look {
                kind,
                icon: None,
                on_card: true,
            };
            v.buttons.push((id, theme::button(hwnd, id, &t, look)));
        }
        let high = v.height();
        VIEW.with(|x| *x.borrow_mut() = Some(v));
        fit(hwnd, owner, WIDTH, high);
        with_view(|v| v.refresh());
        theme::dress(hwnd);
        Ok(hwnd)
    }
}

/// `wide` and `high` inside when the screen has the room; over the middle of the main window.
pub fn fit(hwnd: HWND, owner: HWND, wide: f32, high: f32) {
    let k = theme::scale(hwnd);
    unsafe {
        let mut m = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut m);
        let (mut own, mut rc) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(owner, &mut own);
        let _ = GetWindowRect(hwnd, &mut rc);
        let mut inner = RECT::default();
        let _ = GetClientRect(hwnd, &mut inner);
        // the frame round the inside
        let frame = (rc.right - rc.left - inner.right).min((40.0 * k) as i32);
        let caption = rc.bottom - rc.top - inner.bottom;
        let area = m.rcWork;
        let w = (wide * k) as i32 + frame;
        let h = ((high * k) as i32 + caption).min(area.bottom - area.top);
        let x = (own.left + own.right - w) / 2;
        let y = (own.top + own.bottom - h) / 2;
        let x = x.clamp(area.left, (area.right - w).max(area.left));
        let y = y.clamp(area.top, (area.bottom - h).max(area.top));
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// The key for translating over other programs, likewise.
fn ask_key(hwnd: HWND, now: usize) -> Option<usize> {
    let button = with_view(|v| v.buttons.iter().find(|b| b.0 == ID_OVER_KEY).map(|b| b.1))??;
    let names = over::KEYS.iter().enumerate();
    let names: Vec<(String, bool)> = names.map(|(i, k)| (k.0.into(), i == now)).collect();
    super::menu_under(hwnd, button, &[&names]).map(|(_, i)| i)
}

/// The number of days, chosen from a menu under the button.
fn ask_days(hwnd: HWND, now: u32) -> Option<u32> {
    let button = with_view(|v| v.buttons.iter().find(|b| b.0 == ID_DAYS).map(|b| b.1))??;
    let names: Vec<(String, bool)> = DAYS
        .iter()
        .map(|d| (format!("{d}日たったら消す"), *d == now))
        .collect();
    super::menu_under(hwnd, button, &[&names]).map(|(_, i)| DAYS[i])
}

/// Asks before something is deleted for good.
fn sure(hwnd: HWND, q: &str) -> bool {
    let how = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
    super::message_box(hwnd, &format!("{q}\n消すと、元に戻せません。"), how) == IDYES
}

fn delete(hwnd: HWND, id: i32, s: &State) {
    match id {
        ID_DEL_LOG if sure(hwnd, "このパソコンに残した記録を、すべて消しますか？") => {
            let left = crate::settings::delete_logs();
            say(if left == 0 {
                "記録を消しました"
            } else {
                "消せない記録がありました。記録のフォルダを開いて確かめてください"
            });
        }
        ID_DEL_WORDS
            if sure(
                hwnd,
                &format!("自分で足した言葉（{}件）を、すべて消しますか？", s.words),
            ) =>
        {
            let left = crate::words::delete_all(&crate::words::dir());
            std::thread::spawn(crate::engine::load_words);
            super::words::reopen();
            super::with_app(|a| a.show_prefs());
            say(if left.is_empty() {
                "足した言葉を消しました"
            } else {
                "消せない言葉がありました"
            });
        }
        ID_DEL_MODELS
            if sure(
                hwnd,
                &format!(
                    "取得したモデル（約{:.1} GB）を消して、アプリを閉じますか？\n\n{}\n\n次に使うときは、もう一度ダウンロードが必要です。追加学習（LoRA）、足した言葉、記録、設定は残ります。",
                    s.models as f64 / 1e9,
                    s.model_dir
                ),
            ) =>
        {
            super::with_app(|a| a.delete_models());
        }
        _ => {}
    }
}

fn own_version() -> String {
    let own = crate::update::own_build();
    format!("{} (b{own})", env!("CARGO_PKG_VERSION"))
}

/// The log as one file, where the user wants it.
fn give_log(hwnd: HWND) {
    let day = crate::settings::now_string();
    let name = HSTRING::from(format!(
        "magi-log-{}.txt",
        day.split(' ').next().unwrap_or("")
    ));
    let kind = (w!("テキスト ファイル (*.txt)"), w!("*.txt"));
    let to = super::picture::save_as(hwnd, kind, w!("txt"), PCWSTR(name.as_ptr()));
    let Some(to) = to else { return };
    match std::fs::write(&to, crate::settings::log_report(&own_version())) {
        Ok(()) => say("書き出しました。話した文や訳が入っています。渡す相手に気をつけてください"),
        Err(e) => {
            crate::settings::log(&format!("log not written out: {e}"));
            say("書き出せませんでした。ほかの場所を選んでください");
        }
    }
}

fn command(hwnd: HWND, id: i32) {
    let Some(s) = with_view(|v| v.state.clone()) else {
        return;
    };
    let log = |r: Rules| {
        super::with_app(|a| a.set_log(r));
    };
    match id {
        ID_NE => drop(super::with_app(|a| a.set_partner("ne"))),
        ID_VI => drop(super::with_app(|a| a.set_partner("vi"))),
        ID_TONE => drop(super::with_app(|a| a.set_tone(!s.tone))),
        ID_NOISE => drop(super::with_app(|a| a.set_noise_reducer(!s.noise))),
        ID_UPDATE => drop(super::with_app(|a| a.set_auto_update(!s.auto_update))),
        ID_NEW => drop(super::with_app(|a| a.new_version(s.new))),
        ID_AT_SENTENCE => {
            super::with_app(|a| a.set_end_at_sentence(!s.end_at_sentence));
        }
        ID_SPEAKERS if s.voices == Hand::Missing => super::ask_voices(hwnd),
        ID_SPEAKERS => drop(super::with_app(|a| a.set_speaker_split(!s.speaker_split))),
        ID_BY_SOUND => {
            super::with_app(|a| a.set_words_by_sound(!s.words_by_sound));
        }
        ID_REFINE => drop(super::with_app(|a| a.set_refine(!s.refine))),
        ID_LOOK..=318 => {
            super::with_app(|a| a.set_look(LOOKS[(id - ID_LOOK) as usize].1));
        }
        ID_OVER => drop(super::with_app(|a| a.set_over(!s.over, s.over_key))),
        ID_OVER_KEY => {
            if let Some(k) = ask_key(hwnd, s.over_key) {
                super::with_app(|a| a.set_over(s.over, k));
            }
        }
        ID_MODEL => super::choose_model_dir(hwnd),
        ID_LORA_PICK => super::choose_lora(hwnd),
        ID_LORA_ON if s.lora_on => drop(super::with_app(|a| a.start_lora(String::new()))),
        ID_LORA_ON if std::path::Path::new(&s.lora).is_file() => {
            super::with_app(|a| a.start_lora(s.lora));
        }
        ID_LORA_ON => super::choose_lora(hwnd),
        ID_HAND => super::ask_hand_reader(hwnd),
        ID_LOG => log(Rules {
            on: !s.log.on,
            ..s.log
        }),
        ID_TEXTS => log(Rules {
            texts: !s.log.texts,
            ..s.log
        }),
        ID_DAYS => {
            if let Some(days) = ask_days(hwnd, s.log.days) {
                log(Rules { days, ..s.log });
            }
        }
        ID_FOLDER => {
            let dir = crate::settings::log_dir();
            let _ = std::fs::create_dir_all(&dir);
            let opened = unsafe {
                windows::Win32::UI::Shell::ShellExecuteW(
                    Some(hwnd),
                    w!("open"),
                    &HSTRING::from(dir.as_os_str()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                )
            };
            // above 32: it was opened
            if opened.0 as isize <= 32 {
                crate::settings::log(&format!(
                    "folder of the log not opened: {}",
                    opened.0 as isize
                ));
                say("フォルダを開けませんでした。「書き出す」を使ってください");
            }
        }
        ID_GIVE => give_log(hwnd),
        ID_WORDS => {
            if let Some(owner) = super::with_app(|a| a.hwnd) {
                super::words::show(owner);
            }
        }
        ID_DEL_LOG | ID_DEL_WORDS | ID_DEL_MODELS => delete(hwnd, id, &s),
        ID_RESET => {
            let q = "設定をはじめの状態に戻しますか？\n\n相手の言葉はネパール語、文字の大きさは「中」、前後の話から直すのは「切」、記録は文も入れて7日残す形になります。";
            let how = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2;
            if super::message_box(hwnd, q, how) == IDYES {
                super::with_app(|a| a.reset_settings());
                say("設定をはじめの状態に戻しました");
            }
        }
        i if (ID_SIZE..ID_SIZE + SIZES.len() as i32).contains(&i) => {
            super::with_app(|a| a.set_font(SIZES[(i - ID_SIZE) as usize].1));
        }
        _ => {}
    }
}

/// What was moved is drawn now, the page and its buttons together. Not while the view is
/// borrowed: they are drawn from it.
fn draw_now(hwnd: HWND) {
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_UPDATENOW | RDW_ALLCHILDREN);
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let scroll = |to: &dyn Fn(f32, f32) -> f32| {
        with_view(|v| {
            let (_, h, _) = v.size();
            v.scroll = to(v.scroll, h);
            v.place();
        });
        draw_now(hwnd);
    };
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(Err(e)) = with_view(|v| v.paint(dc)) {
                    crate::settings::log(&format!("settings not drawn: {e}"));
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
        WM_COMMAND => {
            let (id, code) = ((wp.0 & 0xFFFF) as i32, (wp.0 >> 16 & 0xFFFF) as u32);
            if id == IDCANCEL.0 {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            } else if code == BN_CLICKED {
                command(hwnd, id);
            } else if code == BN_SETFOCUS {
                // Tab went to a button out of sight
                with_view(|v| {
                    let (w, h, _) = v.size();
                    let at = v.places(w).into_iter().find(|p| p.0 == id).map(|p| p.1);
                    let by = match at {
                        Some(r) if r.top < 4.0 => r.top - HEAD,
                        Some(r) if r.bottom > h - 4.0 => r.bottom - h + ROW / 2.0,
                        _ => return,
                    };
                    v.scroll += by;
                    v.place();
                });
                draw_now(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let by = ((wp.0 >> 16) as u16 as i16) as f32 / 120.0 * 60.0;
            scroll(&|at, _| at - by);
            LRESULT(0)
        }
        WM_VSCROLL => {
            let mut si = SCROLLINFO {
                cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                fMask: SIF_ALL,
                ..Default::default()
            };
            unsafe {
                let _ = GetScrollInfo(hwnd, SB_VERT, &mut si);
            }
            scroll(&|at, h| match SCROLLBAR_COMMAND(wp.0 as i32 & 0xFFFF) {
                SB_LINEUP => at - 40.0,
                SB_LINEDOWN => at + 40.0,
                SB_PAGEUP => at - h,
                SB_PAGEDOWN => at + h,
                SB_THUMBTRACK | SB_THUMBPOSITION => si.nTrackPos as f32,
                SB_TOP => 0.0,
                SB_BOTTOM => 1e6,
                _ => at,
            });
            LRESULT(0)
        }
        WM_SIZE => {
            with_view(|v| v.place());
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let owner = unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or(hwnd);
            if let Some(h) = with_view(|v| v.height()) {
                fit(hwnd, owner, WIDTH, h);
            }
            with_view(|v| v.place());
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
