//! The speed check of this PC (`MagiTranslator.exe --bench`): times the
//! translation model and the speech models with the installed files, at the
//! old split of the cores (half each), at all cores and at every hardware
//! thread, checks that every setting gives the same results, translates for a
//! minute without a pause (a thin laptop slows down when it gets hot) and
//! notes the memory. The report names no person and no computer.
use crate::asr::AsrEngine;
use crate::plamo::Plamo;
use crate::timing::Times;
use crate::translator::{Translator, Verdict};
use std::path::Path;
use std::time::{Duration, Instant};

/// Model files (empty: not installed).
#[derive(Default, Clone)]
pub struct BenchPaths {
    pub plamo: String,
    pub p_enc: String,
    pub p_dec: String,
    pub p_vocab: String,
    /// folder of VietASR's files; empty = none
    pub vi_path: String,
    pub w_enc: String,
    pub w_dec: String,
    pub w_vocab: String,
}

const SENTENCES: &[&str] = &[
    "2錠飲んでください",
    "車椅子への移乗を手伝います。",
    "今日は熱が37度2分あります。",
    "夜遅くに電話しないでください。",
    "ご飯の前に手を洗いましょう。",
];
/// For the times of whole translations: said one after the other, as in a care home; short and
/// long, with numbers and negations. The first WARM_UP are not counted.
const TALK: &[&str] = &[
    "おはようございます。",
    "昨日はよく眠れましたか？",
    "体温を測りますね。",
    "熱は36度8分です。",
    "血圧は128の74でした。",
    "朝食は半分くらい食べました。",
    "薬はまだ飲んでいません。",
    "食後に2錠飲んでください。",
    "お水を持ってきます。",
    "右の膝が痛いそうです。",
    "無理に立たないでください。",
    "車椅子で食堂まで行きましょう。",
    "ブレーキをかけてから、ゆっくり立ってください。",
    "お風呂は午後2時からです。",
    "熱があるので、今日は入浴しないでください。",
    "着替えを手伝いましょうか？",
    "背中に赤いところがあるので、2時間ごとに体の向きを変えてください。",
    "夜中に3回トイレに起きました。",
    "昼食のあとに咳き込んだので、夕食はとろみをつけて、少しずつ食べてもらってください。",
    "ご家族が日曜日の10時に来ます。",
    "床が濡れているので、滑らないように気をつけてください。",
    "明日の朝は検査があるので、夜9時からは何も食べないでください。",
    "左の手がしびれると言っているので、看護師さんに伝えてもらえますか？",
    "それでは、また明日来ますね。",
    "何かあったら、このボタンを押してください。",
    "転んだときに頭を打っていないか、もう一度確認してから記録に書いてください。",
    "おやすみなさい。",
];
const WARM_UP: usize = 3;
/// Tokens generated at most per sentence.
const GEN: usize = 48;
/// How long the translation runs without a pause.
const SUSTAIN: Duration = Duration::from_secs(60);

fn prompt(p: &Plamo, text: &str) -> Vec<i32> {
    let mut t = p
        .tok
        .tokenize("<|plamo:tag|>dataset<|plamo:msg|>translation", true, true);
    t.extend(p.tok.tokenize(
        "<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>",
        false,
        true,
    ));
    t.extend(p.tok.tokenize(text, false, false));
    t.extend(p.tok.tokenize(
        "<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ne<|plamo:msg|>",
        false,
        true,
    ));
    t
}

/// Translates one sentence greedily; returns the tokens.
fn translate(p: &mut Plamo, text: &str) -> Vec<i32> {
    let toks = prompt(p, text);
    p.clear();
    p.reset_sampler();
    if p.decode(&toks).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let _ = p.generate(GEN, &|| true, &mut |tk, t| {
        out.push(t);
        !tk.is_eog(t)
    });
    out
}

