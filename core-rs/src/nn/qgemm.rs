//! Integer matrix products of the dynamically quantized speech models.
//!
//! The ONNX exports quantize activations at run time (DynamicQuantizeLinear:
//! one u8 scale and zero point per tensor) and multiply them with int8 or
//! uint8 weights (MatMulInteger, ConvInteger). Scale and zero point are
//! computed here exactly as ONNX Runtime computes them, and the integer sums
//! are exact on every CPU: with VNNI (vpdpbusd), with AVX2 (16-bit products
//! summed in 32 bits, never saturated) and in plain Rust. So every product
//! gives the integers the ONNX definition gives.
//!
//! Layouts: a weight matrix (K x N) is cut into panels of 16 columns. For
//! VNNI a panel holds groups of 4 rows ([K/4][16][4] bytes), otherwise pairs
//! of rows ([K/2][16][2]). uint8 weights are stored as w - 128 (int8) and
//! the difference is put back with the zero-point terms.

use crate::team::{Parts, Team};
use std::sync::OnceLock;

/// Columns per panel.
pub const NR: usize = 16;
/// Rows per micro tile.
const MR: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kernel {
    /// AVX-VNNI (vpdpbusd on 256-bit registers)
    Vnni,
    /// AVX-512 VNNI with VL (the same instruction, EVEX encoded)
    Vnni512,
    /// AVX2: 16-bit products, 32-bit sums
    Avx2,
    /// no SIMD
    Plain,
}

impl Kernel {
    fn vnni(self) -> bool {
        matches!(self, Kernel::Vnni | Kernel::Vnni512)
    }
}

/// The fastest kernel this CPU runs. MAGI_NN_KERNEL=avx2|plain picks a
/// slower one (for comparisons).
pub fn kernel() -> Kernel {
    static K: OnceLock<Kernel> = OnceLock::new();
    *K.get_or_init(|| {
        let all = available();
        match std::env::var("MAGI_NN_KERNEL").ok().as_deref() {
            Some("plain") => Kernel::Plain,
            Some("avx2") if all.contains(&Kernel::Avx2) => Kernel::Avx2,
            _ => all[0],
        }
    })
}

/// The kernels this CPU can run, fastest first.
pub fn available() -> Vec<Kernel> {
    let mut v = Vec::new();
    #[cfg(target_arch = "x86_64")]
    {
        let avx2 = std::arch::is_x86_feature_detected!("avx2");
        if avx2 && std::arch::is_x86_feature_detected!("avxvnni") {
            v.push(Kernel::Vnni);
        }
        if avx2
            && std::arch::is_x86_feature_detected!("avx512vnni")
            && std::arch::is_x86_feature_detected!("avx512vl")
        {
            v.push(Kernel::Vnni512);
        }
        if avx2 {
            v.push(Kernel::Avx2);
        }
    }
    v.push(Kernel::Plain);
    v
}

/// Scale and zero point of DynamicQuantizeLinear for a tensor with this
/// minimum and maximum, as ONNX Runtime computes them.
pub fn quant_params(min: f32, max: f32) -> (f32, i32) {
    let min = min.min(0.0);
    let max = max.max(0.0);
    let scale = if max == min {
        1.0f32
    } else {
        (max - min) / 255.0f32
    };
    let izp = 0.0f32 - min / scale;
    let zp = izp.clamp(0.0, 255.0).round_ties_even() as i32;
    (scale, zp)
}

/// One value quantized like MlasQuantizeLinear (division, round half to even).
#[inline(always)]
pub fn quant_one(x: f32, scale: f32, zp: i32) -> u8 {
    let lo = (0 - zp) as f32;
    let hi = (255 - zp) as f32;
    let v = (x / scale).max(lo).min(hi).round_ties_even();
    (v as i32 + zp) as u8
}

#[inline(always)]
fn quant_slice_body(x: &[f32], scale: f32, zp: i32, out: &mut [u8]) {
    for (o, &v) in out.iter_mut().zip(x) {
        *o = quant_one(v, scale, zp);
    }
}

#[inline(always)]
fn minmax_body(x: &[f32]) -> (f32, f32) {
    let (mut lo, mut hi) = ([f32::INFINITY; 8], [f32::NEG_INFINITY; 8]);
    let mut it = x.chunks_exact(8);
    for c in &mut it {
        for j in 0..8 {
            lo[j] = lo[j].min(c[j]);
            hi[j] = hi[j].max(c[j]);
        }
    }
    for &v in it.remainder() {
        lo[0] = lo[0].min(v);
        hi[0] = hi[0].max(v);
    }
    (
        lo.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        hi.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
    )
}

