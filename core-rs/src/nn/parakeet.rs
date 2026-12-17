//! Parakeet TDT 0.6B (Japanese) in Rust, with the weights of the int8 ONNX
//! exports encoder.int8.onnx (FastConformer) and decoder_joint.int8.onnx
//! (LSTM prediction network and joint).
//!
//! Every step follows the exported graphs: per-tensor u8 quantization of
//! each integer product's input (exact, see qgemm), the 2-D subsampling
//! convolutions, the Conformer layers (two half-step feed-forward modules,
//! self-attention with relative positions, a convolution module) and the
//! decoder's dynamically quantized LSTM. The input always has its full
//! length, so the graph's padding masks are all ones and are left out.
//!
//! The decoder is split where its parts can be reused: the projection of an
//! encoder frame, the prediction network (it depends only on the last token
//! and the LSTM state) and the joint. Every row of a batch is quantized on
//! its own, so a batch gives the numbers of one ONNX call per row.

use super::onnx::{Model, INT8, UINT8};
use super::qgemm::{matmul, minmax_par, quant_params, quant_slice, Kernel, QAct, QWeight};
use super::{add_par, ln_params, load_q, ops, trace, Cancel, Stop};
use crate::team::Parts;
use crate::team::Team;
use std::cell::RefCell;

/// The graph's layer norm epsilon (1e-5 as an f32).
const EPS: f32 = 1e-5;
/// Mel bins of the encoder input.
pub const N_MELS: usize = 80;

/// Depthwise convolution with integer weights: `taps` weights per channel.
struct DwConv {
    ch: usize,
    taps: usize,
    /// [taps][ch]: weight minus its zero point
    w: Vec<i32>,
    scale: f32,
    bias: Vec<f32>,
}

impl DwConv {
    fn load(
        m: &Model,
        node: &str,
        ch: usize,
        kernel: &[i64],
        stride: i64,
        pad: i64,
    ) -> Result<DwConv, String> {
        let n = m.node(node)?;
        let dims = kernel.len();
        let ok = n.op == "ConvInteger"
            && n.int("group", 1) == ch as i64
            && n.ints("kernel_shape") == kernel
            && n.ints("strides") == vec![stride; dims]
            && n.ints("pads") == vec![pad; 2 * dims]
            && n.ints("dilations").iter().all(|&d| d == 1);
        if !ok {
            return Err(format!("{node}: not the expected depthwise convolution"));
        }
        let taps: usize = kernel.iter().map(|&k| k.max(0) as usize).product();
        let s = m.qweight(node)?;
        let raw = m.raw(&s.name)?;
        if raw.len() != ch * taps {
            return Err(format!("{node}: weight size"));
        }
        let mut w = vec![0i32; taps * ch];
        for c in 0..ch {
            for t in 0..taps {
                let b = raw[c * taps + t];
                let v = if s.signed { b as i8 as i32 } else { b as i32 };
                w[t * ch + c] = v - s.zp;
            }
        }
        let bias = s
            .bias
            .filter(|b| b.len() == ch)
            .ok_or_else(|| format!("{node}: bias"))?;
        Ok(DwConv {
            ch,
            taps,
            w,
            scale: s.scale,
            bias,
        })
    }

    /// 3x3, stride 2, padding 1 on quantized [t][f][ch] values (zero
    /// point z, scale sx); returns the output's (t, f) and fills
    /// out[t2][f2][ch] with acc * (sx * w_scale) + bias.
    #[allow(clippy::too_many_arguments)]
    fn run_2d(
        &self,
        team: &Team,
        q: &[u8],
        z: i32,
        sx: f32,
        t: usize,
        f: usize,
        out: &mut Vec<f32>,
    ) -> (usize, usize) {
        let (t2, f2) = ((t - 1) / 2 + 1, (f - 1) / 2 + 1);
        let c = self.ch;
        out.clear();
        out.resize(t2 * f2 * c, 0.0);
        let s = sx * self.scale;
        let po = Parts::new(&mut out[..]);
        team.for_chunks(t2, &|i| {
            let mut acc = vec![0i32; c];
            for j in 0..f2 {
                acc.fill(0);
                for kh in 0..3 {
                    let Some(ti) = (2 * i + kh).checked_sub(1).filter(|&v| v < t) else {
                        continue;
                    };
                    for kw in 0..3 {
                        let Some(fj) = (2 * j + kw).checked_sub(1).filter(|&v| v < f) else {
                            continue;
                        };
                        let x = &q[(ti * f + fj) * c..(ti * f + fj + 1) * c];
                        let w = &self.w[(kh * 3 + kw) * c..(kh * 3 + kw + 1) * c];
                        for ((a, &xv), &wv) in acc.iter_mut().zip(x).zip(w) {
                            *a += (xv as i32 - z) * wv;
                        }
                    }
                }
                // SAFETY: output row i belongs to this task only
                let o = unsafe { po.range((i * f2 + j) * c, c) };
                for ((o, &a), &b) in o.iter_mut().zip(&acc).zip(&self.bias) {
                    *o = a as f32 * s + b;
                }
            }
        });
        (t2, f2)
    }

