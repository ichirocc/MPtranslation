//! Zipformer2 transducer (icefall / k2-fsa export with int8 weights, as
//! sherpa-onnx reads it): the network of VietASR (Vietnamese) written out
//! by hand, every part spread over the team's threads.
//!
//! The encoder: two-dimensional convolutions that halve the frames (100 to
//! 50 a second), then six stacks of layers that each work at their own
//! rate (50, 25, 12.5, 6.25, 12.5 and 25 a second) and width, their outputs
//! joined to 512 values, halved once more and projected. Every layer:
//! attention weights with relative positions, three feed-forward parts,
//! attention without heads ("non-linear attention"), two value attentions
//! and two convolution modules, a bias-norm, and a learned bypass.
//!
//! Integer products give the same numbers as ONNX Runtime does with
//! DynamicQuantizeLinear and MatMulInteger (see qgemm.rs); the float parts
//! round in their own order, so values differ from ONNX Runtime in the last
//! bits (as ONNX Runtime does from itself on another machine). The number of
//! threads never changes a result: every value is computed by one task in a
//! fixed order.

use super::onnx::Model;
use super::ops;
use super::qgemm::{matmul, Kernel, QAct, QWeight};
use super::{load_q, trace, Cancel, Stop};
use crate::team::{Parts, Team};
use std::cell::RefCell;

/// Mel bins of the input.
pub const N_MELS: usize = 80;
/// Values of the relative position code.
const POS_DIM: usize = 48;
/// Query and key values per head, position values per head.
const QUERY_HEAD: usize = 32;
const POS_HEAD: usize = 4;
/// Query rows per attention task.
const QB: usize = 16;
/// Rows per task of the float products and element-wise parts.
const RB: usize = 64;

type R<T> = Result<T, String>;

