//! Whisper (large-v3-turbo) in Rust, with the weights of the int8 ONNX
//! exports: Whisper_encoder.onnx and Whisper_decoder.onnx.
//!
//! Every step follows the exported graphs: per-tensor u8 quantization of
//! each matrix product's input (exact, see qgemm), float bias, layer norm,
//! attention and GELU. The decoder keeps its own key/value cache, so each
//! new token costs one row through the network; the audio's cross-attention
//! keys and values are computed once per utterance.

use super::onnx::Model;
use super::qgemm::{matmul, Kernel, QAct, QWeight};
use super::{add_par, ln_params, load_q, ops, trace};
pub use super::{Cancel, Stop};
use crate::team::Parts;
use crate::team::Team;
use std::cell::RefCell;

fn check_conv(m: &Model, node: &str, stride: i64, pad: i64, k: i64) -> Result<(), String> {
    let n = m.node(node)?;
    let ok = n.ints("strides") == [stride]
        && n.ints("pads") == [pad, pad]
        && n.ints("kernel_shape") == [k]
        && n.int("group", 1) == 1;
    if ok {
        Ok(())
    } else {
        Err(format!("{node}: unexpected convolution attributes"))
    }
}

/// A layer norm's weight and bias, both `d` wide.
fn ln_fits(ln: &(Vec<f32>, Vec<f32>), d: usize) -> bool {
    ln.0.len() == d && ln.1.len() == d
}

/// fc1: d -> hidden, fc2: hidden -> d.
fn ffn_fits(fc1: &QWeight, fc2: &QWeight, d: usize) -> bool {
    fc1.k == d && fc2.k == fc1.n && fc2.n == d
}

struct EncLayer {
    ln1: (Vec<f32>, Vec<f32>),
    q: QWeight,
    k: QWeight,
    v: QWeight,
    o: QWeight,
    ln2: (Vec<f32>, Vec<f32>),
    fc1: QWeight,
    fc2: QWeight,
}

pub struct Encoder {
    kernel: Kernel,
    conv1: QWeight,
    conv2: QWeight,
    pos: Vec<f32>,
    layers: Vec<EncLayer>,
    ln: (Vec<f32>, Vec<f32>),
    pub n_mels: usize,
    /// input frames (3000)
    pub frames: usize,
    /// output positions (1500)
    pub n_ctx: usize,
    pub d: usize,
    heads: usize,
}

/// The graph's layer norm epsilon (1e-5 as an f32).
const EPS: f32 = 1e-5;
const HEAD_DIM: usize = 64;

thread_local! {
    static SCORES: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// Query rows per attention task (a multiple of the gemm tile's 6 rows).
const QB: usize = 30;
/// Keys per block of the probabilities-times-values product (keeps the
/// block of values in L1).
const KB: usize = 128;

/// Attention of `nq` query rows against `nk` key rows for every head:
/// out[i][h*64..] = softmax(q_h[i] . k_h^T) . v_h. Queries are already
/// scaled. q, k, v, out: rows of `d` values. `kt` is scratch space.
#[allow(clippy::too_many_arguments)]
fn attention(
    team: &Team,
    q: &[f32],
    k: &[f32],
    v: &[f32],
    nq: usize,
    nk: usize,
    d: usize,
    heads: usize,
    out: &mut [f32],
    kt: &mut Vec<f32>,
) {
    // keys transposed per head: kt[h][dim][j], 16 keys at a time
    kt.resize(heads * HEAD_DIM * nk, 0.0);
    let pk = Parts::new(&mut kt[..]);
    team.for_chunks(heads, &|h| {
        // SAFETY: head h owns its block
        let blk = unsafe { pk.range(h * HEAD_DIM * nk, HEAD_DIM * nk) };
        let mut j0 = 0;
        while j0 < nk {
            let jn = (nk - j0).min(16);
            for dd in 0..HEAD_DIM {
                let row = &mut blk[dd * nk + j0..dd * nk + j0 + jn];
                for (jj, o) in row.iter_mut().enumerate() {
                    *o = k[(j0 + jj) * d + h * HEAD_DIM + dd];
                }
            }
            j0 += 16;
        }
    });
    let kt: &[f32] = kt;
    let qblocks = nq.div_ceil(QB);
    let po = Parts::new(&mut out[..]);
    team.for_chunks(heads * qblocks, &|t| {
        let (h, b) = (t / qblocks, t % qblocks);
        let (i0, i1) = (b * QB, ((b + 1) * QB).min(nq));
        let rows = i1 - i0;
        SCORES.with(|s| {
            let mut s = s.borrow_mut();
            s.resize(QB * nk + QB * HEAD_DIM, 0.0);
            let (sc, o) = s.split_at_mut(QB * nk);
            ops::gemm(
                rows,
                nk,
                HEAD_DIM,
                &q[i0 * d + h * HEAD_DIM..],
                d,
                &kt[h * HEAD_DIM * nk..],
                nk,
                sc,
                nk,
                false,
            );
            for r in 0..rows {
                ops::softmax(&mut sc[r * nk..(r + 1) * nk]);
            }
            let mut k0 = 0;
            while k0 < nk {
                let kn = (nk - k0).min(KB);
                ops::gemm(
                    rows,
                    HEAD_DIM,
                    kn,
                    &sc[k0..],
                    nk,
                    &v[k0 * d + h * HEAD_DIM..],
                    d,
                    o,
                    HEAD_DIM,
                    k0 > 0,
                );
                k0 += kn;
            }
            for r in 0..rows {
                // SAFETY: rows i0..i1 of head h's columns belong to this task only
                let dst = unsafe { po.range((i0 + r) * d + h * HEAD_DIM, HEAD_DIM) };
                dst.copy_from_slice(&o[r * HEAD_DIM..(r + 1) * HEAD_DIM]);
            }
        });
    });
}

/// The encoder's attention, for benchmarks.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn bench_attention(
    team: &Team,
    q: &[f32],
    k: &[f32],
    v: &[f32],
    nq: usize,
    nk: usize,
    d: usize,
    heads: usize,
    out: &mut [f32],
) {
    attention(team, q, k, v, nq, nk, d, heads, out, &mut Vec::new())
}

