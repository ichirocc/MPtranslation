//! Trial only: every picture of a folder read by the Japanese reader built into Windows,
//! as it is (no scaling), with the place of each word. One JSON line per picture.
//! cargo run --release --example ocr_dump -- <folder>
#[cfg(windows)]
fn main() {
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::*;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    let dir = std::env::args().nth(1).expect("folder");
    let engine =
        OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(std::env::var("MAGI_LANG").unwrap_or("ja".into()))).unwrap())
            .unwrap();
    eprintln!("max {}", OcrEngine::MaxImageDimension().unwrap());
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    files.sort();
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        let t0 = std::time::Instant::now();
        let read = || -> windows::core::Result<serde_json::Value> {
            let stream = InMemoryRandomAccessStream::new()?;
            let w = DataWriter::CreateDataWriter(&stream)?;
            w.WriteBytes(&bytes)?;
            w.StoreAsync()?.join()?;
            w.FlushAsync()?.join()?;
            w.DetachStream()?;
            stream.Seek(0)?;
            let dec = BitmapDecoder::CreateAsync(&stream)?.join()?;
            let bmp = dec
                .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)?
                .join()?;
            let r = engine.RecognizeAsync(&bmp)?.join()?;
            let angle = r.TextAngle().ok().and_then(|a| a.Value().ok());
            let mut lines = Vec::new();
            for l in r.Lines()? {
                let mut words = Vec::new();
                for w in l.Words()? {
                    let b = w.BoundingRect()?;
                    words.push(serde_json::json!([
                        w.Text()?.to_string_lossy(),
                        b.X,
                        b.Y,
                        b.Width,
                        b.Height
                    ]));
                }
                lines
                    .push(serde_json::json!({"text": l.Text()?.to_string_lossy(), "words": words}));
            }
            Ok(serde_json::json!({"angle": angle, "lines": lines}))
        };
        let v = match read() {
            Ok(v) => v,
            Err(e) => serde_json::json!({"error": e.to_string()}),
        };
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        println!(
            "{}",
            serde_json::json!({"file": name, "ms": t0.elapsed().as_millis() as u64, "result": v})
        );
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
