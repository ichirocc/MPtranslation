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
    let lines = lines(&engine, bytes, 0).map_err(|e| {
        crate::settings::log(&format!("picture not read: {e}"));
        "画像を読めませんでした".to_string()
    })?;
    let t = paste::text_of(&lines);
    if paste::has_japanese(&t) {
        Ok(t)
    } else {
        Err("画像に日本語の文字が見つかりませんでした".into())
    }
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

    /// What the reader makes of each picture in each direction (to measure).
    #[test]
    #[ignore = "needs Windows with the Japanese reader"]
    fn directions() {
        let engine =
            OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&"ja".into()).unwrap())
                .unwrap();
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("MAGI_PICTURES").unwrap())
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        files.sort();
        for f in files {
            let bytes = std::fs::read(&f).unwrap();
            print!("DIR {}", f.file_name().unwrap().to_string_lossy());
            for turn in 0..4 {
                let t0 = std::time::Instant::now();
                let r = lines(&engine, &bytes, turn);
                let ms = t0.elapsed().as_millis();
                match r {
                    Ok(l) => print!("\t{ms}:{}", paste::text_of(&l).replace('\n', "|")),
                    Err(e) => print!("\t{ms}:ERR {e}"),
                }
            }
            println!();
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
            let t = t.unwrap();
            assert!(
                t.contains("薬") && t.contains("140") && t.contains('\n'),
                "{t}"
            );
        }
    }
}
