//! The Japanese text of a picture, read by the reader built into Windows (Windows.Media.Ocr):
//! on this computer, without a network.
use crate::page::{self, Gray, Page, Read, Rules};
use crate::paste::{self, Boxed};
use windows::core::{Result, HSTRING};
use windows::Globalization::Language;
use windows::Graphics::Imaging::*;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{Buffer, DataReader, DataWriter, InMemoryRandomAccessStream};

pub const NO_READER: &str =
    "日本語の画像を読む機能が Windows にありません（設定 → 時刻と言語 → 言語と地域 で日本語を追加してください）";

/// The text of the picture file `bytes` (png, jpg, bmp ...) with its layout. Blocking: off
/// the UI thread. The error is the line for the user.
pub fn read(bytes: &[u8]) -> std::result::Result<Page, String> {
    let ja = HSTRING::from("ja");
    let engine = Language::CreateLanguage(&ja)
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
        .map_err(|_| NO_READER.to_string())?;
    let p = upright(&engine, bytes).map_err(|e| {
        crate::settings::log(&format!("picture not read: {e}"));
        "画像を読めませんでした".to_string()
    })?;
    if paste::has_japanese(&p.text()) {
        Ok(p)
    } else {
        Err("画像に日本語の文字が見つかりませんでした".into())
    }
}

/// The page in the direction that reads best. The turn a phone writes into a photo and a
/// tilt are put right by Windows itself; a sheet that lay sideways or upside down, or a
/// photo that lost that note on its way, is read in the four directions.
fn upright(engine: &OcrEngine, bytes: &[u8]) -> Result<Page> {
    let mut pages = vec![page(engine, bytes, 0)?];
    let mut texts = vec![pages[0].text()];
    if !paste::reads_well(&texts[0]) {
        for turn in 1..4 {
            // one direction that fails does not take away the others
            let p = page(engine, bytes, turn).unwrap_or_default();
            texts.push(p.text());
            pages.push(p);
        }
    }
    let i = paste::best_direction(&texts);
    crate::settings::log(&format!("picture read, turned {} degrees", i * 90));
    Ok(pages.swap_remove(i))
}

/// The page of the picture turned by `turn` quarters, clockwise.
fn page(engine: &OcrEngine, bytes: &[u8], turn: i32) -> Result<Page> {
    let (read, picture) = words(engine, bytes, turn)?;
    let flat = page::compose(&read, &page::rules(&picture));
    if !read.is_vertical() {
        return Ok(flat);
    }
    let Some(laid) = page::lay_down(&picture) else {
        return Ok(flat);
    };
    let (read, _) = words(engine, &laid.page.bmp(), 0)?;
    let stood = laid.compose(&read);
    // the score does not see the order, which is what the laid page puts right
    let fine = as_good(&stood.text(), &flat.text());
    Ok(if fine { stood } else { flat })
}

/// `t` was meant to read better than `than`, and did not come out worse: the score only
/// tells Japanese from nonsense, not a small misreading.
fn as_good(t: &str, than: &str) -> bool {
    5 * paste::reading_score(t) >= 4 * paste::reading_score(than)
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
/// and evened out. With the picture in grey, in the same measure.
fn words(engine: &OcrEngine, bytes: &[u8], turn: i32) -> Result<(Read, Gray)> {
    let dec = open(bytes)?;
    let (cx, cy) = (dec.PixelWidth()?, dec.PixelHeight()?);
    let limit = OcrEngine::MaxImageDimension()?;
    let plain = paste::reading_scale(cx, cy, limit, None);
    let bmp = bitmap(&dec, plain, turn)?;
    let mut read = recognize(engine, &bmp)?;
    let large = paste::reading_scale(cx, cy, limit, Some(read.letter_height()));
    if large > plain {
        let k = (large / plain) as f32;
        let even =
            gray(&bitmap(&dec, large, turn)?)?.evened((1.1 * k * read.letter_height()) as usize);
        let even = bitmap(&open(&even.bmp())?, 1.0, 0)?;
        let again = recognize(engine, &even)?.shrunk(k);
        let text = |r: &Read| page::compose(r, &Rules::default()).text();
        if as_good(&text(&again), &text(&read)) {
            read = again;
        }
    }
    Ok((read, gray(&bmp)?))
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
    })
}

