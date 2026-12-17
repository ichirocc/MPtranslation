//! Attention over the f16 key/value cache (one shared key/value head).
//!
//! Keys are stored in blocks of 8 positions, dimension-major, so the scores
//! of 8 positions are computed together in one vector. Each score still adds
//! its products in dimension order, starting from -0.0, exactly as a plain
//! `iter().map(k * q).sum()` does; the value sum likewise adds positions in
//! order. The vector path and the portable path therefore give the same bits.
use super::quant::{f16_to_f32, f32_to_f16};

/// Positions per key block.
pub const KB: usize = 8;

pub struct KvLayer {
    /// [block][dim][KB] f16 bits
    k: Vec<u16>,
    /// [pos][dim] f16 bits
    v: Vec<u16>,
    hd: usize,
}

impl KvLayer {
    pub fn new(cap: usize, hd: usize) -> KvLayer {
        KvLayer {
            k: vec![0; cap.div_ceil(KB) * KB * hd],
            v: vec![0; cap * hd],
            hd,
        }
    }

    /// Stores the key and value of position `pos`, rounded to f16.
    pub fn store(&mut self, pos: usize, k: &[f32], v: &[f32]) {
        let hd = self.hd;
        let (b, l) = (pos / KB, pos % KB);
        for d in 0..hd {
            self.k[(b * hd + d) * KB + l] = f32_to_f16(k[d]);
            self.v[pos * hd + d] = f32_to_f16(v[d]);
        }
    }

