//! The LoRA delta of one weight: out += scale * B (A x).
//!
//! Every sum runs in the same order as the plain loop (one value after the
//! other, from -0.0, multiply then add), so the results are the same bit for
//! bit. Speed comes from running many such sums side by side instead: A is
//! stored column by column and B row by row, so one vector instruction moves
//! 8 independent sums one step each (8 LoRA ranks, or 8 output rows), and the
//! tokens and the output rows are shared out over the thread team.
//!
//! A LoRA file stores its weights as f16. When every value is an f16 (and the
//! CPU converts f16 in hardware), they stay f16 in memory: half the bytes to
//! read per token, and each converts back to the same f32 exactly.
use super::quant::{f16_to_f32, f32_to_f16};
use crate::team::{Parts, Team};

/// Output rows per task (and per local buffer) of the B step.
const CB: usize = 64;

pub struct LoraPair {
    /// A transposed: at[kk * r + j] = A[j][kk] (k x r).
    at: Vec<f32>,
    /// B transposed: bt[j * n + i] = B[i][j] (r x n).
    bt: Vec<f32>,
    /// The same two as f16 bits (then `at` and `bt` are empty).
    half: Option<(Vec<u16>, Vec<u16>)>,
    r: usize,
    k: usize,
    n: usize,
    scale: f32,
}

impl LoraPair {
    /// `a` is r x k (row j = A[j]), `b` is n x r (row i = B[i]).
    pub fn new(a: &[f32], b: &[f32], r: usize, k: usize, n: usize, scale: f32) -> LoraPair {
        assert!(a.len() == r * k && b.len() == n * r);
        let mut at = vec![0f32; k * r];
        for j in 0..r {
            for kk in 0..k {
                at[kk * r + j] = a[j * k + kk];
            }
        }
        let mut bt = vec![0f32; r * n];
        for i in 0..n {
            for j in 0..r {
                bt[j * n + i] = b[i * r + j];
            }
        }
        let exact = |v: &[f32]| {
            v.iter()
                .all(|x| f16_to_f32(f32_to_f16(*x)).to_bits() == x.to_bits())
        };
        let half = if half_ok(r, n) && exact(&at) && exact(&bt) {
            let h = |v: Vec<f32>| v.into_iter().map(f32_to_f16).collect::<Vec<u16>>();
            Some((h(std::mem::take(&mut at)), h(std::mem::take(&mut bt))))
        } else {
            None
        };
        LoraPair {
            at,
            bt,
            half,
            r,
            k,
            n,
            scale,
        }
    }

    /// Lanes of A x computed by one call of `down_part`.
    pub const LANES: usize = 8;

    pub fn rank(&self) -> usize {
        self.r
    }

    /// How many `down_part` calls make one token's A x.
    pub fn parts(&self) -> usize {
        self.r.div_ceil(Self::LANES)
    }

    /// Part g of A x (ranks 8g.. up to 8 of them) for one token's x (length k).
    pub fn down_part(&self, x: &[f32], g: usize, dst: &mut [f32]) {
        let j0 = g * Self::LANES;
        let j1 = (j0 + Self::LANES).min(self.r);
        let (x, dst) = (&x[..self.k], &mut dst[..j1 - j0]);
        #[cfg(target_arch = "x86_64")]
        if let Some((at, _)) = &self.half {
            // SAFETY: `half` is only set when the CPU has AVX2 and F16C, r is
            // a multiple of 8 (so dst has 8 lanes) and at holds k x r values.
            return unsafe { half::down(at, self.r, j0, x, dst) };
        }
        down(&self.at, self.r, j0, x, dst);
    }

    /// o (output rows r0..r0+o.len() of one token) += scale * B[rows] ax.
    pub fn up_rows(&self, ax: &[f32], r0: usize, o: &mut [f32]) {
        assert!(r0 + o.len() <= self.n && ax.len() >= self.r);
        for (c, oc) in o.chunks_mut(CB).enumerate() {
            #[cfg(target_arch = "x86_64")]
            if let Some((_, bt)) = &self.half {
                // SAFETY: as in `down_part`; n is a multiple of 8, so is every
                // chunk's start, and the rows are inside B.
                unsafe { half::up(bt, self.n, r0 + c * CB, &ax[..self.r], self.scale, oc) };
                continue;
            }
            up(&self.bt, self.n, r0 + c * CB, &ax[..self.r], self.scale, oc);
        }
    }