    /// 1-D, stride 1, `taps` wide, padded with (taps-1)/2 zeros on each side,
    /// on quantized [t][ch] values; out[t][ch].
    fn run_1d(&self, team: &Team, q: &[u8], z: i32, sx: f32, t: usize, out: &mut [f32]) {
        let (c, k) = (self.ch, self.taps);
        let pad = (k - 1) / 2;
        let s = sx * self.scale;
        let po = Parts::new(&mut out[..]);
        const ROWS: usize = 8;
        team.for_chunks(t.div_ceil(ROWS), &|blk| {
            let mut acc = vec![0i32; c];
            for i in blk * ROWS..((blk + 1) * ROWS).min(t) {
                acc.fill(0);
                for j in 0..k {
                    let Some(ti) = (i + j).checked_sub(pad).filter(|&v| v < t) else {
                        continue;
                    };
                    let x = &q[ti * c..(ti + 1) * c];
                    let w = &self.w[j * c..(j + 1) * c];
                    for ((a, &xv), &wv) in acc.iter_mut().zip(x).zip(w) {
                        *a += (xv as i32 - z) * wv;
                    }
                }
                // SAFETY: row i belongs to this task only
                let o = unsafe { po.range(i * c, c) };
                for ((o, &a), &b) in o.iter_mut().zip(&acc).zip(&self.bias) {
                    *o = a as f32 * s + b;
                }
            }
        });
    }
}

/// Per-tensor quantization of `x` into `q` (DynamicQuantizeLinear); returns (scale, zero point).
fn quantize_all(team: &Team, x: &[f32], q: &mut Vec<u8>) -> (f32, i32) {
    let (lo, hi) = minmax_par(team, x);
    let (s, z) = quant_params(lo, hi);
    q.clear();
    q.resize(x.len(), 0);
    const CH: usize = 16384;
    let pq = Parts::new(&mut q[..]);
    team.for_chunks(x.len().div_ceil(CH), &|c| {
        let (a, b) = (c * CH, ((c + 1) * CH).min(x.len()));
        // SAFETY: chunk c owns [a, b)
        let o = unsafe { pq.range(a, b - a) };
        quant_slice(&x[a..b], s, z, o);
    });
    (s, z)
}

fn relu(team: &Team, x: &mut [f32]) {
    ops::par_chunks(team, x, &|s| s.iter_mut().for_each(|v| *v = v.max(0.0)));
}

struct Layer {
    ln_ff1: (Vec<f32>, Vec<f32>),
    ff1_up: QWeight,
    ff1_down: QWeight,
    ff1_scale: f32,
    ln_att: (Vec<f32>, Vec<f32>),
    q: QWeight,
    k: QWeight,
    v: QWeight,
    pos: QWeight,
    bias_u: Vec<f32>,
    bias_v: Vec<f32>,
    att_div: f32,
    out: QWeight,
    ln_conv: (Vec<f32>, Vec<f32>),
    pw1: QWeight,
    dw: DwConv,
    pw2: QWeight,
    ln_ff2: (Vec<f32>, Vec<f32>),
    ff2_up: QWeight,
    ff2_down: QWeight,
    ff2_scale: f32,
    ln_out: (Vec<f32>, Vec<f32>),
}

pub struct Encoder {
    kernel: Kernel,
    conv0: QWeight,
    dw2: DwConv,
    pw3: QWeight,
    dw5: DwConv,
    pw6: QWeight,
    out: QWeight,
    xscale: f32,
    /// relative position table [rows][d]; row `center - 1 - r` is position r
    pos: Vec<f32>,
    center: usize,
    layers: Vec<Layer>,
    /// subsampling channels (256)
    ch: usize,
    pub n_mels: usize,
    pub d: usize,
    heads: usize,
}

/// The second input of node `name` as a float scalar (a Constant).
fn const_input(m: &Model, name: &str, idx: usize) -> Result<f32, String> {
    let n = m.node(name)?;
    let x = n
        .inputs
        .get(idx)
        .ok_or_else(|| format!("{name}: input {idx}"))?;
    m.scalar_f32(x)
}

/// An integer scalar Constant.
fn const_int(m: &Model, name: &str) -> Result<i64, String> {
    match m.i64s(name)?.as_slice() {
        [v] => Ok(*v),
        _ => Err(format!("{name}: not a scalar")),
    }
}