impl Encoder {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> Result<Encoder, String> {
        let m = Model::open(path)?;
        check_conv(&m, "/conv1/Conv_quant", 1, 1, 3)?;
        check_conv(&m, "/conv2/Conv_quant", 2, 1, 3)?;
        let conv1 = load_q(&m, team, kernel, "/conv1/Conv_quant")?;
        let conv2 = load_q(&m, team, kernel, "/conv2/Conv_quant")?;
        let pos = m.f32s("embed_positions.weight")?;
        let d = conv2.n;
        let n_mels = conv1.k / 3;
        if d % HEAD_DIM != 0 || pos.len() % d != 0 || conv2.k != d * 3 || conv1.n != d {
            return Err("Whisper encoder: unexpected shapes".into());
        }
        let n_ctx = pos.len() / d;
        let mut layers = Vec::new();
        loop {
            let l = layers.len();
            let p = format!("/layers.{l}");
            if m.node(&format!("{p}/self_attn/q_proj/MatMul_quant"))
                .is_err()
            {
                break;
            }
            layers.push(EncLayer {
                ln1: ln_params(&m, &format!("layers.{l}.self_attn_layer_norm"))?,
                q: load_q(
                    &m,
                    team,
                    kernel,
                    &format!("{p}/self_attn/q_proj/MatMul_quant"),
                )?,
                k: load_q(
                    &m,
                    team,
                    kernel,
                    &format!("{p}/self_attn/k_proj/MatMul_quant"),
                )?,
                v: load_q(
                    &m,
                    team,
                    kernel,
                    &format!("{p}/self_attn/v_proj/MatMul_quant"),
                )?,
                o: load_q(
                    &m,
                    team,
                    kernel,
                    &format!("{p}/self_attn/out_proj/MatMul_quant"),
                )?,
                ln2: ln_params(&m, &format!("layers.{l}.final_layer_norm"))?,
                fc1: load_q(&m, team, kernel, &format!("{p}/fc1/MatMul_quant"))?,
                fc2: load_q(&m, team, kernel, &format!("{p}/fc2/MatMul_quant"))?,
            });
        }
        if layers.is_empty() {
            return Err("Whisper encoder: no layers".into());
        }
        let ln = ln_params(&m, "layer_norm")?;
        // every product's shape, so a different export fails here, not in a run
        let ok = ln_fits(&ln, d)
            && layers.iter().all(|l| {
                [&l.q, &l.k, &l.v, &l.o]
                    .into_iter()
                    .all(|w| w.k == d && w.n == d)
                    && ffn_fits(&l.fc1, &l.fc2, d)
                    && l.fc1.n == layers[0].fc1.n
                    && ln_fits(&l.ln1, d)
                    && ln_fits(&l.ln2, d)
            });
        if !ok {
            return Err("Whisper encoder: unexpected layer shapes".into());
        }
        Ok(Encoder {
            kernel,
            conv1,
            conv2,
            pos,
            layers,
            ln,
            n_mels,
            frames: n_ctx * 2,
            n_ctx,
            d,
            heads: d / HEAD_DIM,
        })
    }