/// All sentences: (tokens of every sentence, seconds, tokens made).
fn translate_all(p: &mut Plamo) -> (Vec<Vec<i32>>, f64, usize) {
    let t0 = Instant::now();
    let outs: Vec<Vec<i32>> = SENTENCES.iter().map(|s| translate(p, s)).collect();
    let n = outs.iter().map(Vec::len).sum();
    (outs, t0.elapsed().as_secs_f64(), n)
}

/// Six seconds of a voice-like sound (a low voice's harmonics, four
/// syllables a second): the speech models' time depends on the length.
pub fn voice_like(seconds: f32) -> Vec<f32> {
    let n = (16000.0 * seconds) as usize;
    let mut seed = 12345u32;
    (0..n)
        .map(|i| {
            let t = i as f32 / 16000.0;
            let f0 = 130.0 + 20.0 * (t * 1.3).sin();
            let syl = (t * 4.0).fract();
            let env = if syl < 0.7 {
                (syl / 0.7 * std::f32::consts::PI).sin()
            } else {
                0.0
            };
            let mut v = 0.0;
            for h in 1..=20 {
                let f = f0 * h as f32;
                // two formants that move from syllable to syllable
                let f1 = 500.0 + 300.0 * ((t * 4.0).floor() * 1.7).sin();
                let f2 = 1500.0 + 600.0 * ((t * 4.0).floor() * 2.3).cos();
                let g =
                    (-((f - f1) / 200.0).powi(2)).exp() + 0.6 * (-((f - f2) / 300.0).powi(2)).exp();
                v += g * (std::f32::consts::TAU * f * t).sin() / h as f32;
            }
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let noise = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.004;
            0.25 * env * v + noise
        })
        .collect()
}

/// The middle one; None: there is none.
fn median(v: &[f64]) -> Option<f64> {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some((v.get(n.checked_sub(1)? / 2)? + v[n / 2]) / 2.0)
}

/// Every sentence of TALK by itself and after the ones before it, as the app translates it.
/// One JSON object for each: (after others?, sentence, times).
fn whole_translations(plamo: &str, threads: usize) -> Option<Vec<(bool, usize, Times)>> {
    let mut alone = Translator::load(plamo, threads)?;
    alone.set_phrase_answers(false);
    alone.sync_history(1);
    let check = |src: &str, sl: &str, out: &str, dl: &str| {
        let (score, issues) = crate::check::score(src, sl, out, dl);
        Verdict {
            score,
            issues: crate::check::hard_kinds(&issues),
        }
    };
    let mut all = Vec::new();
    // in turns of a few, so that heat and other programs meet both alike
    const TURN: usize = 9;
    let mut one = |i: usize, talk: bool, count: bool| {
        if !talk {
            alone.clear_history();
        }
        // read ahead while nobody waits, as the app does between two sentences
        alone.warm(1, &|| false);
        let mut t = Times::typed(Instant::now());
        t.begun = t.text_at;
        let r = alone.translate(TALK[i], "ja", "ne", &|| true, Some(&check));
        t.made = Some(Instant::now());
        t.done("ja", "ne", TALK[i], &r);
        if count {
            all.push((talk, i, t));
        }
    };
    for from in (0..TALK.len()).step_by(TURN) {
        let part = from..(from + TURN).min(TALK.len());
        let talk_first = (from / TURN).is_multiple_of(2);
        for talk in [talk_first, !talk_first] {
            if talk {
                // what was said just before
                for i in from.saturating_sub(WARM_UP)..from {
                    one(i, i + WARM_UP != from, false);
                }
            }
            for i in part.clone() {
                one(i, talk && i > 0, i >= WARM_UP);
            }
        }
    }
    Some(all)
}

