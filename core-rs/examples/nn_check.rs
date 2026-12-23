//! Runs the Rust speech networks on test input and writes their outputs,
//! for comparison with ONNX Runtime (developer check).
//!
//! nn_check wenc MODEL_DIR WAV OUTDIR
//!     Whisper mel (OUTDIR/mel.f32, [128][3000]) and encoder output (enc.f32).
//! nn_check wdec MODEL_DIR ENC_F32 LANG_ID STEPS OUTDIR
//!     Prompt [sot, LANG_ID, transcribe, notimestamps] in one step, then
//!     STEPS greedy tokens one at a time. Writes tokens.txt and logits.f32
//!     (the 4 prompt rows, then one row per step).
//! nn_check wstep MODEL_DIR LANG_ID WAV...
//!     Whisper greedy decoding of each WAV twice, with the exact output
//!     layer and with the screened one: the tokens must be the same. Prints
//!     the milliseconds per step of both and the largest difference of the
//!     log normalizer (the screened one counts far tokens at int8 values).
//! nn_check penc MODEL_DIR WAV OUTDIR
//!     Parakeet mel (OUTDIR/mel.f32, [t][80]) and encoder output (enc.f32,
//!     [frames][1024]); with MAGI_NN_TRACE=OUTDIR also intermediate tensors.
//! nn_check pdec MODEL_DIR ENC_F32 OUTDIR
//!     Parakeet decoder: frame projections (proj.f32), then greedy TDT
//!     steps; writes the joint outputs of every step (joint.f32) and the
//!     tokens (tokens.txt).
//! nn_check nepali ZIP LIST
//!     The Nepali model on the WAV (or .f32) files named in LIST. Prints for
//!     each one: FILE TAB TEXT TAB AVG_LOGPROB TAB VOICE(0|1) TAB MILLISECONDS.
use magi_core::nn::{parakeet, qgemm, whisper};
use magi_core::team::Team;
use std::io::Write;
use std::time::Instant;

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

fn write_f32(p: &str, x: &[f32]) {
    let mut f = std::fs::File::create(p).unwrap();
    for v in x {
        f.write_all(&v.to_le_bytes()).unwrap();
    }
}