    /// mel: [n_mels][frames] (the ONNX input_features). Returns [n_ctx][d].
    pub fn forward(&self, team: &Team, mel: &[f32], cancel: Cancel) -> Result<Vec<f32>, Stop> {
        let (nm, nf, d, nc) = (self.n_mels, self.frames, self.d, self.n_ctx);
        if mel.len() != nm * nf {
            return Err(Stop);
        }
        let mut qa = QAct::new(self.kernel);
        // conv1 (k3, pad 1) on the quantized mel: rows t, columns c*3 + j
        let (lo, hi) = super::qgemm::minmax_par(team, mel);
        let (s0, z0) = super::qgemm::quant_params(lo, hi);
        let mut qmel = vec![0u8; mel.len()];
        super::qgemm::quant_slice(mel, s0, z0, &mut qmel);
        qa.build(team, nf, nm * 3, s0, z0, &|t, row| {
            for c in 0..nm {
                for j in 0..3 {
                    let tt = t as isize + j as isize - 1;
                    row[c * 3 + j] = if tt >= 0 && (tt as usize) < nf {
                        qmel[c * nf + tt as usize]
                    } else {
                        z0 as u8
                    };
                }
            }
        });
        let mut h1 = vec![0f32; nf * d];
        matmul(team, &qa, &self.conv1, &mut h1);
        ops::par_chunks(team, &mut h1, &|s| ops::gelu(s));
        trace("conv1", &h1);
        if cancel() {
            return Err(Stop);
        }
        // conv2 (k3, stride 2, pad 1)
        let (lo, hi) = super::qgemm::minmax_par(team, &h1);
        let (s1, z1) = super::qgemm::quant_params(lo, hi);
        let mut q1 = vec![0u8; h1.len()];
        {
            let pq = Parts::new(&mut q1[..]);
            team.for_chunks(nf, &|t| {
                // SAFETY: row t belongs to this chunk
                let r = unsafe { pq.range(t * d, d) };
                super::qgemm::quant_slice(&h1[t * d..(t + 1) * d], s1, z1, r);
            });
        }
        drop(h1);
        qa.build(team, nc, d * 3, s1, z1, &|t, row| {
            for j in 0..3 {
                let tt = (2 * t + j) as isize - 1;
                for c in 0..d {
                    row[c * 3 + j] = if tt >= 0 && (tt as usize) < nf {
                        q1[tt as usize * d + c]
                    } else {
                        z1 as u8
                    };
                }
            }
        });
        drop(q1);
        let mut x = vec![0f32; nc * d];
        matmul(team, &qa, &self.conv2, &mut x);
        ops::par_chunks(team, &mut x, &|s| ops::gelu(s));
        trace("conv2", &x);
        {
            let pos = &self.pos;
            let px = Parts::new(&mut x[..]);
            let n = x.len();
            team.for_chunks(n.div_ceil(16384), &|c| {
                let (s, e) = (c * 16384, ((c + 1) * 16384).min(n));
                // SAFETY: chunk c owns [s, e)
                let xs = unsafe { px.range(s, e - s) };
                ops::add_into(xs, &pos[s..e]);
            });
        }
        let mut h = vec![0f32; nc * d];
        let mut q = vec![0f32; nc * d];
        let mut k = vec![0f32; nc * d];
        let mut v = vec![0f32; nc * d];
        // every layer has the same feed-forward width (checked by load)
        let mut f = vec![0f32; nc * self.layers[0].fc1.n];
        let mut kt = Vec::new();
        trace("pos", &x);
        for (li, ly) in self.layers.iter().enumerate() {
            if cancel() {
                return Err(Stop);
            }
            let tl: usize = std::env::var("MAGI_NN_TRACE_LAYER")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let tr = |n: &str, t: &[f32]| {
                if li == tl {
                    trace(n, t)
                }
            };
            ops::layer_norm(team, &x, &ly.ln1.0, &ly.ln1.1, EPS, &mut h);
            tr("l0_ln1", &h);
            qa.quantize(team, &h, nc, d);
            matmul(team, &qa, &ly.q, &mut q);
            ops::par_chunks(team, &mut q, &|s| s.iter_mut().for_each(|v| *v *= 0.125));
            matmul(team, &qa, &ly.k, &mut k);
            matmul(team, &qa, &ly.v, &mut v);
            tr("l0_q", &q);
            tr("l0_k", &k);
            tr("l0_v", &v);
            attention(team, &q, &k, &v, nc, nc, d, self.heads, &mut h, &mut kt);
            tr("l0_att", &h);
            qa.quantize(team, &h, nc, d);
            matmul(team, &qa, &ly.o, &mut q);
            add_par(team, &mut x, &q);
            tr("l0_res1", &x);
            ops::layer_norm(team, &x, &ly.ln2.0, &ly.ln2.1, EPS, &mut h);
            tr("l0_ln2", &h);
            qa.quantize(team, &h, nc, d);
            matmul(team, &qa, &ly.fc1, &mut f);
            tr("l0_fc1", &f);
            ops::par_chunks(team, &mut f, &|s| ops::gelu(s));
            tr("l0_gelu", &f);
            qa.quantize(team, &f, nc, ly.fc1.n);
            matmul(team, &qa, &ly.fc2, &mut q);
            tr("l0_fc2", &q);
            add_par(team, &mut x, &q);
            trace(&format!("l{li}_out"), &x);
        }
        ops::layer_norm(team, &x, &self.ln.0, &self.ln.1, EPS, &mut h);
        trace("enc_out", &h);
        Ok(h)
    }
}