    /// out (t x n) += scale * B (A x) for each of the t rows of x (t x k).
    pub fn apply(&self, team: &Team, x: &[f32], t: usize, out: &mut [f32]) {
        let (r, k, n) = (self.r, self.k, self.n);
        assert!(x.len() >= t * k && out.len() >= t * n);
        let mut ax = vec![0f32; t * r];
        let axp = Parts::new(&mut ax);
        let parts = self.parts();
        team.for_chunks(t * parts, &|idx| {
            let (ti, g) = (idx / parts, idx % parts);
            let j0 = g * Self::LANES;
            let len = Self::LANES.min(r - j0);
            // SAFETY: task (ti, g) writes ranks j0..j0+len of token ti only.
            let dst = unsafe { axp.range(ti * r + j0, len) };
            self.down_part(&x[ti * k..(ti + 1) * k], g, dst);
        });
        let ax = &ax;
        let op = Parts::new(out);
        team.for_chunks(n.div_ceil(CB), &|c| {
            let i0 = c * CB;
            let m = CB.min(n - i0);
            for ti in 0..t {
                // SAFETY: task c writes output rows i0..i0+m of every token, no one else does.
                let o = unsafe { op.range(ti * n + i0, m) };
                self.up_rows(&ax[ti * r..(ti + 1) * r], i0, o);
            }
        });
    }
}

/// Whether the f16 kernels can run for this shape on this CPU.
fn half_ok(r: usize, n: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        r.is_multiple_of(8)
            && n.is_multiple_of(8)
            && std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("f16c")
            && std::env::var_os("MAGI_LORA_F32").is_none()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (r, n);
        false
    }
}

#[cfg(target_arch = "x86_64")]
mod half {
    //! The loops of `down_plain` and `up_plain` on f16 weights: 8 lanes per
    //! vector, each one multiply then one add per step, as there.
    use super::{LoraPair, CB};
    use std::arch::x86_64::*;

    /// SAFETY: AVX2 and F16C; r is a multiple of 8, j0 + 8 <= r, dst has 8
    /// lanes, at holds x.len() x r values.
    #[target_feature(enable = "avx2,f16c")]
    pub unsafe fn down(at: &[u16], r: usize, j0: usize, x: &[f32], dst: &mut [f32]) {
        assert!(dst.len() == LoraPair::LANES && j0 + 8 <= r && at.len() >= x.len() * r);
        let mut d = _mm256_set1_ps(-0.0);
        let p = at.as_ptr().add(j0);
        for (kk, &xv) in x.iter().enumerate() {
            let a = _mm256_cvtph_ps(_mm_loadu_si128(p.add(kk * r) as *const __m128i));
            d = _mm256_add_ps(d, _mm256_mul_ps(a, _mm256_set1_ps(xv)));
        }
        _mm256_storeu_ps(dst.as_mut_ptr(), d);
    }