#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn quant8(
    p: *const f32,
    sc: std::arch::x86_64::__m256,
    lo: std::arch::x86_64::__m256,
    hi: std::arch::x86_64::__m256,
    z: std::arch::x86_64::__m256i,
) -> std::arch::x86_64::__m256i {
    use std::arch::x86_64::*;
    let v = _mm256_div_ps(_mm256_loadu_ps(p), sc);
    let v = _mm256_min_ps(_mm256_max_ps(v, lo), hi);
    let v = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(v);
    _mm256_add_epi32(_mm256_cvttps_epi32(v), z)
}

/// quant_one on 32 values at a time (the same operations: divide, clamp,
/// round half to even, add the zero point).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn quant_slice_avx2(x: &[f32], scale: f32, zp: i32, out: &mut [u8]) {
    use std::arch::x86_64::*;
    let n = x.len().min(out.len());
    let sc = _mm256_set1_ps(scale);
    let lo = _mm256_set1_ps((0 - zp) as f32);
    let hi = _mm256_set1_ps((255 - zp) as f32);
    let z = _mm256_set1_epi32(zp);
    let perm = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7);
    let (px, po) = (x.as_ptr(), out.as_mut_ptr());
    let mut i = 0;
    while i + 32 <= n {
        let a = quant8(px.add(i), sc, lo, hi, z);
        let b = quant8(px.add(i + 8), sc, lo, hi, z);
        let c = quant8(px.add(i + 16), sc, lo, hi, z);
        let d = quant8(px.add(i + 24), sc, lo, hi, z);
        let bytes = _mm256_packus_epi16(_mm256_packs_epi32(a, b), _mm256_packs_epi32(c, d));
        _mm256_storeu_si256(
            po.add(i) as *mut __m256i,
            _mm256_permutevar8x32_epi32(bytes, perm),
        );
        i += 32;
    }
    quant_slice_body(&x[i..n], scale, zp, &mut out[i..n])
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn minmax_avx2(x: &[f32]) -> (f32, f32) {
    use std::arch::x86_64::*;
    let n = x.len();
    let p = x.as_ptr();
    let mut lo = [_mm256_set1_ps(f32::INFINITY); 4];
    let mut hi = [_mm256_set1_ps(f32::NEG_INFINITY); 4];
    let mut i = 0;
    while i + 32 <= n {
        for j in 0..4 {
            let v = _mm256_loadu_ps(p.add(i + 8 * j));
            lo[j] = _mm256_min_ps(lo[j], v);
            hi[j] = _mm256_max_ps(hi[j], v);
        }
        i += 32;
    }
    let l = _mm256_min_ps(_mm256_min_ps(lo[0], lo[1]), _mm256_min_ps(lo[2], lo[3]));
    let h = _mm256_max_ps(_mm256_max_ps(hi[0], hi[1]), _mm256_max_ps(hi[2], hi[3]));
    let (mut a, mut b) = ([0f32; 8], [0f32; 8]);
    _mm256_storeu_ps(a.as_mut_ptr(), l);
    _mm256_storeu_ps(b.as_mut_ptr(), h);
    let (rl, rh) = minmax_body(&x[i..]);
    (
        a.iter().fold(rl, |m, &v| m.min(v)),
        b.iter().fold(rh, |m, &v| m.max(v)),
    )
}

fn avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        static A: OnceLock<bool> = OnceLock::new();
        *A.get_or_init(|| std::arch::is_x86_feature_detected!("avx2"))
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Quantizes `x` into `out` with the given scale and zero point.
pub fn quant_slice(x: &[f32], scale: f32, zp: i32, out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: AVX2 is present
        return unsafe { quant_slice_avx2(x, scale, zp, out) };
    }
    quant_slice_body(x, scale, zp, out)
}

/// Minimum and maximum of `x` (exact).
pub fn minmax(x: &[f32]) -> (f32, f32) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: AVX2 is present
        return unsafe { minmax_avx2(x) };
    }
    minmax_body(x)
}

/// Minimum and maximum over the team.
pub fn minmax_par(team: &Team, x: &[f32]) -> (f32, f32) {
    let chunk = 1 << 16;
    let n = x.len().div_ceil(chunk);
    if n <= 1 {
        return minmax(x);
    }
    let parts: Vec<std::sync::Mutex<(f32, f32)>> = (0..n)
        .map(|_| std::sync::Mutex::new((f32::INFINITY, f32::NEG_INFINITY)))
        .collect();
    team.for_chunks(n, &|c| {
        let s = &x[c * chunk..((c + 1) * chunk).min(x.len())];
        *parts[c].lock().unwrap_or_else(|e| e.into_inner()) = minmax(s);
    });
    parts
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| {
            let (l, h) = *p.lock().unwrap_or_else(|e| e.into_inner());
            (a.min(l), b.max(h))
        })
}

