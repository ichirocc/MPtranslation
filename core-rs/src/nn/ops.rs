//! Float parts of the speech models: layer norm, softmax, activations and
//! the float matrix products of attention, on the model's thread team.
//!
//! Each function has a plain version and an AVX2 + FMA version, chosen at
//! run time. Both do the same operations in the same order (fused
//! multiply-add in both), so they give the same bits; the plain versions
//! are the reference the tests compare against.

use crate::team::Parts;
use crate::team::Team;
use std::sync::OnceLock;

/// AVX2 and FMA are present.
pub fn simd() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        static A: OnceLock<bool> = OnceLock::new();
        *A.get_or_init(|| {
            std::env::var_os("MAGI_NN_PLAIN").is_none()
                && std::arch::is_x86_feature_detected!("avx2")
                && std::arch::is_x86_feature_detected!("fma")
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

const LOG2E: f32 = std::f32::consts::LOG2_E;
/// Below this exp gives 0; above it every result is a normal number.
const EXP_LO: f32 = -87.0;
const EXP_HI: f32 = 88.0;
const EXP_C1: f32 = 0.693_359_4;
const EXP_C2: f32 = -2.121_944_4e-4;
// The polynomial coefficients are the reference implementation's (Cephes)
// literals, kept digit for digit.
#[allow(clippy::excessive_precision)]
const EXP_P: [f32; 6] = [
    1.987_569_1e-4,
    1.398_199_9e-3,
    8.333_452e-3,
    4.166_579_6e-2,
    1.666_666_5e-1,
    5.000_000_1e-1,
];

#[allow(clippy::excessive_precision, clippy::approx_constant)]
const ERF_A: [f32; 9] = [
    1.128_379_2,
    -0.376_126_38,
    0.112_837_91,
    -0.026_866_134,
    0.005_223_785,
    -0.000_854_267_04,
    0.000_119_569_464,
    -1.391_170_0e-5,
    1.059_527e-6,
];
#[allow(clippy::excessive_precision)]
const ERF_B: [f32; 12] = [
    -9.547_73e-6,
    0.564_527_03,
    -0.005_130_379,
    -0.237_122_63,
    -0.253_671_6,
    1.382_708_1,
    -2.407_091_6,
    2.550_128_5,
    -1.793_632_5,
    0.824_598_07,
    -0.225_705_49,
    0.027_985_647,
];
const ERF_SPLIT: f32 = 3.9375;

/// e^x within about 2 ulp; 0 below -87 (so never a denormal).
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    // max then min, as the reference does (clamp would differ for NaN)
    #[allow(clippy::manual_clamp)]
    let xc = x.max(EXP_LO).min(EXP_HI);
    let n = (xc * LOG2E).round_ties_even();
    let r = (-n).mul_add(EXP_C1, xc);
    let r = (-n).mul_add(EXP_C2, r);
    let mut p = EXP_P[0];
    for &c in &EXP_P[1..] {
        p = p.mul_add(r, c);
    }
    let y = p.mul_add(r * r, r) + 1.0;
    let e = f32::from_bits(((n as i32 + 127) as u32) << 23);
    if x < EXP_LO {
        0.0
    } else {
        y * e
    }
}

/// erf(x), absolute error about 2e-7: x * P(x^2) up to |x| = 1, then
/// 1 - exp(-x^2) * Q(1/|x|), and 1 from |x| = 3.9375.
#[inline(always)]
pub fn erf(x: f32) -> f32 {
    let a = x.abs();
    let t = a * a;
    let mut p = ERF_A[8];
    for i in (0..8).rev() {
        p = p.mul_add(t, ERF_A[i]);
    }
    let small = a * p;
    let u = 1.0 / a.max(1.0);
    let mut q = ERF_B[11];
    for i in (0..11).rev() {
        q = q.mul_add(u, ERF_B[i]);
    }
    let big = (-exp(-t)).mul_add(q, 1.0);
    let r = if a <= 1.0 {
        small
    } else if a < ERF_SPLIT {
        big
    } else {
        1.0
    };
    r.copysign(x)
}

#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + exp(-x))
}

#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let a = x.abs().min(20.0);
    let e = exp(2.0 * a);
    (1.0 - 2.0 / (e + 1.0)).copysign(x)
}

/// Cephes' logf polynomial.
const LN_P: [f32; 9] = [
    7.037_683_6e-2,
    -1.151_461e-1,
    1.167_699_9e-1,
    -1.242_014_1e-1,
    1.424_932_3e-1,
    -1.666_805_8e-1,
    2.000_071_5e-1,
    -2.499_999_4e-1,
    0.333_333_3,
];
const LN_HI: f32 = 0.693_359_4;
const LN_LO: f32 = -2.121_944_4e-4;

/// ln(s) for s in [1, 2], within about 1 ulp (Cephes' logf).
#[inline(always)]
pub fn ln_1_2(s: f32) -> f32 {
    let big = s > std::f32::consts::SQRT_2;
    let f = if big { s * 0.5 } else { s } - 1.0;
    let e = if big { 1.0f32 } else { 0.0 };
    let z = f * f;
    let mut p = LN_P[0];
    for &c in &LN_P[1..] {
        p = p.mul_add(f, c);
    }
    let y = p * f * z;
    let y = e.mul_add(LN_LO, y);
    let y = (-0.5f32).mul_add(z, y);
    e.mul_add(LN_HI, f + y)
}

