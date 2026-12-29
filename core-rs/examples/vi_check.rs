//! Runs VietASR (nn/zipformer.rs) on 16 kHz mono 16-bit WAV files (developer check).
//! Usage: vi_check DIR LIST [FEATS_OUT]
//! DIR: the published archive (VietASR_v4.zip), or a folder that
//! holds encoder-epoch-12-avg-8.int8.onnx, decoder-..., joiner-..., tokens.txt;
//! LIST lines: WAV paths (relative to the list's folder's parent when not found).
//! Prints: WAV TAB MS TAB SECONDS TAB TEXT TAB N_TOKENS TAB AVG_LOGPROB.
//! FEATS_OUT: writes the first clip's features ([frames][80] f32). MAGI_THREADS: threads (default 4).
use magi_core::nn::qgemm;
use magi_core::team::Team;
use magi_core::vietnamese::{Files, Vietnamese};

fn read_wav(p: &str) -> Vec<f32> {
    let b = std::fs::read(p).unwrap_or_default();
    if b.len() < 44 {
        return Vec::new();
    }
    b[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = &a[1];
    let threads = std::env::var("MAGI_THREADS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);
    let team = Team::new(threads, "vi").expect("team");
    let t0 = std::time::Instant::now();
    let v = if d.ends_with(".zip") {
        Vietnamese::open(d, &team, qgemm::kernel())
    } else {
        let p = |n: &str| format!("{d}/{n}");
        let files = Files {
            encoder: &p("encoder-epoch-12-avg-8.int8.onnx"),
            decoder: &p("decoder-epoch-12-avg-8.int8.onnx"),
            joiner: &p("joiner-epoch-12-avg-8.int8.onnx"),
            tokens: &p("tokens.txt"),
        };
        Vietnamese::load(&files, &team, qgemm::kernel())
    }
    .expect("load");
    eprintln!(
        "load {} ms, kernel {:?}",
        t0.elapsed().as_millis(),
        qgemm::kernel()
    );
    let base = std::path::Path::new(&a[2]).parent().unwrap().to_path_buf();
    let mut total = 0u128;
    for (n, line) in std::fs::read_to_string(&a[2]).unwrap().lines().enumerate() {
        let path = if std::path::Path::new(line).is_file() {
            line.to_string()
        } else {
            base.join(line).to_string_lossy().into_owned()
        };
        let pcm = read_wav(&path);
        if n == 0 {
            if let Some(out) = a.get(3) {
                let (f, _) = v.fbank.features(&team, &pcm);
                let b: Vec<u8> = f.iter().flat_map(|x| x.to_le_bytes()).collect();
                std::fs::write(out, b).unwrap();
            }
        }
        let t1 = std::time::Instant::now();
        let h = v.hear(&team, &pcm, &|| false).expect("hear");
        let ms = t1.elapsed().as_millis();
        total += ms;
        println!(
            "{}\t{ms}ms\t{}\t{}\t{}\t{:.4}",
            path.rsplit('/').next().unwrap_or(""),
            pcm.len() as f64 / 16000.0,
            h.text,
            h.n_tokens,
            h.avg_logprob
        );
    }
    eprintln!("total {total} ms");
}
