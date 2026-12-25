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

/// f32 -> f16 bits, round to nearest even (`f16_to_f32(f32_to_f16(x)) == round_f16(x)`
/// for every non-NaN x).
pub fn f32_to_f16(x: f32) -> u16 {
    let b = x.to_bits();
    let s = ((b >> 16) & 0x8000) as u16;
    let a = b & 0x7fff_ffff;
    if a > 0x7f80_0000 {
        return s | 0x7e00; // NaN
    }
    let r = round_f16(f32::from_bits(a)).to_bits();
    if r >= 0x7f80_0000 {
        return s | 0x7c00;
    }
    if r < 0x3880_0000 {
        // subnormal f16 (below 2^-14): a multiple of 2^-24
        return s | (f32::from_bits(r) * 16_777_216.0) as u16;
    }
    s | (((r >> 23) - 112) << 10 | ((r >> 13) & 0x3ff)) as u16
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

    /// Rows r0..r0+n of token t's output.
    ///
    /// # Safety
    /// The buffer outlives the slice, and nothing else reads or writes these
    /// elements while it lives.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn span<'a>(self, t: usize, r0: usize, n: usize) -> &'a mut [f32] {
        assert!(r0 + n <= self.stride && (t + 1) * self.stride <= self.len);
        std::slice::from_raw_parts_mut(self.ptr.add(t * self.stride + r0), n)
    }

    fn fits(self, tokens: usize, r_end: usize) -> bool {
        r_end <= self.stride
            && tokens
                .checked_mul(self.stride)
                .is_some_and(|n| n <= self.len)
    }
}

/// One row of activations quantized to Q8_K.
#[derive(Clone, Default)]
pub struct Q8Row {
    pub d: Vec<f32>,
    pub qs: Vec<i8>,
    /// sums of each 16 values
    pub bsums: Vec<i16>,
    /// sums of each 32 values (pairs of `bsums`)
    pub bsum32: Vec<i16>,
}

pub fn quantize_q8k(x: &[f32]) -> Q8Row {
    let mut r = Q8Row::default();
    quantize_q8k_into(x, &mut r);
    r
}