/// Swoosh of Zipformer: softplus(x - shift) - 0.08 x - off, the softplus
/// as max(z, 0) + ln(1 + e^-|z|).
#[inline(always)]
pub fn swoosh1(x: f32, shift: f32, off: f32) -> f32 {
    let z = x - shift;
    let sp = z.max(0.0) + ln_1_2(1.0 + exp(-z.abs()));
    (sp - x * 0.08) - off
}

#[inline(always)]
fn gelu1(v: f32) -> f32 {
    let e = erf(v / std::f32::consts::SQRT_2);
    v * (e + 1.0) * 0.5
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn exp8(x: __m256) -> __m256 {
        let xc = _mm256_min_ps(
            _mm256_max_ps(x, _mm256_set1_ps(EXP_LO)),
            _mm256_set1_ps(EXP_HI),
        );
        let n = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(
            _mm256_mul_ps(xc, _mm256_set1_ps(LOG2E)),
        );
        let r = _mm256_fnmadd_ps(n, _mm256_set1_ps(EXP_C1), xc);
        let r = _mm256_fnmadd_ps(n, _mm256_set1_ps(EXP_C2), r);
        let mut p = _mm256_set1_ps(EXP_P[0]);
        for &c in &EXP_P[1..] {
            p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(c));
        }
        let y = _mm256_add_ps(
            _mm256_fmadd_ps(p, _mm256_mul_ps(r, r), r),
            _mm256_set1_ps(1.0),
        );
        let e = _mm256_castsi256_ps(_mm256_slli_epi32::<23>(_mm256_add_epi32(
            _mm256_cvttps_epi32(n),
            _mm256_set1_epi32(127),
        )));
        let below = _mm256_cmp_ps::<_CMP_LT_OQ>(x, _mm256_set1_ps(EXP_LO));
        _mm256_andnot_ps(below, _mm256_mul_ps(y, e))
    }

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn erf8(x: __m256) -> __m256 {
        let sign = _mm256_set1_ps(-0.0);
        let one = _mm256_set1_ps(1.0);
        let a = _mm256_andnot_ps(sign, x);
        let t = _mm256_mul_ps(a, a);
        let mut p = _mm256_set1_ps(ERF_A[8]);
        for i in (0..8).rev() {
            p = _mm256_fmadd_ps(p, t, _mm256_set1_ps(ERF_A[i]));
        }
        let small = _mm256_mul_ps(a, p);
        let u = _mm256_div_ps(one, _mm256_max_ps(a, one));
        let mut q = _mm256_set1_ps(ERF_B[11]);
        for i in (0..11).rev() {
            q = _mm256_fmadd_ps(q, u, _mm256_set1_ps(ERF_B[i]));
        }
        let e = exp8(_mm256_xor_ps(t, sign));
        let big = _mm256_fnmadd_ps(e, q, one);
        let r = _mm256_blendv_ps(
            one,
            big,
            _mm256_cmp_ps::<_CMP_LT_OQ>(a, _mm256_set1_ps(ERF_SPLIT)),
        );
        let r = _mm256_blendv_ps(r, small, _mm256_cmp_ps::<_CMP_LE_OQ>(a, one));
        _mm256_or_ps(_mm256_andnot_ps(sign, r), _mm256_and_ps(x, sign))
    }

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn sigmoid8(x: __m256) -> __m256 {
        let one = _mm256_set1_ps(1.0);
        let e = exp8(_mm256_xor_ps(x, _mm256_set1_ps(-0.0)));
        _mm256_div_ps(one, _mm256_add_ps(one, e))
    }

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn tanh8(x: __m256) -> __m256 {
        let sign = _mm256_set1_ps(-0.0);
        let one = _mm256_set1_ps(1.0);
        let a = _mm256_min_ps(_mm256_andnot_ps(sign, x), _mm256_set1_ps(20.0));
        let e = exp8(_mm256_mul_ps(_mm256_set1_ps(2.0), a));
        let r = _mm256_sub_ps(
            one,
            _mm256_div_ps(_mm256_set1_ps(2.0), _mm256_add_ps(e, one)),
        );
        _mm256_or_ps(_mm256_andnot_ps(sign, r), _mm256_and_ps(x, sign))
    }

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn gelu8(v: __m256) -> __m256 {
        let e = erf8(_mm256_div_ps(v, _mm256_set1_ps(std::f32::consts::SQRT_2)));
        _mm256_mul_ps(
            _mm256_mul_ps(v, _mm256_add_ps(e, _mm256_set1_ps(1.0))),
            _mm256_set1_ps(0.5),
        )
    }

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn swoosh8(x: __m256, shift: f32, off: f32) -> __m256 {
        let sign = _mm256_set1_ps(-0.0);
        let one = _mm256_set1_ps(1.0);
        let z = _mm256_sub_ps(x, _mm256_set1_ps(shift));
        let u = exp8(_mm256_or_ps(z, sign));
        let s = _mm256_add_ps(one, u);
        let big = _mm256_cmp_ps::<_CMP_GT_OQ>(s, _mm256_set1_ps(std::f32::consts::SQRT_2));
        let m = _mm256_blendv_ps(s, _mm256_mul_ps(s, _mm256_set1_ps(0.5)), big);
        let f = _mm256_sub_ps(m, one);
        let e = _mm256_and_ps(big, one);
        let zz = _mm256_mul_ps(f, f);
        let mut p = _mm256_set1_ps(LN_P[0]);
        for &c in &LN_P[1..] {
            p = _mm256_fmadd_ps(p, f, _mm256_set1_ps(c));
        }
        let y = _mm256_mul_ps(_mm256_mul_ps(p, f), zz);
        let y = _mm256_fmadd_ps(e, _mm256_set1_ps(LN_LO), y);
        let y = _mm256_fmadd_ps(_mm256_set1_ps(-0.5), zz, y);
        let l = _mm256_fmadd_ps(e, _mm256_set1_ps(LN_HI), _mm256_add_ps(f, y));
        let sp = _mm256_add_ps(_mm256_max_ps(z, _mm256_setzero_ps()), l);
        _mm256_sub_ps(
            _mm256_sub_ps(sp, _mm256_mul_ps(x, _mm256_set1_ps(0.08))),
            _mm256_set1_ps(off),
        )
    }

    /// In place: `$v => $f8` on blocks of 8, `$s => $f1` on the rest.
    macro_rules! map8 {
        ($x:expr, $v:ident => $f8:expr, $s:ident => $f1:expr) => {{
            let x: &mut [f32] = $x;
            let n = x.len();
            let p = x.as_mut_ptr();
            let mut i = 0;
            while i + 8 <= n {
                let $v = _mm256_loadu_ps(p.add(i));
                _mm256_storeu_ps(p.add(i), $f8);
                i += 8;
            }
            for e in &mut x[i..] {
                let $s = *e;
                *e = $f1;
            }
        }};
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn gelu(x: &mut [f32]) {
        map8!(x, v => gelu8(v), s => super::gelu1(s))
    }
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn sigmoid_slice(x: &mut [f32]) {
        map8!(x, v => sigmoid8(v), s => super::sigmoid(s))
    }
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn tanh_slice(x: &mut [f32]) {
        map8!(x, v => tanh8(v), s => super::tanh(s))
    }
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn swish(x: &mut [f32]) {
        map8!(x, v => _mm256_mul_ps(v, sigmoid8(v)), s => s * super::sigmoid(s))
    }
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn swoosh(x: &mut [f32], shift: f32, off: f32) {
        map8!(x, v => swoosh8(v, shift, off), s => super::swoosh1(s, shift, off))
    }
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn scale(y: &mut [f32], f: f32) {
        let fv = _mm256_set1_ps(f);
        map8!(y, v => _mm256_mul_ps(v, fv), s => s * f)
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn glu(a: &[f32], g: &[f32], out: &mut [f32]) {
        let n = out.len().min(a.len()).min(g.len());
        let mut i = 0;
        while i + 8 <= n {
            let v = _mm256_mul_ps(
                _mm256_loadu_ps(a.as_ptr().add(i)),
                sigmoid8(_mm256_loadu_ps(g.as_ptr().add(i))),
            );
            _mm256_storeu_ps(out.as_mut_ptr().add(i), v);
            i += 8;
        }
        for j in i..n {
            out[j] = a[j] * super::sigmoid(g[j]);
        }
    }

    /// Horizontal sum in the order of `super::hsum8`.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn hsum(v: __m256) -> f32 {
        let mut l = [0f32; 8];
        _mm256_storeu_ps(l.as_mut_ptr(), v);
        super::hsum8(&l)
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn softmax(x: &mut [f32]) {
        let n = x.len();
        let p = x.as_mut_ptr();
        let mut mv = _mm256_set1_ps(f32::NEG_INFINITY);
        let mut i = 0;
        while i + 8 <= n {
            mv = _mm256_max_ps(mv, _mm256_loadu_ps(p.add(i)));
            i += 8;
        }
        let mut l = [0f32; 8];
        _mm256_storeu_ps(l.as_mut_ptr(), mv);
        let mut m = l.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
        for &v in &x[i..] {
            m = m.max(v);
        }
        let mm = _mm256_set1_ps(m);
        let mut s = _mm256_setzero_ps();
        let mut i = 0;
        while i + 8 <= n {
            let e = exp8(_mm256_sub_ps(_mm256_loadu_ps(p.add(i)), mm));
            _mm256_storeu_ps(p.add(i), e);
            s = _mm256_add_ps(s, e);
            i += 8;
        }
        let mut tail = 0f32;
        for v in &mut x[i..] {
            *v = super::exp(*v - m);
            tail += *v;
        }
        let inv = 1.0 / (hsum(s) + tail);
        let iv = _mm256_set1_ps(inv);
        let mut i = 0;
        while i + 8 <= n {
            _mm256_storeu_ps(p.add(i), _mm256_mul_ps(_mm256_loadu_ps(p.add(i)), iv));
            i += 8;
        }
        for v in &mut x[i..] {
            *v *= inv;
        }
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn dot(a: &[f32], b: &[f32]) -> f32 {
        let n = a.len().min(b.len());
        let (pa, pb) = (a.as_ptr(), b.as_ptr());
        let mut acc = [_mm256_setzero_ps(); 4];
        let mut i = 0;
        while i + 32 <= n {
            for (j, s) in acc.iter_mut().enumerate() {
                *s = _mm256_fmadd_ps(
                    _mm256_loadu_ps(pa.add(i + 8 * j)),
                    _mm256_loadu_ps(pb.add(i + 8 * j)),
                    *s,
                );
            }
            i += 32;
        }
        while i + 8 <= n {
            acc[0] = _mm256_fmadd_ps(
                _mm256_loadu_ps(pa.add(i)),
                _mm256_loadu_ps(pb.add(i)),
                acc[0],
            );
            i += 8;
        }
        let v = _mm256_add_ps(_mm256_add_ps(acc[0], acc[1]), _mm256_add_ps(acc[2], acc[3]));
        let mut t = 0f32;
        while i < n {
            t = a[i].mul_add(b[i], t);
            i += 1;
        }
        hsum(v) + t
    }

    /// `dot` of `a` with each row of `rows` (rows of a.len() values).
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn dots(a: &[f32], rows: &[f32], out: &mut [f32]) {
        let len = a.len();
        let n = out.len().min(rows.len() / len);
        if len != 64 {
            for (o, r) in out[..n].iter_mut().zip(rows.chunks_exact(len)) {
                *o = dot(a, r);
            }
            return;
        }
        // 64 values: `dot`'s two blocks of 32, `a` kept in registers
        let pa = a.as_ptr();
        let av: [__m256; 8] = std::array::from_fn(|k| _mm256_loadu_ps(pa.add(8 * k)));
        for (j, o) in out[..n].iter_mut().enumerate() {
            let pr = rows.as_ptr().add(j * 64);
            let mut acc = [_mm256_setzero_ps(); 4];
            for (k, s) in acc.iter_mut().enumerate() {
                *s = _mm256_fmadd_ps(av[k], _mm256_loadu_ps(pr.add(8 * k)), *s);
            }
            for (k, s) in acc.iter_mut().enumerate() {
                *s = _mm256_fmadd_ps(av[4 + k], _mm256_loadu_ps(pr.add(32 + 8 * k)), *s);
            }
            let v = _mm256_add_ps(_mm256_add_ps(acc[0], acc[1]), _mm256_add_ps(acc[2], acc[3]));
            *o = hsum(v) + 0.0;
        }
    }

    /// `axpy(o, p[j], row j)` for every row j, in row order.
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn axpys(o: &mut [f32], p: &[f32], rows: &[f32]) {
        let len = o.len();
        let n = p.len().min(rows.len() / len);
        if len != 64 {
            for (&pj, r) in p[..n].iter().zip(rows.chunks_exact(len)) {
                axpy(o, pj, r);
            }
            return;
        }
        // 64 values: the 8 vectors of `o` stay in registers
        let po = o.as_mut_ptr();
        let mut acc: [__m256; 8] = std::array::from_fn(|k| _mm256_loadu_ps(po.add(8 * k)));
        for (j, &pj) in p[..n].iter().enumerate() {
            let pr = rows.as_ptr().add(j * 64);
            let pv = _mm256_set1_ps(pj);
            for (k, s) in acc.iter_mut().enumerate() {
                *s = _mm256_fmadd_ps(pv, _mm256_loadu_ps(pr.add(8 * k)), *s);
            }
        }
        for (k, s) in acc.iter().enumerate() {
            _mm256_storeu_ps(po.add(8 * k), *s);
        }
    }

    /// Exact Σ a[i] q[i]: 16 values per step in 32-bit lanes, at most 2048
    /// values per lane sum (|a| <= 32767, |q| <= 127: no overflow).
    #[target_feature(enable = "avx2")]
    pub unsafe fn dot_i16_i8(a: &[i16], q: &[i8]) -> i64 {
        let n = a.len().min(q.len());
        let (pa, pq) = (a.as_ptr(), q.as_ptr());
        let mut total = 0i64;
        let mut i = 0;
        while i + 16 <= n {
            let stop = i + ((n - i) / 16).min(128) * 16;
            let mut acc = _mm256_setzero_si256();
            while i < stop {
                let qv = _mm256_cvtepi8_epi16(_mm_loadu_si128(pq.add(i) as *const __m128i));
                let av = _mm256_loadu_si256(pa.add(i) as *const __m256i);
                acc = _mm256_add_epi32(acc, _mm256_madd_epi16(av, qv));
                i += 16;
            }
            let mut l = [0i32; 8];
            _mm256_storeu_si256(l.as_mut_ptr() as *mut __m256i, acc);
            total += l.iter().map(|&x| x as i64).sum::<i64>();
        }
        while i < n {
            total += a[i] as i64 * q[i] as i64;
            i += 1;
        }
        total
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
        let n = y.len().min(x.len());
        let av = _mm256_set1_ps(a);
        let mut i = 0;
        while i + 8 <= n {
            let v = _mm256_fmadd_ps(
                av,
                _mm256_loadu_ps(x.as_ptr().add(i)),
                _mm256_loadu_ps(y.as_ptr().add(i)),
            );
            _mm256_storeu_ps(y.as_mut_ptr().add(i), v);
            i += 8;
        }
        for j in i..n {
            y[j] = a.mul_add(x[j], y[j]);
        }
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn add_into(y: &mut [f32], x: &[f32]) {
        let n = y.len().min(x.len());
        let mut i = 0;
        while i + 8 <= n {
            let v = _mm256_add_ps(
                _mm256_loadu_ps(y.as_ptr().add(i)),
                _mm256_loadu_ps(x.as_ptr().add(i)),
            );
            _mm256_storeu_ps(y.as_mut_ptr().add(i), v);
            i += 8;
        }
        for j in i..n {
            y[j] += x[j];
        }
    }

    /// C[R][16] (+)= A[R][k] * B[k][16] (B rows at stride ldb); `w` < 16
    /// valid columns are loaded and stored with masks.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn tile<const R: usize>(
        a: *const f32,
        lda: usize,
        b: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        w: usize,
        acc: bool,
    ) {
        let mut acc0 = [_mm256_setzero_ps(); R];
        let mut acc1 = [_mm256_setzero_ps(); R];
        let lane = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
        let m0 = _mm256_cmpgt_epi32(_mm256_set1_epi32(w as i32), lane);
        let m1 = _mm256_cmpgt_epi32(_mm256_set1_epi32(w as i32 - 8), lane);
        if acc {
            for r in 0..R {
                acc0[r] = _mm256_maskload_ps(c.wrapping_add(r * ldc), m0);
                acc1[r] = _mm256_maskload_ps(c.wrapping_add(r * ldc + 8), m1);
            }
        }
        if w == 16 {
            for kk in 0..k {
                let b0 = _mm256_loadu_ps(b.add(kk * ldb));
                let b1 = _mm256_loadu_ps(b.add(kk * ldb + 8));
                for r in 0..R {
                    let av = _mm256_broadcast_ss(&*a.add(r * lda + kk));
                    acc0[r] = _mm256_fmadd_ps(av, b0, acc0[r]);
                    acc1[r] = _mm256_fmadd_ps(av, b1, acc1[r]);
                }
            }
            for r in 0..R {
                _mm256_storeu_ps(c.add(r * ldc), acc0[r]);
                _mm256_storeu_ps(c.add(r * ldc + 8), acc1[r]);
            }
        } else {
            for kk in 0..k {
                let b0 = _mm256_maskload_ps(b.wrapping_add(kk * ldb), m0);
                let b1 = _mm256_maskload_ps(b.wrapping_add(kk * ldb + 8), m1);
                for r in 0..R {
                    let av = _mm256_broadcast_ss(&*a.add(r * lda + kk));
                    acc0[r] = _mm256_fmadd_ps(av, b0, acc0[r]);
                    acc1[r] = _mm256_fmadd_ps(av, b1, acc1[r]);
                }
            }
            for r in 0..R {
                _mm256_maskstore_ps(c.wrapping_add(r * ldc), m0, acc0[r]);
                _mm256_maskstore_ps(c.wrapping_add(r * ldc + 8), m1, acc1[r]);
            }
        }
    }

    /// Column tiles outer, row tiles inner: a 16-column strip of B stays in
    /// L1 while every row of A passes over it.
    #[target_feature(enable = "avx2,fma")]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn gemm(
        m: usize,
        n: usize,
        k: usize,
        a: &[f32],
        lda: usize,
        b: &[f32],
        ldb: usize,
        c: &mut [f32],
        ldc: usize,
        acc: bool,
    ) {
        let (pa, pb, pc) = (a.as_ptr(), b.as_ptr(), c.as_mut_ptr());
        let mut j = 0;
        while j < n {
            let w = (n - j).min(16);
            let mut i = 0;
            while i < m {
                let rows = (m - i).min(super::GEMM_MR);
                let (ap, bp, cp) = (pa.add(i * lda), pb.add(j), pc.add(i * ldc + j));
                match rows {
                    1 => tile::<1>(ap, lda, bp, ldb, k, cp, ldc, w, acc),
                    2 => tile::<2>(ap, lda, bp, ldb, k, cp, ldc, w, acc),
                    3 => tile::<3>(ap, lda, bp, ldb, k, cp, ldc, w, acc),
                    4 => tile::<4>(ap, lda, bp, ldb, k, cp, ldc, w, acc),
                    5 => tile::<5>(ap, lda, bp, ldb, k, cp, ldc, w, acc),
                    _ => tile::<6>(ap, lda, bp, ldb, k, cp, ldc, w, acc),
                }
                i += rows;
            }
            j += 16;
        }
    }
}

/// Rows per register tile of `gemm`.
pub const GEMM_MR: usize = 6;

/// Sum of 8 lanes in a fixed order (the SIMD versions use the same).
#[inline(always)]
fn hsum8(l: &[f32; 8]) -> f32 {
    ((l[0] + l[4]) + (l[1] + l[5])) + ((l[2] + l[6]) + (l[3] + l[7]))
}

/// GELU as the ONNX graphs write it: x * (erf(x / sqrt 2) + 1) * 0.5.
pub fn gelu(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: the CPU has AVX2 and FMA
        return unsafe { x86::gelu(x) };
    }
    x.iter_mut().for_each(|v| *v = gelu1(*v));
}

