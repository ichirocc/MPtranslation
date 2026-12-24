//! The PC speed check without the app: `bench MODEL_DIR` (file names as the app's).
fn main() {
    let d = std::env::args().nth(1).expect("bench MODEL_DIR");
    let f = |n: &str| {
        let p = format!("{d}/{n}");
        if std::path::Path::new(&p).exists() {
            p
        } else {
            String::new()
        }
    };
    let ja = f("Parakeet_ja_v4.zip");
    let p = magi_core::bench::BenchPaths {
        plamo: f("plamo-3-translate-0.8b-Q4_K_M.gguf"),
        p_enc: ja.clone(),
        p_dec: ja.clone(),
        p_vocab: ja,
        vi_dir: if std::path::Path::new(&f(magi_core::vietnamese::ENCODER)).is_file() {
            d.to_string()
        } else {
            String::new()
        },
        w_enc: f("Whisper_encoder.onnx"),
        w_dec: f("Whisper_decoder.onnx"),
        w_vocab: f("whisper_tokens.txt"),
    };
    magi_core::bench::run(&p, &mut |s| println!("{s}"));
}
