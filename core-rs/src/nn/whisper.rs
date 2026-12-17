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

/// Logits within this many nats of the best are always computed exactly
/// (`Head::screen`); the rest weigh at most e^-12 of the best each.
pub const EXACT_WINDOW: f32 = 12.0;

/// The output layer: the float weights [vocab][d] (embed_tokens.weight),
/// which give the exact logits, and an int8 copy of them for screening.
///
/// Int8 copy: row t is scale[t] q[t] + r with |r| <= err[t] elementwise
/// (symmetric, one scale per row). A hidden row h is rounded to 16 bits,
/// h = sh hq + u with |u| <= umax, and the screening value is
/// scale[t] sh (hq . q[t]), an exact integer sum scaled in f64. The exact
/// logit (`ops::dot` of h and the float row) differs from it by at most
///   err[t] sh ||hq||_1 + l1[t] umax + 1.1 d 2^-24 amax[t] ||h||_1
/// plus 2^-23 of the value (its rounding to f32): the weights' rounding,
/// the activations' rounding and the float rounding of the exact dot
/// product (each term of a d-long sum goes through fewer than d roundings
/// of relative size 2^-24). l1[t] and amax[t] are the row's L1 norm and
/// largest magnitude. A row that is not finite gets value 0 and an
/// unbounded radius, so it is always computed exactly.
pub struct Head {
    w: Vec<f32>,
    q: Vec<i8>,
    scale: Vec<f32>,
    /// per row, rounded up: err (f32::INFINITY: a row that is not finite),
    /// L1 norm, largest magnitude
    err: Vec<f32>,
    l1: Vec<f32>,
    amax: Vec<f32>,
    d: usize,
    vocab: usize,
}

/// f64 to f32 rounded up (for bounds).
fn up(x: f64) -> f32 {
    let f = x as f32;
    if (f as f64) < x {
        f.next_up()
    } else {
        f
    }
}

impl Head {
    /// The int8 copy of `w` ([vocab][d]) is made on the team.
    pub fn new(team: &Team, w: Vec<f32>, d: usize) -> Head {
        let vocab = w.len().checked_div(d).unwrap_or(0);
        let mut q = vec![0i8; vocab * d];
        let mut scale = vec![0f32; vocab];
        let mut err = vec![0f32; vocab];
        let mut l1 = vec![0f32; vocab];
        let mut amax = vec![0f32; vocab];
        const CH: usize = 256;
        {
            let pq = Parts::new(&mut q[..]);
            let (ps, pe, pl, pa) = (
                Parts::new(&mut scale[..]),
                Parts::new(&mut err[..]),
                Parts::new(&mut l1[..]),
                Parts::new(&mut amax[..]),
            );
            let w = &w;
            team.for_chunks(vocab.div_ceil(CH), &|c| {
                let (t0, t1) = (c * CH, ((c + 1) * CH).min(vocab));
                // SAFETY: rows t0..t1 belong to chunk c only
                let (q, sc, er, nl, nm) = unsafe {
                    (
                        pq.range(t0 * d, (t1 - t0) * d),
                        ps.range(t0, t1 - t0),
                        pe.range(t0, t1 - t0),
                        pl.range(t0, t1 - t0),
                        pa.range(t0, t1 - t0),
                    )
                };
                for (r, t) in (t0..t1).enumerate() {
                    let row = &w[t * d..(t + 1) * d];
                    if !row.iter().all(|x| x.is_finite()) {
                        // value 0, unbounded radius: always computed exactly
                        er[r] = f32::INFINITY;
                        continue;
                    }
                    let mx = row.iter().fold(0f32, |m, &x| m.max(x.abs()));
                    let s = if mx > 0.0 { mx / 127.0 } else { 1.0 };
                    let (mut e, mut n1) = (0f64, 0f64);
                    for (o, &x) in q[r * d..(r + 1) * d].iter_mut().zip(row) {
                        let v = (x / s).round().clamp(-127.0, 127.0);
                        *o = v as i8;
                        // exact in f64: an int8 value times an f32
                        e = e.max((x as f64 - v as f64 * s as f64).abs());
                        n1 += (x as f64).abs();
                    }
                    sc[r] = s;
                    er[r] = up(e);
                    nl[r] = up(n1 * (1.0 + 1e-12));
                    nm[r] = mx;
                }
            });
        }
        Head {
            w,
            q,
            scale,
            err,
            l1,
            amax,
            d,
            vocab,
        }
    }