/// Zipformer's Swoosh in place (see `swoosh1`).
pub fn swoosh(x: &mut [f32], shift: f32, off: f32) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: the CPU has AVX2 and FMA
        return unsafe { x86::swoosh(x, shift, off) };
    }
    x.iter_mut().for_each(|v| *v = swoosh1(*v, shift, off));
}

/// x * sigmoid(x) in place.
pub fn swish(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::swish(x) };
    }
    x.iter_mut().for_each(|v| *v *= sigmoid(*v));
}

/// out = a * sigmoid(g) (GLU halves).
pub fn glu(a: &[f32], g: &[f32], out: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::glu(a, g, out) };
    }
    for ((o, &x), &y) in out.iter_mut().zip(a).zip(g) {
        *o = x * sigmoid(y);
    }
}

/// sigmoid in place.
pub fn sigmoid_slice(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::sigmoid_slice(x) };
    }
    x.iter_mut().for_each(|v| *v = sigmoid(*v));
}

/// tanh in place.
pub fn tanh_slice(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::tanh_slice(x) };
    }
    x.iter_mut().for_each(|v| *v = tanh(*v));
}

/// Softmax of one row in place: max, exp(x - max) summed in 8 lanes, times 1/sum.
pub fn softmax(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::softmax(x) };
    }
    let n = x.len();
    let full = n / 8 * 8;
    let mut l = [f32::NEG_INFINITY; 8];
    for c in x[..full].chunks_exact(8) {
        for j in 0..8 {
            l[j] = l[j].max(c[j]);
        }
    }
    let mut m = l.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
    for &v in &x[full..] {
        m = m.max(v);
    }
    let mut s = [0f32; 8];
    for c in x[..full].chunks_exact_mut(8) {
        for j in 0..8 {
            c[j] = exp(c[j] - m);
            s[j] += c[j];
        }
    }
    let mut tail = 0f32;
    for v in &mut x[full..] {
        *v = exp(*v - m);
        tail += *v;
    }
    let inv = 1.0 / (hsum8(&s) + tail);
    x.iter_mut().for_each(|v| *v *= inv);
}