thread_local! {
    static SCRATCH: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// SwooshL (shift 4, offset 0.035) and SwooshR (shift 1, offset 0.313...):
/// softplus(x - shift) - 0.08 x - offset.
#[derive(Clone, Copy)]
enum Swoosh {
    L,
    R,
}

fn swoosh(team: &Team, x: &mut [f32], kind: Swoosh) {
    let (shift, off) = match kind {
        Swoosh::L => (4.0, 0.035),
        Swoosh::R => (1.0, 0.313_261_7),
    };
    ops::par_chunks(team, x, &|s| ops::swoosh(s, shift, off));
}

/// out[m][n] = a[m][k] * b[k][n] + bias[n], rows spread over the team.
#[allow(clippy::too_many_arguments)]
fn gemm_bias(
    team: &Team,
    m: usize,
    n: usize,
    k: usize,
    a: &[f32],
    b: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    let po = Parts::new(&mut out[..m * n]);
    team.for_chunks(m.div_ceil(RB), &|c| {
        let (r0, r1) = (c * RB, ((c + 1) * RB).min(m));
        // SAFETY: rows r0..r1 belong to this task only
        let o = unsafe { po.range(r0 * n, (r1 - r0) * n) };
        ops::gemm(r1 - r0, n, k, &a[r0 * k..], k, b, n, o, n, false);
        if let Some(bias) = bias {
            for row in o.chunks_exact_mut(n) {
                for (v, &bb) in row.iter_mut().zip(bias) {
                    *v += bb;
                }
            }
        }
    });
}

/// A linear layer with int8 weights: the whole input quantized at once
/// (DynamicQuantizeLinear), the integer product, scale and bias.
fn linear(team: &Team, qa: &mut QAct, x: &[f32], rows: usize, w: &QWeight) -> Vec<f32> {
    qa.quantize(team, x, rows, w.k);
    let mut out = vec![0f32; rows * w.n];
    matmul(team, qa, w, &mut out);
    out
}

/// f(r, row) for every row of x ([rows][w]), blocks of rows spread over the team.
fn rows_par(team: &Team, x: &mut [f32], w: usize, f: &(dyn Fn(usize, &mut [f32]) + Sync)) {
    let rows = x.len() / w;
    let po = Parts::new(&mut x[..]);
    team.for_chunks(rows.div_ceil(RB), &|c| {
        let (r0, r1) = (c * RB, ((c + 1) * RB).min(rows));
        // SAFETY: rows r0..r1 belong to this task only
        let o = unsafe { po.range(r0 * w, (r1 - r0) * w) };
        for (r, row) in (r0..r1).zip(o.chunks_exact_mut(w)) {
            f(r, row);
        }
    });
}

/// x = orig + (x - orig) * scale (per channel), row by row.
fn bypass(team: &Team, x: &mut [f32], orig: &[f32], scale: &[f32]) {
    let d = scale.len();
    let po = Parts::new(&mut x[..]);
    let rows = orig.len() / d;
    team.for_chunks(rows.div_ceil(RB), &|c| {
        let (r0, r1) = (c * RB, ((c + 1) * RB).min(rows));
        // SAFETY: rows r0..r1 belong to this task only
        let o = unsafe { po.range(r0 * d, (r1 - r0) * d) };
        for (orow, srow) in o
            .chunks_exact_mut(d)
            .zip(orig[r0 * d..r1 * d].chunks_exact(d))
        {
            for ((v, &s0), &k) in orow.iter_mut().zip(srow).zip(scale) {
                *v = s0 + (*v - s0) * k;
            }
        }
    });
}

/// BiasNorm: x * mean((x - bias)^2)^-0.5 * exp(log_scale), per row.
struct BiasNorm {
    bias: Vec<f32>,
    scale: f32,
}

impl BiasNorm {
    fn load(m: &Model, base: &str) -> R<BiasNorm> {
        let bias = m.f32s(&format!("{base}.bias"))?;
        let ls = m.f32s(&format!("{base}.log_scale"))?;
        let &[ls] = ls.as_slice() else {
            return Err(format!("{base}.log_scale: not a scalar"));
        };
        Ok(BiasNorm {
            bias,
            scale: (ls as f64).exp() as f32,
        })
    }

    fn run(&self, team: &Team, x: &mut [f32]) {
        let d = self.bias.len();
        let rows = x.len() / d;
        let po = Parts::new(&mut x[..]);
        team.for_chunks(rows.div_ceil(RB), &|c| {
            let (r0, r1) = (c * RB, ((c + 1) * RB).min(rows));
            // SAFETY: rows r0..r1 belong to this task only
            let o = unsafe { po.range(r0 * d, (r1 - r0) * d) };
            for row in o.chunks_exact_mut(d) {
                let mut s = 0f64;
                for (&v, &b) in row.iter().zip(&self.bias) {
                    let e = v - b;
                    s += (e * e) as f64;
                }
                let mean = (s / d as f64) as f32;
                let k = ((mean as f64).powf(-0.5) as f32) * self.scale;
                for v in row.iter_mut() {
                    *v *= k;
                }
            }
        });
    }
}

/// The relative position code of CompactRelPositionalEncoding for t frames:
/// [2t-1][48], row j for the distance j - (t - 1).
fn position_code(t: usize) -> Vec<f32> {
    let d = POS_DIM;
    let comp = (d as f64).sqrt();
    let len_scale = d as f64 / (2.0 * std::f64::consts::PI);
    let mut pe = vec![0f32; (2 * t - 1) * d];
    for (j, row) in pe.chunks_exact_mut(d).enumerate() {
        let x = j as f64 - (t as f64 - 1.0);
        let xc = comp * x.signum() * ((x.abs() + comp).ln() - comp.ln());
        let a = (xc / len_scale).atan();
        for f in 0..d / 2 {
            let w = a * (f + 1) as f64;
            row[2 * f] = w.cos() as f32;
            row[2 * f + 1] = w.sin() as f32;
        }
        row[d - 1] = 1.0;
    }
    pe
}

/// Depthwise convolution over time with float weights, padded with zeros.
struct DwTime {
    ch: usize,
    taps: usize,
    /// [taps][ch]
    w: Vec<f32>,
    bias: Vec<f32>,
}

impl DwTime {
    fn load(m: &Model, base: &str, ch: usize) -> R<DwTime> {
        let w = m.f32s(&format!("{base}.weight"))?;
        let bias = m.f32s(&format!("{base}.bias"))?;
        if bias.len() != ch || w.is_empty() || !w.len().is_multiple_of(ch) {
            return Err(format!("{base}: depthwise convolution sizes"));
        }
        let taps = w.len() / ch;
        if taps.is_multiple_of(2) {
            return Err(format!("{base}: even kernel"));
        }
        let mut wt = vec![0f32; w.len()];
        for c in 0..ch {
            for k in 0..taps {
                wt[k * ch + c] = w[c * taps + k];
            }
        }
        Ok(DwTime {
            ch,
            taps,
            w: wt,
            bias,
        })
    }

    /// x, out: [t][ch]
    fn run(&self, team: &Team, x: &[f32], t: usize, out: &mut [f32]) {
        let (c, k) = (self.ch, self.taps);
        let pad = (k - 1) / 2;
        let po = Parts::new(&mut out[..t * c]);
        const ROWS: usize = 8;
        team.for_chunks(t.div_ceil(ROWS), &|blk| {
            let mut acc = vec![0f32; c];
            for i in blk * ROWS..((blk + 1) * ROWS).min(t) {
                acc.fill(0.0);
                for j in 0..k {
                    let Some(ti) = (i + j).checked_sub(pad).filter(|&v| v < t) else {
                        continue;
                    };
                    let xr = &x[ti * c..(ti + 1) * c];
                    let wr = &self.w[j * c..(j + 1) * c];
                    for ((a, &xv), &wv) in acc.iter_mut().zip(xr).zip(wr) {
                        *a += wv * xv;
                    }
                }
                // SAFETY: row i belongs to this task only
                let o = unsafe { po.range(i * c, c) };
                for ((o, &a), &b) in o.iter_mut().zip(&acc).zip(&self.bias) {
                    *o = a + b;
                }
            }
        });
    }
}

/// A two-dimensional float convolution (3x3) as rows of patches times the
/// weight; input and output [t][f][ch].
struct Conv2 {
    cin: usize,
    cout: usize,
    /// [cin * 9][cout]
    w: Vec<f32>,
    bias: Vec<f32>,
    stride_t: usize,
    stride_f: usize,
    pad_f: usize,
}

impl Conv2 {
    fn load(m: &Model, base: &str, stride_t: usize, stride_f: usize, pad_f: usize) -> R<Conv2> {
        let t = m.tensor(&format!("{base}.weight"))?;
        let dims: Vec<usize> = t.dims.iter().map(|&x| x.max(0) as usize).collect();
        let &[cout, cin, 3, 3] = dims.as_slice() else {
            return Err(format!("{base}: weight dims {dims:?}"));
        };
        let w = m.f32s(&format!("{base}.weight"))?;
        let bias = m.f32s(&format!("{base}.bias"))?;
        if bias.len() != cout {
            return Err(format!("{base}: bias"));
        }
        let kk = cin * 9;
        let mut wt = vec![0f32; kk * cout];
        for o in 0..cout {
            for i in 0..kk {
                wt[i * cout + o] = w[o * kk + i];
            }
        }
        Ok(Conv2 {
            cin,
            cout,
            w: wt,
            bias,
            stride_t,
            stride_f,
            pad_f,
        })
    }

    fn out_size(&self, t: usize, f: usize) -> (usize, usize) {
        let f_in = f + 2 * self.pad_f;
        ((t - 3) / self.stride_t + 1, (f_in - 3) / self.stride_f + 1)
    }

    fn run(
        &self,
        team: &Team,
        x: &[f32],
        t: usize,
        f: usize,
        out: &mut Vec<f32>,
    ) -> (usize, usize) {
        let (to, fo) = self.out_size(t, f);
        let (cin, cout) = (self.cin, self.cout);
        let kk = cin * 9;
        out.clear();
        out.resize(to * fo * cout, 0.0);
        let po = Parts::new(&mut out[..]);
        team.for_chunks(to, &|i| {
            SCRATCH.with(|s| {
                let mut s = s.borrow_mut();
                s.clear();
                s.resize(fo * kk, 0.0);
                for j in 0..fo {
                    let row = &mut s[j * kk..(j + 1) * kk];
                    for kh in 0..3 {
                        let ti = i * self.stride_t + kh;
                        for kw in 0..3 {
                            let fj = (j * self.stride_f + kw).checked_sub(self.pad_f);
                            for c in 0..cin {
                                row[(c * 3 + kh) * 3 + kw] = match fj.filter(|&v| v < f) {
                                    Some(fj) => x[(ti * f + fj) * cin + c],
                                    None => 0.0,
                                };
                            }
                        }
                    }
                }
                // SAFETY: output row i belongs to this task only
                let o = unsafe { po.range(i * fo * cout, fo * cout) };
                ops::gemm(fo, cout, kk, &s, kk, &self.w, cout, o, cout, false);
                for r in o.chunks_exact_mut(cout) {
                    for (v, &b) in r.iter_mut().zip(&self.bias) {
                        *v += b;
                    }
                }
            });
        });
        (to, fo)
    }
}

/// The first part: mel frames [t][80] to frames [(t-7)/2][192].
struct Embed {
    conv0: Conv2,
    conv4: Conv2,
    conv7: Conv2,
    /// ConvNeXt: depthwise 7x7 [49][ch], bias; 1x1 up [ch][4ch'], down
    dw_w: Vec<f32>,
    dw_b: Vec<f32>,
    pw1: Vec<f32>,
    pw1_b: Vec<f32>,
    pw2: Vec<f32>,
    pw2_b: Vec<f32>,
    hidden: usize,
    out: QWeight,
    norm: BiasNorm,
}

/// A float 1x1 convolution weight [cout][cin][1][1] as [cin][cout].
fn pointwise(m: &Model, base: &str) -> R<(Vec<f32>, Vec<f32>, usize, usize)> {
    let t = m.tensor(&format!("{base}.weight"))?;
    let dims: Vec<usize> = t.dims.iter().map(|&x| x.max(0) as usize).collect();
    let &[cout, cin, 1, 1] = dims.as_slice() else {
        return Err(format!("{base}: weight dims {dims:?}"));
    };
    let w = m.f32s(&format!("{base}.weight"))?;
    let b = m.f32s(&format!("{base}.bias"))?;
    let mut wt = vec![0f32; cin * cout];
    for o in 0..cout {
        for i in 0..cin {
            wt[i * cout + o] = w[o * cin + i];
        }
    }
    Ok((wt, b, cin, cout))
}

impl Embed {
    fn load(m: &Model, team: &Team, kernel: Kernel) -> R<Embed> {
        let conv0 = Conv2::load(m, "encoder_embed.conv.0", 1, 1, 1)?;
        let conv4 = Conv2::load(m, "encoder_embed.conv.4", 2, 2, 0)?;
        let conv7 = Conv2::load(m, "encoder_embed.conv.7", 1, 2, 0)?;
        let ch = conv7.cout;
        if conv0.cin != 1 || conv4.cin != conv0.cout || conv7.cin != conv4.cout {
            return Err("encoder_embed: channels".into());
        }
        let dw = m.f32s("encoder_embed.convnext.depthwise_conv.weight")?;
        if dw.len() != ch * 49 {
            return Err("encoder_embed.convnext: depthwise size".into());
        }
        let mut dw_w = vec![0f32; 49 * ch];
        for c in 0..ch {
            for k in 0..49 {
                dw_w[k * ch + c] = dw[c * 49 + k];
            }
        }
        let dw_b = m.f32s("encoder_embed.convnext.depthwise_conv.bias")?;
        let (pw1, pw1_b, c1, hidden) = pointwise(m, "encoder_embed.convnext.pointwise_conv1")?;
        let (pw2, pw2_b, c2, c3) = pointwise(m, "encoder_embed.convnext.pointwise_conv2")?;
        if c1 != ch || c2 != hidden || c3 != ch || dw_b.len() != ch {
            return Err("encoder_embed.convnext: channels".into());
        }
        let (out, _) = lin_by_bias(m, team, kernel, "encoder_embed.out")?;
        Ok(Embed {
            conv0,
            conv4,
            conv7,
            dw_w,
            dw_b,
            pw1,
            pw1_b,
            pw2,
            pw2_b,
            hidden,
            out,
            norm: BiasNorm::load(m, "encoder_embed.out_norm")?,
        })
    }

    fn frames_out(t: usize) -> usize {
        if t < 7 {
            0
        } else {
            (t - 7) / 2
        }
    }

    /// mel [t][80] -> [(t-7)/2][d]
    fn run(&self, team: &Team, qa: &mut QAct, mel: &[f32], t: usize) -> R<(Vec<f32>, usize)> {
        let mut a = Vec::new();
        let mut b = Vec::new();
        let (t1, f1) = self.conv0.run(team, mel, t, N_MELS, &mut a);
        swoosh(team, &mut a, Swoosh::R);
        let (t2, f2) = self.conv4.run(team, &a, t1, f1, &mut b);
        swoosh(team, &mut b, Swoosh::R);
        let (t3, f3) = self.conv7.run(team, &b, t2, f2, &mut a);
        swoosh(team, &mut a, Swoosh::R);
        let ch = self.conv7.cout;
        if f3 * ch != self.out.k {
            return Err(format!("encoder_embed: {f3} x {ch} values per frame"));
        }
        // ConvNeXt: depthwise 7x7 (padding 3), 1x1 up, SwooshL, 1x1 down, plus the input
        let rows = t3 * f3;
        let mut dwo = vec![0f32; rows * ch];
        {
            let po = Parts::new(&mut dwo[..]);
            let x = &a;
            team.for_chunks(t3, &|i| {
                // SAFETY: frame i's rows belong to this task only
                let o = unsafe { po.range(i * f3 * ch, f3 * ch) };
                for j in 0..f3 {
                    let orow = &mut o[j * ch..(j + 1) * ch];
                    orow.fill(0.0);
                    for kh in 0..7 {
                        let Some(ti) = (i + kh).checked_sub(3).filter(|&v| v < t3) else {
                            continue;
                        };
                        for kw in 0..7 {
                            let Some(fj) = (j + kw).checked_sub(3).filter(|&v| v < f3) else {
                                continue;
                            };
                            let xr = &x[(ti * f3 + fj) * ch..(ti * f3 + fj + 1) * ch];
                            let wr = &self.dw_w[(kh * 7 + kw) * ch..(kh * 7 + kw + 1) * ch];
                            for ((v, &xv), &wv) in orow.iter_mut().zip(xr).zip(wr) {
                                *v += wv * xv;
                            }
                        }
                    }
                    for (v, &bb) in orow.iter_mut().zip(&self.dw_b) {
                        *v += bb;
                    }
                }
            });
        }
        let mut up = vec![0f32; rows * self.hidden];
        gemm_bias(
            team,
            rows,
            self.hidden,
            ch,
            &dwo,
            &self.pw1,
            Some(&self.pw1_b),
            &mut up,
        );
        swoosh(team, &mut up, Swoosh::L);
        gemm_bias(
            team,
            rows,
            ch,
            self.hidden,
            &up,
            &self.pw2,
            Some(&self.pw2_b),
            &mut dwo,
        );
        super::add_par(team, &mut dwo, &a);
        // [t3][f3][ch] -> [t3][ch][f3], the linear layer and the norm
        let mut flat = vec![0f32; rows * ch];
        {
            let pf = Parts::new(&mut flat[..]);
            let src = &dwo;
            team.for_chunks(t3, &|i| {
                // SAFETY: frame i belongs to this task only
                let o = unsafe { pf.range(i * f3 * ch, f3 * ch) };
                for j in 0..f3 {
                    for c in 0..ch {
                        o[c * f3 + j] = src[(i * f3 + j) * ch + c];
                    }
                }
            });
        }
        trace("zf_embed_flat", &flat);
        let mut y = linear(team, qa, &flat, t3, &self.out);
        self.norm.run(team, &mut y);
        Ok((y, t3))
    }
}

/// The linear layer whose bias is the initializer `{name}.bias`, and its
/// MatMulInteger node's name.
fn lin_by_bias(m: &Model, team: &Team, kernel: Kernel, name: &str) -> R<(QWeight, String)> {
    let bias = format!("{name}.bias");
    let add = m
        .consumers(&bias)
        .into_iter()
        .find(|n| n.op == "Add")
        .ok_or_else(|| format!("{bias}: not added anywhere"))?;
    let other = add
        .inputs
        .iter()
        .find(|x| **x != bias)
        .ok_or_else(|| format!("{bias}: Add has one input"))?;
    let mul = m
        .producer(other)
        .filter(|n| n.op == "Mul")
        .ok_or_else(|| format!("{name}: no scale before the bias"))?;
    let cast = mul
        .inputs
        .iter()
        .filter_map(|x| m.producer(x))
        .find(|n| n.op == "Cast")
        .ok_or_else(|| format!("{name}: no Cast before the scale"))?;
    let mm = m
        .producer(&cast.inputs[0])
        .filter(|n| n.op == "MatMulInteger")
        .ok_or_else(|| format!("{name}: no integer product"))?;
    let w = load_q(m, team, kernel, &mm.name)?;
    if w.bias.is_none() {
        return Err(format!("{name}: bias not found"));
    }
    Ok((w, mm.name.clone()))
}

struct FeedForward {
    up: QWeight,
    down: QWeight,
}

impl FeedForward {
    fn load(m: &Model, team: &Team, kernel: Kernel, base: &str) -> R<FeedForward> {
        Ok(FeedForward {
            up: lin_by_bias(m, team, kernel, &format!("{base}.in_proj"))?.0,
            down: lin_by_bias(m, team, kernel, &format!("{base}.out_proj"))?.0,
        })
    }

    /// x += ff(x)
    fn add_to(&self, team: &Team, qa: &mut QAct, x: &mut [f32], t: usize) {
        let mut h = linear(team, qa, x, t, &self.up);
        swoosh(team, &mut h, Swoosh::L);
        let y = linear(team, qa, &h, t, &self.down);
        super::add_par(team, x, &y);
    }
}

struct ConvModule {
    up: QWeight,
    dw: DwTime,
    down: QWeight,
}

impl ConvModule {
    fn load(m: &Model, team: &Team, kernel: Kernel, base: &str, d: usize) -> R<ConvModule> {
        Ok(ConvModule {
            up: lin_by_bias(m, team, kernel, &format!("{base}.in_proj"))?.0,
            dw: DwTime::load(m, &format!("{base}.depthwise_conv"), d)?,
            down: lin_by_bias(m, team, kernel, &format!("{base}.out_proj"))?.0,
        })
    }

    /// x += conv(x): in_proj to 2d, x * sigmoid(gate), depthwise over
    /// time, SwooshR, out_proj.
    fn add_to(&self, team: &Team, qa: &mut QAct, x: &mut [f32], t: usize) {
        let d = self.dw.ch;
        let h = linear(team, qa, x, t, &self.up);
        let mut g = vec![0f32; t * d];
        {
            let pg = Parts::new(&mut g[..]);
            team.for_chunks(t.div_ceil(RB), &|c| {
                let (r0, r1) = (c * RB, ((c + 1) * RB).min(t));
                // SAFETY: rows r0..r1 belong to this task only
                let o = unsafe { pg.range(r0 * d, (r1 - r0) * d) };
                for (r, orow) in (r0..r1).zip(o.chunks_exact_mut(d)) {
                    let hr = &h[r * 2 * d..(r + 1) * 2 * d];
                    ops::glu(&hr[..d], &hr[d..], orow);
                }
            });
        }
        let mut c = vec![0f32; t * d];
        self.dw.run(team, &g, t, &mut c);
        swoosh(team, &mut c, Swoosh::R);
        let y = linear(team, qa, &c, t, &self.down);
        super::add_par(team, x, &y);
    }
}

struct Layer {
    /// trace name (stack and layer)
    name: String,
    /// queries, keys and position queries of every head
    attn_in: QWeight,
    pos: QWeight,
    heads: usize,
    ff1: FeedForward,
    nonlin_in: QWeight,
    nonlin_out: QWeight,
    sa1_in: QWeight,
    sa1_out: QWeight,
    conv1: ConvModule,
    ff2: FeedForward,
    bypass_mid: Vec<f32>,
    sa2_in: QWeight,
    sa2_out: QWeight,
    conv2: ConvModule,
    ff3: FeedForward,
    norm: BiasNorm,
    bypass: Vec<f32>,
}

impl Layer {
    fn load(m: &Model, team: &Team, kernel: Kernel, p: &str, d: usize) -> R<Layer> {
        let (attn_in, node) =
            lin_by_bias(m, team, kernel, &format!("{p}.self_attn_weights.in_proj"))?;
        let per_head = 2 * QUERY_HEAD + POS_HEAD;
        if attn_in.k != d || !attn_in.n.is_multiple_of(per_head) {
            return Err(format!(
                "{p}: attention input {} x {}",
                attn_in.k, attn_in.n
            ));
        }
        let heads = attn_in.n / per_head;
        let pos_node = node.replace("/in_proj/", "/linear_pos/");
        let pos = load_q(m, team, kernel, &pos_node)?;
        if pos.k != POS_DIM || pos.n != heads * POS_HEAD || pos.bias.is_some() {
            return Err(format!("{p}: position projection {} x {}", pos.k, pos.n));
        }
        let l = |s: &str| lin_by_bias(m, team, kernel, &format!("{p}.{s}")).map(|x| x.0);
        let layer = Layer {
            name: String::new(),
            attn_in,
            pos,
            heads,
            ff1: FeedForward::load(m, team, kernel, &format!("{p}.feed_forward1"))?,
            nonlin_in: l("nonlin_attention.in_proj")?,
            nonlin_out: l("nonlin_attention.out_proj")?,
            sa1_in: l("self_attn1.in_proj")?,
            sa1_out: l("self_attn1.out_proj")?,
            conv1: ConvModule::load(m, team, kernel, &format!("{p}.conv_module1"), d)?,
            ff2: FeedForward::load(m, team, kernel, &format!("{p}.feed_forward2"))?,
            bypass_mid: m.f32s(&format!("{p}.bypass_mid.bypass_scale"))?,
            sa2_in: l("self_attn2.in_proj")?,
            sa2_out: l("self_attn2.out_proj")?,
            conv2: ConvModule::load(m, team, kernel, &format!("{p}.conv_module2"), d)?,
            ff3: FeedForward::load(m, team, kernel, &format!("{p}.feed_forward3"))?,
            norm: BiasNorm::load(m, &format!("{p}.norm"))?,
            bypass: m.f32s(&format!("{p}.bypass.bypass_scale"))?,
        };
        let hid = layer.nonlin_in.n / 3;
        let ok = layer.nonlin_in.n == 3 * hid
            && layer.nonlin_out.k == hid
            && layer.sa1_in.n.is_multiple_of(heads)
            && layer.sa1_out.k == layer.sa1_in.n
            && layer.sa2_in.n.is_multiple_of(heads)
            && layer.sa2_out.k == layer.sa2_in.n
            && layer.bypass.len() == d
            && layer.bypass_mid.len() == d
            && layer.norm.bias.len() == d;
        if !ok {
            return Err(format!("{p}: sizes do not fit"));
        }
        Ok(layer)
    }

    /// x [t][d]; pos: the position code [2t-1][48].
    fn run(&self, team: &Team, qa: &mut QAct, x: &mut [f32], t: usize, pos: &[f32]) {
        let heads = self.heads;
        let orig = x.to_vec();
        // attention weights [heads][t][t]
        let a = linear(team, qa, x, t, &self.attn_in);
        let pl = linear(team, qa, pos, 2 * t - 1, &self.pos);
        let attn = attention_weights(team, &a, self.attn_in.n, &pl, t, heads);
        trace(&format!("{}_attn", self.name), &attn);
        self.ff1.add_to(team, qa, x, t);
        trace(&format!("{}_ff1", self.name), x);
        // non-linear attention with the first head's weights
        {
            let h = linear(team, qa, x, t, &self.nonlin_in);
            let hid = self.nonlin_in.n / 3;
            let mut v = vec![0f32; t * hid];
            rows_par(team, &mut v, hid, &|r, vr| {
                let hr = &h[r * 3 * hid..(r + 1) * 3 * hid];
                vr.copy_from_slice(&hr[..hid]);
                ops::tanh_slice(vr);
                for (o, &xv) in vr.iter_mut().zip(&hr[hid..2 * hid]) {
                    *o *= xv;
                }
            });
            let mut z = vec![0f32; t * hid];
            apply_attention(team, &attn, 1, t, &v, hid, &mut z);
            rows_par(team, &mut z, hid, &|r, zr| {
                let y = &h[r * 3 * hid + 2 * hid..(r + 1) * 3 * hid];
                for (o, &yv) in zr.iter_mut().zip(y) {
                    *o *= yv;
                }
            });
            let y = linear(team, qa, &z, t, &self.nonlin_out);
            super::add_par(team, x, &y);
        }
        trace(&format!("{}_na", self.name), x);
        self.value_attention(team, qa, x, t, &attn, &self.sa1_in, &self.sa1_out);
        trace(&format!("{}_sa1", self.name), x);
        self.conv1.add_to(team, qa, x, t);
        trace(&format!("{}_conv1", self.name), x);
        self.ff2.add_to(team, qa, x, t);
        trace(&format!("{}_ff2", self.name), x);
        bypass(team, x, &orig, &self.bypass_mid);
        self.value_attention(team, qa, x, t, &attn, &self.sa2_in, &self.sa2_out);
        self.conv2.add_to(team, qa, x, t);
        self.ff3.add_to(team, qa, x, t);
        self.norm.run(team, x);
        bypass(team, x, &orig, &self.bypass);
    }

    /// x += out_proj(attention-weighted in_proj(x)), per head.
    #[allow(clippy::too_many_arguments)]
    fn value_attention(
        &self,
        team: &Team,
        qa: &mut QAct,
        x: &mut [f32],
        t: usize,
        attn: &[f32],
        w_in: &QWeight,
        w_out: &QWeight,
    ) {
        let v = linear(team, qa, x, t, w_in);
        let mut z = vec![0f32; t * w_in.n];
        apply_attention(team, attn, self.heads, t, &v, w_in.n / self.heads, &mut z);
        let y = linear(team, qa, &z, t, w_out);
        super::add_par(team, x, &y);
    }
}

/// Softmax over keys of q.k + p.pos[t-1-i+j] for every head:
/// a [t][wa] holds the queries (heads x 32), keys (heads x 32) and position
/// queries (heads x 4) of every frame; pl [2t-1][heads x 4]. Returns
/// [heads][t][t].
fn attention_weights(
    team: &Team,
    a: &[f32],
    wa: usize,
    pl: &[f32],
    t: usize,
    heads: usize,
) -> Vec<f32> {
    let (qd, pd) = (QUERY_HEAD, POS_HEAD);
    let np = 2 * t - 1;
    let wp = heads * pd;
    // keys and positions transposed per head: [h][dim][j]
    let mut kt = vec![0f32; heads * qd * t];
    let mut pt = vec![0f32; heads * pd * np];
    {
        let (pk, pp) = (Parts::new(&mut kt[..]), Parts::new(&mut pt[..]));
        team.for_chunks(2 * heads, &|task| {
            let (h, is_pos) = (task % heads, task >= heads);
            if is_pos {
                // SAFETY: head h's block of the position buffer belongs to this task
                let blk = unsafe { pp.range(h * pd * np, pd * np) };
                for j in 0..np {
                    for e in 0..pd {
                        blk[e * np + j] = pl[j * wp + h * pd + e];
                    }
                }
            } else {
                // SAFETY: head h's block of the key buffer belongs to this task
                let blk = unsafe { pk.range(h * qd * t, qd * t) };
                for j in 0..t {
                    let kr = &a[j * wa + heads * qd + h * qd..j * wa + heads * qd + (h + 1) * qd];
                    for (e, &kv) in kr.iter().enumerate() {
                        blk[e * t + j] = kv;
                    }
                }
            }
        });
    }
    let mut out = vec![0f32; heads * t * t];
    let qblocks = t.div_ceil(QB);
    let po = Parts::new(&mut out[..]);
    let (kt, pt) = (&kt, &pt);
    team.for_chunks(heads * qblocks, &|task| {
        let (h, b) = (task / qblocks, task % qblocks);
        let (i0, i1) = (b * QB, ((b + 1) * QB).min(t));
        let rows = i1 - i0;
        let wn = t + rows - 1;
        // SAFETY: rows i0..i1 of head h belong to this task only
        let sc = unsafe { po.range((h * t + i0) * t, rows * t) };
        ops::gemm(
            rows,
            t,
            qd,
            &a[i0 * wa + h * qd..],
            wa,
            &kt[h * qd * t..],
            t,
            sc,
            t,
            false,
        );
        SCRATCH.with(|s| {
            let mut bw = s.borrow_mut();
            bw.clear();
            bw.resize(rows * wn, 0.0);
            // the positions rows i0..i1 use: columns t-i1 .. 2t-1-i0
            let c0 = t - i1;
            let p0 = 2 * heads * qd + h * pd;
            ops::gemm(
                rows,
                wn,
                pd,
                &a[i0 * wa + p0..],
                wa,
                &pt[h * pd * np + c0..],
                np,
                &mut bw,
                wn,
                false,
            );
            for r in 0..rows {
                let off = rows - 1 - r;
                let srow = &mut sc[r * t..(r + 1) * t];
                for (j, x) in srow.iter_mut().enumerate() {
                    *x += bw[r * wn + off + j];
                }
                ops::softmax(srow);
            }
        });
    });
    out
}

/// out[i][h*vd + e] = sum_j attn[h][i][j] v[j][h*vd + e] for the first
/// `heads` heads of attn ([>=heads][t][t]); v, out: [t][heads*vd].
fn apply_attention(
    team: &Team,
    attn: &[f32],
    heads: usize,
    t: usize,
    v: &[f32],
    vd: usize,
    out: &mut [f32],
) {
    let w = heads * vd;
    let qblocks = t.div_ceil(QB);
    let po = Parts::new(&mut out[..t * w]);
    team.for_chunks(heads * qblocks, &|task| {
        let (h, b) = (task / qblocks, task % qblocks);
        let (i0, i1) = (b * QB, ((b + 1) * QB).min(t));
        let rows = i1 - i0;
        SCRATCH.with(|s| {
            let mut o = s.borrow_mut();
            o.clear();
            o.resize(rows * vd, 0.0);
            ops::gemm(
                rows,
                vd,
                t,
                &attn[(h * t + i0) * t..],
                t,
                &v[h * vd..],
                w,
                &mut o,
                vd,
                false,
            );
            for r in 0..rows {
                // SAFETY: rows i0..i1 of head h's columns belong to this task only
                let dst = unsafe { po.range((i0 + r) * w + h * vd, vd) };
                dst.copy_from_slice(&o[r * vd..(r + 1) * vd]);
            }
        });
    });
}

/// One stack of layers at its own frame rate.
struct Stack {
    d: usize,
    /// frames averaged into one (1 for the first stack)
    ds: usize,
    /// softmax-ed weights of the averaged frames
    ds_w: Vec<f32>,
    layers: Vec<Layer>,
    /// out_combiner.bypass_scale (stacks after the first)
    combine: Vec<f32>,
}

impl Stack {
    fn load(m: &Model, team: &Team, kernel: Kernel, i: usize) -> R<Option<Stack>> {
        let prefix = if i == 0 {
            "encoder.encoders.0.layers".to_string()
        } else {
            format!("encoder.encoders.{i}.encoder.layers")
        };
        if !m.has(&format!("{prefix}.0.bypass.bypass_scale")) {
            return Ok(None);
        }
        let d = m.f32s(&format!("{prefix}.0.bypass.bypass_scale"))?.len();
        let mut layers = Vec::new();
        while m.has(&format!("{prefix}.{}.bypass.bypass_scale", layers.len())) {
            let p = format!("{prefix}.{}", layers.len());
            let mut l = Layer::load(m, team, kernel, &p, d)?;
            l.name = format!("zf_s{i}l{}", layers.len());
            layers.push(l);
        }
        let (ds_w, combine) = if i == 0 {
            (vec![1.0], Vec::new())
        } else {
            let node = m.node(&format!("/encoder/{i}/downsample/Mul_2"))?;
            let w = m.f32s(node.inputs.get(1).ok_or("downsample weights")?)?;
            let c = m.f32s(&format!("encoder.encoders.{i}.out_combiner.bypass_scale"))?;
            if c.len() != d {
                return Err(format!("stack {i}: combiner size"));
            }
            (w, c)
        };
        Ok(Some(Stack {
            d,
            ds: ds_w.len(),
            ds_w,
            layers,
            combine,
        }))
    }

    /// x [t][d] (already d wide) -> [t][d]
    fn run(
        &self,
        team: &Team,
        qa: &mut QAct,
        x: &[f32],
        t: usize,
        cancel: Cancel,
    ) -> Result<Vec<f32>, Stop> {
        let (d, ds) = (self.d, self.ds);
        let t2 = t.div_ceil(ds);
        // average every ds frames (the last frame repeated to fill the end)
        let mut y = if ds == 1 {
            x.to_vec()
        } else {
            let mut y = vec![0f32; t2 * d];
            for (i, yr) in y.chunks_exact_mut(d).enumerate() {
                for (j, &w) in self.ds_w.iter().enumerate() {
                    let src = (i * ds + j).min(t - 1);
                    for (o, &v) in yr.iter_mut().zip(&x[src * d..(src + 1) * d]) {
                        *o = if j == 0 { v * w } else { *o + v * w };
                    }
                }
            }
            y
        };
        let pos = position_code(t2);
        for l in &self.layers {
            if cancel() {
                return Err(Stop);
            }
            l.run(team, qa, &mut y, t2, &pos);
        }
        if ds == 1 {
            return Ok(y);
        }
        // every frame repeated ds times, cut to t, mixed with the input
        let mut out = vec![0f32; t * d];
        for (i, o) in out.chunks_exact_mut(d).enumerate() {
            o.copy_from_slice(&y[(i / ds) * d..(i / ds + 1) * d]);
        }
        bypass(team, &mut out, x, &self.combine);
        Ok(out)
    }
}

pub struct Encoder {
    kernel: Kernel,
    embed: Embed,
    stacks: Vec<Stack>,
    /// weights of the final halving
    out_ds: Vec<f32>,
    proj: QWeight,
    /// values per output frame
    pub d: usize,
}

impl Encoder {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> R<Encoder> {
        Self::from_model(&Model::open(path)?, team, kernel)
    }

    pub fn from_model(m: &Model, team: &Team, kernel: Kernel) -> R<Encoder> {
        let embed = Embed::load(m, team, kernel)?;
        let mut stacks = Vec::new();
        while let Some(s) = Stack::load(m, team, kernel, stacks.len())? {
            stacks.push(s);
        }
        if stacks.is_empty() || stacks[0].d != embed.out.n || stacks[0].ds != 1 {
            return Err("encoder: the first stack does not fit the input part".into());
        }
        let node = m.node("/encoder/downsample_output/Mul_2")?;
        let out_ds = m.f32s(node.inputs.get(1).ok_or("output downsample weights")?)?;
        let (proj, _) = lin_by_bias(m, team, kernel, "encoder_proj")?;
        let full = stacks.iter().map(|s| s.d).max().unwrap_or(0);
        if proj.k != full {
            return Err(format!("encoder_proj: {} inputs for {full} values", proj.k));
        }
        Ok(Encoder {
            kernel,
            embed,
            stacks,
            out_ds,
            d: proj.n,
            proj,
        })
    }

    /// Output frames for t mel frames.
    pub fn frames_out(&self, t: usize) -> usize {
        Embed::frames_out(t).div_ceil(self.out_ds.len().max(1))
    }

    /// mel [t][80] -> encoder frames [frames_out(t)][d].
    pub fn forward(&self, team: &Team, mel: &[f32], cancel: Cancel) -> Result<Vec<f32>, Stop> {
        if mel.is_empty() || !mel.len().is_multiple_of(N_MELS) {
            return Err(Stop);
        }
        let t = mel.len() / N_MELS;
        if Embed::frames_out(t) == 0 {
            return Err(Stop);
        }
        let mut qa = QAct::new(self.kernel);
        let (mut x, t1) = self.embed.run(team, &mut qa, mel, t).map_err(|_| Stop)?;
        trace("zf_embed", &x);
        let mut dx = self.embed.out.n;
        let mut outs: Vec<Vec<f32>> = Vec::new();
        for (i, s) in self.stacks.iter().enumerate() {
            // keep the first d values, or add zeros up to d
            let d = s.d;
            if d != dx {
                let mut y = vec![0f32; t1 * d];
                let c = d.min(dx);
                for (yr, xr) in y.chunks_exact_mut(d).zip(x.chunks_exact(dx)) {
                    yr[..c].copy_from_slice(&xr[..c]);
                }
                x = y;
                dx = d;
            }
            x = s.run(team, &mut qa, &x, t1, cancel)?;
            trace(&format!("zf_stack{i}"), &x);
            outs.push(x.clone());
        }
        // the full width: the last stack's values, then the extra values of
        // the wider stacks before it, from the last to the first
        let full = self.proj.k;
        let mut pieces: Vec<(usize, usize, usize)> = Vec::new(); // (stack, from, to)
        let last = self.stacks.len() - 1;
        let mut cur = self.stacks[last].d;
        pieces.push((last, 0, cur));
        for i in (0..last).rev() {
            let d = self.stacks[i].d;
            if d > cur {
                pieces.push((i, cur, d));
                cur = d;
            }
        }
        if cur != full {
            return Err(Stop);
        }
        let mut cat = vec![0f32; t1 * full];
        for (r, row) in cat.chunks_exact_mut(full).enumerate() {
            for &(s, a, b) in &pieces {
                let d = self.stacks[s].d;
                row[a..b].copy_from_slice(&outs[s][r * d + a..r * d + b]);
            }
        }
        // halve (the last frame repeated to fill the end) and project
        let ds = self.out_ds.len();
        let t2 = t1.div_ceil(ds);
        let mut y = vec![0f32; t2 * full];
        for (i, yr) in y.chunks_exact_mut(full).enumerate() {
            for (j, &w) in self.out_ds.iter().enumerate() {
                let src = (i * ds + j).min(t1 - 1);
                for (o, &v) in yr.iter_mut().zip(&cat[src * full..(src + 1) * full]) {
                    *o = if j == 0 { v * w } else { *o + v * w };
                }
            }
        }
        if cancel() {
            return Err(Stop);
        }
        let out = linear(team, &mut qa, &y, t2, &self.proj);
        trace("zf_out", &out);
        Ok(out)
    }
}

/// The prediction network: the last two tokens -> [d].
pub struct Decoder {
    kernel: Kernel,
    /// dequantized embedding [vocab][d]
    emb: Vec<f32>,
    /// grouped convolution over the two tokens: [d][4][2]
    conv: Vec<f32>,
    group: usize,
    proj: QWeight,
    pub d: usize,
    pub vocab: usize,
}

impl Decoder {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> R<Decoder> {
        Self::from_model(&Model::open(path)?, team, kernel)
    }

    pub fn from_model(m: &Model, team: &Team, kernel: Kernel) -> R<Decoder> {
        let raw = m.raw("decoder.embedding.weight_quantized")?;
        let t = m.tensor("decoder.embedding.weight_quantized")?;
        let &[vocab, d] = t.dims.as_slice() else {
            return Err("decoder.embedding: dims".into());
        };
        let (vocab, d) = (vocab as usize, d as usize);
        let scale = m.scalar_f32("decoder.embedding.weight_scale")?;
        let (zp, signed) = m.zero_point("decoder.embedding.weight_zero_point")?;
        if raw.len() != vocab * d {
            return Err("decoder.embedding: size".into());
        }
        let emb = raw
            .iter()
            .map(|&b| {
                let q = if signed { b as i8 as i32 } else { b as i32 };
                (q - zp) as f32 * scale
            })
            .collect();
        let conv = m.f32s("decoder.conv.weight")?;
        let ct = m.tensor("decoder.conv.weight")?;
        let group = ct.dims.get(1).copied().unwrap_or(0) as usize;
        if conv.len() != d * group * 2 || group == 0 || !d.is_multiple_of(group) {
            return Err("decoder.conv: dims".into());
        }
        let (proj, _) = lin_by_bias(m, team, kernel, "decoder_proj").or_else(|_| {
            let n = m
                .nodes
                .iter()
                .find(|n| n.op == "MatMulInteger")
                .ok_or("decoder: no projection")?;
            load_q(m, team, kernel, &n.name).map(|w| (w, n.name.clone()))
        })?;
        if proj.k != d || proj.bias.is_none() {
            return Err("decoder_proj: sizes".into());
        }
        Ok(Decoder {
            kernel,
            emb,
            conv,
            group,
            d: proj.n,
            proj,
            vocab,
        })
    }

    /// The output for the tokens (a, b); -1 = no token.
    pub fn run(&self, team: &Team, y: [i64; 2]) -> Vec<f32> {
        let d = self.emb.len() / self.vocab;
        let row = |tok: i64| -> Vec<f32> {
            if tok < 0 || tok as usize >= self.vocab {
                vec![0.0; d]
            } else {
                self.emb[tok as usize * d..(tok as usize + 1) * d].to_vec()
            }
        };
        let (e0, e1) = (row(y[0]), row(y[1]));
        let g = self.group;
        let mut h = vec![0f32; d];
        for (o, hv) in h.iter_mut().enumerate() {
            let base = (o / g) * g;
            let mut s = 0f32;
            for i in 0..g {
                let w = &self.conv[(o * g + i) * 2..(o * g + i) * 2 + 2];
                s += w[0] * e0[base + i];
                s += w[1] * e1[base + i];
            }
            *hv = s.max(0.0);
        }
        let mut qa = QAct::new(self.kernel);
        linear(team, &mut qa, &h, 1, &self.proj)
    }
}

/// The joiner: tanh(encoder frame + decoder output) -> token scores.
pub struct Joiner {
    out: QWeight,
    pub vocab: usize,
}

impl Joiner {
    pub fn load(path: &str, team: &Team, kernel: Kernel) -> R<Joiner> {
        Self::from_model(&Model::open(path)?, team, kernel)
    }

    pub fn from_model(m: &Model, team: &Team, kernel: Kernel) -> R<Joiner> {
        let (out, _) = lin_by_bias(m, team, kernel, "output_linear")?;
        Ok(Joiner { vocab: out.n, out })
    }

    pub fn d(&self) -> usize {
        self.out.k
    }

    /// Scores [rows][vocab] for encoder frames `enc` ([rows][d]) with one
    /// decoder output; every row quantized on its own, so the numbers are
    /// those of one call per frame.
    pub fn run(&self, team: &Team, qa: &mut QAct, enc: &[f32], dec: &[f32], out: &mut Vec<f32>) {
        let d = self.out.k;
        let rows = enc.len() / d;
        let mut h = vec![0f32; rows * d];
        for (hr, er) in h.chunks_exact_mut(d).zip(enc.chunks_exact(d)) {
            for ((o, &a), &b) in hr.iter_mut().zip(er).zip(dec) {
                *o = ops::tanh(a + b);
            }
        }
        qa.quantize_rows(team, &h, rows, d);
        out.clear();
        out.resize(rows * self.vocab, 0.0);
        matmul(team, qa, &self.out, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_code_center_and_ends() {
        let pe = position_code(3);
        assert_eq!(pe.len(), 5 * POS_DIM);
        // distance 0: angle 0 -> cos 1, sin 0
        let mid = &pe[2 * POS_DIM..3 * POS_DIM];
        assert_eq!(&mid[..4], &[1.0, 0.0, 1.0, 0.0]);
        assert_eq!(mid[POS_DIM - 1], 1.0);
        // symmetric distances: same cosines, opposite sines
        let (a, b) = (&pe[..POS_DIM], &pe[4 * POS_DIM..]);
        assert!((a[0] - b[0]).abs() < 1e-7 && (a[1] + b[1]).abs() < 1e-7);
        // the value the export's table holds at distance -999 (first row)
        let big = position_code(1000);
        let want = [0.216_261_46f32, -0.976_335_47, -0.906_461_95, -0.422_287_46];
        for (g, w) in big[..4].iter().zip(want) {
            assert!((g - w).abs() < 1e-6, "{g} {w}");
        }
    }
}