    pub fn vocab(&self) -> usize {
        self.vocab
    }

    /// The exact logits of hidden row `h`, appended to `out`.
    pub fn logits(&self, team: &Team, h: &[f32], out: &mut Vec<f32>) {
        let (d, vocab) = (self.d, self.vocab);
        let row = &h[..d];
        let start = out.len();
        out.resize(start + vocab, 0.0);
        let po = Parts::new(&mut out[start..]);
        const CH: usize = 512;
        let w = &self.w;
        team.for_chunks(vocab.div_ceil(CH), &|c| {
            let (t0, t1) = (c * CH, ((c + 1) * CH).min(vocab));
            // SAFETY: tokens t0..t1 belong to chunk c only
            let o = unsafe { po.range(t0, t1 - t0) };
            for (o, t) in o.iter_mut().zip(t0..t1) {
                *o = ops::dot(row, &w[t * d..(t + 1) * d]);
            }
        });
    }

    /// Screens the vocabulary for hidden row `h` (see `Screened`): values
    /// and radii for every token from the int8 copy, then the exact logit of
    /// every token that may lie within EXACT_WINDOW nats of the best.
    pub fn screen(&self, team: &Team, h: &[f32], s: &mut Screened) {
        let (d, vocab) = (self.d, self.vocab);
        s.h.clear();
        s.h.extend_from_slice(&h[..d]);
        s.val.clear();
        s.val.resize(vocab, 0.0);
        s.rad.clear();
        s.rad.resize(vocab, 0.0);
        let h1: f64 = s.h.iter().map(|&x| (x as f64).abs()).sum();
        if !h1.is_finite() {
            // nothing can be bounded: every logit exactly (radius 0)
            let mut out = std::mem::take(&mut s.val);
            out.clear();
            self.logits(team, &s.h, &mut out);
            s.val = out;
            return;
        }
        // h in 16 bits: h = sh hq + u, |u| <= umax
        let hmax = s.h.iter().fold(0f32, |m, &x| m.max(x.abs()));
        let sh = if hmax > 0.0 { hmax / 32767.0 } else { 1.0 };
        s.hq.clear();
        s.hq.extend(
            s.h.iter()
                .map(|&x| (x / sh).round().clamp(-32767.0, 32767.0) as i16),
        );
        let (mut umax, mut hq1) = (0f64, 0f64);
        for (&x, &v) in s.h.iter().zip(&s.hq) {
            umax = umax.max((x as f64 - v as f64 * sh as f64).abs());
            hq1 += (v as f64).abs();
        }
        let slack = 1.0 + 1e-6;
        let (ce, cl, cm) = (
            sh as f64 * hq1 * slack,
            umax * slack,
            1.1 * d as f64 * (-24f64).exp2() * h1 * slack,
        );
        const CH: usize = 512;
        let nch = vocab.div_ceil(CH);
        // each chunk's highest lower bound
        let mut top = vec![f64::NEG_INFINITY; nch];
        {
            let (pv, pr, pt) = (
                Parts::new(&mut s.val[..]),
                Parts::new(&mut s.rad[..]),
                Parts::new(&mut top[..]),
            );
            let hq = &s.hq;
            team.for_chunks(nch, &|c| {
                let (t0, t1) = (c * CH, ((c + 1) * CH).min(vocab));
                // SAFETY: tokens t0..t1 and slot c belong to chunk c only
                let (v, r, tp) =
                    unsafe { (pv.range(t0, t1 - t0), pr.range(t0, t1 - t0), pt.range(c, 1)) };
                let mut best = f64::NEG_INFINITY;
                for (i, t) in (t0..t1).enumerate() {
                    let e = self.err[t];
                    let (a, rd) = if e.is_infinite() {
                        (0.0, f32::INFINITY)
                    } else {
                        let dot = ops::dot_i16_i8(hq, &self.q[t * d..(t + 1) * d]);
                        let a = (dot as f64 * self.scale[t] as f64 * sh as f64) as f32;
                        let b = e as f64 * ce
                            + self.l1[t] as f64 * cl
                            + self.amax[t] as f64 * cm
                            + (a as f64).abs() * (-23f64).exp2();
                        (a, if b == 0.0 { 0.0 } else { up(b) })
                    };
                    v[i] = a;
                    r[i] = rd;
                    let lo = a as f64 - rd as f64;
                    if lo > best {
                        best = lo;
                    }
                }
                tp[0] = best;
            });
        }
        let m = top.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
        let floor = m - EXACT_WINDOW as f64;
        let mut cand = std::mem::take(&mut s.cand);
        cand.clear();
        cand.extend((0..vocab).filter(|&t| s.upper(t) >= floor));
        self.settle(team, s, &cand);
        s.cand = cand;
    }