    /// SAFETY: AVX2 and F16C; o.len() <= CB is a multiple of 8 and rows
    /// i0..i0+o.len() of every j are inside bt (r = ax.len() rows of n).
    #[target_feature(enable = "avx2,f16c")]
    pub unsafe fn up(bt: &[u16], n: usize, i0: usize, ax: &[f32], scale: f32, o: &mut [f32]) {
        let m = o.len();
        assert!(m <= CB && m.is_multiple_of(8) && i0 + m <= n && bt.len() >= ax.len() * n);
        let mut d = [_mm256_set1_ps(-0.0); CB / 8];
        let d = &mut d[..m / 8];
        for (j, &a) in ax.iter().enumerate() {
            let av = _mm256_set1_ps(a);
            let row = bt.as_ptr().add(j * n + i0);
            for (v, dv) in d.iter_mut().enumerate() {
                let b = _mm256_cvtph_ps(_mm_loadu_si128(row.add(8 * v) as *const __m128i));
                *dv = _mm256_add_ps(*dv, _mm256_mul_ps(b, av));
            }
        }
        let sv = _mm256_set1_ps(scale);
        for (v, dv) in d.iter().enumerate() {
            let po = o.as_mut_ptr().add(8 * v);
            _mm256_storeu_ps(
                po,
                _mm256_add_ps(_mm256_loadu_ps(po), _mm256_mul_ps(sv, *dv)),
            );
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn avx2() -> bool {
    static K: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *K.get_or_init(|| std::is_x86_feature_detected!("avx2"))
}

/// dst[jj] = sum over kk of A[j0 + jj][kk] * x[kk], for all jj at once.
fn down(at: &[f32], r: usize, j0: usize, x: &[f32], dst: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU has AVX2.
        return unsafe { down_avx2(at, r, j0, x, dst) };
    }
    down_plain(at, r, j0, x, dst)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn down_avx2(at: &[f32], r: usize, j0: usize, x: &[f32], dst: &mut [f32]) {
    down_plain(at, r, j0, x, dst)
}

#[inline(always)]
fn down_plain(at: &[f32], r: usize, j0: usize, x: &[f32], dst: &mut [f32]) {
    let m = dst.len().min(LoraPair::LANES);
    let mut d = [-0.0f32; LoraPair::LANES];
    let d = &mut d[..m];
    for (row, &xv) in at.chunks_exact(r).zip(x) {
        for (dd, &a) in d.iter_mut().zip(&row[j0..j0 + m]) {
            *dd += a * xv;
        }
    }
    dst[..m].copy_from_slice(d);
}

/// o[ii] += scale * (sum over j of B[i0 + ii][j] * ax[j]), for all ii at once.
fn up(bt: &[f32], n: usize, i0: usize, ax: &[f32], scale: f32, o: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU has AVX2.
        return unsafe { up_avx2(bt, n, i0, ax, scale, o) };
    }
    up_plain(bt, n, i0, ax, scale, o)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn up_avx2(bt: &[f32], n: usize, i0: usize, ax: &[f32], scale: f32, o: &mut [f32]) {
    up_plain(bt, n, i0, ax, scale, o)
}

#[inline(always)]
fn up_plain(bt: &[f32], n: usize, i0: usize, ax: &[f32], scale: f32, o: &mut [f32]) {
    let m = o.len().min(CB);
    let mut d = [-0.0f32; CB];
    let d = &mut d[..m];
    for (j, &a) in ax.iter().enumerate() {
        let row = &bt[j * n + i0..j * n + i0 + m];
        for (dd, &b) in d.iter_mut().zip(row) {
            *dd += b * a;
        }
    }
    for (oi, &dd) in o.iter_mut().zip(d.iter()) {
        *oi += scale * dd;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loop this replaces, kept as the reference.
    #[allow(clippy::too_many_arguments)]
    fn plain(
        a: &[f32],
        b: &[f32],
        r: usize,
        k: usize,
        n: usize,
        scale: f32,
        x: &[f32],
        t: usize,
        out: &mut [f32],
    ) {
        for ti in 0..t {
            let xi = &x[ti * k..(ti + 1) * k];
            let ax: Vec<f32> = (0..r)
                .map(|j| {
                    a[j * k..(j + 1) * k]
                        .iter()
                        .zip(xi)
                        .map(|(a, b)| a * b)
                        .sum::<f32>()
                })
                .collect();
            let o = &mut out[ti * n..(ti + 1) * n];
            for (i, oi) in o.iter_mut().enumerate() {
                let d: f32 = b[i * r..(i + 1) * r]
                    .iter()
                    .zip(&ax)
                    .map(|(a, b)| a * b)
                    .sum();
                *oi += scale * d;
            }
        }
    }

    #[test]
    fn same_bits_as_the_plain_loop() {
        let mut s = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            ((s >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 3.0
        };
        for &(r, k, n, t, threads) in &[
            (32, 96, 200, 5, 3),
            (8, 40, 64, 1, 1),
            (5, 17, 130, 9, 4),
            (32, 64, 8, 2, 2),
            (16, 72, 136, 3, 2),
        ] {
            let mut a: Vec<f32> = (0..r * k).map(|_| rnd()).collect();
            let mut b: Vec<f32> = (0..n * r).map(|_| rnd()).collect();
            if r % 2 == 0 {
                // f16 values, as in a LoRA file: the f16 kernels where they can run
                for v in a.iter_mut().chain(b.iter_mut()) {
                    *v = f16_to_f32(f32_to_f16(*v));
                }
            }
            let x: Vec<f32> = (0..t * k)
                .map(|i| if i % 7 == 0 { 0.0 } else { rnd() })
                .collect();
            let base: Vec<f32> = (0..t * n).map(|_| rnd()).collect();
            let mut want = base.clone();
            plain(&a, &b, r, k, n, 0.75, &x, t, &mut want);
            let p = LoraPair::new(&a, &b, r, k, n, 0.75);
            let mut got = base.clone();
            let team = Team::new(threads, "lora-test").expect("team");
            p.apply(&team, &x, t, &mut got);
            let wb: Vec<u32> = want.iter().map(|v| v.to_bits()).collect();
            let gb: Vec<u32> = got.iter().map(|v| v.to_bits()).collect();
            assert_eq!(wb, gb, "r {r} k {k} n {n} t {t}");
        }
    }
}