/// Quantized activations: rows of K values, ready for one kernel.
pub struct QAct {
    pub m: usize,
    pub k: usize,
    kp: usize,
    kernel: Kernel,
    /// [m][kp] u8 (always filled)
    u8s: Vec<u8>,
    /// [m][kp] the same values as i16 (AVX2 / plain kernels)
    i16s: Vec<i16>,
    rowsum: Vec<i32>,
    pub scale: f32,
    pub zp: i32,
    /// per-row (scale, zero point) when each row was quantized on its own
    /// (one ONNX call per row, run as one product); empty: `scale`/`zp`
    rq: Vec<(f32, i32)>,
}

impl QAct {
    pub fn new(kernel: Kernel) -> QAct {
        QAct {
            m: 0,
            k: 0,
            kp: 0,
            kernel,
            u8s: Vec::new(),
            i16s: Vec::new(),
            rowsum: Vec::new(),
            scale: 1.0,
            zp: 0,
            rq: Vec::new(),
        }
    }

    pub fn kernel(&self) -> Kernel {
        self.kernel
    }

    /// Row r of the quantized values (K bytes).
    pub fn row(&self, r: usize) -> &[u8] {
        &self.u8s[r * self.kp..r * self.kp + self.k]
    }

    /// Quantizes `x` ([m][k] row-major) with one scale and zero point for
    /// the whole tensor, exactly as DynamicQuantizeLinear in ONNX Runtime.
    pub fn quantize(&mut self, team: &Team, x: &[f32], m: usize, k: usize) {
        assert!(x.len() >= m * k);
        let x = &x[..m * k];
        let (lo, hi) = minmax_par(team, x);
        let (scale, zp) = quant_params(lo, hi);
        self.build(team, m, k, scale, zp, &|r, row| {
            quant_slice(&x[r * k..(r + 1) * k], scale, zp, row)
        });
    }

    /// Quantizes every row of `x` ([m][k]) with its own scale and zero
    /// point: the same numbers as m separate DynamicQuantizeLinear calls on
    /// one row each, so m one-row ONNX calls can run as one product.
    pub fn quantize_rows(&mut self, team: &Team, x: &[f32], m: usize, k: usize) {
        assert!(x.len() >= m * k);
        let rq: Vec<(f32, i32)> = (0..m)
            .map(|r| {
                let (lo, hi) = minmax(&x[r * k..(r + 1) * k]);
                quant_params(lo, hi)
            })
            .collect();
        let q = &rq;
        self.build(team, m, k, 1.0, 0, &|r, row| {
            quant_slice(&x[r * k..(r + 1) * k], q[r].0, q[r].1, row)
        });
        self.rq = rq;
    }

    /// Scale and zero point of row r.
    #[inline]
    fn params(&self, r: usize) -> (f32, i32) {
        if self.rq.is_empty() {
            (self.scale, self.zp)
        } else {
            self.rq[r]
        }
    }

    /// Rows of already-quantized values: `fill(r, row)` writes row r (K
    /// bytes, e.g. an im2col row of a quantized tensor).
    pub fn build(
        &mut self,
        team: &Team,
        m: usize,
        k: usize,
        scale: f32,
        zp: i32,
        fill: &(dyn Fn(usize, &mut [u8]) + Sync),
    ) {
        let kp = k.div_ceil(4) * 4;
        self.m = m;
        self.k = k;
        self.kp = kp;
        self.scale = scale;
        self.zp = zp;
        self.rq.clear();
        self.u8s.clear();
        self.u8s.resize(m * kp, 0);
        self.rowsum.clear();
        self.rowsum.resize(m, 0);
        let wide = !self.kernel.vnni();
        if wide {
            self.i16s.clear();
            self.i16s.resize(m * kp, 0);
        }
        let pu = Parts::new(&mut self.u8s[..]);
        let pi = Parts::new(&mut self.i16s[..]);
        let ps = Parts::new(&mut self.rowsum[..]);
        let rows_per = (4096 / kp.max(1)).clamp(1, 64);
        let chunks = m.div_ceil(rows_per);
        team.for_chunks(chunks, &|c| {
            for r in c * rows_per..((c + 1) * rows_per).min(m) {
                // SAFETY: row r belongs to this chunk only
                let row = unsafe { pu.range(r * kp, kp) };
                fill(r, &mut row[..k]);
                let s: i32 = row[..k].iter().map(|&v| v as i32).sum();
                unsafe { ps.range(r, 1)[0] = s };
                if wide {
                    let w = unsafe { pi.range(r * kp, kp) };
                    for (d, &v) in w.iter_mut().zip(row.iter()) {
                        *d = v as i16;
                    }
                }
            }
        });
    }
}

