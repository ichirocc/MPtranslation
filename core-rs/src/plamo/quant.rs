//! k-quant blocks (Q4_K, Q6_K) and 8-bit activations (Q8_K), as in ggml:
//! activations are quantized per 256 values, then each weight block is dotted
//! with integer sums, so results follow llama.cpp's CPU path closely.
use super::gguf::DType;

pub const QK: usize = 256;

pub fn f16_to_f32(h: u16) -> f32 {
    let s = ((h >> 15) as u32) << 31;
    let e = ((h >> 10) & 0x1f) as u32;
    let m = (h & 0x3ff) as u32;
    let bits = if e == 0 {
        if m == 0 {
            s
        } else {
            // subnormal: normalize
            let mut e2 = 127 - 15 + 1;
            let mut m2 = m;
            while m2 & 0x400 == 0 {
                m2 <<= 1;
                e2 -= 1;
            }
            s | ((e2 as u32) << 23) | ((m2 & 0x3ff) << 13)
        }
    } else if e == 31 {
        s | 0x7f80_0000 | (m << 13)
    } else {
        s | ((e + 127 - 15) << 23) | (m << 13)
    };
    f32::from_bits(bits)
}

/// f32 -> f16 -> f32 (round to nearest even), as the f16 KV cache stores values.
pub fn round_f16(x: f32) -> f32 {
    let b = x.to_bits();
    let s = b & 0x8000_0000;
    let a = f32::from_bits(b & 0x7fff_ffff);
    if a.is_nan() {
        return x;
    }
    if a >= 65520.0 {
        return f32::from_bits(s | 0x7f80_0000);
    }
    if a < 6.103_515_6e-5 {
        // subnormal f16: multiples of 2^-24
        let q = (a * 16_777_216.0).round_ties_even() / 16_777_216.0;
        return f32::from_bits(s | q.to_bits());
    }
    // keep 10 mantissa bits, round half to even
    let ab = a.to_bits();
    let lsb = (ab >> 13) & 1;
    let r = (ab + 0x0fff + lsb) & !0x1fff;
    f32::from_bits(s | r)
}

#[inline]
fn rd16(b: &[u8], o: usize) -> f32 {
    f16_to_f32(u16::from_le_bytes([b[o], b[o + 1]]))
}

/// Destination of a matrix product: element (token t, row r) is at
/// `t * stride + r`. A raw pointer, so that parallel workers can each write
/// their own rows without any of them holding a `&mut` to the whole buffer.
#[derive(Clone, Copy)]
pub struct Out {
    ptr: *mut f32,
    len: usize,
    stride: usize,
}

// SAFETY: workers write disjoint rows only (see `rows`).
unsafe impl Send for Out {}
unsafe impl Sync for Out {}

impl Out {
    pub fn new(buf: &mut [f32], stride: usize) -> Out {
        Out {
            ptr: buf.as_mut_ptr(),
            len: buf.len(),
            stride,
        }
    }

    /// SAFETY: (t, r) is inside the buffer (checked by `rows`) and no other
    /// thread writes the same element.
    #[inline(always)]
    unsafe fn put(self, t: usize, r: usize, v: f32) {
        self.ptr.add(t * self.stride + r).write(v)
    }

    fn fits(self, tokens: usize, r_end: usize) -> bool {
        r_end <= self.stride
            && tokens
                .checked_mul(self.stride)
                .is_some_and(|n| n <= self.len)
    }
}

/// One row of activations quantized to Q8_K.
#[derive(Clone)]
pub struct Q8Row {
    pub d: Vec<f32>,
    pub qs: Vec<i8>,
    /// sums of each 16 values
    pub bsums: Vec<i16>,
}

pub fn quantize_q8k(x: &[f32]) -> Q8Row {
    let nb = x.len() / QK;
    let mut r = Q8Row {
        d: vec![0.0; nb],
        qs: vec![0; nb * QK],
        bsums: vec![0; nb * 16],
    };
    for i in 0..nb {
        let xb = &x[i * QK..(i + 1) * QK];
        let (mut amax, mut max) = (0f32, 0f32);
        for &v in xb {
            if v.abs() > amax {
                amax = v.abs();
                max = v;
            }
        }
        if amax == 0.0 {
            continue;
        }
        let iscale = -127.0 / max;
        let q = &mut r.qs[i * QK..(i + 1) * QK];
        for j in 0..QK {
            let v = (iscale * xb[j]).round_ties_even() as i32;
            q[j] = v.min(127) as i8;
        }
        for j in 0..16 {
            r.bsums[i * 16 + j] = q[j * 16..j * 16 + 16].iter().map(|&v| v as i16).sum();
        }
        r.d[i] = 1.0 / iscale;
    }
    r
}