/// Layer normalization of one row (statistics in f64).
pub fn layer_norm_row(x: &[f32], w: &[f32], b: &[f32], eps: f32, out: &mut [f32]) {
    let n = x.len();
    let mut s = [0f64; 4];
    let mut it = x.chunks_exact(4);
    for c in &mut it {
        for j in 0..4 {
            s[j] += c[j] as f64;
        }
    }
    let mut sum = s[0] + s[1] + s[2] + s[3];
    for &v in it.remainder() {
        sum += v as f64;
    }
    let mean = sum / n as f64;
    let mut q = [0f64; 4];
    let mut it = x.chunks_exact(4);
    for c in &mut it {
        for j in 0..4 {
            let d = c[j] as f64 - mean;
            q[j] += d * d;
        }
    }
    let mut var = q[0] + q[1] + q[2] + q[3];
    for &v in it.remainder() {
        let d = v as f64 - mean;
        var += d * d;
    }
    let inv = 1.0 / (var / n as f64 + eps as f64).sqrt();
    let (meanf, invf) = (mean as f32, inv as f32);
    for i in 0..n {
        out[i] = (x[i] - meanf) * invf * w[i] + b[i];
    }
}

/// Layer norm of every row of x ([rows][dim]) into out, over the team.
pub fn layer_norm(team: &Team, x: &[f32], w: &[f32], b: &[f32], eps: f32, out: &mut [f32]) {
    let dim = w.len();
    let rows = x.len() / dim;
    assert!(out.len() >= rows * dim);
    let per = (16384 / dim).max(1);
    let po = Parts::new(&mut out[..]);
    team.for_chunks(rows.div_ceil(per), &|c| {
        for r in c * per..((c + 1) * per).min(rows) {
            // SAFETY: row r belongs to this chunk only
            let o = unsafe { po.range(r * dim, dim) };
            layer_norm_row(&x[r * dim..(r + 1) * dim], w, b, eps, o);
        }
    });
}