/// A weight matrix (K x N) packed for one kernel.
pub struct QWeight {
    pub k: usize,
    pub n: usize,
    kp: usize,
    kernel: Kernel,
    data: Vec<i8>,
    /// per column: sum over k of the stored int8 values
    colsum: Vec<i32>,
    /// stored value + c = weight - zero point
    c: i32,
    pub scale: f32,
    /// one scale per column (filled up to whole panels), when the export has
    /// them; empty: `scale` for every column
    scales: Vec<f32>,
    pub bias: Option<Vec<f32>>,
}

impl QWeight {
    /// Packs a K x N matrix; `get(k, n)` gives the stored byte (uint8 or
    /// int8 bits) of row k, column n.
    #[allow(clippy::too_many_arguments)]
    pub fn pack(
        team: &Team,
        kernel: Kernel,
        k: usize,
        n: usize,
        signed: bool,
        zp: i32,
        scale: f32,
        bias: Option<Vec<f32>>,
        get: &(dyn Fn(usize, usize) -> u8 + Sync),
    ) -> QWeight {
        if let Some(b) = &bias {
            assert_eq!(b.len(), n, "bias length");
        }
        let kp = k.div_ceil(4) * 4;
        let panels = n.div_ceil(NR);
        let mut data = vec![0i8; panels * kp * NR];
        let mut colsum = vec![0i32; panels * NR];
        let conv = |b: u8| -> i8 {
            if signed {
                b as i8
            } else {
                (b as i32 - 128) as i8
            }
        };
        let pd = Parts::new(&mut data[..]);
        let pc = Parts::new(&mut colsum[..]);
        let vnni = kernel.vnni();
        team.for_chunks(panels, &|p| {
            // SAFETY: panel p owns its block of data and its 16 column sums
            let d = unsafe { pd.range(p * kp * NR, kp * NR) };
            let cs = unsafe { pc.range(p * NR, NR) };
            for (j, csj) in cs.iter_mut().enumerate() {
                let col = p * NR + j;
                if col >= n {
                    continue;
                }
                let mut s = 0i32;
                for kk in 0..k {
                    let v = conv(get(kk, col));
                    s += v as i32;
                    let idx = if vnni {
                        (kk / 4) * 64 + j * 4 + kk % 4
                    } else {
                        (kk / 2) * 32 + j * 2 + kk % 2
                    };
                    d[idx] = v;
                }
                *csj = s;
            }
        });
        QWeight {
            k,
            n,
            kp,
            kernel,
            data,
            colsum,
            c: if signed { -zp } else { 128 - zp },
            scale,
            scales: Vec::new(),
            bias,
        }
    }

    /// The same weights with a scale of its own for every column.
    pub fn with_scales(mut self, scales: &[f32]) -> QWeight {
        assert_eq!(scales.len(), self.n, "one scale per column");
        self.scales = scales.to_vec();
        self.scales.resize(self.n.div_ceil(NR) * NR, 0.0);
        self
    }

    /// Packs a row-major K x N matrix (MatMulInteger's B).
    #[allow(clippy::too_many_arguments)]
    pub fn from_kn(
        team: &Team,
        kernel: Kernel,
        w: &[u8],
        k: usize,
        n: usize,
        signed: bool,
        zp: i32,
        scale: f32,
        bias: Option<Vec<f32>>,
    ) -> QWeight {
        assert_eq!(w.len(), k * n);
        Self::pack(team, kernel, k, n, signed, zp, scale, bias, &|r, c| {
            w[r * n + c]
        })
    }

    /// Packs a matrix stored as N rows of K (conv weights [cout][cin*kw]).
    #[allow(clippy::too_many_arguments)]
    pub fn from_nk(
        team: &Team,
        kernel: Kernel,
        w: &[u8],
        k: usize,
        n: usize,
        signed: bool,
        zp: i32,
        scale: f32,
        bias: Option<Vec<f32>>,
    ) -> QWeight {
        assert_eq!(w.len(), k * n);
        Self::pack(team, kernel, k, n, signed, zp, scale, bias, &|r, c| {
            w[c * k + r]
        })
    }

    pub fn bytes(&self) -> usize {
        self.data.len()
    }
}

/// out[r][col] = sum_k (a - za) * (w - zw) * (a.scale * w.scale[col]) + bias[col],
/// for every row r of `a`; `out` is [a.m][w.n] row-major.
pub fn matmul(team: &Team, a: &QAct, w: &QWeight, out: &mut [f32]) {
    matmul_cols(team, a, w, 0, w.n, out, w.n);
}

