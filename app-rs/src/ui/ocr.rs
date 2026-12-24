//! The Japanese text of a picture, read by the reader built into Windows (Windows.Media.Ocr):
//! on this computer, without a network.
use crate::paste::{self, Boxed};
use windows::core::{Result, HSTRING};
use windows::Globalization::Language;
use windows::Graphics::Imaging::*;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

pub const NO_READER: &str =
    "日本語の画像を読む機能が Windows にありません（設定 → 時刻と言語 → 言語と地域 で日本語を追加してください）";

/// The text of the picture file `bytes` (png, jpg, bmp ...). Blocking: off the UI thread.
/// The error is the line for the user.
pub fn read(bytes: &[u8]) -> std::result::Result<String, String> {
    let ja = HSTRING::from("ja");
    let engine = Language::CreateLanguage(&ja)
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
        .map_err(|_| NO_READER.to_string())?;
    let t = upright(&engine, bytes).map_err(|e| {
        crate::settings::log(&format!("picture not read: {e}"));
        "画像を読めませんでした".to_string()
    })?;
    if paste::has_japanese(&t) {
        Ok(t)
    } else {
        Err("画像に日本語の文字が見つかりませんでした".into())
    }
}

/// The text in the direction that reads best. The turn a phone writes into a photo and a
/// tilt are put right by Windows itself; a sheet that lay sideways or upside down, or a
/// photo that lost that note on its way, is read in the four directions.
fn upright(engine: &OcrEngine, bytes: &[u8]) -> Result<String> {
    let mut texts = vec![paste::text_of(&lines(engine, bytes, 0)?)];
    if !paste::reads_well(&texts[0]) {
        for turn in 1..4 {
            // one direction that fails does not take away the others
            let l = lines(engine, bytes, turn).unwrap_or_default();
            texts.push(paste::text_of(&l));
        }
    }
    let i = paste::best_direction(&texts);
    crate::settings::log(&format!("picture read, turned {} degrees", i * 90));
    Ok(texts.swap_remove(i))
}

/// The lines of the picture turned by `turn` quarters, clockwise.
fn lines(engine: &OcrEngine, bytes: &[u8], turn: i32) -> Result<Vec<Boxed>> {
    let stream = InMemoryRandomAccessStream::new()?;
    let w = DataWriter::CreateDataWriter(&stream)?;
    w.WriteBytes(bytes)?;
    w.StoreAsync()?.join()?;
    w.FlushAsync()?.join()?;
    w.DetachStream()?;
    stream.Seek(0)?;
    let dec = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let (cx, cy) = paste::reading_size(
        dec.PixelWidth()?,
        dec.PixelHeight()?,
        OcrEngine::MaxImageDimension()?,
    );
    let t = BitmapTransform::new()?;
    t.SetScaledWidth(cx)?;
    t.SetScaledHeight(cy)?;
    t.SetRotation(BitmapRotation(turn))?;
    t.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    // A copied window often carries an empty alpha channel: it is not looked at.
    let bmp = dec
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &t,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let mut out = Vec::new();
    for l in engine.RecognizeAsync(&bmp)?.join()?.Lines()? {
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
        out.extend(paste::line_of(&words));
    }
    Ok(out)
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
            let t = read(&std::fs::read(&f).unwrap());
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
            let t = t.unwrap();
            assert!(
                t.contains("薬") && t.contains("140") && t.contains('\n'),
                "{t}"
            );
        }
    }
}