fn cpu_line() -> String {
    #[allow(unused_mut)]
    let mut s = String::new();
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let max = __cpuid(0x8000_0000).eax;
        if max >= 0x8000_0004 {
            let mut b = Vec::new();
            for leaf in 0x8000_0002u32..=0x8000_0004 {
                let r = __cpuid(leaf);
                for v in [r.eax, r.ebx, r.ecx, r.edx] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
            }
            s = String::from_utf8_lossy(&b)
                .trim_matches(char::from(0))
                .trim()
                .to_string();
        }
        let f = |b: bool| if b { "あり" } else { "なし" };
        s.push_str(&format!(
            "\n  AVX2 {} / AVX-512 {} / VNNI {}",
            f(std::is_x86_feature_detected!("avx2")),
            f(std::is_x86_feature_detected!("avx512bw")),
            f(std::is_x86_feature_detected!("avx512vnni")
                || std::is_x86_feature_detected!("avxvnni"))
        ));
    }
    let logical = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    format!(
        "{s}\n  コア {} / スレッド {logical}",
        crate::platform::physical_cores()
    )
}

fn gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / (1u64 << 30) as f64)
}

fn mem_line(tag: &str) -> String {
    let m = crate::platform::memory();
    format!(
        "{tag}: 空き {} / 全体 {}、このアプリ {}（最大 {}）",
        gb(m.available),
        gb(m.total),
        gb(m.used_now),
        gb(m.used_peak)
    )
}

/// Part 5: whole translations, step by step.
pub fn whole(
    plamo: &str,
    threads: usize,
    put: &mut dyn FnMut(&str, &mut String),
    report: &mut String,
) {
    let n = TALK.len() - WARM_UP;
    put(
        &format!("[5] 1 文ごとの時間（日本語→ネパール語 {n} 文、検査と訳し直しも入る）"),
        report,
    );
    let whole = whole_translations(plamo, threads).unwrap_or_default();
    if whole.is_empty() {
        put("  翻訳モデルを読めませんでした", report);
    }
    for (talk, name) in [(false, "前の会話なし"), (true, "前の会話 3 文まで")] {
        let steps: Vec<[f64; 3]> = whole
            .iter()
            .filter(|w| w.0 == talk)
            .map(|w| w.2.model_ms())
            .collect();
        let col = |c: usize| steps.iter().map(|s| s[c]).collect::<Vec<_>>();
        let (Some(first), Some(write), Some(both)) =
            (median(&col(0)), median(&col(1)), median(&col(2)))
        else {
            continue;
        };
        let worst = col(2).into_iter().fold(0.0, f64::max);
        put(
            &format!(
                "  {name}: 真ん中 {both:.0} ms（最初の 1 語まで {first:.0}、書き終わるまで {write:.0}）、いちばん遅い文 {worst:.0} ms"
            ),
            report,
        );
    }
    put("  1 行 1 文の数字（ms。原文は入れていません）", report);
    for (talk, i, t) in &whole {
        let line = t.json(*i as i64, t.made.unwrap_or_else(Instant::now));
        put(&format!("{{\"talk\":{talk},{}", &line[1..]), report);
    }
    put("", report);
}