/// The same for columns [c0, c1) only, written to out[r * ldo + (col - c0)].
pub fn matmul_cols(
    team: &Team,
    a: &QAct,
    w: &QWeight,
    c0: usize,
    c1: usize,
    out: &mut [f32],
    ldo: usize,
) {
    assert_eq!(a.k, w.k, "inner dimensions differ");
    assert_eq!(a.kernel, w.kernel, "packed for different kernels");
    assert!(c0.is_multiple_of(NR) && c1 <= w.n && c0 <= c1);
    let m = a.m;
    if m == 0 || c1 == c0 {
        return;
    }
    assert!(out.len() >= (m - 1) * ldo + (c1 - c0) && c1 - c0 <= ldo);
    let p0 = c0 / NR;
    let p1 = c1.div_ceil(NR);
    let panels = p1 - p0;
    // Tasks: blocks of rows x blocks of panels, enough of them for the team.
    let mb = if m >= 256 { 64 } else { m.min(64) };
    let mblocks = m.div_ceil(mb);
    let want = team.threads() * 4;
    let pb = if mblocks >= want {
        4.min(panels)
    } else {
        (panels * mblocks).div_ceil(want).clamp(1, 4.min(panels))
    };
    let pblocks = panels.div_ceil(pb);
    let per_row = !a.rq.is_empty();
    let po = Parts::new(&mut out[..]);
    team.for_chunks(mblocks * pblocks, &|t| {
        let (bi, bj) = (t / pblocks, t % pblocks);
        let (r0, r1) = (bi * mb, ((bi + 1) * mb).min(m));
        let (q0, q1) = (p0 + bj * pb, (p0 + (bj + 1) * pb).min(p1));
        let mut acc = [[0i32; NR]; MR];
        let mut zcol = [0i32; NR];
        let zcols = |zcol: &mut [i32; NR], zp: i32, p: usize| {
            for (j, z) in zcol.iter_mut().enumerate() {
                *z = zp.wrapping_mul(w.colsum[p * NR + j]);
            }
        };
        let mut scol = [0f32; NR];
        let scols = |scol: &mut [f32; NR], sa: f32, p: usize| {
            if w.scales.is_empty() {
                scol.fill(sa * w.scale);
            } else {
                for (s, &ws) in scol.iter_mut().zip(&w.scales[p * NR..]) {
                    *s = sa * ws;
                }
            }
        };
        for p in q0..q1 {
            let cols = (c1 - p * NR).min(NR);
            if !per_row {
                zcols(&mut zcol, a.zp, p);
                scols(&mut scol, a.scale, p);
            }
            let bias = w.bias.as_ref().map(|b| &b[p * NR..p * NR + cols]);
            let mut r = r0;
            while r < r1 {
                let rows = (r1 - r).min(MR);
                tile(a, w, r, rows, p, &mut acc);
                for (i, accr) in acc.iter().enumerate().take(rows) {
                    let row = r + i;
                    let (sa, za) = a.params(row);
                    if per_row {
                        zcols(&mut zcol, za, p);
                        scols(&mut scol, sa, p);
                    }
                    let base =
                        w.c.wrapping_mul(a.rowsum[row].wrapping_sub((w.k as i32).wrapping_mul(za)));
                    // SAFETY: the columns of panel p in this row belong to this task only
                    let o = unsafe { po.range(row * ldo + p * NR - c0, cols) };
                    epilogue(accr, &zcol, base, &scol, bias, o);
                }
                r += rows;
            }
        }
    });
}