    /// Computes the exact logits of `toks` that are not exact yet.
    fn settle(&self, team: &Team, s: &mut Screened, toks: &[usize]) {
        let d = self.d;
        let need: Vec<usize> = toks.iter().copied().filter(|&t| s.rad[t] != 0.0).collect();
        let mut ex = vec![0f32; need.len()];
        if need.len() <= 16 {
            for (o, &t) in ex.iter_mut().zip(&need) {
                *o = ops::dot(&s.h, &self.w[t * d..(t + 1) * d]);
            }
        } else {
            const CH: usize = 32;
            let pe = Parts::new(&mut ex[..]);
            let (h, need) = (&s.h, &need);
            team.for_chunks(need.len().div_ceil(CH), &|c| {
                let (i0, i1) = (c * CH, ((c + 1) * CH).min(need.len()));
                // SAFETY: entries i0..i1 belong to chunk c only
                let o = unsafe { pe.range(i0, i1 - i0) };
                for (o, &t) in o.iter_mut().zip(&need[i0..i1]) {
                    *o = ops::dot(h, &self.w[t * d..(t + 1) * d]);
                }
            });
        }
        for (&t, &x) in need.iter().zip(&ex) {
            s.val[t] = x;
            s.rad[t] = 0.0;
        }
    }
}

/// One step's logits from `Head::screen`. Each token has a value and a
/// radius: its exact logit (what `Head::logits` gives, bit for bit) lies in
/// value ± radius, and the radius is 0 where the value is that exact logit.
/// After `screen`, every token whose logit may be within EXACT_WINDOW nats
/// of the highest is exact; `best` makes the candidates of a choice exact,
/// so it chooses the token a scan of the exact logits would.
#[derive(Default)]
pub struct Screened {
    h: Vec<f32>,
    hq: Vec<i16>,
    val: Vec<f32>,
    rad: Vec<f32>,
    cand: Vec<usize>,
}

impl Screened {
    fn lower(&self, t: usize) -> f64 {
        self.val[t] as f64 - self.rad[t] as f64
    }

    fn upper(&self, t: usize) -> f64 {
        self.val[t] as f64 + self.rad[t] as f64
    }

    pub fn len(&self) -> usize {
        self.val.len()
    }

    pub fn is_empty(&self) -> bool {
        self.val.is_empty()
    }