/// Runs the check; `say` gets each line as soon as it is known. Returns the
/// whole report.
pub fn run(p: &BenchPaths, say: &mut dyn FnMut(&str)) -> String {
    let mut report = String::new();
    let mut put = |s: &str, report: &mut String| {
        say(s);
        report.push_str(s);
        report.push('\n');
    };
    let cores = crate::platform::physical_cores();
    let logical = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(cores)
        .min(16);
    let half = (cores / 2).max(1);
    let mut settings = vec![half, cores];
    if logical > cores {
        settings.push(logical);
    }
    settings.dedup();
    let label = |t: usize| {
        if t == half && t != cores {
            format!("{t} スレッド（前の分け方）")
        } else if t == cores {
            format!("{t} スレッド（新しい分け方）")
        } else {
            format!("{t} スレッド（ハイパースレッディング込み）")
        }
    };
    put("MagiTranslator 速さの測定", &mut report);
    put(&format!("CPU: {}", cpu_line()), &mut report);
    if std::env::var_os("MAGI_NO_AVX512").is_some() {
        put("  （AVX-512 を使わない経路に固定して測定）", &mut report);
    }
    put(&mem_line("メモリ（測定前）"), &mut report);
    put("", &mut report);

    // 1. translation
    put(
        &format!("[1] 翻訳（日本語→ネパール語 {} 文）", SENTENCES.len()),
        &mut report,
    );
    let mut first: Option<Vec<Vec<i32>>> = None;
    let mut same_tr = true;
    let mut kept: Vec<(usize, Plamo)> = Vec::new();
    let mut tr_speed: Vec<(usize, f64)> = Vec::new();
    for &t in &settings {
        let Ok(mut m) = Plamo::load(Path::new(&p.plamo), 1024, t) else {
            put("  翻訳モデルを読めませんでした", &mut report);
            break;
        };
        translate(&mut m, SENTENCES[0]); // warm up (file pages, buffers)
        let (outs, sec, n) = translate_all(&mut m);
        let ms = sec * 1000.0 / n.max(1) as f64;
        tr_speed.push((t, ms));
        put(
            &format!(
                "  {}: 1 語 {ms:.1} ms、{} 文で {sec:.1} 秒",
                label(t),
                SENTENCES.len()
            ),
            &mut report,
        );
        match &first {
            None => first = Some(outs),
            Some(f) => same_tr &= *f == outs,
        }
        if t == half || t == cores {
            kept.push((t, m));
        }
    }
    if first.is_some() {
        put(
            &format!(
                "  訳: {}",
                if same_tr {
                    "どの設定でも同じ"
                } else {
                    "設定で違う（要報告）"
                }
            ),
            &mut report,
        );
    }
    put("", &mut report);

    // 2. speech
    put("[2] 聞き取り（6 秒の音声）", &mut report);
    let pcm = voice_like(6.0);
    let has_whisper = !p.w_enc.is_empty();
    let mut ja_texts: Vec<String> = Vec::new();
    let mut vi_texts: Vec<String> = Vec::new();
    for &t in &settings {
        let e = AsrEngine::default();
        let (we, wd, wv) = if has_whisper {
            (p.w_enc.as_str(), p.w_dec.as_str(), p.w_vocab.as_str())
        } else {
            ("", "", "")
        };
        if !e.init(
            &p.p_enc, &p.p_dec, &p.p_vocab, "", &p.vi_path, we, wd, wv, t,
        ) {
            put("  聞き取りのモデルを読めませんでした", &mut report);
            break;
        }
        e.transcribe_ex(&pcm[..16000], "ja", false, &[]); // warm up
        let t0 = Instant::now();
        let r = e.transcribe_ex(&pcm, "ja", false, &[]);
        let ja = t0.elapsed().as_secs_f64();
        ja_texts.push(r.text);
        let mut line = format!("  {}: 日本語 {ja:.2} 秒", label(t));
        if e.hears("vi") {
            let t0 = Instant::now();
            let r = e.transcribe_ex(&pcm, "vi", false, &[]);
            line.push_str(&format!(
                "、ベトナム語（{}） {:.2} 秒",
                if e.has_vietnamese() {
                    "VietASR"
                } else {
                    "Whisper"
                },
                t0.elapsed().as_secs_f64()
            ));
            vi_texts.push(r.text);
        }
        put(&line, &mut report);
        if t == cores {
            put(
                &mem_line("  メモリ（聞き取りのモデルを読んだ後）"),
                &mut report,
            );
        }
    }
    let same = |v: &[String]| v.windows(2).all(|w| w[0] == w[1]);
    put(
        &format!(
            "  結果: {}",
            if same(&ja_texts) && same(&vi_texts) {
                "どの設定でも同じ"
            } else {
                "設定で違う（要報告）"
            }
        ),
        &mut report,
    );
    put("", &mut report);

    // 3. hearing and translating at the same time
    if kept.len() == 2 || (kept.len() == 1 && half == cores) {
        put(
            "[3] 聞き取りと翻訳を同時に（日本語 3 回の間に翻訳）",
            &mut report,
        );
        for (t, m) in kept.iter_mut() {
            let e = AsrEngine::default();
            if !e.init(&p.p_enc, &p.p_dec, &p.p_vocab, "", "", "", "", "", *t) {
                break;
            }
            // the old split: each part has its half and keeps it
            let old = *t == half && half != cores;
            // the new split a second time, the hearing counting double (team::set_hearing_first)
            for first in [false, true] {
                if first && old {
                    continue;
                }
                crate::team::set_sharing(!old);
                crate::team::set_hearing_first(first);
                let (asr_sec, (sec, n)) = std::thread::scope(|s| {
                    let h = s.spawn(|| {
                        let t0 = Instant::now();
                        for _ in 0..3 {
                            e.transcribe_ex(&pcm, "ja", false, &[]);
                        }
                        t0.elapsed().as_secs_f64() / 3.0
                    });
                    let (_, sec, n) = translate_all(m);
                    (h.join().unwrap_or(0.0), (sec, n))
                });
                crate::team::set_sharing(true);
                crate::team::set_hearing_first(false);
                let how = if old {
                    format!("前の分け方（聞き取り {t}・翻訳 {t} に固定）")
                } else if first {
                    "聞き取りを多めに（同時なら聞き取り 2：翻訳 1）".to_string()
                } else {
                    format!("新しい分け方（どちらも {t}、同時なら分け合う）")
                };
                put(
                    &format!(
                        "  {how}: 翻訳 1 語 {:.1} ms、日本語 1 回 {asr_sec:.2} 秒",
                        sec * 1000.0 / n.max(1) as f64
                    ),
                    &mut report,
                );
            }
        }
        put("", &mut report);
    }

    // 4. a minute without a pause
    if let Some((_, m)) = kept.iter_mut().find(|(t, _)| *t == cores) {
        put(
            &format!("[4] {} 秒続けて翻訳（熱で遅くなるか）", SUSTAIN.as_secs()),
            &mut report,
        );
        let t0 = Instant::now();
        let mut windows: Vec<(f64, usize)> = vec![(0.0, 0)];
        let mut i = 0;
        while t0.elapsed() < SUSTAIN {
            let a = Instant::now();
            let n = translate(m, SENTENCES[i % SENTENCES.len()]).len();
            i += 1;
            let w = windows.last_mut().unwrap();
            w.0 += a.elapsed().as_secs_f64();
            w.1 += n;
            if w.0 >= 10.0 {
                windows.push((0.0, 0));
            }
        }
        let ms: Vec<f64> = windows
            .iter()
            .filter(|w| w.1 > 0 && w.0 >= 5.0)
            .map(|w| w.0 * 1000.0 / w.1 as f64)
            .collect();
        let list: Vec<String> = ms.iter().map(|v| format!("{v:.1}")).collect();
        put(
            &format!("  10 秒ごとの 1 語 ms: {}", list.join(" → ")),
            &mut report,
        );
        if let (Some(a), Some(b)) = (ms.first(), ms.last()) {
            put(
                &format!(
                    "  最初と最後: {:+.0}%（+ は遅くなった）",
                    (b / a - 1.0) * 100.0
                ),
                &mut report,
            );
        }
        put("", &mut report);
    }
    drop(kept);

    whole(&p.plamo, cores, &mut put, &mut report);
    put(&mem_line("メモリ（測定後）"), &mut report);
    if let (Some(&(_, old)), Some(&(_, new))) = (
        tr_speed.iter().find(|(t, _)| *t == half),
        tr_speed.iter().find(|(t, _)| *t == cores),
    ) {
        if half != cores {
            put(
                &format!("まとめ: 翻訳は前の分け方の {:.1} 倍の速さ", old / new),
                &mut report,
            );
        }
    }
    report
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_middle_one() {
        assert_eq!(super::median(&[]), None);
        assert_eq!(super::median(&[5.0]), Some(5.0));
        assert_eq!(super::median(&[9.0, 1.0, 4.0]), Some(4.0));
        assert_eq!(super::median(&[9.0, 1.0, 4.0, 2.0]), Some(3.0));
    }

    #[test]
    fn the_sound_is_voiced() {
        let pcm = super::voice_like(6.0);
        assert_eq!(pcm.len(), 96000);
        assert!(crate::voice::has_voice(&pcm));
        assert!(!crate::fbank::is_silent_pcm(&pcm));
    }
}