#[inline]
fn scale_min_k4(j: usize, q: &[u8]) -> (u8, u8) {
    if j < 4 {
        (q[j] & 63, q[j + 4] & 63)
    } else {
        (
            (q[j + 4] & 0xF) | ((q[j - 4] >> 6) << 4),
            (q[j + 4] >> 4) | ((q[j] >> 6) << 4),
        )
    }
}

/// A weight block unpacked to small integers (decoded once, used for every token).
pub struct Unpacked {
    pub q: [i8; QK],
    /// integer scale per 16 (Q6_K) or per 32 values (Q4_K, repeated twice)
    pub sc: [i32; 16],
    /// Q4_K mins per 32 values (repeated per 16)
    pub mn: [i32; 16],
    pub d: f32,
    pub dmin: f32,
}

impl Default for Unpacked {
    fn default() -> Self {
        Self::new()
    }
}

impl Unpacked {
    pub fn new() -> Unpacked {
        Unpacked {
            q: [0; QK],
            sc: [0; 16],
            mn: [0; 16],
            d: 0.0,
            dmin: 0.0,
        }
    }
}

pub fn unpack_q4k(b: &[u8], u: &mut Unpacked) {
    u.d = rd16(b, 0);
    u.dmin = rd16(b, 2);
    let scales = &b[4..16];
    let qs = &b[16..144];
    for j in 0..4 {
        let (s0, m0) = scale_min_k4(2 * j, scales);
        let (s1, m1) = scale_min_k4(2 * j + 1, scales);
        u.sc[4 * j] = s0 as i32;
        u.sc[4 * j + 1] = s0 as i32;
        u.sc[4 * j + 2] = s1 as i32;
        u.sc[4 * j + 3] = s1 as i32;
        u.mn[4 * j] = m0 as i32;
        u.mn[4 * j + 1] = m0 as i32;
        u.mn[4 * j + 2] = m1 as i32;
        u.mn[4 * j + 3] = m1 as i32;
        for (l, &b) in qs[32 * j..32 * j + 32].iter().enumerate() {
            u.q[64 * j + l] = (b & 0xF) as i8;
            u.q[64 * j + 32 + l] = (b >> 4) as i8;
        }
    }
}

pub fn unpack_q6k(b: &[u8], u: &mut Unpacked) {
    let ql = &b[0..128];
    let qh = &b[128..192];
    let sc = &b[192..208];
    u.d = rd16(b, 208);
    u.dmin = 0.0;
    for (i, s) in sc.iter().enumerate() {
        u.sc[i] = *s as i8 as i32;
        u.mn[i] = 0;
    }
    for n in 0..2 {
        let (ql, qh) = (&ql[64 * n..64 * n + 64], &qh[32 * n..32 * n + 32]);
        let y = &mut u.q[128 * n..128 * n + 128];
        for l in 0..32 {
            y[l] = ((ql[l] & 0xF) | ((qh[l] & 3) << 4)) as i8 - 32;
            y[l + 32] = ((ql[l + 32] & 0xF) | (((qh[l] >> 2) & 3) << 4)) as i8 - 32;
            y[l + 64] = ((ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4)) as i8 - 32;
            y[l + 96] = ((ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4)) as i8 - 32;
        }
    }
}

/// Dot of one unpacked weight block with block `bi` of an activation row.
#[inline(always)]
fn dot_block(u: &Unpacked, x: &Q8Row, bi: usize, is_q4: bool) -> f32 {
    let q8 = &x.qs[bi * QK..bi * QK + QK];
    let mut sumi = 0i32;
    for g in 0..16 {
        let mut s = 0i32;
        let (a, b) = (&u.q[g * 16..g * 16 + 16], &q8[g * 16..g * 16 + 16]);
        for l in 0..16 {
            s += a[l] as i32 * b[l] as i32;
        }
        sumi += u.sc[g] * s;
    }
    let d8 = x.d[bi];
    if is_q4 {
        let mut summ = 0i32;
        for g in 0..16 {
            summ += u.mn[g] * x.bsums[bi * 16 + g] as i32;
        }
        u.d * d8 * sumi as f32 - u.dmin * d8 * summ as f32
    } else {
        u.d * d8 * sumi as f32
    }
}