fn gray(bmp: &SoftwareBitmap) -> Result<Gray> {
    let (w, h) = (bmp.PixelWidth()? as usize, bmp.PixelHeight()? as usize);
    let buf = Buffer::Create((4 * w * h) as u32)?;
    bmp.CopyToBuffer(&buf)?;
    let mut px = vec![0u8; buf.Length()? as usize];
    DataReader::FromBuffer(&buf)?.ReadBytes(&mut px)?;
    let luma = |p: &[u8]| ((p[0] as u32 * 29 + p[1] as u32 * 150 + p[2] as u32 * 77) >> 8) as u8;
    Ok(Gray {
        w,
        h,
        px: px.chunks_exact(4).map(luma).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let t = read(&std::fs::read(&f).unwrap()).map(|p| p.text());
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
        for f in std::fs::read_dir(std::env::var("MAGI_LAYOUTS").unwrap()).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_none_or(|e| e != "txt") {
                continue;
            }
            let want = std::fs::read_to_string(&f).unwrap();
            let (least, want) = want.split_once('\n').unwrap();
            let t0 = std::time::Instant::now();
            let p = read(&std::fs::read(f.with_extension("png")).unwrap()).unwrap_or_default();
            let share = page::share_right(&p.text(), want);
            n += 1;
            bad += (share < least.trim().parse().unwrap()) as u32;
            println!(
                "PAGE {} {share}% (at least {}%) {} ms {:?} doubts {:?}",
                f.file_stem().unwrap().to_string_lossy(),
                least.trim(),
                t0.elapsed().as_millis(),
                p.text(),
                p.doubts()
            );
        }
        assert!(n > 0 && bad == 0);
    }

    #[test]
    #[ignore]
    fn variants() {
        let engine = OcrEngine::TryCreateFromLanguage(
            &Language::CreateLanguage(&HSTRING::from("ja")).unwrap(),
        )
        .unwrap();
        for f in std::fs::read_dir(std::env::var("MAGI_VARIANTS").unwrap()).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_none_or(|e| e != "txt") {
                continue;
            }
            let want = std::fs::read_to_string(&f).unwrap();
            let bytes = std::fs::read(f.with_extension("png")).unwrap();
            let dec = open(&bytes).unwrap();
            let read = |k: f64, print: f32| {
                let bmp = bitmap(&dec, k, 0).unwrap();
                if k == 1.0 {
                    return recognize(&engine, &bmp).unwrap();
                }
                let even = gray(&bmp)
                    .unwrap()
                    .evened((1.1 * k as f32 * print) as usize);
                recognize(
                    &engine,
                    &bitmap(&open(&even.bmp()).unwrap(), 1.0, 0).unwrap(),
                )
                .unwrap()
            };
            let print = read(1.0, 0.0).letter_height();
            let rel = 26.0 / print.max(6.5) as f64;
            let mut line = format!(
                "VAR {} print {print:.1}",
                f.file_stem().unwrap().to_string_lossy()
            );
            for (how, k) in [
                ("1", 1.0),
                ("1.5", 1.5),
                ("2", 2.0),
                ("3", 3.0),
                ("4", 4.0),
                ("to20", rel * 20.0 / 26.0),
                ("to26", rel),
                ("to32", rel * 32.0 / 26.0),
                ("to40", rel * 40.0 / 26.0),
            ] {
                let t = page::compose(&read(k, print), &Rules::default()).text();
                let share = page::share_right(&t, want.split_once('\n').unwrap().1);
                line += &format!(" {how}:{share}");
            }
            println!("{line}");
        }
    }

    /// On a real Windows with the Japanese reader (.github/workflows/app-windows.yml):
    /// a picture file and the clipboard's picture (put there by the workflow).
    #[test]
    #[ignore = "needs Windows with the Japanese reader and a prepared clipboard"]
    fn japanese_picture() {
        let file = std::env::var("MAGI_PICTURE").expect("MAGI_PICTURE");
        let from_file = read(&std::fs::read(file).unwrap());
        println!("FILE {from_file:?}");
        let from_clip = match crate::ui::get_clip(Default::default()) {
            crate::ui::Clip::Picture(b) => read(&b),
            crate::ui::Clip::Text(t) => Err(format!("text on the clipboard: {t}")),
            crate::ui::Clip::Unusable(e) => Err(e.into()),
        };
        println!("CLIP {from_clip:?}");
        for t in [from_file, from_clip] {
            let t = t.unwrap().text();
            assert!(
                t.contains("薬") && t.contains("140") && t.contains('\n'),
                "{t}"
            );
        }
    }
}