struct DecLayer {
    ln1: (Vec<f32>, Vec<f32>),
    q: QWeight,
    k: QWeight,
    v: QWeight,
    o: QWeight,
    ln2: (Vec<f32>, Vec<f32>),
    cq: QWeight,
    ck: QWeight,
    cv: QWeight,
    co: QWeight,
    ln3: (Vec<f32>, Vec<f32>),
    fc1: QWeight,
    fc2: QWeight,
}

pub struct Decoder {
    kernel: Kernel,
    emb_q: Vec<u8>,
    emb_scale: f32,
    emb_zp: i32,
    pos: Vec<f32>,
    layers: Vec<DecLayer>,
    ln: (Vec<f32>, Vec<f32>),
    /// float output projection [vocab][d] (embed_tokens.weight)
    head: Vec<f32>,
    pub vocab: usize,
    pub d: usize,
    heads: usize,
    pub max_pos: usize,
}

/// One utterance's decoder state: the audio's cross-attention keys/values
/// and the self-attention cache of the tokens so far.
pub struct DecState {
    cross_k: Vec<Vec<f32>>,
    cross_v: Vec<Vec<f32>>,
    n_audio: usize,
    self_k: Vec<Vec<f32>>,
    self_v: Vec<Vec<f32>>,
    pub len: usize,
}