/// out[j] = (acc[j] - zcol[j] + base) as f32 * s[j] + bias[j] for the valid
/// columns. The sum is the exact integer of the zero-point-corrected
/// product (it fits in i32, so wrapping arithmetic gives it).
#[inline]
fn epilogue(
    acc: &[i32; NR],
    zcol: &[i32; NR],
    base: i32,
    s: &[f32; NR],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: AVX2 is present; out and bias hold out.len() <= 16 values
        return unsafe { epilogue_avx2(acc, zcol, base, s, bias, out) };
    }
    for (j, o) in out.iter_mut().enumerate() {
        let exact = acc[j].wrapping_sub(zcol[j]).wrapping_add(base);
        let mut y = exact as f32 * s[j];
        if let Some(b) = bias {
            y += b[j];
        }
        *o = y;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn epilogue_avx2(
    acc: &[i32; NR],
    zcol: &[i32; NR],
    base: i32,
    s: &[f32; NR],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let w = out.len() as i32;
    let lane = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
    let bv = _mm256_set1_epi32(base);
    for h in 0..2 {
        let sv = _mm256_loadu_ps(s.as_ptr().add(8 * h));
        let m = _mm256_cmpgt_epi32(_mm256_set1_epi32(w - 8 * h as i32), lane);
        let d = _mm256_loadu_si256(acc.as_ptr().add(8 * h) as *const __m256i);
        let z = _mm256_loadu_si256(zcol.as_ptr().add(8 * h) as *const __m256i);
        let e = _mm256_add_epi32(_mm256_sub_epi32(d, z), bv);
        let mut y = _mm256_mul_ps(_mm256_cvtepi32_ps(e), sv);
        if let Some(b) = bias {
            y = _mm256_add_ps(y, _mm256_maskload_ps(b.as_ptr().wrapping_add(8 * h), m));
        }
        _mm256_maskstore_ps(out.as_mut_ptr().wrapping_add(8 * h), m, y);
    }
}

/// Raw integer sums sum_k a[r][k] * stored_w[k][col] for rows r..r+rows of panel p.
fn tile(a: &QAct, w: &QWeight, r: usize, rows: usize, p: usize, acc: &mut [[i32; NR]; MR]) {
    let bp = &w.data[p * w.kp * NR..(p + 1) * w.kp * NR];
    match a.kernel {
        #[cfg(target_arch = "x86_64")]
        Kernel::Vnni | Kernel::Vnni512 => {
            let ap = a.u8s[r * a.kp..].as_ptr();
            let kg = a.kp / 4;
            // SAFETY: the kernel was chosen from the CPU's features; the
            // pointers cover rows r..r+rows of kp bytes and kg groups of 64 bytes.
            unsafe {
                macro_rules! go {
                    ($f:ident) => {
                        match rows {
                            1 => x86::$f::<1>(ap, a.kp, bp.as_ptr(), kg, acc),
                            2 => x86::$f::<2>(ap, a.kp, bp.as_ptr(), kg, acc),
                            3 => x86::$f::<3>(ap, a.kp, bp.as_ptr(), kg, acc),
                            _ => x86::$f::<4>(ap, a.kp, bp.as_ptr(), kg, acc),
                        }
                    };
                }
                if a.kernel == Kernel::Vnni {
                    go!(tile_vnni)
                } else {
                    go!(tile_vnni512)
                }
            }
        }
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx2 => {
            let ap = a.i16s[r * a.kp..].as_ptr();
            let kq = a.kp / 2;
            // SAFETY: as above, with pairs of rows (32 bytes per pair)
            unsafe {
                match rows {
                    1 => x86::tile_avx2::<1>(ap, a.kp, bp.as_ptr(), kq, acc),
                    2 => x86::tile_avx2::<2>(ap, a.kp, bp.as_ptr(), kq, acc),
                    3 => x86::tile_avx2::<3>(ap, a.kp, bp.as_ptr(), kq, acc),
                    _ => x86::tile_avx2::<4>(ap, a.kp, bp.as_ptr(), kq, acc),
                }
            }
        }
        _ => {
            for (i, accr) in acc.iter_mut().enumerate().take(rows) {
                let ar = &a.i16s[(r + i) * a.kp..(r + i + 1) * a.kp];
                *accr = [0; NR];
                for (q, pair) in ar.chunks_exact(2).enumerate() {
                    let (a0, a1) = (pair[0] as i32, pair[1] as i32);
                    let b = &bp[q * 32..q * 32 + 32];
                    for (j, x) in accr.iter_mut().enumerate() {
                        *x += a0 * b[2 * j] as i32 + a1 * b[2 * j + 1] as i32;
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::{MR, NR};
    use std::arch::x86_64::*;

    macro_rules! vnni_tile {
        ($name:ident, $feat:literal, $dp:ident) => {
            /// # Safety
            /// The CPU has the features; `a` covers R rows of `lda` bytes
            /// (4 * kg used), `b` covers kg groups of 64 bytes.
            #[target_feature(enable = $feat)]
            pub unsafe fn $name<const R: usize>(
                a: *const u8,
                lda: usize,
                b: *const i8,
                kg: usize,
                out: &mut [[i32; NR]; MR],
            ) {
                let mut acc = [[_mm256_setzero_si256(); 2]; R];
                for g in 0..kg {
                    let b0 = _mm256_loadu_si256(b.add(g * 64) as *const __m256i);
                    let b1 = _mm256_loadu_si256(b.add(g * 64 + 32) as *const __m256i);
                    for (r, accr) in acc.iter_mut().enumerate() {
                        let av = _mm256_set1_epi32(
                            (a.add(r * lda + g * 4) as *const i32).read_unaligned(),
                        );
                        accr[0] = $dp(accr[0], av, b0);
                        accr[1] = $dp(accr[1], av, b1);
                    }
                }
                for (r, accr) in acc.iter().enumerate() {
                    _mm256_storeu_si256(out[r].as_mut_ptr() as *mut __m256i, accr[0]);
                    _mm256_storeu_si256(out[r].as_mut_ptr().add(8) as *mut __m256i, accr[1]);
                }
            }
        };
    }
    vnni_tile!(tile_vnni, "avx2,avxvnni", _mm256_dpbusd_avx_epi32);
    vnni_tile!(
        tile_vnni512,
        "avx2,avx512vnni,avx512vl",
        _mm256_dpbusd_epi32
    );

    /// # Safety
    /// AVX2 present; `a` covers R rows of `lda` i16 (2 * kq used), `b`
    /// covers kq pairs of 32 bytes.
    #[target_feature(enable = "avx2")]
    pub unsafe fn tile_avx2<const R: usize>(
        a: *const i16,
        lda: usize,
        b: *const i8,
        kq: usize,
        out: &mut [[i32; NR]; MR],
    ) {
        let mut acc = [[_mm256_setzero_si256(); 2]; R];
        for q in 0..kq {
            let b0 = _mm256_cvtepi8_epi16(_mm_loadu_si128(b.add(q * 32) as *const __m128i));
            let b1 = _mm256_cvtepi8_epi16(_mm_loadu_si128(b.add(q * 32 + 16) as *const __m128i));
            for (r, accr) in acc.iter_mut().enumerate() {
                let av = _mm256_set1_epi32((a.add(r * lda + q * 2) as *const i32).read_unaligned());
                accr[0] = _mm256_add_epi32(accr[0], _mm256_madd_epi16(av, b0));
                accr[1] = _mm256_add_epi32(accr[1], _mm256_madd_epi16(av, b1));
            }
        }
        for (r, accr) in acc.iter().enumerate() {
            _mm256_storeu_si256(out[r].as_mut_ptr() as *mut __m256i, accr[0]);
            _mm256_storeu_si256(out[r].as_mut_ptr().add(8) as *mut __m256i, accr[1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn f(&mut self) -> f32 {
            (self.next() % 20001) as f32 / 10000.0 - 1.0
        }
    }

    /// The SIMD quantizer gives quant_one's bytes, ties included.
    #[test]
    fn quantize_matches_scalar() {
        let mut g = Lcg(11);
        let mut x: Vec<f32> = (-300..300).map(|i| i as f32 * 0.5).collect();
        x.extend((0..1000).map(|_| g.f() * 7.0));
        for &(scale, zp) in &[(1.0f32, 128i32), (0.5, 0), (0.031, 255), (0.0123, 77)] {
            let mut out = vec![0u8; x.len()];
            quant_slice(&x, scale, zp, &mut out);
            for (i, (&v, &q)) in x.iter().zip(&out).enumerate() {
                assert_eq!(
                    q,
                    quant_one(v, scale, zp),
                    "x[{i}] = {v} scale {scale} zp {zp}"
                );
            }
        }
        let (lo, hi) = minmax(&x);
        assert_eq!(
            (lo, hi),
            (
                x.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
                x.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b))
            )
        );
    }

    /// Rows quantized on their own give, in one product, the numbers of
    /// one-row products.
    #[test]
    fn rows_quantized_alone() {
        let team = Team::new(3, "qgemm-rows").unwrap();
        let mut g = Lcg(5);
        let (m, k, n) = (9usize, 70usize, 37usize);
        // rows with very different ranges
        let x: Vec<f32> = (0..m * k)
            .map(|i| g.f() * (1 + i / k) as f32 * 0.7 + 0.1)
            .collect();
        let w: Vec<u8> = (0..k * n).map(|_| g.next() as u8).collect();
        let bias: Vec<f32> = (0..n).map(|_| g.f()).collect();
        for kern in available() {
            let qw = QWeight::from_kn(&team, kern, &w, k, n, true, 0, 0.02, Some(bias.clone()));
            let mut qa = QAct::new(kern);
            qa.quantize_rows(&team, &x, m, k);
            let mut all = vec![0f32; m * n];
            matmul(&team, &qa, &qw, &mut all);
            for r in 0..m {
                let mut one = QAct::new(kern);
                one.quantize(&team, &x[r * k..(r + 1) * k], 1, k);
                let mut want = vec![0f32; n];
                matmul(&team, &one, &qw, &mut want);
                assert_eq!(&all[r * n..(r + 1) * n], &want[..], "{kern:?} row {r}");
            }
            // a later per-tensor quantization clears the row parameters
            qa.quantize(&team, &x, m, k);
            let mut t = vec![0f32; m * n];
            matmul(&team, &qa, &qw, &mut t);
            assert_ne!(t, all);
        }
    }

    #[test]
    fn params_like_onnx_runtime() {
        assert_eq!(quant_params(0.0, 0.0), (1.0, 0));
        let (s, z) = quant_params(-1.0, 3.0);
        assert_eq!(s, 4.0 / 255.0);
        assert_eq!(z, (1.0f32 / s).round_ties_even() as i32);
        assert_eq!(quant_one(3.0, s, z), 255);
        assert_eq!(quant_one(-1.0, s, z), 0);
        assert_eq!(quant_one(0.0, s, z), z as u8);
        // all-positive input: zero point 0
        assert_eq!(quant_params(0.5, 2.0).1, 0);
    }

    /// A scale per column gives column by column the numbers of a product
    /// with that one scale.
    #[test]
    fn a_scale_for_every_column() {
        let team = Team::new(2, "qgemm-columns").unwrap();
        let mut g = Lcg(13);
        let (m, k, n) = (6usize, 50usize, 37usize);
        let x: Vec<f32> = (0..m * k).map(|_| g.f() * 2.0).collect();
        let w: Vec<u8> = (0..k * n).map(|_| g.next() as u8).collect();
        let bias: Vec<f32> = (0..n).map(|_| g.f()).collect();
        let scales: Vec<f32> = (0..n).map(|c| 0.001 * (c + 1) as f32).collect();
        let one = |kern, s| QWeight::from_kn(&team, kern, &w, k, n, true, 0, s, Some(bias.clone()));
        for kern in available() {
            for rows in [false, true] {
                let mut qa = QAct::new(kern);
                if rows {
                    qa.quantize_rows(&team, &x, m, k);
                } else {
                    qa.quantize(&team, &x, m, k);
                }
                let mut got = vec![0f32; m * n];
                matmul(&team, &qa, &one(kern, 9.0).with_scales(&scales), &mut got);
                let mut want = vec![0f32; m * n];
                for (c, &s) in scales.iter().enumerate() {
                    matmul(&team, &qa, &one(kern, s), &mut want);
                    for r in 0..m {
                        assert_eq!(
                            got[r * n + c],
                            want[r * n + c],
                            "{kern:?} row {r} column {c}"
                        );
                    }
                }
            }
        }
    }

    /// Exact products for every kernel, both weight types, odd sizes.
    #[test]
    fn every_kernel_gives_the_exact_integers() {
        let team = Team::new(3, "qgemm-test").unwrap();
        let mut g = Lcg(7);
        for &(m, k, n) in &[
            (1usize, 5usize, 3usize),
            (7, 33, 40),
            (65, 130, 17),
            (300, 64, 48),
        ] {
            let x: Vec<f32> = (0..m * k).map(|_| g.f() * 3.0 + 0.4).collect();
            for signed in [false, true] {
                let w: Vec<u8> = (0..k * n).map(|_| g.next() as u8).collect();
                let zp = if signed { -3 } else { 131 };
                let bias: Vec<f32> = (0..n).map(|_| g.f()).collect();
                let mut want = vec![0f32; m * n];
                let (lo, hi) = minmax(&x);
                let (sa, za) = quant_params(lo, hi);
                for r in 0..m {
                    for c in 0..n {
                        let mut acc = 0i64;
                        for kk in 0..k {
                            let a = quant_one(x[r * k + kk], sa, za) as i64 - za as i64;
                            let wv = if signed {
                                w[kk * n + c] as i8 as i64
                            } else {
                                w[kk * n + c] as i64
                            };
                            acc += a * (wv - zp as i64);
                        }
                        want[r * n + c] = acc as i32 as f32 * (sa * 0.01) + bias[c];
                    }
                }
                for kern in available() {
                    let qw = QWeight::from_kn(
                        &team,
                        kern,
                        &w,
                        k,
                        n,
                        signed,
                        zp,
                        0.01,
                        Some(bias.clone()),
                    );
                    let mut qa = QAct::new(kern);
                    qa.quantize(&team, &x, m, k);
                    let mut out = vec![0f32; m * n];
                    matmul(&team, &qa, &qw, &mut out);
                    assert_eq!(out, want, "{kern:?} m{m} k{k} n{n} signed {signed}");
                    // a column range
                    if n > 16 {
                        let mut part = vec![0f32; m * 16];
                        matmul_cols(&team, &qa, &qw, 16, n.min(32), &mut part, 16);
                        for r in 0..m {
                            for c in 16..n.min(32) {
                                assert_eq!(part[r * 16 + c - 16], want[r * n + c]);
                            }
                        }
                    }
                }
            }
        }
    }
}