/// Applies `f` to chunks of `x` over the team (elementwise work).
pub fn par_chunks(team: &Team, x: &mut [f32], f: &(dyn Fn(&mut [f32]) + Sync)) {
    const CH: usize = 16384;
    let n = x.len();
    let po = Parts::new(&mut x[..]);
    team.for_chunks(n.div_ceil(CH), &|c| {
        let s = c * CH;
        let e = (s + CH).min(n);
        // SAFETY: chunk c owns [s, e)
        f(unsafe { po.range(s, e - s) });
    });
}

/// y[i] += x[i]
pub fn add_into(y: &mut [f32], x: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::add_into(y, x) };
    }
    for (a, &b) in y.iter_mut().zip(x) {
        *a += b;
    }
}

/// y[i] *= s
pub fn scale(y: &mut [f32], s: f32) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::scale(y, s) };
    }
    y.iter_mut().for_each(|v| *v *= s);
}

/// Dot product: four 8-lane fused multiply-add accumulators, summed in a
/// fixed order.
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::dot(a, b) };
    }
    let n = a.len().min(b.len());
    let mut acc = [[0f32; 8]; 4];
    let mut i = 0;
    while i + 32 <= n {
        for (j, s) in acc.iter_mut().enumerate() {
            for l in 0..8 {
                s[l] = a[i + 8 * j + l].mul_add(b[i + 8 * j + l], s[l]);
            }
        }
        i += 32;
    }
    while i + 8 <= n {
        for l in 0..8 {
            acc[0][l] = a[i + l].mul_add(b[i + l], acc[0][l]);
        }
        i += 8;
    }
    let mut v = [0f32; 8];
    for l in 0..8 {
        v[l] = (acc[0][l] + acc[1][l]) + (acc[2][l] + acc[3][l]);
    }
    let mut t = 0f32;
    while i < n {
        t = a[i].mul_add(b[i], t);
        i += 1;
    }
    hsum8(&v) + t
}