/// out(t, r) = W[r] . x[t] for rows `r0..r0+n` of a quantized matrix
/// (each weight block is unpacked once and used for every token).
/// SAFETY: as `rows`.
unsafe fn rows_kernel(
    w: &[u8],
    dtype: DType,
    k: usize,
    r0: usize,
    n: usize,
    xs: &[Q8Row],
    out: Out,
) {
    let (is_q4, bb) = match dtype {
        DType::Q4K => (true, 144),
        _ => (false, 210),
    };
    let nb = k / QK;
    let row_bytes = nb * bb;
    let mut u = Unpacked::new();
    let mut acc = vec![0f32; xs.len()];
    for r in r0..r0 + n {
        acc.iter_mut().for_each(|a| *a = 0.0);
        let row = &w[r * row_bytes..(r + 1) * row_bytes];
        for bi in 0..nb {
            let b = &row[bi * bb..(bi + 1) * bb];
            if is_q4 {
                unpack_q4k(b, &mut u);
            } else {
                unpack_q6k(b, &mut u);
            }
            for (t, x) in xs.iter().enumerate() {
                acc[t] += dot_block(&u, x, bi, is_q4);
            }
        }
        for (t, a) in acc.iter().enumerate() {
            out.put(t, r, *a);
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::{Out, Q8Row, QK};
    use std::arch::x86_64::*;

    #[inline(always)]
    unsafe fn half(b: *const u8) -> f32 {
        let h = u16::from_le_bytes([*b, *b.add(1)]);
        _mm_cvtss_f32(_mm_cvtph_ps(_mm_cvtsi32_si128(h as i32)))
    }

    /// A weight block decoded to 8 vectors of 32 unsigned values with their
    /// 16-bit scales (decoded once, then used for up to 4 tokens).
    struct Dec {
        q: [__m256i; 8],
        /// scale per 32 values (Q4_K) or a pair of per-16 scales (Q6_K)
        s: [__m256i; 8],
        mins: [i32; 8],
        d: f32,
        dmin: f32,
    }

    #[inline(always)]
    unsafe fn dec_q4k(b: *const u8, o: &mut Dec) {
        o.d = half(b);
        o.dmin = half(b.add(2));
        let scales = std::slice::from_raw_parts(b.add(4), 12);
        let qs = b.add(16);
        let m4 = _mm256_set1_epi8(0x0F);
        for j in 0..4 {
            let (s0, m0) = super::scale_min_k4(2 * j, scales);
            let (s1, m1) = super::scale_min_k4(2 * j + 1, scales);
            o.mins[2 * j] = m0 as i32;
            o.mins[2 * j + 1] = m1 as i32;
            let bits = _mm256_loadu_si256(qs.add(32 * j) as *const __m256i);
            o.q[2 * j] = _mm256_and_si256(bits, m4);
            o.q[2 * j + 1] = _mm256_and_si256(_mm256_srli_epi16(bits, 4), m4);
            o.s[2 * j] = _mm256_set1_epi16(s0 as i16);
            o.s[2 * j + 1] = _mm256_set1_epi16(s1 as i16);
        }
    }

    #[inline(always)]
    unsafe fn dec_q6k(b: *const u8, o: &mut Dec) {
        o.d = half(b.add(208));
        o.dmin = 0.0;
        let sc = b.add(192) as *const i8;
        let m4 = _mm256_set1_epi8(0x0F);
        let m2 = _mm256_set1_epi8(0x03);
        for n in 0..2 {
            let ql = b.add(64 * n);
            let qh = _mm256_loadu_si256(b.add(128 + 32 * n) as *const __m256i);
            let l0 = _mm256_loadu_si256(ql as *const __m256i);
            let l1 = _mm256_loadu_si256(ql.add(32) as *const __m256i);
            o.q[4 * n] = _mm256_or_si256(
                _mm256_and_si256(l0, m4),
                _mm256_slli_epi16(_mm256_and_si256(qh, m2), 4),
            );
            o.q[4 * n + 1] = _mm256_or_si256(
                _mm256_and_si256(l1, m4),
                _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 2), m2), 4),
            );
            o.q[4 * n + 2] = _mm256_or_si256(
                _mm256_and_si256(_mm256_srli_epi16(l0, 4), m4),
                _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 4), m2), 4),
            );
            o.q[4 * n + 3] = _mm256_or_si256(
                _mm256_and_si256(_mm256_srli_epi16(l1, 4), m4),
                _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 6), m2), 4),
            );
            for k in 0..4 {
                let g = 8 * n + 2 * k;
                let (sa, sb) = (*sc.add(g) as i16, *sc.add(g + 1) as i16);
                o.s[4 * n + k] = _mm256_setr_epi16(
                    sa, sa, sa, sa, sa, sa, sa, sa, sb, sb, sb, sb, sb, sb, sb, sb,
                );
            }
        }
    }

    /// Adds block `bi` of token `x` to `acc` / `summs` (ggml's Q4_K and Q6_K dots).
    #[inline(always)]
    unsafe fn apply(
        o: &Dec,
        is_q4: bool,
        sc6: __m256i,
        x: &Q8Row,
        bi: usize,
        acc: &mut __m256,
        summs: &mut f32,
    ) {
        let d8 = *x.d.get_unchecked(bi);
        let q8 = x.qs.as_ptr().add(bi * QK);
        let mut sumi = if is_q4 {
            let bs = x.bsums.as_ptr().add(bi * 16);
            let mut summ = 0i32;
            for j in 0..8 {
                summ += o.mins[j] * (*bs.add(2 * j) as i32 + *bs.add(2 * j + 1) as i32);
            }
            *summs += o.dmin * d8 * summ as f32;
            _mm256_setzero_si256()
        } else {
            // minus 32 x sum(scale * activation sum of 16)
            let bsums = _mm256_loadu_si256(x.bsums.as_ptr().add(bi * 16) as *const __m256i);
            _mm256_sub_epi32(
                _mm256_setzero_si256(),
                _mm256_slli_epi32(_mm256_madd_epi16(bsums, sc6), 5),
            )
        };
        for k in 0..8 {
            let a = _mm256_loadu_si256(q8.add(32 * k) as *const __m256i);
            sumi = _mm256_add_epi32(
                sumi,
                _mm256_madd_epi16(_mm256_maddubs_epi16(o.q[k], a), o.s[k]),
            );
        }
        *acc = _mm256_fmadd_ps(_mm256_set1_ps(o.d * d8), _mm256_cvtepi32_ps(sumi), *acc);
    }

    #[inline(always)]
    unsafe fn hsum_ps(v: __m256) -> f32 {
        let s = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps(v, 1));
        let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
        let s = _mm_add_ss(s, _mm_movehdup_ps(s));
        _mm_cvtss_f32(s)
    }

    /// SAFETY: the CPU has AVX2, FMA and F16C; `out` as in `super::rows`.
    #[target_feature(enable = "avx2,fma,f16c")]
    pub unsafe fn rows(
        w: &[u8],
        is_q4: bool,
        k: usize,
        r0: usize,
        n: usize,
        xs: &[Q8Row],
        out: Out,
    ) {
        const T: usize = 4;
        let bb = if is_q4 { 144 } else { 210 };
        let nb = k / QK;
        let row_bytes = nb * bb;
        assert!(
            (r0 + n) * row_bytes <= w.len()
                && xs
                    .iter()
                    .all(|x| x.d.len() >= nb && x.qs.len() >= nb * QK && x.bsums.len() >= nb * 16)
                && out.fits(xs.len(), r0 + n)
        );
        let mut o = Dec {
            q: [_mm256_setzero_si256(); 8],
            s: [_mm256_setzero_si256(); 8],
            mins: [0; 8],
            d: 0.0,
            dmin: 0.0,
        };
        for r in r0..r0 + n {
            let row = w.as_ptr().add(r * row_bytes);
            for (c, xc) in xs.chunks(T).enumerate() {
                let mut acc = [_mm256_setzero_ps(); T];
                let mut summs = [0f32; T];
                for bi in 0..nb {
                    let b = row.add(bi * bb);
                    let sc6 = if is_q4 {
                        dec_q4k(b, &mut o);
                        _mm256_setzero_si256()
                    } else {
                        dec_q6k(b, &mut o);
                        _mm256_cvtepi8_epi16(_mm_loadu_si128(b.add(192) as *const __m128i))
                    };
                    for (t, x) in xc.iter().enumerate() {
                        apply(&o, is_q4, sc6, x, bi, &mut acc[t], &mut summs[t]);
                    }
                }
                for t in 0..xc.len() {
                    out.put(c * T + t, r, hsum_ps(acc[t]) - summs[t]);
                }
            }
        }
    }
}