    /// The first token in 0..n whose exact logit is the highest above -1e30
    /// among those `keep` accepts, with that logit; None when there is none.
    /// A token whose upper bound is below the highest lower bound of the
    /// accepted tokens cannot be the highest, so only the others are made
    /// exact and compared, in token order.
    pub fn best(
        &mut self,
        head: &Head,
        team: &Team,
        n: usize,
        keep: &mut dyn FnMut(usize) -> bool,
    ) -> Option<(usize, f32)> {
        let n = n.min(self.val.len());
        let mut lo = f64::NEG_INFINITY;
        for t in 0..n {
            let l = self.lower(t);
            if l > lo && keep(t) {
                lo = l;
            }
        }
        let mut cand = std::mem::take(&mut self.cand);
        cand.clear();
        cand.extend((0..n).filter(|&t| self.upper(t) >= lo && keep(t)));
        head.settle(team, self, &cand);
        let (mut best, mut bv) = (None, -1e30f32);
        for &t in &cand {
            let x = self.val[t];
            if x > bv {
                bv = x;
                best = Some(t);
            }
        }
        self.cand = cand;
        best.map(|t| (t, bv))
    }

    /// The highest logit (at least -1e30) and the sum of exp(logit - highest)
    /// in f64 over the vocabulary. The highest is exact; tokens more than
    /// EXACT_WINDOW nats below it count with their int8 values.
    pub fn norm(&self, team: &Team) -> (f32, f64) {
        let mx = self.val.iter().fold(-1e30f32, |a, &b| a.max(b));
        const CH: usize = 4096;
        let n = self.val.len();
        let nch = n.div_ceil(CH);
        let mut part = vec![0f64; nch];
        {
            let pp = Parts::new(&mut part[..]);
            team.for_chunks(nch, &|c| {
                let (t0, t1) = (c * CH, ((c + 1) * CH).min(n));
                // SAFETY: slot c belongs to chunk c only
                let p = unsafe { pp.range(c, 1) };
                p[0] = self.val[t0..t1]
                    .iter()
                    .map(|&v| ((v - mx) as f64).exp())
                    .sum();
            });
        }
        (mx, part.iter().sum())
    }
}

pub struct Decoder {
    kernel: Kernel,
    emb_q: Vec<u8>,
    emb_scale: f32,
    emb_zp: i32,
    pos: Vec<f32>,
    layers: Vec<DecLayer>,
    ln: (Vec<f32>, Vec<f32>),
    head: Head,
    pub vocab: usize,
    pub d: usize,
    heads: usize,
    pub max_pos: usize,
}