/// Exact Σ a[i] q[i] (16-bit by 8-bit integers; a[i] != -32768).
pub fn dot_i16_i8(a: &[i16], q: &[i8]) -> i64 {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: the CPU has AVX2
        return unsafe { x86::dot_i16_i8(a, q) };
    }
    a.iter().zip(q).map(|(&x, &y)| x as i64 * y as i64).sum()
}

/// out[j] = dot(a, row j of `rows`) (rows of a.len() values), each in the
/// order of `dot`.
pub fn dots(a: &[f32], rows: &[f32], out: &mut [f32]) {
    if a.is_empty() {
        out.fill(0.0);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::dots(a, rows, out) };
    }
    for (o, r) in out.iter_mut().zip(rows.chunks_exact(a.len())) {
        *o = dot(a, r);
    }
}

/// o += p[j] * row j of `rows` (rows of o.len() values) for j in order:
/// `axpy` row after row, so each value is one fused multiply-add chain.
pub fn axpys(o: &mut [f32], p: &[f32], rows: &[f32]) {
    if o.is_empty() {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::axpys(o, p, rows) };
    }
    for (&pj, r) in p.iter().zip(rows.chunks_exact(o.len())) {
        axpy(o, pj, r);
    }
}

/// y += a * x (fused)
pub fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above
        return unsafe { x86::axpy(y, a, x) };
    }
    for (v, &u) in y.iter_mut().zip(x) {
        *v = a.mul_add(u, *v);
    }
}