    /// out = softmax(scale * K q) V over positions `start..=pos`.
    /// `sc` is scratch space for the scores.
    pub fn head(
        &self,
        q: &[f32],
        start: usize,
        pos: usize,
        scale: f32,
        sc: &mut Vec<f32>,
        out: &mut [f32],
    ) {
        let hd = self.hd;
        assert!(
            start <= pos
                && q.len() >= hd
                && out.len() >= hd
                && (pos + 1) * hd <= self.v.len()
                && (pos / KB + 1) * KB * hd <= self.k.len()
        );
        sc.clear();
        sc.resize(pos + 1 - start, 0.0);
        #[cfg(target_arch = "x86_64")]
        let simd = simd_ok(hd);
        #[cfg(not(target_arch = "x86_64"))]
        let simd = false;
        if simd {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: AVX2/F16C checked; ranges asserted above.
            unsafe {
                avx2::scores(&self.k, hd, q, start, pos, scale, sc)
            };
        } else {
            for (j, p) in (start..=pos).enumerate() {
                let (b, l) = (p / KB, p % KB);
                let mut acc = -0.0f32;
                for (d, &qd) in q[..hd].iter().enumerate() {
                    acc += f16_to_f32(self.k[(b * hd + d) * KB + l]) * qd;
                }
                sc[j] = acc * scale;
            }
        }
        let mx = sc.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let mut sum = 0f32;
        for s in sc.iter_mut() {
            *s = (*s - mx).exp();
            sum += *s;
        }
        for s in sc.iter_mut() {
            *s /= sum;
        }
        if simd {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: as above.
            unsafe {
                avx2::weighted(&self.v, hd, sc, start, out)
            };
        } else {
            out[..hd].iter_mut().for_each(|o| *o = 0.0);
            for (j, &w) in sc.iter().enumerate() {
                let row = &self.v[(start + j) * hd..(start + j + 1) * hd];
                for (o, &v) in out.iter_mut().zip(row) {
                    *o += w * f16_to_f32(v);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn simd_ok(hd: usize) -> bool {
    hd.is_multiple_of(64)
        && std::is_x86_feature_detected!("avx2")
        && std::is_x86_feature_detected!("f16c")
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::KB;
    use std::arch::x86_64::*;

    #[inline(always)]
    unsafe fn ld8(p: *const u16) -> __m256 {
        _mm256_cvtph_ps(_mm_loadu_si128(p as *const __m128i))
    }

    /// Scores of key blocks `b..b+NB` (NB blocks in flight to hide the add latency).
    #[inline(always)]
    unsafe fn blocks<const NB: usize>(
        k: &[u16],
        hd: usize,
        q: &[f32],
        b: usize,
        scale: f32,
        out: &mut [[f32; KB]; 4],
    ) {
        let mut acc = [_mm256_set1_ps(-0.0); NB];
        let base = k.as_ptr().add(b * hd * KB);
        for d in 0..hd {
            let qd = _mm256_set1_ps(*q.get_unchecked(d));
            for (i, a) in acc.iter_mut().enumerate() {
                let k8 = ld8(base.add((i * hd + d) * KB));
                *a = _mm256_add_ps(*a, _mm256_mul_ps(k8, qd));
            }
        }
        let s = _mm256_set1_ps(scale);
        for i in 0..NB {
            _mm256_storeu_ps(out[i].as_mut_ptr(), _mm256_mul_ps(acc[i], s));
        }
    }

    /// SAFETY: AVX2 and F16C; `k` holds the block of `pos`; `q` has `hd` values.
    #[target_feature(enable = "avx2,f16c")]
    pub unsafe fn scores(
        k: &[u16],
        hd: usize,
        q: &[f32],
        start: usize,
        pos: usize,
        scale: f32,
        sc: &mut [f32],
    ) {
        let (b0, b1) = (start / KB, pos / KB);
        let mut tmp = [[0f32; KB]; 4];
        let mut b = b0;
        while b <= b1 {
            let nb = if b1 + 1 - b >= 4 { 4 } else { 1 };
            if nb == 4 {
                blocks::<4>(k, hd, q, b, scale, &mut tmp);
            } else {
                blocks::<1>(k, hd, q, b, scale, &mut tmp);
            }
            for (i, t) in tmp.iter().enumerate().take(nb) {
                for (l, &v) in t.iter().enumerate() {
                    let p = (b + i) * KB + l;
                    if p >= start && p <= pos {
                        sc[p - start] = v;
                    }
                }
            }
            b += nb;
        }
    }

    /// out[..hd] = sum over positions j of w[j] * V[start + j], in position order.
    /// SAFETY: AVX2 and F16C; `hd` is a multiple of 64; rows exist.
    #[target_feature(enable = "avx2,f16c")]
    pub unsafe fn weighted(v: &[u16], hd: usize, w: &[f32], start: usize, out: &mut [f32]) {
        for h0 in (0..hd).step_by(64) {
            let mut o = [_mm256_setzero_ps(); 8];
            for (j, &wj) in w.iter().enumerate() {
                let ww = _mm256_set1_ps(wj);
                let row = v.as_ptr().add((start + j) * hd + h0);
                for (c, oc) in o.iter_mut().enumerate() {
                    *oc = _mm256_add_ps(*oc, _mm256_mul_ps(ww, ld8(row.add(8 * c))));
                }
            }
            for (c, oc) in o.iter().enumerate() {
                _mm256_storeu_ps(out.as_mut_ptr().add(h0 + 8 * c), *oc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_matches_plain_loop_bit_for_bit() {
        let hd = 128;
        let mut seed = 7u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * 4.0
        };
        let n = 61;
        let mut kv = KvLayer::new(64, hd);
        let mut plain_k = vec![0f32; n * hd];
        let mut plain_v = vec![0f32; n * hd];
        for p in 0..n {
            let k: Vec<f32> = (0..hd).map(|_| rnd()).collect();
            let v: Vec<f32> = (0..hd).map(|_| rnd()).collect();
            kv.store(p, &k, &v);
            for d in 0..hd {
                plain_k[p * hd + d] = super::super::quant::round_f16(k[d]);
                plain_v[p * hd + d] = super::super::quant::round_f16(v[d]);
            }
        }
        let q: Vec<f32> = (0..hd).map(|_| rnd()).collect();
        let scale = 1.0 / (hd as f32).sqrt();
        for &(start, pos) in &[(0usize, 0usize), (0, 7), (3, 40), (0, 60), (9, 9), (17, 50)] {
            // the reference: the plain loops this module replaces
            let mut sc: Vec<f32> = (start..=pos)
                .map(|p| {
                    plain_k[p * hd..(p + 1) * hd]
                        .iter()
                        .zip(&q)
                        .map(|(a, b)| a * b)
                        .sum::<f32>()
                        * scale
                })
                .collect();
            let mx = sc.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            let mut sum = 0f32;
            for s in sc.iter_mut() {
                *s = (*s - mx).exp();
                sum += *s;
            }
            let mut want = vec![0f32; hd];
            for (j, p) in (start..=pos).enumerate() {
                let wgt = sc[j] / sum;
                for (o, v) in want.iter_mut().zip(&plain_v[p * hd..(p + 1) * hd]) {
                    *o += wgt * v;
                }
            }
            let mut got = vec![0f32; hd];
            let mut scratch = Vec::new();
            kv.head(&q, start, pos, scale, &mut scratch, &mut got);
            let same = want
                .iter()
                .zip(&got)
                .all(|(a, b)| a.to_bits() == b.to_bits());
            assert!(same, "{start}..={pos}");
        }
    }

    #[test]
    fn f16_store_round_trip() {
        for &x in &[
            0.0f32, -0.0, 1.0, 65504.0, 70000.0, 1e-7, -3.3e-5, 0.333_333,
        ] {
            let h = f32_to_f16(x);
            assert_eq!(
                f16_to_f32(h).to_bits(),
                super::super::quant::round_f16(x).to_bits()
            );
        }
    }
}