/// out(t, r) = W[r] . x[t] for rows r0..r0+n (AVX2 when the CPU has it).
///
/// # Safety
/// The buffer behind `out` stays alive and is not read or written through
/// anything else during the call, except by other calls that write other
/// rows. Out-of-range rows are refused with a panic.
pub unsafe fn rows(w: &[u8], dtype: DType, k: usize, r0: usize, n: usize, xs: &[Q8Row], out: Out) {
    assert!(out.fits(xs.len(), r0 + n), "matrix product out of range");
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c")
        {
            avx2::rows(w, dtype == DType::Q4K, k, r0, n, xs, out);
            return;
        }
    }
    rows_kernel(w, dtype, k, r0, n, xs, out)
}

/// Dequantizes row `r` (length k) of a tensor to f32.
pub fn dequant_row(w: &[u8], dtype: DType, k: usize, r: usize, out: &mut [f32]) {
    match dtype {
        DType::F32 => {
            for (i, o) in out.iter_mut().enumerate() {
                let p = (r * k + i) * 4;
                *o = f32::from_le_bytes(w[p..p + 4].try_into().unwrap());
            }
        }
        DType::F16 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = rd16(w, (r * k + i) * 2);
            }
        }
        DType::Q8_0 => {
            let nb = k / 32;
            for bi in 0..nb {
                let b = &w[(r * nb + bi) * 34..(r * nb + bi + 1) * 34];
                let d = rd16(b, 0);
                for l in 0..32 {
                    out[bi * 32 + l] = d * (b[2 + l] as i8) as f32;
                }
            }
        }
        DType::Q4K | DType::Q6K => {
            let (is_q4, bb) = if dtype == DType::Q4K {
                (true, 144)
            } else {
                (false, 210)
            };
            let nb = k / QK;
            let mut u = Unpacked::new();
            for bi in 0..nb {
                let b = &w[(r * nb + bi) * bb..(r * nb + bi + 1) * bb];
                if is_q4 {
                    unpack_q4k(b, &mut u);
                    for i in 0..QK {
                        out[bi * QK + i] = u.d * u.sc[i / 16] as f32 * u.q[i] as f32
                            - u.dmin * u.mn[i / 16] as f32;
                    }
                } else {
                    unpack_q6k(b, &mut u);
                    for i in 0..QK {
                        out[bi * QK + i] = u.d * (u.sc[i / 16] * u.q[i] as i32) as f32;
                    }
                }
            }
        }
        DType::Other(_) => out.iter_mut().for_each(|o| *o = 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_round_trip() {
        for &(h, f) in &[
            (0x3c00u16, 1.0f32),
            (0xc000, -2.0),
            (0x7bff, 65504.0),
            (0x0001, 5.960_464_5e-8),
        ] {
            assert_eq!(f16_to_f32(h), f);
            assert_eq!(round_f16(f), f);
        }
        assert_eq!(round_f16(1.000_244_1), 1.0); // half of the f16 step rounds to even
    }

    #[test]
    fn simd_dot_matches_scalar() {
        // random-ish blocks of both types against the portable kernel
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as u8
        };
        for (dt, bb) in [(DType::Q4K, 144usize), (DType::Q6K, 210)] {
            let k = 512;
            let nrows = 3;
            let mut w: Vec<u8> = (0..nrows * (k / QK) * bb).map(|_| rnd()).collect();
            for r in 0..nrows * (k / QK) {
                let b = &mut w[r * bb..(r + 1) * bb];
                let (o1, o2) = if dt == DType::Q4K { (0, 2) } else { (208, 208) };
                b[o1..o1 + 2].copy_from_slice(&0x2c00u16.to_le_bytes()); // 0.0625
                b[o2..o2 + 2].copy_from_slice(&0x2c00u16.to_le_bytes());
            }
            let xs: Vec<Q8Row> = (0..2)
                .map(|_| {
                    quantize_q8k(
                        &(0..k)
                            .map(|_| rnd() as f32 / 25.0 - 5.0)
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            let mut a = vec![0f32; 2 * nrows];
            let mut b = vec![0f32; 2 * nrows];
            // SAFETY: each buffer is written by one call and read afterwards.
            unsafe {
                rows_kernel(&w, dt, k, 0, nrows, &xs, Out::new(&mut a, nrows));
                rows(&w, dt, k, 0, nrows, &xs, Out::new(&mut b, nrows));
            }
            for (x, y) in a.iter().zip(&b) {
                assert!(
                    (x - y).abs() <= 1e-3 * x.abs().max(1.0),
                    "{dt:?}: {x} vs {y}"
                );
            }
        }
    }

    #[test]
    fn q8k_matches_values() {
        let x: Vec<f32> = (0..512)
            .map(|i| ((i * 37 % 101) as f32 - 50.0) / 7.0)
            .collect();
        let q = quantize_q8k(&x);
        for (i, &xi) in x.iter().enumerate() {
            let back = q.d[i / QK] * q.qs[i] as f32;
            assert!((back - xi).abs() <= q.d[i / QK].abs() * 0.51 + 1e-6);
        }
    }
}