/// C[m][n] = A[m][k] * B[k][n] (row-major with leading dimensions), or
/// C += A * B with `acc`; every element is a fused multiply-add chain over
/// k in order (so splitting k into blocks with `acc` gives the same bits).
#[allow(clippy::too_many_arguments)]
pub fn gemm(
    m: usize,
    n: usize,
    k: usize,
    a: &[f32],
    lda: usize,
    b: &[f32],
    ldb: usize,
    c: &mut [f32],
    ldc: usize,
    acc: bool,
) {
    if m == 0 || n == 0 {
        return;
    }
    assert!(a.len() >= (m - 1) * lda + k && c.len() >= (m - 1) * ldc + n);
    assert!(k == 0 || b.len() >= (k - 1) * ldb + n);
    #[cfg(target_arch = "x86_64")]
    if simd() {
        // SAFETY: as above; the sizes were checked
        return unsafe { x86::gemm(m, n, k, a, lda, b, ldb, c, ldc, acc) };
    }
    for i in 0..m {
        for j in 0..n {
            let mut s = if acc { c[i * ldc + j] } else { 0f32 };
            for kk in 0..k {
                s = a[i * lda + kk].mul_add(b[kk * ldb + j], s);
            }
            c[i * ldc + j] = s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_erf_accuracy() {
        let mut worst_e = 0f64;
        let mut x = -86.9f32;
        while x < 88.0 {
            let r = (exp(x) as f64 / (x as f64).exp() - 1.0).abs();
            worst_e = worst_e.max(r);
            x += 0.0137;
        }
        assert!(worst_e < 3e-7, "exp rel err {worst_e}");
        assert_eq!(exp(-100.0), 0.0);
        assert!(exp(-86.999).is_normal());
        let known = [
            (0.0f32, 0.0f64),
            (0.1, 0.112_462_916_018_284_9),
            (0.5, 0.520_499_877_813_046_5),
            (1.0, 0.842_700_792_949_714_9),
            (1.5, 0.966_105_146_475_310_7),
            (2.0, 0.995_322_265_018_952_7),
            (3.0, 0.999_977_909_503_001_4),
            (5.0, 1.0),
        ];
        for (x, want) in known {
            assert!(
                (erf(x) as f64 - want).abs() < 2.5e-7,
                "erf({x}) = {}",
                erf(x)
            );
            assert!((erf(-x) as f64 + want).abs() < 2.5e-7, "erf(-{x})");
        }
        assert!((tanh(0.5) as f64 - 0.5f64.tanh()).abs() < 2e-7);
        assert!((sigmoid(-3.0) as f64 - 1.0 / (1.0 + 3f64.exp())).abs() < 2e-7);
    }

    #[test]
    fn ln_accuracy() {
        let mut worst = 0f64;
        let mut s = 1.0f32;
        while s <= 2.0 {
            let r = (ln_1_2(s) as f64 - (s as f64).ln()).abs() / (s as f64).ln().max(1e-30);
            if s > 1.0 {
                worst = worst.max(r);
            }
            s += 1.0 / 65536.0;
        }
        assert!(worst < 3e-7, "ln rel err {worst}");
        assert_eq!(ln_1_2(1.0), 0.0);
        let w = swoosh1(0.3, 1.0, 0.313_261_7) as f64;
        let want = (1.0 + (0.3f64 - 1.0).exp()).ln() - 0.08 * 0.3 - 0.313_261_7;
        assert!((w - want).abs() < 1e-6, "{w} {want}");
    }

    /// The SIMD versions give the same bits as the plain ones.
    #[test]
    fn simd_matches_plain() {
        if !simd() {
            return;
        }
        let x: Vec<f32> = (0..1003)
            .map(|i| ((i * 7919) % 2001) as f32 / 100.0 - 10.0)
            .collect();
        let y: Vec<f32> = (0..1003)
            .map(|i| ((i * 104_729) % 1999) as f32 / 300.0 - 3.0)
            .collect();
        let mut a = x.clone();
        gelu(&mut a);
        assert!(
            a.iter()
                .zip(&x)
                .all(|(g, &v)| g.to_bits() == gelu1(v).to_bits()),
            "gelu"
        );
        let mut a = x.clone();
        sigmoid_slice(&mut a);
        assert!(
            a.iter()
                .zip(&x)
                .all(|(g, &v)| g.to_bits() == sigmoid(v).to_bits()),
            "sigmoid"
        );
        let mut a = x.clone();
        tanh_slice(&mut a);
        assert!(
            a.iter()
                .zip(&x)
                .all(|(g, &v)| g.to_bits() == tanh(v).to_bits()),
            "tanh"
        );
        let mut a = x.clone();
        swoosh(&mut a, 4.0, 0.035);
        assert!(
            a.iter()
                .zip(&x)
                .all(|(g, &v)| g.to_bits() == swoosh1(v, 4.0, 0.035).to_bits()),
            "swoosh"
        );
        let mut a = x.clone();
        swish(&mut a);
        assert!(
            a.iter()
                .zip(&x)
                .all(|(g, &v)| g.to_bits() == (v * sigmoid(v)).to_bits()),
            "swish"
        );
        // softmax and dot against the plain code paths (same order by construction)
        let mut s1 = x.clone();
        softmax(&mut s1);
        let mut s2 = x.clone();
        {
            let n = s2.len();
            let full = n / 8 * 8;
            let m = s2.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
            let mut l = [0f32; 8];
            for c in s2[..full].chunks_exact_mut(8) {
                for j in 0..8 {
                    c[j] = exp(c[j] - m);
                    l[j] += c[j];
                }
            }
            let mut tail = 0f32;
            for v in &mut s2[full..] {
                *v = exp(*v - m);
                tail += *v;
            }
            let inv = 1.0 / (hsum8(&l) + tail);
            s2.iter_mut().for_each(|v| *v *= inv);
        }
        assert_eq!(s1, s2, "softmax");
        let d = dot(&x, &y);
        let mut acc = [[0f32; 8]; 4];
        let mut i = 0;
        while i + 32 <= x.len() {
            for (j, s) in acc.iter_mut().enumerate() {
                for l in 0..8 {
                    s[l] = x[i + 8 * j + l].mul_add(y[i + 8 * j + l], s[l]);
                }
            }
            i += 32;
        }
        while i + 8 <= x.len() {
            for l in 0..8 {
                acc[0][l] = x[i + l].mul_add(y[i + l], acc[0][l]);
            }
            i += 8;
        }
        let mut v = [0f32; 8];
        for l in 0..8 {
            v[l] = (acc[0][l] + acc[1][l]) + (acc[2][l] + acc[3][l]);
        }
        let mut t = 0f32;
        while i < x.len() {
            t = x[i].mul_add(y[i], t);
            i += 1;
        }
        assert_eq!(d.to_bits(), (hsum8(&v) + t).to_bits(), "dot");
    }

    #[test]
    fn dots_and_axpys_match_dot_and_axpy() {
        for len in [1usize, 8, 33, 64, 72] {
            let n = 37;
            let a: Vec<f32> = (0..len)
                .map(|i| ((i * 19 + 3) % 23) as f32 * 0.07 - 0.8)
                .collect();
            let rows: Vec<f32> = (0..n * len)
                .map(|i| ((i * 41 + 5) % 97) as f32 * 0.021 - 1.0)
                .collect();
            let mut out = vec![0f32; n];
            dots(&a, &rows, &mut out);
            for (j, &o) in out.iter().enumerate() {
                assert_eq!(
                    o.to_bits(),
                    dot(&a, &rows[j * len..(j + 1) * len]).to_bits(),
                    "dots {len} {j}"
                );
            }
            let p: Vec<f32> = (0..n).map(|j| ((j * 7) % 11) as f32 * 0.09).collect();
            let mut o1: Vec<f32> = (0..len).map(|i| i as f32 * 0.01).collect();
            let mut o2 = o1.clone();
            axpys(&mut o1, &p, &rows);
            for j in 0..n {
                axpy(&mut o2, p[j], &rows[j * len..(j + 1) * len]);
            }
            assert_eq!(
                o1.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                o2.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                "axpys {len}"
            );
        }
    }

    #[test]
    fn dot_i16_i8_is_exact() {
        for n in [
            0usize, 1, 15, 16, 17, 31, 32, 100, 1280, 2047, 2048, 2049, 4111,
        ] {
            let a: Vec<i16> = (0..n)
                .map(|i| if i % 5 == 0 { 32767 } else { ((i * 7919 + 13) % 65535) as i32 - 32767 } as i16)
                .collect();
            let q: Vec<i8> = (0..n)
                .map(|i| if i % 5 == 0 { 127 } else { ((i * 53 + 7) % 255) as i32 - 127 } as i8)
                .collect();
            let want: i64 = a.iter().zip(&q).map(|(&x, &y)| x as i64 * y as i64).sum();
            assert_eq!(dot_i16_i8(&a, &q), want, "n {n}");
        }
        // the largest sums (every product 32767 * 127, both signs)
        let a = vec![32767i16; 4100];
        for qv in [127i8, -127] {
            let q = vec![qv; 4100];
            assert_eq!(dot_i16_i8(&a, &q), 4100 * 32767 * qv as i64);
        }
    }

    #[test]
    fn gemm_and_softmax() {
        for &(m, n, k) in &[
            (7usize, 37usize, 19usize),
            (13, 16, 64),
            (6, 5, 3),
            (1, 70, 1500),
        ] {
            let a: Vec<f32> = (0..m * k)
                .map(|i| ((i * 7) % 13) as f32 * 0.1 - 0.5)
                .collect();
            let b: Vec<f32> = (0..k * n)
                .map(|i| ((i * 5) % 11) as f32 * 0.2 - 1.0)
                .collect();
            let mut c = vec![0f32; m * n];
            gemm(m, n, k, &a, k, &b, n, &mut c, n, false);
            // the same in two blocks of k
            let mut c2 = vec![0f32; m * n];
            let k1 = k / 3;
            gemm(m, n, k1, &a, k, &b, n, &mut c2, n, false);
            gemm(m, n, k - k1, &a[k1..], k, &b[k1 * n..], n, &mut c2, n, true);
            assert_eq!(c, c2, "blocked gemm");
            for i in 0..m {
                for j in 0..n {
                    let mut s = 0f32;
                    for t in 0..k {
                        s = a[i * k + t].mul_add(b[t * n + j], s);
                    }
                    assert_eq!(
                        c[i * n + j].to_bits(),
                        s.to_bits(),
                        "gemm {m}x{n}x{k} at {i},{j}"
                    );
                }
            }
        }
        let mut s = vec![1.0f32, 2.0, 3.0, -1e4, 0.5, 0.0, 2.0, 1.0, 7.0, -3.0];
        softmax(&mut s);
        assert!((s.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert_eq!(s[3], 0.0);
    }
}