thread_local! {
    static SCRATCH: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// Query rows per attention task (a multiple of the gemm tile's 6 rows).
const QB: usize = 24;
/// Keys per block of the probabilities-times-values product.
const KB: usize = 128;

/// Self-attention with relative positions (NeMo's RelPositionMultiHeadAttention):
/// for head h, score[i][j] = ((q_i + u) . k_j + (q_i + v) . p[t-1-i+j]) / div,
/// softmax over j, out_i = sum_j a_ij v_j. q, k, v, out: [t][d];
/// p: [2t-1][d] (relative positions t-1 down to -(t-1)).
#[allow(clippy::too_many_arguments)]
fn rel_attention(
    team: &Team,
    q: &[f32],
    k: &[f32],
    v: &[f32],
    p: &[f32],
    bu: &[f32],
    bv: &[f32],
    t: usize,
    d: usize,
    heads: usize,
    div: f32,
    out: &mut [f32],
    kt: &mut Vec<f32>,
    pt: &mut Vec<f32>,
) {
    let dk = d / heads;
    let np = 2 * t - 1;
    // keys and positions transposed per head: [h][dim][j]
    kt.clear();
    kt.resize(heads * dk * t, 0.0);
    pt.clear();
    pt.resize(heads * dk * np, 0.0);
    let (pk, pp) = (Parts::new(&mut kt[..]), Parts::new(&mut pt[..]));
    team.for_chunks(2 * heads, &|task| {
        let (h, is_pos) = (task % heads, task >= heads);
        let (src, n, dst) = if is_pos { (p, np, &pp) } else { (k, t, &pk) };
        // SAFETY: head h's block of one of the two buffers belongs to this task
        let blk = unsafe { dst.range(h * dk * n, dk * n) };
        let mut j0 = 0;
        while j0 < n {
            let jn = (n - j0).min(16);
            for dd in 0..dk {
                let row = &mut blk[dd * n + j0..dd * n + j0 + jn];
                for (jj, o) in row.iter_mut().enumerate() {
                    *o = src[(j0 + jj) * d + h * dk + dd];
                }
            }
            j0 += 16;
        }
    });
    let (kt, pt): (&[f32], &[f32]) = (kt, pt);
    let qblocks = t.div_ceil(QB);
    let po = Parts::new(&mut out[..]);
    team.for_chunks(heads * qblocks, &|task| {
        let (h, b) = (task / qblocks, task % qblocks);
        let (i0, i1) = (b * QB, ((b + 1) * QB).min(t));
        let rows = i1 - i0;
        let wn = t + rows - 1;
        SCRATCH.with(|s| {
            let mut s = s.borrow_mut();
            s.resize(2 * QB * dk + QB * t + QB * (t + QB) + QB * dk, 0.0);
            let (qu, rest) = s.split_at_mut(QB * dk);
            let (qv, rest) = rest.split_at_mut(QB * dk);
            let (sc, rest) = rest.split_at_mut(QB * t);
            let (bw, o) = rest.split_at_mut(QB * (t + QB));
            for r in 0..rows {
                let qr = &q[(i0 + r) * d + h * dk..(i0 + r) * d + (h + 1) * dk];
                for dd in 0..dk {
                    qu[r * dk + dd] = qr[dd] + bu[h * dk + dd];
                    qv[r * dk + dd] = qr[dd] + bv[h * dk + dd];
                }
            }
            ops::gemm(rows, t, dk, qu, dk, &kt[h * dk * t..], t, sc, t, false);
            // the positions rows i0..i1 use: columns t-i1 .. 2t-1-i0
            let c0 = t - i1;
            ops::gemm(
                rows,
                wn,
                dk,
                qv,
                dk,
                &pt[h * dk * np + c0..],
                np,
                bw,
                wn,
                false,
            );
            for r in 0..rows {
                let off = rows - 1 - r;
                let srow = &mut sc[r * t..(r + 1) * t];
                for (j, x) in srow.iter_mut().enumerate() {
                    *x = (*x + bw[r * wn + off + j]) / div;
                }
                ops::softmax(srow);
            }
            let mut k0 = 0;
            while k0 < t {
                let kn = (t - k0).min(KB);
                ops::gemm(
                    rows,
                    dk,
                    kn,
                    &sc[k0..],
                    t,
                    &v[k0 * d + h * dk..],
                    d,
                    o,
                    dk,
                    k0 > 0,
                );
                k0 += kn;
            }
            for r in 0..rows {
                // SAFETY: rows i0..i1 of head h's columns belong to this task only
                let dst = unsafe { po.range((i0 + r) * d + h * dk, dk) };
                dst.copy_from_slice(&o[r * dk..(r + 1) * dk]);
            }
        });
    });
}

impl Encoder {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> Result<Encoder, String> {
        let m = Model::open(path)?;
        let pc = "/pre_encode/conv";
        let c0 = m.node(&format!("{pc}/conv.0/Conv_quant"))?;
        if c0.ints("kernel_shape") != [3, 3]
            || c0.ints("strides") != [2, 2]
            || c0.ints("pads") != [1, 1, 1, 1]
        {
            return Err("Parakeet encoder: unexpected first convolution".into());
        }
        let conv0 = load_q(&m, team, kernel, &format!("{pc}/conv.0/Conv_quant"))?;
        let ch = conv0.n;
        if conv0.k != 9 {
            return Err("Parakeet encoder: first convolution is not 3x3 on one channel".into());
        }
        let dw2 = DwConv::load(&m, &format!("{pc}/conv.2/Conv_quant"), ch, &[3, 3], 2, 1)?;
        let pw3 = load_q(&m, team, kernel, &format!("{pc}/conv.3/Conv_quant"))?;
        let dw5 = DwConv::load(&m, &format!("{pc}/conv.5/Conv_quant"), ch, &[3, 3], 2, 1)?;
        let pw6 = load_q(&m, team, kernel, &format!("{pc}/conv.6/Conv_quant"))?;
        let out = load_q(&m, team, kernel, "/pre_encode/out/MatMul_quant")?;
        if pw3.k != ch || pw3.n != ch || pw6.k != ch || pw6.n != ch || out.k % ch != 0 {
            return Err("Parakeet encoder: unexpected subsampling shapes".into());
        }
        // 80 mel bins, halved three times
        if Self::frames_out(N_MELS) * ch != out.k {
            return Err("Parakeet encoder: mel bins".into());
        }
        let d = out.n;
        let xscale = const_input(&m, "/pos_enc/Mul", 1)?;
        let slice = m.node("/pos_enc/Slice")?;
        let table = slice.inputs.first().cloned().unwrap_or_default();
        let center = const_int(&m, "/pos_enc/Constant_2_output_0")?;
        if const_int(&m, "/pos_enc/Constant_3_output_0")? != center
            || const_int(&m, "/pos_enc/Constant_4_output_0")? != 1
        {
            return Err("Parakeet encoder: unexpected position slice".into());
        }
        let pos = m.f32s(&table)?;
        if pos.len() % d != 0 || center <= 0 || center as usize > pos.len() / d {
            return Err("Parakeet encoder: position table".into());
        }
        let mut layers = Vec::new();
        loop {
            let l = layers.len();
            let p = format!("/layers.{l}");
            if m.node(&format!("{p}/self_attn/linear_q/MatMul_quant"))
                .is_err()
            {
                break;
            }
            let q = |s: &str| load_q(&m, team, kernel, &format!("{p}/{s}"));
            let ln = |s: &str| ln_params(&m, &format!("layers.{l}.{s}"));
            let ly = Layer {
                ln_ff1: ln("norm_feed_forward1")?,
                ff1_up: q("feed_forward1/linear1/MatMul_quant")?,
                ff1_down: q("feed_forward1/linear2/MatMul_quant")?,
                ff1_scale: const_input(&m, &format!("{p}/Mul"), 1)?,
                ln_att: ln("norm_self_att")?,
                q: q("self_attn/linear_q/MatMul_quant")?,
                k: q("self_attn/linear_k/MatMul_quant")?,
                v: q("self_attn/linear_v/MatMul_quant")?,
                pos: q("self_attn/linear_pos/MatMul_quant")?,
                bias_u: m.f32s(&format!("layers.{l}.self_attn.pos_bias_u"))?,
                bias_v: m.f32s(&format!("layers.{l}.self_attn.pos_bias_v"))?,
                att_div: const_input(&m, &format!("{p}/self_attn/Div"), 1)?,
                out: q("self_attn/linear_out/MatMul_quant")?,
                ln_conv: ln("norm_conv")?,
                pw1: q("conv/pointwise_conv1/Conv_quant")?,
                dw: DwConv::load(
                    &m,
                    &format!("{p}/conv/depthwise_conv/Conv_quant"),
                    d,
                    &[9],
                    1,
                    0,
                )?,
                pw2: q("conv/pointwise_conv2/Conv_quant")?,
                ln_ff2: ln("norm_feed_forward2")?,
                ff2_up: q("feed_forward2/linear1/MatMul_quant")?,
                ff2_down: q("feed_forward2/linear2/MatMul_quant")?,
                ff2_scale: const_input(&m, &format!("{p}/Mul_1"), 1)?,
                ln_out: ln("norm_out")?,
            };
            // every product's shape, so a different export fails here, not in a run
            let square = |w: &QWeight| w.k == d && w.n == d;
            let ok = [&ly.q, &ly.k, &ly.v, &ly.pos, &ly.out, &ly.pw2]
                .into_iter()
                .all(square)
                && ly.pos.bias.is_none()
                && ly.bias_u.len() == d
                && ly.bias_v.len() == d
                && ly.pw1.k == d
                && ly.pw1.n == 2 * d
                && ly.ff1_up.k == d
                && ly.ff1_down.k == ly.ff1_up.n
                && ly.ff1_down.n == d
                && ly.ff2_up.k == d
                && ly.ff2_down.k == ly.ff2_up.n
                && ly.ff2_down.n == d
                && [&ly.ln_ff1, &ly.ln_att, &ly.ln_conv, &ly.ln_ff2, &ly.ln_out]
                    .into_iter()
                    .all(|(g, b)| g.len() == d && b.len() == d);
            if !ok {
                return Err(format!("Parakeet encoder: unexpected shapes in layer {l}"));
            }
            layers.push(ly);
        }
        if layers.is_empty() {
            return Err("Parakeet encoder: no layers".into());
        }
        let heads = {
            let t = m.tensor("layers.0.self_attn.pos_bias_u")?;
            t.dims.first().copied().unwrap_or(0).max(0) as usize
        };
        if heads == 0 || d % heads != 0 {
            return Err("Parakeet encoder: heads".into());
        }
        Ok(Encoder {
            kernel,
            conv0,
            dw2,
            pw3,
            dw5,
            pw6,
            out,
            xscale,
            pos,
            center: center as usize,
            layers,
            ch,
            n_mels: N_MELS,
            d,
            heads,
        })
    }

    /// Number of output frames for `t` input frames.
    pub fn frames_out(t: usize) -> usize {
        let h = |x: usize| (x - 1) / 2 + 1;
        if t == 0 {
            0
        } else {
            h(h(h(t)))
        }
    }

    /// mel: [t][n_mels] (log mel, time-major). Returns [frames_out(t)][d].
    pub fn forward(&self, team: &Team, mel: &[f32], cancel: Cancel) -> Result<Vec<f32>, Stop> {
        let (nm, ch, d) = (self.n_mels, self.ch, self.d);
        if mel.is_empty() || !mel.len().is_multiple_of(nm) {
            return Err(Stop);
        }
        let t = mel.len() / nm;
        let t3 = Self::frames_out(t);
        // relative positions t3-1 .. -(t3-1): table rows center-t3 .. center+t3-1
        if t3 > self.center || self.center + t3 - 1 > self.pos.len() / d {
            return Err(Stop);
        }
        let mut qa = QAct::new(self.kernel);
        let mut q8 = Vec::new();
        // conv.0: 3x3, stride 2, padding 1 on the quantized mel image [t][nm]
        let (s0, z0) = quantize_all(team, mel, &mut q8);
        let (t1, f1) = ((t - 1) / 2 + 1, (nm - 1) / 2 + 1);
        {
            let q8 = &q8;
            qa.build(team, t1 * f1, 9, s0, z0, &|r, row| {
                let (i, j) = (r / f1, r % f1);
                for kh in 0..3 {
                    for kw in 0..3 {
                        let ti = (2 * i + kh).checked_sub(1).filter(|&v| v < t);
                        let fj = (2 * j + kw).checked_sub(1).filter(|&v| v < nm);
                        row[kh * 3 + kw] = match (ti, fj) {
                            (Some(a), Some(b)) => q8[a * nm + b],
                            _ => z0 as u8,
                        };
                    }
                }
            });
        }
        let mut h = vec![0f32; t1 * f1 * ch];
        matmul(team, &qa, &self.conv0, &mut h);
        relu(team, &mut h);
        trace("pk_conv0", &h);
        if cancel() {
            return Err(Stop);
        }
        // conv.2 (depthwise, stride 2), conv.3 (1x1) + ReLU
        let (s1, z1) = quantize_all(team, &h, &mut q8);
        let mut g = Vec::new();
        let (t2, f2) = self.dw2.run_2d(team, &q8, z1, s1, t1, f1, &mut g);
        qa.quantize(team, &g, t2 * f2, ch);
        h.clear();
        h.resize(t2 * f2 * ch, 0.0);
        matmul(team, &qa, &self.pw3, &mut h);
        relu(team, &mut h);
        trace("pk_conv3", &h);
        // conv.5 (depthwise, stride 2), conv.6 (1x1) + ReLU
        let (s3, z3) = quantize_all(team, &h, &mut q8);
        let (t3b, f3) = self.dw5.run_2d(team, &q8, z3, s3, t2, f2, &mut g);
        debug_assert_eq!(t3b, t3);
        qa.quantize(team, &g, t3 * f3, ch);
        h.clear();
        h.resize(t3 * f3 * ch, 0.0);
        matmul(team, &qa, &self.pw6, &mut h);
        relu(team, &mut h);
        if f3 * ch != self.out.k {
            return Err(Stop);
        }
        // [t3][f3][ch] -> rows of (ch, f3) for the output projection
        let (s6, z6) = quantize_all(team, &h, &mut q8);
        {
            let q8 = &q8;
            qa.build(team, t3, ch * f3, s6, z6, &|r, row| {
                for f in 0..f3 {
                    for c in 0..ch {
                        row[c * f3 + f] = q8[(r * f3 + f) * ch + c];
                    }
                }
            });
        }
        drop(g);
        let mut x = vec![0f32; t3 * d];
        matmul(team, &qa, &self.out, &mut x);
        ops::par_chunks(team, &mut x, &|s| ops::scale(s, self.xscale));
        trace("pk_pre", &x);
        // relative positions t3-1 .. -(t3-1), quantized once for every layer
        let np = 2 * t3 - 1;
        let p0 = self.center - t3;
        let mut pq = QAct::new(self.kernel);
        pq.quantize(team, &self.pos[p0 * d..(p0 + np) * d], np, d);

        let mut hb = vec![0f32; t3 * d];
        let mut qb = vec![0f32; t3 * d];
        let mut kb = vec![0f32; t3 * d];
        let mut vb = vec![0f32; t3 * d];
        let mut pb = vec![0f32; np * d];
        // the widest of every layer's feed-forward and convolution module rows
        let fw = self
            .layers
            .iter()
            .map(|l| l.ff1_up.n.max(l.ff2_up.n))
            .fold(2 * d, usize::max);
        let mut fb = vec![0f32; t3 * fw];
        let (mut kt, mut pt) = (Vec::new(), Vec::new());
        for (li, ly) in self.layers.iter().enumerate() {
            if cancel() {
                return Err(Stop);
            }
            let tr = |n: &str, v: &[f32]| {
                if li == 0 {
                    trace(&format!("pk_l0_{n}"), v)
                }
            };
            // feed-forward 1 (half step)
            self.feed_forward(
                team,
                &mut qa,
                &ly.ln_ff1,
                &ly.ff1_up,
                &ly.ff1_down,
                ly.ff1_scale,
                &mut x,
                &mut hb,
                &mut fb,
                &mut qb,
                t3,
            );
            tr("ff1", &x);
            // self-attention
            ops::layer_norm(team, &x, &ly.ln_att.0, &ly.ln_att.1, EPS, &mut hb);
            qa.quantize(team, &hb, t3, d);
            matmul(team, &qa, &ly.q, &mut qb);
            matmul(team, &qa, &ly.k, &mut kb);
            matmul(team, &qa, &ly.v, &mut vb);
            matmul(team, &pq, &ly.pos, &mut pb);
            rel_attention(
                team, &qb, &kb, &vb, &pb, &ly.bias_u, &ly.bias_v, t3, d, self.heads, ly.att_div,
                &mut hb, &mut kt, &mut pt,
            );
            qa.quantize(team, &hb, t3, d);
            matmul(team, &qa, &ly.out, &mut qb);
            add_par(team, &mut x, &qb);
            tr("att", &x);
            // convolution module
            ops::layer_norm(team, &x, &ly.ln_conv.0, &ly.ln_conv.1, EPS, &mut hb);
            qa.quantize(team, &hb, t3, d);
            let g2 = &mut fb[..t3 * 2 * d];
            matmul(team, &qa, &ly.pw1, g2);
            {
                let po = Parts::new(&mut hb[..]);
                let g2: &[f32] = g2;
                team.for_chunks(t3, &|i| {
                    // SAFETY: row i belongs to this task only
                    let o = unsafe { po.range(i * d, d) };
                    ops::glu(
                        &g2[i * 2 * d..i * 2 * d + d],
                        &g2[i * 2 * d + d..(i + 1) * 2 * d],
                        o,
                    );
                });
            }
            let (su, zu) = quantize_all(team, &hb, &mut q8);
            ly.dw.run_1d(team, &q8, zu, su, t3, &mut kb);
            ops::par_chunks(team, &mut kb, &|s| ops::swish(s));
            qa.quantize(team, &kb, t3, d);
            matmul(team, &qa, &ly.pw2, &mut qb);
            add_par(team, &mut x, &qb);
            tr("conv", &x);
            // feed-forward 2 (half step), output norm
            self.feed_forward(
                team,
                &mut qa,
                &ly.ln_ff2,
                &ly.ff2_up,
                &ly.ff2_down,
                ly.ff2_scale,
                &mut x,
                &mut hb,
                &mut fb,
                &mut qb,
                t3,
            );
            tr("ff2", &x);
            ops::layer_norm(team, &x, &ly.ln_out.0, &ly.ln_out.1, EPS, &mut hb);
            std::mem::swap(&mut x, &mut hb);
            trace(&format!("pk_l{li}_out"), &x);
        }
        Ok(x)
    }

    /// x += scale * W2(swish(W1(LN(x)))).
    #[allow(clippy::too_many_arguments)]
    fn feed_forward(
        &self,
        team: &Team,
        qa: &mut QAct,
        ln: &(Vec<f32>, Vec<f32>),
        up: &QWeight,
        down: &QWeight,
        scale: f32,
        x: &mut [f32],
        h: &mut [f32],
        f: &mut [f32],
        y: &mut [f32],
        t: usize,
    ) {
        let d = self.d;
        ops::layer_norm(team, x, &ln.0, &ln.1, EPS, h);
        qa.quantize(team, h, t, d);
        let f = &mut f[..t * up.n];
        matmul(team, qa, up, f);
        ops::par_chunks(team, f, &|s| ops::swish(s));
        qa.quantize(team, f, t, up.n);
        matmul(team, qa, down, y);
        ops::par_chunks(team, y, &|s| ops::scale(s, scale));
        add_par(team, x, y);
    }
}

/// One LSTM layer of DynamicQuantizeLSTM (gates i, o, f, c).
struct Lstm {
    w: QWeight,
    r: QWeight,
    /// input bias + recurrence bias, [4 * hidden]
    b: Vec<f32>,
}

fn load_lstm(
    m: &Model,
    team: &Team,
    kernel: Kernel,
    node: &str,
    hidden: usize,
) -> Result<Lstm, String> {
    let n = m.node(node)?;
    let plain = n.op == "DynamicQuantizeLSTM"
        && n.inputs.len() >= 12
        && n.int("hidden_size", 0) == hidden as i64
        && n.attrs.iter().all(|a| a.name == "hidden_size")
        && n.inputs[4].is_empty()
        && n.inputs[7].is_empty();
    if !plain {
        return Err(format!("{node}: not a plain one-direction LSTM"));
    }
    let weight = |wi: usize, si: usize, zi: usize| -> Result<QWeight, String> {
        let name = &n.inputs[wi];
        let t = m.tensor(name)?;
        let (zp, signed) = m.zero_point(&n.inputs[zi])?;
        if t.dtype != if signed { INT8 } else { UINT8 }
            || t.dims.len() != 3
            || t.dims[0] != 1
            || t.dims[2] != 4 * hidden as i64
        {
            return Err(format!("{node}: weight {name}"));
        }
        let k = t.dims[1].max(0) as usize;
        let scale = m.scalar_f32(&n.inputs[si])?;
        Ok(QWeight::from_kn(
            team,
            kernel,
            m.raw(name)?,
            k,
            4 * hidden,
            signed,
            zp,
            scale,
            None,
        ))
    };
    let w = weight(1, 8, 9)?;
    let r = weight(2, 10, 11)?;
    let bb = m.f32s(&n.inputs[3])?;
    if r.k != hidden || bb.len() != 8 * hidden {
        return Err(format!("{node}: recurrence or bias shape"));
    }
    let b = (0..4 * hidden)
        .map(|j| bb[j] + bb[4 * hidden + j])
        .collect();
    Ok(Lstm { w, r, b })
}

/// The prediction network after one token: the joint's projection of its
/// output and the LSTM state it leaves.
#[derive(Clone, Debug)]
pub struct Pred {
    /// joint pred projection [hidden]
    pub g: Vec<f32>,
    /// state after the token: h and c of every layer, [layers][hidden]
    pub h: Vec<f32>,
    pub c: Vec<f32>,
}

pub struct Decoder {
    kernel: Kernel,
    emb: Vec<u8>,
    emb_scale: f32,
    emb_zp: i32,
    /// embedding rows (the token vocabulary with blank)
    pub tokens: usize,
    lstm: Vec<Lstm>,
    pred: QWeight,
    enc: QWeight,
    joint: QWeight,
    pub hidden: usize,
    /// encoder frame width
    pub enc_dim: usize,
    /// joint outputs: token logits, then duration logits
    pub outputs: usize,
}

impl Decoder {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> Result<Decoder, String> {
        let m = Model::open(path)?;
        let emb_name = "decoder.prediction.embed.weight_quantized";
        let et = m.tensor(emb_name)?;
        let (emb_zp, signed) = m.zero_point("decoder.prediction.embed.weight_zero_point")?;
        if signed || et.dtype != UINT8 || et.dims.len() != 2 {
            return Err("Parakeet decoder: embedding".into());
        }
        let (tokens, hidden) = (et.dims[0].max(0) as usize, et.dims[1].max(0) as usize);
        let emb = m.raw(emb_name)?.to_vec();
        let emb_scale = m.scalar_f32("decoder.prediction.embed.weight_scale")?;
        let mut lstm = Vec::new();
        for name in [
            "/decoder/dec_rnn/lstm/LSTM_quant",
            "/decoder/dec_rnn/lstm/LSTM_1_quant",
        ] {
            lstm.push(load_lstm(&m, team, kernel, name, hidden)?);
        }
        let pred = load_q(&m, team, kernel, "/joint/pred/MatMul_quant")?;
        let enc = load_q(&m, team, kernel, "/joint/enc/MatMul_quant")?;
        let joint = load_q(
            &m,
            team,
            kernel,
            "/joint/joint_net/joint_net.2/MatMul_quant",
        )?;
        let ok = emb.len() == tokens * hidden
            && lstm[0].w.k == hidden
            && lstm[1].w.k == hidden
            && pred.k == hidden
            && pred.n == hidden
            && enc.n == hidden
            && joint.k == hidden
            && joint.n >= tokens
            && pred.bias.is_some()
            && enc.bias.is_some()
            && joint.bias.is_some();
        if !ok {
            return Err("Parakeet decoder: unexpected shapes".into());
        }
        Ok(Decoder {
            kernel,
            emb,
            emb_scale,
            emb_zp,
            tokens,
            lstm,
            enc_dim: enc.k,
            outputs: joint.n,
            pred,
            enc,
            joint,
            hidden,
        })
    }

    /// LSTM state of no history (h and c, both zero).
    pub fn zero_state(&self) -> Vec<f32> {
        vec![0.0; self.lstm.len() * self.hidden]
    }

    /// The prediction network for rows (token, h, c), each row as its own
    /// ONNX call: h and c are [layers][hidden] each.
    pub fn predict(
        &self,
        team: &Team,
        rows: &[(usize, &[f32], &[f32])],
    ) -> Result<Vec<Pred>, Stop> {
        let (n, hd, nl) = (rows.len(), self.hidden, self.lstm.len());
        let mut x = vec![0f32; n * hd];
        for (r, &(tok, h, c)) in rows.iter().enumerate() {
            if tok >= self.tokens || h.len() != nl * hd || c.len() != nl * hd {
                return Err(Stop);
            }
            let e = &self.emb[tok * hd..(tok + 1) * hd];
            for (o, &q) in x[r * hd..(r + 1) * hd].iter_mut().zip(e) {
                *o = (q as i32 - self.emb_zp) as f32 * self.emb_scale;
            }
        }
        let mut out: Vec<Pred> = (0..n)
            .map(|_| Pred {
                g: vec![0.0; hd],
                h: vec![0.0; nl * hd],
                c: vec![0.0; nl * hd],
            })
            .collect();
        let mut qa = QAct::new(self.kernel);
        let mut gx = vec![0f32; n * 4 * hd];
        let mut gh = vec![0f32; n * 4 * hd];
        let mut hp = vec![0f32; n * hd];
        for (l, ly) in self.lstm.iter().enumerate() {
            qa.quantize_rows(team, &x, n, hd);
            matmul(team, &qa, &ly.w, &mut gx);
            for (r, &(_, h, _)) in rows.iter().enumerate() {
                hp[r * hd..(r + 1) * hd].copy_from_slice(&h[l * hd..(l + 1) * hd]);
            }
            qa.quantize_rows(team, &hp, n, hd);
            matmul(team, &qa, &ly.r, &mut gh);
            for (r, &(_, _, c)) in rows.iter().enumerate() {
                let pre = &mut gh[r * 4 * hd..(r + 1) * 4 * hd];
                for ((v, &a), &b) in pre
                    .iter_mut()
                    .zip(&gx[r * 4 * hd..(r + 1) * 4 * hd])
                    .zip(&ly.b)
                {
                    *v = (*v + a) + b;
                }
                let (gi, rest) = pre.split_at_mut(hd);
                let (go, rest) = rest.split_at_mut(hd);
                let (gf, gc) = rest.split_at_mut(hd);
                ops::sigmoid_slice(gi);
                ops::sigmoid_slice(go);
                ops::sigmoid_slice(gf);
                ops::tanh_slice(gc);
                let cp = &c[l * hd..(l + 1) * hd];
                let o = &mut out[r];
                let cn = &mut o.c[l * hd..(l + 1) * hd];
                for j in 0..hd {
                    cn[j] = cp[j] * gf[j] + gi[j] * gc[j];
                }
                let hn = &mut o.h[l * hd..(l + 1) * hd];
                hn.copy_from_slice(cn);
                ops::tanh_slice(hn);
                for j in 0..hd {
                    hn[j] *= go[j];
                }
                x[r * hd..(r + 1) * hd].copy_from_slice(hn);
            }
        }
        qa.quantize_rows(team, &x, n, hd);
        let mut g = vec![0f32; n * hd];
        matmul(team, &qa, &self.pred, &mut g);
        for (r, o) in out.iter_mut().enumerate() {
            o.g.copy_from_slice(&g[r * hd..(r + 1) * hd]);
        }
        Ok(out)
    }

    /// The joint's projection of every encoder frame ([t][enc_dim], each
    /// frame as its own call): [t][hidden].
    pub fn project_frames(&self, team: &Team, enc: &[f32]) -> Vec<f32> {
        let t = enc.len() / self.enc_dim;
        let mut out = vec![0f32; t * self.hidden];
        if t > 0 {
            let mut qa = QAct::new(self.kernel);
            qa.quantize_rows(team, enc, t, self.enc_dim);
            matmul(team, &qa, &self.enc, &mut out);
        }
        out
    }

    /// Joint outputs for rows (projected frame, pred projection): out [n][outputs].
    pub fn joint(&self, team: &Team, rows: &[(&[f32], &[f32])], out: &mut Vec<f32>) {
        let (n, hd) = (rows.len(), self.hidden);
        let mut z = vec![0f32; n * hd];
        for (r, &(f, g)) in rows.iter().enumerate() {
            for ((o, &a), &b) in z[r * hd..(r + 1) * hd].iter_mut().zip(f).zip(g) {
                *o = (a + b).max(0.0);
            }
        }
        out.clear();
        out.resize(n * self.outputs, 0.0);
        if n > 0 {
            let mut qa = QAct::new(self.kernel);
            qa.quantize_rows(team, &z, n, hd);
            matmul(team, &qa, &self.joint, out);
        }
    }
}