impl Decoder {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> Result<Decoder, String> {
        let m = Model::open(path)?;
        let pre = "/model/decoder";
        let mut layers = Vec::new();
        loop {
            let l = layers.len();
            let p = format!("{pre}/layers.{l}");
            if m.node(&format!("{p}/self_attn/q_proj/MatMul_quant"))
                .is_err()
            {
                break;
            }
            let n = |s: &str| format!("{p}/{s}/MatMul_quant");
            let ln = |s: &str| ln_params(&m, &format!("model.decoder.layers.{l}.{s}"));
            layers.push(DecLayer {
                ln1: ln("self_attn_layer_norm")?,
                q: load_q(&m, team, kernel, &n("self_attn/q_proj"))?,
                k: load_q(&m, team, kernel, &n("self_attn/k_proj"))?,
                v: load_q(&m, team, kernel, &n("self_attn/v_proj"))?,
                o: load_q(&m, team, kernel, &n("self_attn/out_proj"))?,
                ln2: ln("encoder_attn_layer_norm")?,
                cq: load_q(&m, team, kernel, &n("encoder_attn/q_proj"))?,
                ck: load_q(&m, team, kernel, &n("encoder_attn/k_proj"))?,
                cv: load_q(&m, team, kernel, &n("encoder_attn/v_proj"))?,
                co: load_q(&m, team, kernel, &n("encoder_attn/out_proj"))?,
                ln3: ln("final_layer_norm")?,
                fc1: load_q(&m, team, kernel, &n("fc1"))?,
                fc2: load_q(&m, team, kernel, &n("fc2"))?,
            });
        }
        if layers.is_empty() {
            return Err("Whisper decoder: no layers".into());
        }
        let emb_name = "model.decoder.embed_tokens.weight_quantized";
        let emb_q = m.raw(emb_name)?.to_vec();
        let emb_scale = m.scalar_f32("model.decoder.embed_tokens.weight_scale")?;
        let (emb_zp, signed) = m.zero_point("model.decoder.embed_tokens.weight_zero_point")?;
        let head = m.f32s("model.decoder.embed_tokens.weight")?;
        let pos = m.f32s("model.decoder.embed_positions.weight")?;
        let d = layers[0].q.k;
        if signed
            || d == 0
            || d % HEAD_DIM != 0
            || head.len() % d != 0
            || emb_q.len() != head.len()
            || pos.len() % d != 0
        {
            return Err("Whisper decoder: unexpected shapes".into());
        }
        let ln = ln_params(&m, "model.decoder.layer_norm")?;
        // The audio's width is checked against the encoder's d by the caller.
        let ok = ln_fits(&ln, d)
            && layers.iter().all(|l| {
                [&l.q, &l.k, &l.v, &l.o, &l.cq, &l.ck, &l.cv, &l.co]
                    .into_iter()
                    .all(|w| w.k == d && w.n == d)
                    && ffn_fits(&l.fc1, &l.fc2, d)
                    && l.fc1.n == layers[0].fc1.n
                    && [&l.ln1, &l.ln2, &l.ln3].into_iter().all(|x| ln_fits(x, d))
            });
        if !ok {
            return Err("Whisper decoder: unexpected layer shapes".into());
        }
        Ok(Decoder {
            kernel,
            emb_q,
            emb_scale,
            emb_zp,
            max_pos: pos.len() / d,
            pos,
            layers,
            ln,
            vocab: head.len() / d,
            head,
            d,
            heads: d / HEAD_DIM,
        })
    }

    /// Cross-attention keys and values of the audio (enc: [n][d]).
    pub fn start(&self, team: &Team, enc: &[f32]) -> DecState {
        let d = self.d;
        let n = enc.len() / d;
        let mut qa = QAct::new(self.kernel);
        qa.quantize(team, enc, n, d);
        let mut st = DecState {
            cross_k: Vec::new(),
            cross_v: Vec::new(),
            n_audio: n,
            self_k: vec![Vec::new(); self.layers.len()],
            self_v: vec![Vec::new(); self.layers.len()],
            len: 0,
        };
        for ly in &self.layers {
            let mut k = vec![0f32; n * d];
            let mut v = vec![0f32; n * d];
            matmul(team, &qa, &ly.ck, &mut k);
            matmul(team, &qa, &ly.cv, &mut v);
            st.cross_k.push(k);
            st.cross_v.push(v);
        }
        st
    }