fn read_f32(p: &str) -> Vec<f32> {
    std::fs::read(p)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = std::env::var("NN_THREADS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);
    let team = Team::new(threads, "nn-check").unwrap();
    let kernel = qgemm::kernel();
    eprintln!("kernel {kernel:?} threads {threads}");
    let never = || false;
    match a[1].as_str() {
        "wenc" => {
            let (dir, wav, out) = (&a[2], &a[3], &a[4]);
            let t = Instant::now();
            let enc = whisper::Encoder::load(&format!("{dir}/Whisper_encoder.onnx"), &team, kernel)
                .unwrap();
            eprintln!("load {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            let pcm = read_wav(wav);
            let (mel, frames) =
                magi_core::fbank::compute_log_mel(&pcm, 128, false, 3000, true, threads);
            let mut mel_t = vec![0f32; mel.len()];
            for t in 0..frames {
                for k in 0..128 {
                    mel_t[k * frames + t] = mel[t * 128 + k];
                }
            }
            write_f32(&format!("{out}/mel.f32"), &mel_t);
            for rep in 0..2 {
                let t = Instant::now();
                let h = enc.forward(&team, &mel_t, &never).unwrap();
                eprintln!(
                    "encoder run {rep}: {:.0} ms",
                    t.elapsed().as_secs_f64() * 1e3
                );
                if rep == 0 {
                    write_f32(&format!("{out}/enc.f32"), &h);
                }
            }
        }
        "wdec" => {
            let (dir, encf, lang, steps, out) = (&a[2], &a[3], &a[4], &a[5], &a[6]);
            let lang: i64 = lang.parse().unwrap();
            let steps: usize = steps.parse().unwrap();
            let t = Instant::now();
            let dec = whisper::Decoder::load(&format!("{dir}/Whisper_decoder.onnx"), &team, kernel)
                .unwrap();
            eprintln!("load {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            let enc = read_f32(encf);
            let t = Instant::now();
            let mut st = dec.start(&team, &enc);
            let mut logits = Vec::new();
            dec.forward(
                &team,
                &mut st,
                &[50258, lang, 50360, 50364],
                &[0, 1, 2, 3],
                &mut logits,
            )
            .unwrap();
            let v = dec.vocab;
            let argmax = |row: &[f32]| {
                let mut b = 0;
                for (i, &x) in row.iter().enumerate().take(50258) {
                    if x > row[b] {
                        b = i;
                    }
                }
                b as i64
            };
            let mut toks = vec![argmax(&logits[3 * v..4 * v])];
            for _ in 0..steps {
                let last = *toks.last().unwrap();
                if last == 50257 {
                    break;
                }
                let n = logits.len();
                dec.forward(&team, &mut st, &[last], &[0], &mut logits)
                    .unwrap();
                toks.push(argmax(&logits[n..n + v]));
            }
            eprintln!(
                "decode {} tokens: {:.0} ms",
                toks.len(),
                t.elapsed().as_secs_f64() * 1e3
            );
            write_f32(&format!("{out}/logits.f32"), &logits);
            let s: Vec<String> = toks.iter().map(|t| t.to_string()).collect();
            std::fs::write(format!("{out}/tokens.txt"), s.join(" ")).unwrap();
            println!("{}", s.join(" "));
        }
        "wstep" => {
            let (dir, lang) = (&a[2], a[3].parse::<i64>().unwrap());
            let enc = whisper::Encoder::load(&format!("{dir}/Whisper_encoder.onnx"), &team, kernel)
                .unwrap();
            let dec = whisper::Decoder::load(&format!("{dir}/Whisper_decoder.onnx"), &team, kernel)
                .unwrap();
            let (eot, allowed) = (50257usize, 50258usize);
            let head = dec.head();
            let prompt = [50258, lang, 50360, 50364];
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
            let (mut n_steps, mut t_exact, mut t_layers, mut t_screen, mut t_pick) =
                (0usize, 0f64, 0f64, 0f64, 0f64);
            let (mut worst_z, mut same) = (0f64, true);
            for wav in &a[4..] {
                let pcm = read_wav(wav);
                let (mel, frames) =
                    magi_core::fbank::compute_log_mel(&pcm, 128, false, 3000, true, threads);
                let mut mel_t = vec![0f32; mel.len()];
                for t in 0..frames {
                    for k in 0..128 {
                        mel_t[k * frames + t] = mel[t * 128 + k];
                    }
                }
                let hid = enc.forward(&team, &mel_t, &never).unwrap();
                let scan = |row: &[f32]| {
                    let (mut b, mut bv) = (eot, -1e30f32);
                    for (i, &x) in row[..allowed].iter().enumerate() {
                        if x > bv {
                            bv = x;
                            b = i;
                        }
                    }
                    b
                };
                // exact output layer
                let mut st = dec.start(&team, &hid);
                let mut lg = Vec::new();
                dec.forward(&team, &mut st, &prompt, &[3], &mut lg).unwrap();
                let first = scan(&lg);
                let mut exact = vec![first];
                while *exact.last().unwrap() != eot && exact.len() < 120 {
                    lg.clear();
                    let t = Instant::now();
                    dec.forward(
                        &team,
                        &mut st,
                        &[*exact.last().unwrap() as i64],
                        &[0],
                        &mut lg,
                    )
                    .unwrap();
                    t_exact += ms(t);
                    exact.push(scan(&lg));
                }
                // screened output layer
                let mut st = dec.start(&team, &hid);
                let mut h = Vec::new();
                lg.clear();
                dec.forward(&team, &mut st, &prompt, &[3], &mut lg).unwrap();
                let mut toks = vec![first];
                let mut s = whisper::Screened::default();
                while *toks.last().unwrap() != eot && toks.len() < 120 {
                    h.clear();
                    let t = Instant::now();
                    dec.forward_hidden(
                        &team,
                        &mut st,
                        &[*toks.last().unwrap() as i64],
                        &[0],
                        &mut h,
                    )
                    .unwrap();
                    t_layers += ms(t);
                    let t = Instant::now();
                    head.screen(&team, &h, &mut s);
                    t_screen += ms(t);
                    let t = Instant::now();
                    let b = s
                        .best(head, &team, allowed, &mut |_| true)
                        .map_or(eot, |b| b.0);
                    let (mx, z) = s.norm(&team);
                    t_pick += ms(t);
                    toks.push(b);
                    n_steps += 1;
                    // the normalizer against the exact one (not timed)
                    lg.clear();
                    head.logits(&team, &h, &mut lg);
                    let emx = lg.iter().fold(-1e30f32, |p, &q| p.max(q));
                    let ez: f64 = lg.iter().map(|&x| ((x - emx) as f64).exp()).sum();
                    assert_eq!(mx.to_bits(), emx.to_bits());
                    worst_z = worst_z.max((z.ln() - ez.ln()).abs());
                }
                same &= toks == exact;
                eprintln!("{wav}: {} tokens, same {}", toks.len(), toks == exact);
            }
            let n = n_steps.max(1) as f64;
            println!(
                "{n_steps} steps, same tokens {same}: exact {:.2} ms/step; screened {:.2} ms/step = layers {:.2} + screen {:.2} + choice {:.2}; largest log normalizer difference {:.2e}",
                t_exact / n,
                (t_layers + t_screen + t_pick) / n,
                t_layers / n,
                t_screen / n,
                t_pick / n,
                worst_z
            );
        }
        "penc" => {
            let (dir, wav, out) = (&a[2], &a[3], &a[4]);
            let t = Instant::now();
            let enc = parakeet::Encoder::load(&format!("{dir}/encoder.int8.onnx"), &team, kernel)
                .unwrap();
            eprintln!("load {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            let pcm = read_wav(wav);
            let (mel, frames) =
                magi_core::fbank::compute_log_mel(&pcm, 80, true, 0, false, threads);
            eprintln!("{frames} frames");
            write_f32(&format!("{out}/mel.f32"), &mel);
            for rep in 0..2 {
                let t = Instant::now();
                let h = enc.forward(&team, &mel, &never).unwrap();
                eprintln!(
                    "encoder run {rep}: {:.0} ms",
                    t.elapsed().as_secs_f64() * 1e3
                );
                if rep == 0 {
                    write_f32(&format!("{out}/enc.f32"), &h);
                }
            }
        }
        "pdec" => {
            let (dir, encf, out) = (&a[2], &a[3], &a[4]);
            let t = Instant::now();
            let dec =
                parakeet::Decoder::load(&format!("{dir}/decoder_joint.int8.onnx"), &team, kernel)
                    .unwrap();
            eprintln!("load {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            let enc = read_f32(encf);
            let t = Instant::now();
            let proj = dec.project_frames(&team, &enc);
            write_f32(&format!("{out}/proj.f32"), &proj);
            let (hd, blank) = (dec.hidden, dec.tokens - 1);
            let frames = enc.len() / dec.enc_dim;
            let z = dec.zero_state();
            let mut cur = dec
                .predict(&team, &[(blank, &z[..], &z[..])])
                .unwrap()
                .pop()
                .unwrap();
            let (mut all, mut lg, mut toks) = (Vec::new(), Vec::new(), Vec::new());
            let mut tt = 0;
            while tt < frames {
                let mut adv = 1;
                for _ in 0..6 {
                    dec.joint(
                        &team,
                        &[(&proj[tt * hd..(tt + 1) * hd], &cur.g[..])],
                        &mut lg,
                    );
                    all.extend_from_slice(&lg);
                    let v = &lg[..dec.tokens];
                    let best = (0..v.len()).fold(0, |b, i| if v[i] > v[b] { i } else { b });
                    let d = &lg[dec.tokens..];
                    let dur = (0..d.len()).fold(0, |b, i| if d[i] > d[b] { i } else { b });
                    adv = dur.max(1);
                    if best == blank {
                        break;
                    }
                    toks.push(best);
                    cur = dec
                        .predict(&team, &[(best, &cur.h[..], &cur.c[..])])
                        .unwrap()
                        .pop()
                        .unwrap();
                    if dur > 0 {
                        break;
                    }
                    adv = 1;
                }
                tt += adv;
            }
            eprintln!(
                "decode {} tokens: {:.1} ms",
                toks.len(),
                t.elapsed().as_secs_f64() * 1e3
            );
            write_f32(&format!("{out}/joint.f32"), &all);
            let s: Vec<String> = toks.iter().map(|t| t.to_string()).collect();
            std::fs::write(format!("{out}/tokens.txt"), s.join(" ")).unwrap();
            println!("{}", s.join(" "));
        }
        "nepali" => {
            let t = Instant::now();
            let ne = magi_core::nepali::Nepali::load(&a[2], &team, kernel).unwrap();
            eprintln!("load {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            for wav in std::fs::read_to_string(&a[3]).unwrap().lines() {
                let x = match wav.ends_with(".f32") {
                    true => read_f32(wav),
                    false => read_wav(wav),
                };
                let t = Instant::now();
                let h = ne.hear(&team, &x, &never).unwrap();
                println!(
                    "{wav}\t{}\t{:.4}\t{}\t{:.0}",
                    h.text,
                    h.avg_logprob,
                    magi_core::voice::has_voice(&x) as i32,
                    t.elapsed().as_secs_f64() * 1e3
                );
            }
        }
        "bench" => {
            // timings of the encoder's parts at Whisper's sizes
            let (m, d, ff) = (1500usize, 1280usize, 5120usize);
            let x: Vec<f32> = (0..m * ff)
                .map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0)
                .collect();
            let time = |name: &str, reps: usize, f: &mut dyn FnMut()| {
                f();
                let t = Instant::now();
                for _ in 0..reps {
                    f();
                }
                eprintln!(
                    "{name:32} {:8.2} ms",
                    t.elapsed().as_secs_f64() * 1e3 / reps as f64
                );
            };
            for (k, n) in [(d, d), (d, ff), (ff, d)] {
                let w: Vec<u8> = (0..k * n).map(|i| (i * 31 % 251) as u8).collect();
                let qw = qgemm::QWeight::from_kn(
                    &team,
                    kernel,
                    &w,
                    k,
                    n,
                    false,
                    128,
                    0.01,
                    Some(vec![0.5; n]),
                );
                let mut qa = qgemm::QAct::new(kernel);
                qa.quantize(&team, &x, m, k);
                let mut out = vec![0f32; m * n];
                let gops = 2.0 * (m * k * n) as f64 / 1e9;
                let t = Instant::now();
                for _ in 0..5 {
                    qgemm::matmul(&team, &qa, &qw, &mut out);
                }
                let ms = t.elapsed().as_secs_f64() * 1e3 / 5.0;
                eprintln!(
                    "matmul {m}x{k}x{n}             {ms:8.2} ms  {:.0} GOPS",
                    gops / ms * 1e3
                );
                time(&format!("quantize {m}x{k}"), 5, &mut || {
                    qa.quantize(&team, &x, m, k)
                });
            }
            let mut y = x.clone();
            time("gelu 1500x5120", 5, &mut || {
                magi_core::nn::ops::par_chunks(&team, &mut y, &|s| magi_core::nn::ops::gelu(s))
            });
            let lw = vec![1.0f32; d];
            let lb = vec![0.0f32; d];
            let mut o = vec![0f32; m * d];
            time("layer_norm 1500x1280", 5, &mut || {
                magi_core::nn::ops::layer_norm(&team, &x[..m * d], &lw, &lb, 1e-5, &mut o)
            });
            let q = x[..m * d].to_vec();
            time("attention 1500x1500x20", 3, &mut || {
                whisper::bench_attention(&team, &q, &q, &q, m, m, d, 20, &mut o)
            });
        }
        m => panic!("unknown mode {m}"),
    }
}