/// As `quantize_q8k`, reusing the row's buffers.
///
/// The values are those of ggml's quantize_row_q8_K (largest magnitude first
/// found, round half to even), computed without a library call per value:
/// adding and subtracting 1.5 * 2^23 rounds a float of magnitude below 2^22 to
/// the nearest integer, ties to even, exactly as `round_ties_even`; NaN and
/// infinities give the same integers as before (see the tests).
pub fn quantize_q8k_into(x: &[f32], r: &mut Q8Row) {
    const ROUND: f32 = 12_582_912.0; // 1.5 * 2^23
    let nb = x.len() / QK;
    r.d.resize(nb, 0.0);
    r.qs.resize(nb * QK, 0);
    r.bsums.resize(nb * 16, 0);
    r.bsum32.resize(nb * 8, 0);
    for i in 0..nb {
        let xb = &x[i * QK..(i + 1) * QK];
        // the largest magnitude (NaN skipped): eight lanes, then across them
        let mut m8 = [0f32; 8];
        for c in xb.chunks_exact(8) {
            for (m, &v) in m8.iter_mut().zip(c) {
                let a = v.abs();
                *m = if a > *m { a } else { *m };
            }
        }
        let amax = m8.iter().fold(0f32, |m, &a| if a > m { a } else { m });
        if amax == 0.0 {
            r.d[i] = 0.0;
            r.qs[i * QK..(i + 1) * QK].fill(0);
            r.bsums[i * 16..(i + 1) * 16].fill(0);
            r.bsum32[i * 8..(i + 1) * 8].fill(0);
            continue;
        }
        // the first value of that magnitude gives the sign of the scale
        let max = xb.iter().copied().find(|v| v.abs() == amax).unwrap_or(amax);
        let iscale = -127.0 / max;
        let q = &mut r.qs[i * QK..(i + 1) * QK];
        for (qj, &v) in q.iter_mut().zip(xb) {
            let y = iscale * v;
            *qj = (((y + ROUND) - ROUND) as i32).min(127) as i8;
        }
        for (j, c) in q.chunks_exact(16).enumerate() {
            r.bsums[i * 16 + j] = c.iter().map(|&v| v as i16).sum();
        }
        for j in 0..8 {
            r.bsum32[i * 8 + j] = r.bsums[i * 16 + 2 * j] + r.bsums[i * 16 + 2 * j + 1];
        }
        r.d[i] = 1.0 / iscale;
    }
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
    //! The same integer sums per vector lane and the same float steps per
    //! token as a straightforward block-by-block loop, arranged so that up to 8
    //! tokens share each decoded weight vector (kept in registers).
    use super::{Out, Q8Row, QK};
    use std::arch::x86_64::*;

    /// While generating (one token), the weights stream from memory once per
    /// token: each row asks for the bytes this far ahead to be brought into
    /// the L2 cache, so the memory and the page walks run ahead of the math.
    const PREFETCH: usize = 16 * 1024;

    #[inline(always)]
    pub(super) unsafe fn prefetch_row(row: *const u8, row_bytes: usize) {
        let ahead = row.wrapping_add(PREFETCH);
        let mut o = 0;
        while o < row_bytes {
            // a hint only: never faults, even past the end of the weights
            _mm_prefetch(ahead.wrapping_add(o) as *const i8, _MM_HINT_T1);
            o += 64;
        }
    }

    #[inline(always)]
    pub(super) unsafe fn half(b: *const u8) -> f32 {
        let h = u16::from_le_bytes([*b, *b.add(1)]);
        _mm_cvtss_f32(_mm_cvtph_ps(_mm_cvtsi32_si128(h as i32)))
    }

    /// The two f16 at `b` (Q4_K's d and dmin), converted together.
    #[inline(always)]
    pub(super) unsafe fn halves2(b: *const u8) -> (f32, f32) {
        let v = _mm_cvtph_ps(_mm_cvtsi32_si128((b as *const i32).read_unaligned()));
        (_mm_cvtss_f32(v), _mm_cvtss_f32(_mm_movehdup_ps(v)))
    }

    /// A Q4_K block's 8 scales and 8 mins (12 bytes at `b + 4`) as 16-bit
    /// lanes [sc0..sc7, m0..m7], the values of ggml's get_scale_min_k4.
    #[inline(always)]
    pub(super) unsafe fn scales_q4(b: *const u8) -> __m256i {
        // q0..q11 (the 4 bytes after them are values, not used)
        let v = _mm_loadu_si128(b.add(4) as *const __m128i);
        // [q0..q3, q8..q11, q4..q7, q8..q11]: where the low bits are
        let x = _mm_shuffle_epi8(
            v,
            _mm_setr_epi8(0, 1, 2, 3, 8, 9, 10, 11, 4, 5, 6, 7, 8, 9, 10, 11),
        );
        // [-, q0..q3, -, q4..q7]: the top two bits of scales and mins 4..7
        let y = _mm_shuffle_epi8(
            v,
            _mm_setr_epi8(-1, -1, -1, -1, 0, 1, 2, 3, -1, -1, -1, -1, 4, 5, 6, 7),
        );
        let lo = _mm_or_si128(
            _mm_and_si128(
                x,
                _mm_setr_epi8(63, 63, 63, 63, 15, 15, 15, 15, 63, 63, 63, 63, 0, 0, 0, 0),
            ),
            _mm_and_si128(
                _mm_srli_epi16(x, 4),
                _mm_setr_epi8(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 15, 15, 15),
            ),
        );
        let hi = _mm_slli_epi16(_mm_and_si128(_mm_srli_epi16(y, 6), _mm_set1_epi8(3)), 4);
        _mm256_cvtepu8_epi16(_mm_or_si128(lo, hi))
    }

    #[inline(always)]
    pub(super) unsafe fn hsum_ps(v: __m256) -> f32 {
        let s = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps(v, 1));
        let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
        let s = _mm_add_ss(s, _mm_movehdup_ps(s));
        _mm_cvtss_f32(s)
    }

    #[inline(always)]
    pub(super) unsafe fn hsum_epi32(v: __m128i) -> i32 {
        let v = _mm_add_epi32(v, _mm_shuffle_epi32(v, 0b01_00_11_10));
        let v = _mm_add_epi32(v, _mm_shuffle_epi32(v, 0b10_11_00_01));
        _mm_cvtsi128_si32(v)
    }

    /// Byte shuffle that repeats 16-bit lane `k` (Q4_K: the scale of 32 values).
    #[inline(always)]
    unsafe fn shuf_q4(k: usize) -> __m256i {
        let (lo, hi) = (2 * k as i8, 2 * k as i8 + 1);
        _mm256_setr_epi8(
            lo, hi, lo, hi, lo, hi, lo, hi, lo, hi, lo, hi, lo, hi, lo, hi, lo, hi, lo, hi, lo, hi,
            lo, hi, lo, hi, lo, hi, lo, hi, lo, hi,
        )
    }

    /// Byte shuffle giving scale 2v eight times, then scale 2v+1 eight times (Q6_K).
    #[inline(always)]
    unsafe fn shuf_q6(v: usize) -> __m128i {
        let (a, b) = (2 * v as i8, 2 * v as i8 + 1);
        _mm_setr_epi8(a, a, a, a, a, a, a, a, b, b, b, b, b, b, b, b)
    }

    /// Q4_K rows r0..r0+n against N tokens (output tokens t0..t0+N).
    #[inline(always)]
    unsafe fn tile_q4<const N: usize>(
        w: *const u8,
        nb: usize,
        r0: usize,
        n: usize,
        xs: &[Q8Row],
        t0: usize,
        out: Out,
    ) {
        let m4 = _mm256_set1_epi8(0x0F);
        let shuf = [
            shuf_q4(0),
            shuf_q4(1),
            shuf_q4(2),
            shuf_q4(3),
            shuf_q4(4),
            shuf_q4(5),
            shuf_q4(6),
            shuf_q4(7),
        ];
        let row_bytes = nb * 144;
        for r in r0..r0 + n {
            let row = w.add(r * row_bytes);
            if N == 1 {
                prefetch_row(row, row_bytes);
            }
            let mut acc = [_mm256_setzero_ps(); N];
            let mut summs = [0f32; N];
            for bi in 0..nb {
                let b = row.add(bi * 144);
                let (d, dmin) = halves2(b);
                let ms = scales_q4(b);
                let sc128 = _mm256_castsi256_si128(ms);
                let mins = _mm256_extracti128_si256(ms, 1);
                let sc = _mm256_set_m128i(sc128, sc128);
                let mut sumi = [_mm256_setzero_si256(); N];
                let qs = b.add(16);
                for j in 0..4 {
                    let bits = _mm256_loadu_si256(qs.add(32 * j) as *const __m256i);
                    let qa = _mm256_and_si256(bits, m4);
                    let qb = _mm256_and_si256(_mm256_srli_epi16(bits, 4), m4);
                    let sa = _mm256_shuffle_epi8(sc, shuf[2 * j]);
                    let sb = _mm256_shuffle_epi8(sc, shuf[2 * j + 1]);
                    for (t, si) in sumi.iter_mut().enumerate() {
                        let q8 = xs.get_unchecked(t).qs.as_ptr().add(bi * QK + 64 * j);
                        let a0 = _mm256_loadu_si256(q8 as *const __m256i);
                        let a1 = _mm256_loadu_si256(q8.add(32) as *const __m256i);
                        *si = _mm256_add_epi32(
                            *si,
                            _mm256_madd_epi16(_mm256_maddubs_epi16(qa, a0), sa),
                        );
                        *si = _mm256_add_epi32(
                            *si,
                            _mm256_madd_epi16(_mm256_maddubs_epi16(qb, a1), sb),
                        );
                    }
                }
                for t in 0..N {
                    let x = xs.get_unchecked(t);
                    let d8 = *x.d.get_unchecked(bi);
                    let bs = _mm_loadu_si128(x.bsum32.as_ptr().add(bi * 8) as *const __m128i);
                    let summ = hsum_epi32(_mm_madd_epi16(mins, bs));
                    summs[t] += dmin * d8 * summ as f32;
                    acc[t] = _mm256_fmadd_ps(
                        _mm256_set1_ps(d * d8),
                        _mm256_cvtepi32_ps(sumi[t]),
                        acc[t],
                    );
                }
            }
            for t in 0..N {
                out.put(t0 + t, r, hsum_ps(acc[t]) - summs[t]);
            }
        }
    }

    /// Q6_K rows r0..r0+n against N tokens (output tokens t0..t0+N).
    #[inline(always)]
    unsafe fn tile_q6<const N: usize>(
        w: *const u8,
        nb: usize,
        r0: usize,
        n: usize,
        xs: &[Q8Row],
        t0: usize,
        out: Out,
    ) {
        let m4 = _mm256_set1_epi8(0x0F);
        let m2 = _mm256_set1_epi8(0x03);
        let row_bytes = nb * 210;
        for r in r0..r0 + n {
            let row = w.add(r * row_bytes);
            if N == 1 {
                prefetch_row(row, row_bytes);
            }
            let mut acc = [_mm256_setzero_ps(); N];
            let summs = [0f32; N];
            for bi in 0..nb {
                let b = row.add(bi * 210);
                let d = half(b.add(208));
                let scales = _mm_loadu_si128(b.add(192) as *const __m128i);
                let sc6 = _mm256_cvtepi8_epi16(scales);
                // the -32 offset of every value: minus 32 x sum(scale x sum of 16 activations)
                let mut sumi = [_mm256_setzero_si256(); N];
                for (t, si) in sumi.iter_mut().enumerate() {
                    let bs = _mm256_loadu_si256(
                        xs.get_unchecked(t).bsums.as_ptr().add(bi * 16) as *const __m256i
                    );
                    *si = _mm256_sub_epi32(
                        _mm256_setzero_si256(),
                        _mm256_slli_epi32(_mm256_madd_epi16(bs, sc6), 5),
                    );
                }
                for h in 0..2 {
                    let ql = b.add(64 * h);
                    let l0 = _mm256_loadu_si256(ql as *const __m256i);
                    let l1 = _mm256_loadu_si256(ql.add(32) as *const __m256i);
                    let qh = _mm256_loadu_si256(b.add(128 + 32 * h) as *const __m256i);
                    let q = [
                        _mm256_or_si256(
                            _mm256_and_si256(l0, m4),
                            _mm256_slli_epi16(_mm256_and_si256(qh, m2), 4),
                        ),
                        _mm256_or_si256(
                            _mm256_and_si256(l1, m4),
                            _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 2), m2), 4),
                        ),
                        _mm256_or_si256(
                            _mm256_and_si256(_mm256_srli_epi16(l0, 4), m4),
                            _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 4), m2), 4),
                        ),
                        _mm256_or_si256(
                            _mm256_and_si256(_mm256_srli_epi16(l1, 4), m4),
                            _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 6), m2), 4),
                        ),
                    ];
                    for (kk, &qk) in q.iter().enumerate() {
                        let v = 4 * h + kk;
                        let s = _mm256_cvtepi8_epi16(_mm_shuffle_epi8(scales, shuf_q6(v)));
                        for (t, si) in sumi.iter_mut().enumerate() {
                            let a = _mm256_loadu_si256(
                                xs.get_unchecked(t).qs.as_ptr().add(bi * QK + 32 * v)
                                    as *const __m256i,
                            );
                            *si = _mm256_add_epi32(
                                *si,
                                _mm256_madd_epi16(_mm256_maddubs_epi16(qk, a), s),
                            );
                        }
                    }
                }
                for t in 0..N {
                    let d8 = *xs.get_unchecked(t).d.get_unchecked(bi);
                    acc[t] = _mm256_fmadd_ps(
                        _mm256_set1_ps(d * d8),
                        _mm256_cvtepi32_ps(sumi[t]),
                        acc[t],
                    );
                }
            }
            for t in 0..N {
                out.put(t0 + t, r, hsum_ps(acc[t]) - summs[t]);
            }
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn tile<const N: usize>(
        w: *const u8,
        is_q4: bool,
        nb: usize,
        r0: usize,
        n: usize,
        xs: &[Q8Row],
        t0: usize,
        out: Out,
    ) {
        if is_q4 {
            tile_q4::<N>(w, nb, r0, n, xs, t0, out)
        } else {
            tile_q6::<N>(w, nb, r0, n, xs, t0, out)
        }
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
        let bb = if is_q4 { 144 } else { 210 };
        let nb = k / QK;
        assert!(
            (r0 + n) * nb * bb <= w.len()
                && xs.iter().all(|x| {
                    x.d.len() >= nb
                        && x.qs.len() >= nb * QK
                        && x.bsums.len() >= nb * 16
                        && x.bsum32.len() >= nb * 8
                })
                && out.fits(xs.len(), r0 + n)
        );
        let w = w.as_ptr();
        // tokens in groups of up to 8; each group runs over all the rows
        let mut t0 = 0;
        while t0 < xs.len() {
            let m = (xs.len() - t0).min(8);
            let g = &xs[t0..t0 + m];
            match m {
                8 => tile::<8>(w, is_q4, nb, r0, n, g, t0, out),
                7 => tile::<7>(w, is_q4, nb, r0, n, g, t0, out),
                6 => tile::<6>(w, is_q4, nb, r0, n, g, t0, out),
                5 => tile::<5>(w, is_q4, nb, r0, n, g, t0, out),
                4 => tile::<4>(w, is_q4, nb, r0, n, g, t0, out),
                3 => tile::<3>(w, is_q4, nb, r0, n, g, t0, out),
                2 => tile::<2>(w, is_q4, nb, r0, n, g, t0, out),
                _ => tile::<1>(w, is_q4, nb, r0, n, g, t0, out),
            }
            t0 += m;
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod avx512 {
    //! The Q6_K sums of the `avx2` kernel with 512-bit vectors: each multiply
    //! covers two groups of 32 values, and the two halves are added before
    //! the float steps, so every 32-bit lane holds the same integer as in the
    //! `avx2` kernel and the results are the same bit for bit. (Q4_K has less
    //! unpacking to share and measured no faster this way: it stays on AVX2.)
    use super::avx2::{half, hsum_ps, prefetch_row};
    use super::{Out, Q8Row, QK};
    use std::arch::x86_64::*;

    /// The 16-bit lane indices that spread scales over two groups of 32
    /// values: lane i takes scale `first + i / per`.
    #[inline(always)]
    unsafe fn spread(first: usize, per: usize) -> __m512i {
        let mut a = [0i16; 32];
        for (i, x) in a.iter_mut().enumerate() {
            *x = (first + i / per) as i16;
        }
        _mm512_loadu_si512(a.as_ptr() as *const _)
    }

    /// The low and high 256 bits added: lane i of both groups together.
    #[inline(always)]
    unsafe fn fold(v: __m512i) -> __m256i {
        _mm256_add_epi32(_mm512_castsi512_si256(v), _mm512_extracti64x4_epi64::<1>(v))
    }

    /// Q6_K rows r0..r0+n against N tokens (output tokens t0..t0+N).
    #[inline(always)]
    unsafe fn tile_q6<const N: usize>(
        w: *const u8,
        nb: usize,
        r0: usize,
        n: usize,
        xs: &[Q8Row],
        t0: usize,
        out: Out,
    ) {
        let m4 = _mm512_set1_epi8(0x0F);
        let m2 = _mm512_set1_epi8(0x03);
        // groups v, v + 1 (v even): 8 lanes each of scales 2v .. 2v + 3
        let idx = [spread(0, 8), spread(4, 8), spread(8, 8), spread(12, 8)];
        let row_bytes = nb * 210;
        for r in r0..r0 + n {
            let row = w.add(r * row_bytes);
            if N == 1 {
                prefetch_row(row, row_bytes);
            }
            let mut acc = [_mm256_setzero_ps(); N];
            let summs = [0f32; N];
            for bi in 0..nb {
                let b = row.add(bi * 210);
                let d = half(b.add(208));
                let sc6 = _mm256_cvtepi8_epi16(_mm_loadu_si128(b.add(192) as *const __m128i));
                let sc = _mm512_castsi256_si512(sc6);
                let mut sumi = [_mm512_setzero_si512(); N];
                for h in 0..2 {
                    // [l0 | l1] and the high bits for both halves
                    let l = _mm512_loadu_si512(b.add(64 * h) as *const _);
                    let qh = _mm512_broadcast_i64x4(_mm256_loadu_si256(
                        b.add(128 + 32 * h) as *const __m256i
                    ));
                    // groups 4h, 4h + 1: high bits shifted by 0 and 2
                    let h01 = _mm512_mask_srli_epi16::<2>(qh, 0xFFFF_0000, qh);
                    let q01 = _mm512_or_si512(
                        _mm512_and_si512(l, m4),
                        _mm512_slli_epi16::<4>(_mm512_and_si512(h01, m2)),
                    );
                    // groups 4h + 2, 4h + 3: by 4 and 6
                    let h4 = _mm512_srli_epi16::<4>(qh);
                    let h23 = _mm512_mask_srli_epi16::<2>(h4, 0xFFFF_0000, h4);
                    let q23 = _mm512_or_si512(
                        _mm512_and_si512(_mm512_srli_epi16::<4>(l), m4),
                        _mm512_slli_epi16::<4>(_mm512_and_si512(h23, m2)),
                    );
                    for (p, q) in [q01, q23].into_iter().enumerate() {
                        let v = 4 * h + 2 * p;
                        let s = _mm512_permutexvar_epi16(*idx.get_unchecked(v / 2), sc);
                        for (t, si) in sumi.iter_mut().enumerate() {
                            let a = _mm512_loadu_si512(
                                xs.get_unchecked(t).qs.as_ptr().add(bi * QK + 32 * v) as *const _,
                            );
                            *si = _mm512_add_epi32(
                                *si,
                                _mm512_madd_epi16(_mm512_maddubs_epi16(q, a), s),
                            );
                        }
                    }
                }
                for t in 0..N {
                    let x = xs.get_unchecked(t);
                    let d8 = *x.d.get_unchecked(bi);
                    // the -32 offset of every value, as in the avx2 kernel
                    let bs = _mm256_loadu_si256(x.bsums.as_ptr().add(bi * 16) as *const __m256i);
                    let off = _mm256_sub_epi32(
                        _mm256_setzero_si256(),
                        _mm256_slli_epi32(_mm256_madd_epi16(bs, sc6), 5),
                    );
                    acc[t] = _mm256_fmadd_ps(
                        _mm256_set1_ps(d * d8),
                        _mm256_cvtepi32_ps(_mm256_add_epi32(off, fold(sumi[t]))),
                        acc[t],
                    );
                }
            }
            for t in 0..N {
                out.put(t0 + t, r, hsum_ps(acc[t]) - summs[t]);
            }
        }
    }

    /// Q6_K rows. SAFETY: the CPU has AVX-512 F and BW, AVX2, FMA and F16C;
    /// `out` as in `super::rows`.
    #[target_feature(enable = "avx512f,avx512bw,avx2,fma,f16c")]
    pub unsafe fn rows_q6(w: &[u8], k: usize, r0: usize, n: usize, xs: &[Q8Row], out: Out) {
        let bb = 210;
        let nb = k / QK;
        assert!(
            (r0 + n) * nb * bb <= w.len()
                && xs.iter().all(|x| {
                    x.d.len() >= nb
                        && x.qs.len() >= nb * QK
                        && x.bsums.len() >= nb * 16
                        && x.bsum32.len() >= nb * 8
                })
                && out.fits(xs.len(), r0 + n)
        );
        let w = w.as_ptr();
        let mut t0 = 0;
        while t0 < xs.len() {
            let m = (xs.len() - t0).min(8);
            let g = &xs[t0..t0 + m];
            match m {
                8 => tile_q6::<8>(w, nb, r0, n, g, t0, out),
                7 => tile_q6::<7>(w, nb, r0, n, g, t0, out),
                6 => tile_q6::<6>(w, nb, r0, n, g, t0, out),
                5 => tile_q6::<5>(w, nb, r0, n, g, t0, out),
                4 => tile_q6::<4>(w, nb, r0, n, g, t0, out),
                3 => tile_q6::<3>(w, nb, r0, n, g, t0, out),
                2 => tile_q6::<2>(w, nb, r0, n, g, t0, out),
                _ => tile_q6::<1>(w, nb, r0, n, g, t0, out),
            }
            t0 += m;
        }
    }
}

/// Which kernels `rows` uses: 2 = AVX-512 for Q6_K and AVX2 for Q4_K (the
/// CPU has both; MAGI_NO_AVX512 turns it down to 1, for comparisons), 1 =
/// AVX2, 0 = portable code.
#[cfg(target_arch = "x86_64")]
fn kernel() -> u8 {
    static K: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *K.get_or_init(|| {
        let avx2 = std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c");
        let avx512 = avx2
            && std::is_x86_feature_detected!("avx512f")
            && std::is_x86_feature_detected!("avx512bw")
            && std::env::var_os("MAGI_NO_AVX512").is_none();
        if avx512 {
            2
        } else if avx2 {
            1
        } else {
            0
        }
    })
}

/// out(t, r) = W[r] . x[t] for rows r0..r0+n (AVX-512 or AVX2 when the CPU has it).
///
/// # Safety
/// The buffer behind `out` stays alive and is not read or written through
/// anything else during the call, except by other calls that write other
/// rows. Out-of-range rows are refused with a panic.
pub unsafe fn rows(w: &[u8], dtype: DType, k: usize, r0: usize, n: usize, xs: &[Q8Row], out: Out) {
    assert!(out.fits(xs.len(), r0 + n), "matrix product out of range");
    #[cfg(target_arch = "x86_64")]
    {
        match (kernel(), dtype) {
            (2, DType::Q6K) => return avx512::rows_q6(w, k, r0, n, xs, out),
            (1 | 2, _) => return avx2::rows(w, dtype == DType::Q4K, k, r0, n, xs, out),
            _ => {}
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

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn simd_q4_scales_are_get_scale_min_k4() {
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for case in 0..20000 {
            let mut b = [0u8; 144];
            for x in b.iter_mut() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *x = seed as u8;
            }
            if case < 256 {
                b[4..16].fill(case as u8); // every byte value in every position
            }
            let mut got = [0i16; 16];
            // SAFETY: AVX2 checked above; 144 readable bytes.
            unsafe {
                let v = avx2::scales_q4(b.as_ptr());
                std::arch::x86_64::_mm256_storeu_si256(got.as_mut_ptr() as *mut _, v);
            }
            for j in 0..8 {
                let (sc, m) = scale_min_k4(j, &b[4..16]);
                assert_eq!(
                    (got[j], got[8 + j]),
                    (sc as i16, m as i16),
                    "case {case} j {j}"
                );
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn avx512_q6_rows_are_the_avx2_rows_bit_for_bit() {
        if !(std::is_x86_feature_detected!("avx512f")
            && std::is_x86_feature_detected!("avx512bw")
            && std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c"))
        {
            return;
        }
        let mut seed = 0x0123_4567_89ab_cdefu64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for nb in [1usize, 2, 6, 8, 24] {
            let k = nb * QK;
            let nrows = 5;
            let mut w: Vec<u8> = (0..nrows * nb * 210).map(|_| rnd() as u8).collect();
            for blk in w.chunks_mut(210) {
                // a finite scale of either sign (f16 exponents 1..29)
                let h = ((rnd() % 0x7400) as u16 + 0x0400) | ((rnd() as u16 & 1) << 15);
                blk[208..210].copy_from_slice(&h.to_le_bytes());
            }
            for nt in [1usize, 2, 3, 5, 8, 9, 13] {
                let xs: Vec<Q8Row> = (0..nt)
                    .map(|_| {
                        let x: Vec<f32> = (0..k)
                            .map(|_| ((rnd() % 20001) as f32 - 10000.0) / 333.0)
                            .collect();
                        quantize_q8k(&x)
                    })
                    .collect();
                let mut a = vec![0f32; nt * nrows];
                let mut b = vec![0f32; nt * nrows];
                // SAFETY: features checked above; each buffer written by one call.
                unsafe {
                    avx2::rows(&w, false, k, 0, nrows, &xs, Out::new(&mut a, nrows));
                    avx512::rows_q6(&w, k, 0, nrows, &xs, Out::new(&mut b, nrows));
                }
                for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                    assert_eq!(
                        x.to_bits(),
                        y.to_bits(),
                        "nb {nb} tokens {nt} value {i}: {x} vs {y}"
                    );
                }
            }
        }
    }

    /// The quantizer as it was (a library rounding call per value).
    fn quantize_ref(x: &[f32]) -> Q8Row {
        let nb = x.len() / QK;
        let mut r = Q8Row {
            d: vec![0.0; nb],
            qs: vec![0; nb * QK],
            bsums: vec![0; nb * 16],
            bsum32: vec![0; nb * 8],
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
            for j in 0..8 {
                r.bsum32[i * 8 + j] = r.bsums[i * 16 + 2 * j] + r.bsums[i * 16 + 2 * j + 1];
            }
            r.d[i] = 1.0 / iscale;
        }
        r
    }

    #[test]
    fn q8k_is_the_former_quantizer_bit_for_bit() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let specials = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            0.0,
            -0.0,
            1e-45,
            -1e-40,
            f32::MAX,
            f32::MIN,
            f32::MIN_POSITIVE,
        ];
        let mut blocks: Vec<Vec<f32>> = Vec::new();
        for case in 0..3000 {
            let mut b: Vec<f32> = (0..QK)
                .map(|_| {
                    let r = rnd();
                    match case % 6 {
                        // ordinary activations
                        0 | 1 => ((r % 20001) as f32 - 10000.0) / 997.0,
                        // any bit pattern (NaN, infinities, subnormals)
                        2 => f32::from_bits(r as u32),
                        // values whose scaled form is a tie (k + 0.5) for max 127
                        3 => (((r % 255) as f32) - 127.0) * 0.5,
                        // small integers: many equal magnitudes of both signs
                        4 => ((r % 7) as f32) - 3.0,
                        _ => specials[(r % specials.len() as u64) as usize],
                    }
                })
                .collect();
            if case % 6 == 3 {
                b[(rnd() % QK as u64) as usize] = 127.0;
            }
            if case % 50 == 7 {
                b.iter_mut().for_each(|v| *v = 0.0);
            }
            blocks.push(b);
        }
        let x: Vec<f32> = blocks.concat();
        let (got, want) = (quantize_q8k(&x), quantize_ref(&x));
        for i in 0..blocks.len() {
            assert_eq!(
                got.d[i].to_bits(),
                want.d[i].to_bits(),
                "scale of block {i}"
            );
        }
        assert_eq!(got.qs, want.qs);
        assert_eq!(got.bsums, want.bsums);
        assert_eq!(got.bsum32, want.bsum32);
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