    /// Runs `tokens` (positions st.len..) through the decoder and appends
    /// them to the cache. For each index in `rows` (a position among
    /// `tokens`), the vocabulary logits are appended to `logits`.
    pub fn forward(
        &self,
        team: &Team,
        st: &mut DecState,
        tokens: &[i64],
        rows: &[usize],
        logits: &mut Vec<f32>,
    ) -> Result<(), Stop> {
        let (d, m) = (self.d, tokens.len());
        if m == 0 || st.len + m > self.max_pos {
            return Err(Stop);
        }
        let mut x = vec![0f32; m * d];
        for (i, &t) in tokens.iter().enumerate() {
            let t = usize::try_from(t)
                .ok()
                .filter(|&t| t < self.vocab)
                .ok_or(Stop)?;
            let e = &self.emb_q[t * d..(t + 1) * d];
            let p = &self.pos[(st.len + i) * d..(st.len + i + 1) * d];
            for j in 0..d {
                let emb = (e[j] as i32 - self.emb_zp) as f32 * self.emb_scale;
                x[i * d + j] = emb + p[j];
            }
        }
        let mut qa = QAct::new(self.kernel);
        let mut h = vec![0f32; m * d];
        let mut q = vec![0f32; m * d];
        let mut k = vec![0f32; m * d];
        let mut v = vec![0f32; m * d];
        let mut a = vec![0f32; m * d];
        // every layer has the same feed-forward width (checked by load)
        let mut f = vec![0f32; m * self.layers[0].fc1.n];
        let past = st.len;
        let heads = self.heads;
        for (li, ly) in self.layers.iter().enumerate() {
            // self-attention with the cache
            ops::layer_norm(team, &x, &ly.ln1.0, &ly.ln1.1, EPS, &mut h);
            qa.quantize(team, &h, m, d);
            matmul(team, &qa, &ly.q, &mut q);
            q.iter_mut().for_each(|v| *v *= 0.125);
            matmul(team, &qa, &ly.k, &mut k);
            matmul(team, &qa, &ly.v, &mut v);
            st.self_k[li].extend_from_slice(&k);
            st.self_v[li].extend_from_slice(&v);
            let (ck, cv) = (&st.self_k[li], &st.self_v[li]);
            let pa = Parts::new(&mut a[..]);
            team.for_chunks(m * heads, &|t| {
                let (i, hh) = (t / heads, t % heads);
                let n = past + i + 1;
                let qi = &q[i * d + hh * HEAD_DIM..i * d + (hh + 1) * HEAD_DIM];
                let mut sc: Vec<f32> = (0..n)
                    .map(|j| ops::dot(qi, &ck[j * d + hh * HEAD_DIM..j * d + (hh + 1) * HEAD_DIM]))
                    .collect();
                ops::softmax(&mut sc);
                // SAFETY: (row i, head hh) belongs to this task
                let o = unsafe { pa.range(i * d + hh * HEAD_DIM, HEAD_DIM) };
                o.fill(0.0);
                for (j, &p) in sc.iter().enumerate() {
                    ops::axpy(
                        o,
                        p,
                        &cv[j * d + hh * HEAD_DIM..j * d + (hh + 1) * HEAD_DIM],
                    );
                }
            });
            qa.quantize(team, &a, m, d);
            matmul(team, &qa, &ly.o, &mut h);
            ops::add_into(&mut x, &h);
            // cross-attention
            ops::layer_norm(team, &x, &ly.ln2.0, &ly.ln2.1, EPS, &mut h);
            qa.quantize(team, &h, m, d);
            matmul(team, &qa, &ly.cq, &mut q);
            q.iter_mut().for_each(|v| *v *= 0.125);
            let (xk, xv, na) = (&st.cross_k[li], &st.cross_v[li], st.n_audio);
            team.for_chunks(m * heads, &|t| {
                let (i, hh) = (t / heads, t % heads);
                let qi = &q[i * d + hh * HEAD_DIM..i * d + (hh + 1) * HEAD_DIM];
                let mut sc: Vec<f32> = (0..na)
                    .map(|j| ops::dot(qi, &xk[j * d + hh * HEAD_DIM..j * d + (hh + 1) * HEAD_DIM]))
                    .collect();
                ops::softmax(&mut sc);
                // SAFETY: (row i, head hh) belongs to this task
                let o = unsafe { pa.range(i * d + hh * HEAD_DIM, HEAD_DIM) };
                o.fill(0.0);
                for (j, &p) in sc.iter().enumerate() {
                    ops::axpy(
                        o,
                        p,
                        &xv[j * d + hh * HEAD_DIM..j * d + (hh + 1) * HEAD_DIM],
                    );
                }
            });
            qa.quantize(team, &a, m, d);
            matmul(team, &qa, &ly.co, &mut h);
            ops::add_into(&mut x, &h);
            // feed-forward
            ops::layer_norm(team, &x, &ly.ln3.0, &ly.ln3.1, EPS, &mut h);
            qa.quantize(team, &h, m, d);
            matmul(team, &qa, &ly.fc1, &mut f);
            ops::gelu(&mut f);
            qa.quantize(team, &f, m, ly.fc1.n);
            matmul(team, &qa, &ly.fc2, &mut h);
            ops::add_into(&mut x, &h);
        }
        st.len += m;
        ops::layer_norm(team, &x, &self.ln.0, &self.ln.1, EPS, &mut h);
        for &r in rows {
            if r >= m {
                return Err(Stop);
            }
            let row = &h[r * d..(r + 1) * d];
            let start = logits.len();
            logits.resize(start + self.vocab, 0.0);
            let out = Parts::new(&mut logits[start..]);
            const CH: usize = 512;
            let head = &self.head;
            let vocab = self.vocab;
            team.for_chunks(vocab.div_ceil(CH), &|c| {
                let (t0, t1) = (c * CH, ((c + 1) * CH).min(vocab));
                // SAFETY: tokens t0..t1 belong to chunk c only
                let o = unsafe { out.range(t0, t1 - t0) };
                for (o, t) in o.iter_mut().zip(t0..t1) {
                    *o = ops::dot(row, &head[t * d..(t + 1) * d]);
                }
            });
        }
        Ok(())
    }
}
