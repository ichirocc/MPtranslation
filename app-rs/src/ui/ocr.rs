//! The Japanese text of a picture, read by the reader built into Windows (Windows.Media.Ocr):
//! on this computer, without a network.
use crate::form::Form;
use crate::overlay::{Picture, Seen};
use crate::page::{self, Gray, Page, Read, Rules};
use crate::paste::{self, Boxed};
use crate::ppocr::Reader;
use crate::signs;
use crate::struck;
use crate::warp;
use std::sync::Arc;
use windows::core::{Result, HSTRING};
use windows::Globalization::Language;
use windows::Graphics::Imaging::*;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{Buffer, DataReader, DataWriter, InMemoryRandomAccessStream};

pub const NO_READER: &str =
    "日本語の画像を読む機能が Windows にありません（設定 → 時刻と言語 → 言語と地域 で日本語を追加してください）";

/// COM of the thread that reads. The reader of Windows was unloaded under it when the window's
/// thread, the only one that held COM, ended in the middle of a picture (0xC0000005).
pub struct Com(bool);

impl Com {
    pub fn hold() -> Com {
        use windows::Win32::System::Com::*;
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// The text of the picture file `bytes` (png, jpg, bmp ...) with its layout. Blocking: off
/// the UI thread. The error is the line for the user.
/// `fine`: the reader for handwriting, if it was downloaded.
pub fn read(bytes: &[u8], fine: Option<&Reader>) -> std::result::Result<Seen, String> {
    let ja = HSTRING::from("ja");
    let engine = Language::CreateLanguage(&ja)
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
        .map_err(|_| NO_READER.to_string())?;
    let p = upright(&engine, bytes, fine).map_err(|e| {
        crate::settings::log(&format!("picture not read: {e}"));
        "画像を読めませんでした".to_string()
    })?;
    if paste::has_japanese(&p.page.text()) {
        Ok(p)
    } else {
        Err("画像に日本語の文字が見つかりませんでした".into())
    }
}

/// The large things are settled first, single letters last: which way up, then (`page`) the
/// direction of writing, the slant of the photo, tables and lines, what was left out.
fn upright(engine: &OcrEngine, bytes: &[u8], fine: Option<&Reader>) -> Result<Seen> {
    let plain = |r: &(Read, Picture)| page::compose(&r.0, &Rules::default()).text();
    // the boxes of a form are taken out before anything is read
    let shown = first_look(bytes)?;
    let form = Arc::new(Form::new(&shown));
    let bare = (!form.ticks.is_empty()).then(|| {
        crate::settings::log(&format!("boxes to tick: {}", form.ticks.len()));
        let p = form.without_ticks(&shown);
        paste::bmp_file(&paste::part_dib(&p.px, (p.w, p.h), [0, 0, p.w, p.h]))
    });
    let bare = bare.flatten();
    let bytes = bare.as_deref().unwrap_or(bytes);
    let mut reads = vec![words(engine, bytes, 0)?];
    let same = |p: &Picture| (p.w, p.h) == (shown.w, shown.h);
    if same(&reads[0].1) {
        reads[0].0.form = form;
    }
    let mut texts = vec![plain(&reads[0])];
    let well = paste::reads_well(&texts[0]);
    // a heading and a note can read well around a table that was left out
    if !well || signs_left_out(&reads[0]) {
        match month_of_signs(engine, bytes, &reads[0].1) {
            Ok(Some(seen)) => return Ok(seen),
            Ok(None) => {}
            Err(e) => crate::settings::log(&format!("table of signs not read: {e}")),
        }
    }
    if !well {
        for turn in 1..4 {
            // one direction that fails does not take away the others
            let r = words(engine, bytes, turn).unwrap_or_default();
            texts.push(plain(&r));
            reads.push(r);
        }
    }
    let i = paste::best_direction(&texts);
    crate::settings::log(&format!("picture read, turned {} degrees", i * 90));
    let (read, picture) = reads.swap_remove(i);
    let (mut page, picture) = page(engine, read, picture, fine)?;
    let marked = crate::maybe::mark(&mut page);
    crate::settings::log(&format!("sentences near the phrase book: {marked}"));
    // what was read had no boxes: the user sees them
    let picture = match bare.is_some() && i == 0 && page.tilt == 0.0 && same(&picture) {
        true => shown,
        false => picture.levelled(page.tilt),
    };
    Ok(Seen { page, picture })
}

/// The picture as it is read first.
fn first_look(bytes: &[u8]) -> Result<Picture> {
    let dec = open(bytes)?;
    let limit = OcrEngine::MaxImageDimension()?;
    let k = paste::reading_scale(dec.PixelWidth()?, dec.PixelHeight()?, limit, None);
    picture(&bitmap(&dec, k, 0)?)
}

fn signs_left_out((read, picture): &(Read, Picture)) -> bool {
    let gray = picture.levelled(signs::slant(&picture.gray())).gray();
    signs::find(&gray).is_some_and(|t| t.unread(read.lines.iter().flatten()))
}

/// A table of short signs (`signs`). One lying on its side or upside down has a grid too:
/// there the ways to read a cell do not agree.
fn month_of_signs(engine: &OcrEngine, bytes: &[u8], picture: &Picture) -> Result<Option<Seen>> {
    let Some((seen, agreed)) = signs_of(engine, picture)? else {
        return Ok(None);
    };
    if agreed >= 60 {
        return Ok(Some(seen));
    }
    let mut best = (seen, agreed);
    for turn in 1..4 {
        let turned = words(engine, bytes, turn).and_then(|r| signs_of(engine, &r.1));
        if let Ok(Some(other)) = turned {
            if 2 * other.1 > 3 * best.1 {
                best = other;
            }
        }
    }
    Ok((best.1 >= 40).then_some(best.0))
}

/// The table read cell by cell, and in how many of a hundred cells two readings agreed.
fn signs_of(engine: &OcrEngine, picture: &Picture) -> Result<Option<(Seen, usize)>> {
    let t0 = std::time::Instant::now();
    let picture = picture.levelled(signs::slant(&picture.gray()));
    let gray = picture.gray();
    let Some(table) = signs::find(&gray) else {
        return Ok(None);
    };
    let sheets = |w: &signs::Way| -> Result<[Gray; 2]> {
        let size = table.font(w);
        Ok([printed(w.words[0], size)?, printed(w.words[1], size)?])
    };
    let mut printed = Vec::new();
    for w in &signs::WAYS {
        printed.push(sheets(w)?);
    }
    let read = |c: &signs::Cell| -> Result<Vec<String>> {
        let mut own: Vec<String> = Vec::new();
        for (way, words) in signs::WAYS.iter().zip(&printed) {
            // the third only where the first two differ
            if own.len() == 2 && signs::plain(&own[0]) == signs::plain(&own[1]) {
                break;
            }
            let (sheet, at) = table.sentence(c, way, words);
            let read = recognize(engine, &bitmap(&open(&sheet.bmp())?, 1.0, 0)?)?;
            let mut inside: Vec<&Boxed> = read
                .lines
                .iter()
                .flatten()
                .filter(|b| (at.0..at.1).contains(&(b.x + b.w / 2.0)))
                .collect();
            inside.sort_by(|a, b| a.x.total_cmp(&b.x));
            own.push(inside.iter().map(|b| b.text.as_str()).collect());
        }
        Ok(own)
    };
    let agreed = |all: &[Vec<String>]| {
        let same = |r: &&Vec<String>| r.len() == 2 && !signs::plain(&r[0]).is_empty();
        100 * all.iter().filter(same).count() / all.len().max(1)
    };
    // a few cells from all over the table show whether it stands upright
    let few = table.cells.iter().step_by(table.cells.len() / 24 + 1);
    let few = agreed(&few.map(read).collect::<Result<Vec<_>>>()?);
    if few < 30 {
        let page = Page::default();
        return Ok(Some((Seen { page, picture }, few)));
    }
    let readings = table.cells.iter().map(read).collect::<Result<Vec<_>>>()?;
    let agreed = agreed(&readings);
    let mut page = Page::default();
    let groups = table.groups();
    let struck = table.struck(&groups);
    let settled = signs::settle(&table.cells, &groups, &readings);
    for ((c, (text, doubt)), struck) in table.cells.iter().zip(settled).zip(struck) {
        // an old shift must not pass for the one that counts
        let doubt = match struck {
            true if text.is_empty() => Some("線で消した記号かもしれません".into()),
            true => Some(format!("「{text}」は線で消した記号かもしれません")),
            false => doubt,
        };
        page.add_cell(text, doubt, c);
    }
    // the heading above and the notes below
    let (rest, _) = words(engine, &table.rest(&gray).bmp(), 0)?;
    let rest = page::compose(&rest.levelled().0, &Rules::default());
    if paste::reading_score(&rest.text()) > 0 {
        page.around(rest, table.place.y);
    }
    crate::settings::log(&format!(
        "table of signs: {} cells, {agreed}% agreed, {} ms",
        table.cells.len(),
        t0.elapsed().as_millis()
    ));
    Ok(Some((Seen { page, picture }, agreed)))
}

/// `words` in black on white, in a font of `size`.
fn printed(words: &str, size: f32) -> Result<Gray> {
    use windows::Win32::Foundation::{RECT, SIZE};
    use windows::Win32::Graphics::Gdi::*;
    let mut t: Vec<u16> = words.encode_utf16().collect();
    let size = size.round() as i32;
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            SHIFTJIS_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
            windows::core::w!("MS Gothic"),
        );
        let screen = CreateCompatibleDC(None);
        let old = SelectObject(screen, font.into());
        let mut wide = SIZE::default();
        let _ = GetTextExtentPoint32W(screen, &t, &mut wide);
        SelectObject(screen, old);
        let _ = DeleteDC(screen);
        let (w, h) = (wide.cx.max(1) + 12, 2 * size);
        let px = super::capture::Sheet::new(w, h).map(|mut sheet| {
            sheet.pixels().fill(255);
            let old = SelectObject(sheet.dc, font.into());
            SetBkMode(sheet.dc, TRANSPARENT);
            let mut rc = RECT {
                left: 6,
                top: 0,
                right: w,
                bottom: h,
            };
            DrawTextW(
                sheet.dc,
                &mut t,
                &mut rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(sheet.dc, old);
            sheet.pixels().to_vec()
        });
        let _ = DeleteObject(font.into());
        Ok(Picture {
            w: w as usize,
            h: h as usize,
            px: px?,
        }
        .gray())
    }
}

/// The page of the picture turned by `turn` quarters, clockwise, and that picture.
fn page(
    engine: &OcrEngine,
    read: Read,
    picture: Picture,
    fine: Option<&Reader>,
) -> Result<(Page, Picture)> {
    if !read.is_vertical() {
        return level(engine, &read, &picture, fine);
    }
    if let Some(p) = not_upright(engine, &read, &picture)? {
        return level(engine, &p, &picture, fine);
    }
    let gray = picture.gray();
    let flat = page::compose(&read, &page::rules(&gray));
    let Some(laid) = page::lay_down(&gray) else {
        return Ok((flat, picture));
    };
    let (mut read, sheet) = words(engine, &laid.page.bmp(), 0)?;
    if let Some((new, _)) = fine.and_then(|f| second(f, &read, &sheet)) {
        read = new;
    }
    let mut stood = laid.compose(&read);
    stood.by_neighbours();
    // the score does not see the order, which is what the laid page puts right
    let good = as_good(&stood.text(), &flat.text());
    Ok((if good { stood } else { flat }, picture))
}

/// A table that was taken for vertical writing, as its letters stand further apart than its
/// lines: read line by line, if that makes plainly more usual Japanese.
fn not_upright(engine: &OcrEngine, read: &Read, picture: &Picture) -> Result<Option<Read>> {
    // the letters themselves: a line stands upright here
    let h = read.word_height();
    if h < 4.0 {
        return Ok(None);
    }
    let clear = clear_print(picture, h);
    let rules = page::rules(&clear).closed(&clear, h);
    let limit = OcrEngine::MaxImageDimension()?;
    let k = paste::reading_scale(clear.w as u32, clear.h as u32, limit, Some(h));
    let Some(new) = lines_apart(engine, &clear, &rules, h, k)? else {
        return Ok(None);
    };
    let text = |r: &Read| page::compose(r, &rules).text();
    let used = page::stands_level(&text(&new), &text(read));
    crate::settings::log(&format!("vertical or a table, read as a table: {used}"));
    Ok(used.then_some(new))
}

/// Horizontal writing. Coloured bands, shadow and white print on a dark ground make the reader
/// leave out whole lines: where ink stands and nothing was read, it reads again.
/// A picture taken from the side is made straight first, and kept so if it reads as well.
fn level(
    engine: &OcrEngine,
    read: &Read,
    picture: &Picture,
    fine: Option<&Reader>,
) -> Result<(Page, Picture)> {
    let (mut read, angle) = read.levelled();
    let picture = picture.levelled(angle);
    if angle.abs() >= 0.05 {
        read.form = Arc::default(); // its lines stood in the picture as it was
    }
    let h = read.letter_height();
    let there = page::compose(&read, &Rules::default()).text();
    // the direction is settled: not `reads_well`, which a table of numbers and short words
    // fails; only where nothing at all reads as Japanese there is nothing to go by
    if h < 4.0 || paste::reading_score(&there) <= 0 {
        if fine.is_some() {
            return gaps(engine, read, picture, fine); // handwriting, perhaps
        }
        return Ok((page::compose(&read, &Rules::default()), picture));
    }
    let r = 8.max((1.1 * h) as usize);
    let flat = picture.gray().dark_on_light(r).flat(r);
    let shot = picture.gray().is_shot();
    if let Some(w) = warp::find(&flat, &read).filter(|_| !shot) {
        let straight = w.apply(&picture);
        let (again, _) = words(engine, &straight.gray().bmp(), 0)?;
        let again = again.levelled().0;
        let good = as_good(&page::compose(&again, &Rules::default()).text(), &there);
        crate::settings::log(&format!("picture made straight, used: {good}"));
        if good && !again.is_vertical() {
            return gaps(engine, again, straight, fine); // (a photo: it has no form)
        }
    }
    gaps(engine, read, picture, fine)
}

/// Colour, shadow and white print made black on white: lines and gaps are found there.
fn clear_print(p: &Picture, h: f32) -> Gray {
    let r = 8.max((1.1 * h) as usize);
    p.gray().dark_on_light(r).flat(r).evened(r)
}

/// A photo is read once more at this share of its size.
const SMALLER: f32 = 0.6;

/// The reading of the finer reader (and its other one), unless it is worse than what Windows read.
fn second(fine: &Reader, read: &Read, picture: &Picture) -> Option<(Read, Read)> {
    let t = std::time::Instant::now();
    let print = Some(read.letter_height());
    let new = fine.read(picture, print);
    let ms = t.elapsed().as_millis();
    let new = match new {
        Ok(n) => n,
        Err(e) => {
            crate::settings::log(&format!("second reader: {e}"));
            return None;
        }
    };
    let text = |r: &Read| page::compose(r, &Rules::default()).text();
    // A photo of a screen has stripes that tear its lines: smaller they are gone. (Not for a
    // picture of the screen itself: its letters are as fine as they can be.)
    let photo = picture.w.max(picture.h) >= 2000 && !picture.gray().is_shot();
    let small = photo.then(|| {
        let size = |v: usize| (v as f32 * SMALLER) as usize;
        let print = print.map(|h| h * SMALLER);
        fine.read(&picture.shrunk(size(picture.w), size(picture.h)), print)
    });
    let new = match small {
        Some(Ok(s)) => {
            let s = (s.0.shrunk(SMALLER), s.1.shrunk(SMALLER));
            let (a, b) = (text(&s.0), text(&new.0));
            let score = paste::reading_score;
            let better = score(&a) > score(&b) && 10 * digits(&a) >= 9 * digits(&b);
            crate::settings::log(&format!("photo read smaller, used: {better}"));
            if better {
                s
            } else {
                new
            }
        }
        _ => new,
    };
    let used = as_good(&text(&new.0), &text(read));
    crate::settings::log(&format!("second reader: {ms} ms, used: {used}"));
    used.then_some(new)
}

/// `read` stands level in `picture`: what the reader left out there is read again.
fn gaps(
    engine: &OcrEngine,
    mut read: Read,
    picture: Picture,
    fine: Option<&Reader>,
) -> Result<(Page, Picture)> {
    let form = read.form.clone();
    // what the writer crossed out is paper to all that follows; the user sees the whole picture
    let taken = struck::find(&picture, &read);
    let shown = picture;
    let picture;
    (picture, read) = struck::without(&shown, &read, &taken);
    if !taken.is_empty() {
        let sure = taken.iter().filter(|s| s.sure).count();
        crate::settings::log(&format!("crossed out: {sure} of {} surely", taken.len()));
    }
    let mut other = None;
    if let Some((new, leaning)) = fine.and_then(|f| second(f, &read, &picture)) {
        other = Some((std::mem::replace(&mut read, new), leaning));
    }
    let h = read.level_height();
    let clear = clear_print(&picture, h);
    // the lines of a notebook run through the letters: without them it reads better
    let bare = warp::without_lines(&clear, read.word_height());
    if let Some(sheet) = warp::slanted_lines(&bare, &read) {
        let again = words(engine, &sheet.page.bmp(), 0)?.0.levelled().0;
        let score = paste::reading_score;
        sheet.put_back(&mut read, &again, |new, old| {
            score(new) > score(old) && digits(new) >= digits(old)
        });
    }
    let (rules, tables) = page::grids(&clear, &picture, h);
    if !tables.is_empty() {
        crate::settings::log(&format!("tables in parts of the picture: {}", tables.len()));
    }
    // one table through the whole picture, or those in its parts
    let grids: Vec<&Rules> = match tables.is_empty() {
        true => vec![&rules],
        false => tables.iter().collect(),
    };
    let gray = picture.gray();
    let compose = |read: &Read| {
        let mut read = read.clone();
        read.cut_at_edges(&gray);
        read.form = form.clone();
        let mut p = page::compose_form(&read, &rules, &tables);
        if let Some((windows, leaning)) = &other {
            p.compare(leaning, true);
            p.compare(windows, false);
        }
        p.by_neighbours();
        p
    };
    let limit = OcrEngine::MaxImageDimension()?;
    let k = paste::reading_scale(clear.w as u32, clear.h as u32, limit, Some(h));
    // what is read once more only adds: where it fails, the first reading stands
    let ruled = match without_rules(engine, &clear, &grids, h, k) {
        Ok(r) => r.map(|r| compose(&r)),
        Err(e) => {
            crate::settings::log(&format!("table not read without its rules: {e}"));
            None
        }
    };
    let finish = |page: &mut Page| {
        if let Some(other) = &ruled {
            let n: usize = grids.iter().map(|r| page.better_cells(other, r)).sum();
            crate::settings::log(&format!("table read without its rules: {n} cells taken"));
        }
        for rules in &grids {
            match lines_apart(engine, &clear, rules, h, k) {
                Ok(Some(r)) => {
                    let n = page.better_cells(&compose(&r), rules);
                    crate::settings::log(&format!("table read line by line: {n} cells taken"));
                }
                Ok(None) => {}
                Err(e) => crate::settings::log(&format!("table not read line by line: {e}")),
            }
        }
        if let Err(e) = as_numbers(&picture.gray(), page) {
            crate::settings::log(&format!("numbers not read again: {e}"));
        }
        page.marks();
        page.same_names();
        page.cut_off(&gray);
    };
    let mut page = compose(&read);
    let gaps = page::unread(&clear, &read);
    if gaps.is_empty() {
        finish(&mut page);
        page.add_unread(page::unread(&clear, &page.shown(&read)));
        struck::mark(&mut page, taken);
        return Ok((page, shown));
    }
    let again = recognize(engine, &bitmap(&open(&bare.bmp())?, k, 0)?)?.shrunk(k as f32);
    read.fill(&gaps, again.levelled().0);
    let mut page = compose(&read);
    finish(&mut page);
    let left = page::unread(&clear, &page.shown(&read));
    crate::settings::log(&format!(
        "picture: {} gaps, {} left",
        gaps.len(),
        left.len()
    ));
    page.add_unread(left);
    struck::mark(&mut page, taken);
    Ok((page, shown))
}

/// A table with ruled lines, read once more with the lines made paper (`page::without_rules`),
/// at the size small print reads best (`k`). None where there is no table.
fn without_rules(
    engine: &OcrEngine,
    clear: &Gray,
    grids: &[&Rules],
    h: f32,
    k: f64,
) -> Result<Option<Read>> {
    let mut bare = None;
    for r in grids.iter().filter(|r| r.is_grid()) {
        bare = Some(page::without_rules(bare.as_ref().unwrap_or(clear), r, h));
    }
    let Some(bare) = bare else { return Ok(None) };
    let again = recognize(engine, &bitmap(&open(&bare.bmp())?, k, 0)?)?.shrunk(k as f32);
    Ok(Some(again.levelled().0))
}

/// The same with its lines of print laid far apart (`page::Apart`).
fn lines_apart(
    engine: &OcrEngine,
    clear: &Gray,
    rules: &Rules,
    h: f32,
    k: f64,
) -> Result<Option<Read>> {
    let bare = page::without_rules(clear, rules, h);
    let Some(sheet) = page::Apart::new(&bare, rules, h) else {
        return Ok(None);
    };
    // the sheet can be longer than the picture
    let limit = OcrEngine::MaxImageDimension()? as f64;
    let k = k.min(limit / sheet.page.w.max(sheet.page.h) as f64);
    let read = recognize(engine, &bitmap(&open(&sheet.page.bmp())?, k, 0)?)?.shrunk(k as f32);
    Ok(Some(sheet.back(read.levelled().0, clear)))
}

/// Cells that are a time or a number with a letter among the digits (1 1 :圓, 圓4417): the
/// Japanese reader takes the 0 of a pixel font for a kanji. Read again by itself by the
/// reader for English, three times as large with paper around it, and put in only where
/// the digits fit what was read (`page::as_number`). It stays marked for the user to look
/// at: a number is never put right without a word. Nothing where Windows has no such reader.
fn as_numbers(gray: &Gray, page: &mut Page) -> Result<()> {
    let todo: Vec<usize> = (0..page.frames.len())
        .filter(|&i| page::misread_number(&page.frames[i].text))
        .collect();
    let some = |f: &page::Frame| !crate::amount::unsure(&f.text).is_empty();
    if todo.is_empty() && !page.frames.iter().any(some) {
        return Ok(());
    }
    let en = HSTRING::from("en-US");
    let engine = Language::CreateLanguage(&en)
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
        .ok();
    for f in &mut page.frames {
        amounts(engine.as_ref(), gray, f)?;
    }
    let Some(engine) = engine else {
        return Ok(());
    };
    for i in todo {
        let f = &mut page.frames[i];
        let p = &f.place;
        let around = Boxed {
            text: String::new(),
            x: p.x - 2.0,
            y: p.y - 2.0,
            w: p.w + 4.0,
            h: p.h + 4.0,
        };
        let cut = gray.cut(&around, 16);
        let read = recognize(&engine, &bitmap(&open(&cut.bmp())?, 3.0, 0)?)?;
        let words: String = read
            .lines
            .iter()
            .flatten()
            .map(|b| b.text.as_str())
            .collect();
        if let Some(t) = page::as_number(&words, &f.text) {
            crate::settings::log("a number read again by the reader for English");
            f.doubt = match page::zeros_put_back(&t, &f.text) {
                true => Vec::new(), // both read the same digits, and only 0 fits the rest
                false => vec![format!("{t}か{}", f.text.trim())],
            };
            f.text = t;
        }
    }
    Ok(())
}

/// The amounts inside a sentence whose zeros were read as letters (水分1圓cc), each cut out and
/// read by the reader for English (not every Windows has it). What does not fit the digits that
/// were read goes by the shape of its zeros, or stays as it is.
fn amounts(engine: Option<&OcrEngine>, gray: &Gray, f: &mut page::Frame) -> Result<()> {
    for part in f.parts.clone() {
        let letters: Vec<char> = part.text.chars().collect();
        for (from, to) in crate::amount::unsure(&part.text) {
            let was: String = letters[from..to].iter().collect();
            let (a, b) = crate::amount::place(&part.text, from, to);
            let around = Boxed {
                text: String::new(),
                x: part.x + part.w * a - 0.1 * part.h,
                y: part.y - 1.0,
                w: part.w * (b - a) + 0.2 * part.h,
                h: part.h + 2.0,
            };
            let cut = gray.cut(&around, 16);
            let words: String = match engine {
                Some(e) => {
                    let read = recognize(e, &bitmap(&open(&cut.bmp())?, 3.0, 0)?)?;
                    let words = read.lines.iter().flatten();
                    words.map(|b| b.text.as_str()).collect()
                }
                None => String::new(),
            };
            let new = page::as_number(&words, &was);
            crate::settings::log(&format!("an amount read again: {}", new.is_some()));
            let new = new.filter(|t| t.chars().any(|c| c != '0'));
            if let Some(t) = new.or_else(|| crate::amount::by_shape(&was)) {
                if let Some(new) = crate::amount::put(&f.text, &was, &t) {
                    f.text = new;
                    f.doubt.push(format!("{t}か{was}"));
                }
            }
        }
    }
    Ok(())
}

/// `t` was meant to read better than `than`, and did not come out worse: the score only
/// tells Japanese from nonsense, not a small misreading.
fn as_good(t: &str, than: &str) -> bool {
    5 * paste::reading_score(t) >= 4 * paste::reading_score(than)
        && 10 * digits(t) >= 9 * digits(than)
}

/// Numbers go first: doses, times and temperatures must not get lost in a second reading.
fn digits(t: &str) -> usize {
    t.chars().filter(char::is_ascii_digit).count()
}

fn open(bytes: &[u8]) -> Result<BitmapDecoder> {
    let stream = InMemoryRandomAccessStream::new()?;
    let w = DataWriter::CreateDataWriter(&stream)?;
    w.WriteBytes(bytes)?;
    w.StoreAsync()?.join()?;
    w.FlushAsync()?.join()?;
    w.DetachStream()?;
    stream.Seek(0)?;
    BitmapDecoder::CreateAsync(&stream)?.join()
}

/// The words of the picture as it is; small print once more at twice the size
/// and evened out. With the picture in the same measure.
fn words(engine: &OcrEngine, bytes: &[u8], turn: i32) -> Result<(Read, Picture)> {
    let dec = open(bytes)?;
    let (cx, cy) = (dec.PixelWidth()?, dec.PixelHeight()?);
    let limit = OcrEngine::MaxImageDimension()?;
    let plain = paste::reading_scale(cx, cy, limit, None);
    let bmp = bitmap(&dec, plain, turn)?;
    let mut read = recognize(engine, &bmp)?;
    let large = paste::reading_scale(cx, cy, limit, Some(read.letter_height()));
    if large > plain {
        let k = (large / plain) as f32;
        let even = picture(&bitmap(&dec, large, turn)?)?
            .gray()
            .evened((1.1 * k * read.letter_height()) as usize);
        let even = bitmap(&open(&even.bmp())?, 1.0, 0)?;
        let again = recognize(engine, &even)?.shrunk(k);
        let text = |r: &Read| page::compose(r, &Rules::default()).text();
        if as_good(&text(&again), &text(&read)) {
            read = again;
        }
    }
    Ok((read, picture(&bmp)?))
}

fn bitmap(dec: &BitmapDecoder, scale: f64, turn: i32) -> Result<SoftwareBitmap> {
    let t = BitmapTransform::new()?;
    let s = |v: u32| ((v as f64 * scale) as u32).max(1);
    t.SetScaledWidth(s(dec.PixelWidth()?))?;
    t.SetScaledHeight(s(dec.PixelHeight()?))?;
    t.SetRotation(BitmapRotation(turn))?;
    t.SetInterpolationMode(if scale > 1.0 {
        BitmapInterpolationMode::Cubic
    } else {
        BitmapInterpolationMode::Fant
    })?;
    // A copied window often carries an empty alpha channel: it is not looked at.
    dec.GetSoftwareBitmapTransformedAsync(
        BitmapPixelFormat::Bgra8,
        BitmapAlphaMode::Ignore,
        &t,
        ExifOrientationMode::RespectExifOrientation,
        ColorManagementMode::DoNotColorManage,
    )?
    .join()
}

fn recognize(engine: &OcrEngine, bmp: &SoftwareBitmap) -> Result<Read> {
    let r = engine.RecognizeAsync(bmp)?.join()?;
    let mut lines = Vec::new();
    for l in r.Lines()? {
        let mut words = Vec::new();
        for w in l.Words()? {
            let r = w.BoundingRect()?;
            words.push(Boxed {
                text: w.Text()?.to_string_lossy(),
                x: r.X,
                y: r.Y,
                w: r.Width,
                h: r.Height,
            });
        }
        lines.push(words);
    }
    Ok(Read {
        lines,
        // no angle: nothing was read
        angle: r.TextAngle().and_then(|a| a.Value()).unwrap_or(0.0) as f32,
        w: bmp.PixelWidth()? as f32,
        h: bmp.PixelHeight()? as f32,
        ..Default::default()
    })
}

fn picture(bmp: &SoftwareBitmap) -> Result<Picture> {
    let (w, h) = (bmp.PixelWidth()? as usize, bmp.PixelHeight()? as usize);
    let buf = Buffer::Create((4 * w * h) as u32)?;
    bmp.CopyToBuffer(&buf)?;
    let mut px = vec![0u8; buf.Length()? as usize];
    DataReader::FromBuffer(&buf)?.ReadBytes(&mut px)?;
    Ok(Picture { w, h, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With MAGI_PPOCR (a folder with its files) everything is read by both readers.
    fn fine() -> Option<Reader> {
        let dir = std::env::var("MAGI_PPOCR").ok()?;
        Some(Reader::load(std::path::Path::new(&dir)).unwrap())
    }

    /// The pictures of tests/pictures.py: turned, tilted, turned by EXIF only, like a photo.
    #[test]
    #[ignore = "needs Windows with the Japanese reader"]
    fn directions() {
        let (mut n, mut bad, mut slowest) = (0, 0, 0);
        for f in std::fs::read_dir(std::env::var("MAGI_PICTURES").unwrap()).unwrap() {
            let f = f.unwrap().path();
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            let want = match name.split('_').next().unwrap() {
                "care" => "血圧は140/90でした",
                "sign" => "土足厳禁\n関係者以外立入禁止",
                "list" => "\n・タオル2枚\n",
                "kana" => "にすわ",
                _ => "お知らせください。明日の朝食は7時30分からです",
            };
            let t0 = std::time::Instant::now();
            let t = read(&std::fs::read(&f).unwrap(), fine().as_ref()).map(|p| p.page.text());
            slowest = slowest.max(t0.elapsed().as_millis());
            n += 1;
            if !t.as_ref().is_ok_and(|t| t.contains(want)) {
                bad += 1;
                println!("BAD {name} {t:?}");
            }
        }
        println!("DIR {n} pictures, {bad} wrong, slowest {slowest} ms");
        assert!(n > 0 && bad == 0);
    }

    /// The pictures of tests/layouts.py: tables, columns, a screen, vertical writing.
    #[test]
    #[ignore = "needs Windows with the Japanese reader"]
    fn layouts() {
        let (mut n, mut bad) = (0, 0);
        let fine = fine();
        for f in std::fs::read_dir(std::env::var("MAGI_LAYOUTS").unwrap()).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_none_or(|e| e != "txt") {
                continue;
            }
            let want = std::fs::read_to_string(&f).unwrap();
            let (least, want) = want.split_once('\n').unwrap();
            let t0 = std::time::Instant::now();
            let p = read(
                &std::fs::read(f.with_extension("png")).unwrap(),
                fine.as_ref(),
            );
            let p = p.map(|s| s.page).unwrap_or_default();
            let share = page::share_right(&p.text(), want);
            n += 1;
            bad += (share < least.trim().parse().unwrap()) as u32;
            // frames that have to be there, each by itself, and how many of them at least
            if let Ok(must) = std::fs::read_to_string(f.with_extension("must")) {
                let (least, must) = must.split_once('\n').unwrap();
                let bare = |t: &str| t.replace(char::is_whitespace, "").replace('?', "？");
                let own: Vec<String> = p.frames.iter().map(|f| bare(&f.text)).collect();
                let lost: Vec<&str> = must.lines().filter(|m| !own.contains(&bare(m))).collect();
                // the reader of Windows alone is only shown: small print is not its strength
                let few = must.lines().count() - lost.len() < least.trim().parse().unwrap();
                bad += (few && fine.is_some()) as u32;
                println!(
                    "MUST {} without {lost:?}",
                    f.file_stem().unwrap().to_string_lossy()
                );
            }
            println!(
                "PAGE {} {share}% (at least {}%) {} ms {:?} doubts {:?} unread {}",
                f.file_stem().unwrap().to_string_lossy(),
                least.trim(),
                t0.elapsed().as_millis(),
                p.text(),
                p.doubts(),
                p.unread()
            );
        }
        assert!(n > 0 && bad == 0);
    }

    /// On a real Windows with the Japanese reader (.github/workflows/app-windows.yml):
    /// a picture file and the clipboard's picture (put there by the workflow).
    #[test]
    #[ignore = "needs Windows with the Japanese reader and a prepared clipboard"]
    fn japanese_picture() {
        let file = std::env::var("MAGI_PICTURE").expect("MAGI_PICTURE");
        let from_file = read(&std::fs::read(file).unwrap(), fine().as_ref());
        println!("FILE {from_file:?}");
        let from_clip = match crate::ui::get_clip(Default::default()) {
            crate::ui::Clip::Picture(b) => read(&b, fine().as_ref()),
            crate::ui::Clip::Text(t) => Err(format!("text on the clipboard: {t}")),
            crate::ui::Clip::Unusable(e) => Err(e.into()),
        };
        println!("CLIP {from_clip:?}");
        for t in [from_file, from_clip] {
            let t = t.unwrap().page.text();
            assert!(
                t.contains("薬") && t.contains("140") && t.contains('\n'),
                "{t}"
            );
        }
    }
}