/// One utterance's decoder state: the audio's cross-attention keys/values
/// and the self-attention cache of the tokens so far.
pub struct DecState {
    /// per layer, head by head: [heads][n_audio][64], so that one head's
    /// keys (values) are read as one stream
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
            head: Head::new(team, head, d),
            d,
            heads: d / HEAD_DIM,
        })
    }

    /// The output layer.
    pub fn head(&self) -> &Head {
        &self.head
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
        let mut x = vec![0f32; n * d];
        for ly in &self.layers {
            matmul(team, &qa, &ly.ck, &mut x);
            st.cross_k.push(self.by_head(team, &x, n));
            matmul(team, &qa, &ly.cv, &mut x);
            st.cross_v.push(self.by_head(team, &x, n));
        }
        st
    }

    /// Rows [n][d] reordered head by head: [heads][n][64].
    fn by_head(&self, team: &Team, x: &[f32], n: usize) -> Vec<f32> {
        let d = self.d;
        let mut out = vec![0f32; n * d];
        let po = Parts::new(&mut out[..]);
        team.for_chunks(self.heads, &|hh| {
            // SAFETY: head hh's block belongs to this task only
            let o = unsafe { po.range(hh * n * HEAD_DIM, n * HEAD_DIM) };
            for (j, dst) in o.chunks_exact_mut(HEAD_DIM).enumerate() {
                dst.copy_from_slice(&x[j * d + hh * HEAD_DIM..j * d + (hh + 1) * HEAD_DIM]);
            }
        });
        out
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
        let mut h = Vec::new();
        self.forward_hidden(team, st, tokens, rows, &mut h)?;
        for row in h.chunks_exact(self.d) {
            self.head.logits(team, row, logits);
        }
        Ok(())
    }

    /// `forward` up to the output layer: for each index in `rows`, the
    /// final normalized hidden row (d values) is appended to `hidden`.
    pub fn forward_hidden(
        &self,
        team: &Team,
        st: &mut DecState,
        tokens: &[i64],
        rows: &[usize],
        hidden: &mut Vec<f32>,
    ) -> Result<(), Stop> {
        let (d, m) = (self.d, tokens.len());
        if m == 0 || st.len + m > self.max_pos || rows.iter().any(|&r| r >= m) {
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
                let blk = hh * na * HEAD_DIM..(hh + 1) * na * HEAD_DIM;
                SCORES.with(|sc| {
                    let mut sc = sc.borrow_mut();
                    sc.clear();
                    sc.resize(na, 0.0);
                    ops::dots(qi, &xk[blk.clone()], &mut sc);
                    ops::softmax(&mut sc);
                    // SAFETY: (row i, head hh) belongs to this task
                    let o = unsafe { pa.range(i * d + hh * HEAD_DIM, HEAD_DIM) };
                    o.fill(0.0);
                    ops::axpys(o, &sc, &xv[blk]);
                });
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
            hidden.extend_from_slice(&h[r * d..(r + 1) * d]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// The choice of a plain scan of the exact logits (as the greedy search did).
    fn scan(ex: &[f32], n: usize, keep: &dyn Fn(usize) -> bool) -> Option<(usize, f32)> {
        let (mut best, mut bv) = (None, -1e30f32);
        for (t, &x) in ex[..n].iter().enumerate() {
            if x > bv && keep(t) {
                bv = x;
                best = Some(t);
            }
        }
        best.map(|t| (t, bv))
    }

    #[test]
    fn screened_choices_are_those_of_the_exact_logits() {
        let team = Team::new(3, "t").unwrap();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for &(vocab, d) in &[(3001usize, 80usize), (1500, 64), (700, 33)] {
            let mut w: Vec<f32> = (0..vocab * d).map(|_| rng.next() * 0.2).collect();
            // a zero row, two equal rows (a tie), one row with an outlier
            w[5 * d..6 * d].fill(0.0);
            let r10: Vec<f32> = w[10 * d..11 * d].to_vec();
            w[11 * d..12 * d].copy_from_slice(&r10);
            w[20 * d] = 3.0;
            let head = Head::new(&team, w.clone(), d);
            assert_eq!(head.vocab(), vocab);
            let mut s = Screened::default();
            for case in 0..12 {
                let h: Vec<f32> = match case {
                    // aligned with the tied rows: they are the best
                    0 => r10.iter().map(|&x| x * 40.0).collect(),
                    1 => vec![0.0; d],
                    _ => (0..d).map(|_| rng.next() * (case as f32)).collect(),
                };
                let mut ex = Vec::new();
                head.logits(&team, &h, &mut ex);
                head.screen(&team, &h, &mut s);
                let emax = ex.iter().fold(-1e30f32, |a, &b| a.max(b));
                for (t, &e) in ex.iter().enumerate() {
                    let (v, r) = (s.val[t] as f64, s.rad[t] as f64);
                    assert!((e as f64 - v).abs() <= r, "bound at {t}: {e} vs {v} ± {r}");
                    if r == 0.0 {
                        assert_eq!(e.to_bits(), s.val[t].to_bits(), "exact value at {t}");
                    }
                    if e >= emax - EXACT_WINDOW {
                        assert_eq!(s.rad[t], 0.0, "token {t} in the window is not exact");
                    }
                }
                let keeps: [&dyn Fn(usize) -> bool; 5] = [
                    &|_| true,
                    &|t| t % 2 == 0,
                    &|t| t % 7 == 3,
                    &|t| t != 10,
                    &|_| false,
                ];
                for keep in keeps {
                    for n in [vocab, vocab / 3, 12, 1, 0] {
                        let want = scan(&ex, n, keep);
                        let got = s.best(&head, &team, n, &mut |t| keep(t));
                        assert_eq!(
                            got.map(|(t, x)| (t, x.to_bits())),
                            want.map(|(t, x)| (t, x.to_bits())),
                            "case {case}, n {n}"
                        );
                    }
                }
                if case == 0 {
                    assert_eq!(s.best(&head, &team, vocab, &mut |_| true).unwrap().0, 10);
                    assert_eq!(s.best(&head, &team, vocab, &mut |t| t != 10).unwrap().0, 11);
                }
                // the normalizer: the exact highest logit, the rest within the radii
                let (mx, se) = s.norm(&team);
                assert_eq!(mx.to_bits(), emax.to_bits());
                let exact_se: f64 = ex.iter().map(|&v| ((v - emax) as f64).exp()).sum();
                let slack: f64 = (0..vocab)
                    .filter(|&t| s.rad[t] != 0.0)
                    .map(|t| ((ex[t] - emax) as f64).exp() * ((s.rad[t] as f64).exp() - 1.0))
                    .sum();
                assert!(
                    (se - exact_se).abs() <= slack + 1e-9 * exact_se,
                    "normalizer {se} vs {exact_se}"
                );
            }
        }
    }

    #[test]
    fn a_row_that_is_not_finite_is_always_exact() {
        let team = Team::new(2, "t").unwrap();
        let (vocab, d) = (400usize, 48usize);
        let mut w: Vec<f32> = (0..vocab * d)
            .map(|i| ((i * 29 % 89) as f32 - 44.0) * 0.01)
            .collect();
        w[7 * d + 3] = f32::INFINITY;
        w[9 * d + 1] = f32::NAN;
        let head = Head::new(&team, w, d);
        let mut s = Screened::default();
        for h in [
            vec![0.0f32; d],
            (0..d).map(|j| (j as f32 - 20.0) * 0.1).collect(),
        ] {
            let mut ex = Vec::new();
            head.logits(&team, &h, &mut ex);
            head.screen(&team, &h, &mut s);
            for t in [7, 9] {
                assert_eq!(s.rad[t], 0.0);
                assert_eq!(s.val[t].to_bits(), ex[t].to_bits());
            }
            let want = scan(&ex, vocab, &|_| true);
            let got = s.best(&head, &team, vocab, &mut |_| true);
            assert_eq!(
                got.map(|(t, x)| (t, x.to_bits())),
                want.map(|(t, x)| (t, x.to_bits()))
            );
            let (mx, se) = s.norm(&team);
            let emax = ex.iter().fold(-1e30f32, |a, &b| a.max(b));
            assert_eq!(mx.to_bits(), emax.to_bits());
            let exact_se: f64 = ex.iter().map(|&v| ((v - emax) as f64).exp()).sum();
            assert_eq!(se.is_nan(), exact_se.is_nan());
        }
    }

    #[test]
    fn a_hidden_row_that_cannot_be_bounded_gives_exact_logits() {
        let team = Team::new(2, "t").unwrap();
        let (vocab, d) = (300usize, 40usize);
        let w: Vec<f32> = (0..vocab * d)
            .map(|i| ((i * 31 % 97) as f32 - 48.0) * 0.01)
            .collect();
        let head = Head::new(&team, w, d);
        let mut h = vec![0.5f32; d];
        h[3] = f32::INFINITY;
        let mut ex = Vec::new();
        head.logits(&team, &h, &mut ex);
        let mut s = Screened::default();
        head.screen(&team, &h, &mut s);
        assert!(s.rad.iter().all(|&r| r == 0.0));
        assert!(ex
            .iter()
            .zip(&s.val)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
    }
}
