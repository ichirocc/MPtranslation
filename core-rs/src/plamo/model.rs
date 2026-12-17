//! The PLaMo 3 network (llama.cpp's plamo3 graph) on the CPU: RMSNorm
//! sandwich blocks, one shared key/value head, YaRN RoPE (NeoX layout) on the
//! full-attention layers, SwiGLU. Matrix products run in parallel over output
//! rows on the model's thread pool; attention runs in parallel over heads.
use super::gguf::{DType, Gguf, TensorInfo};
use super::quant::{self, Q8Row};
use rayon::prelude::*;
use std::sync::Arc;

pub struct Mat {
    pub dtype: DType,
    /// row length (input size)
    pub k: usize,
    /// rows (output size)
    pub n: usize,
    off: usize,
    nbytes: usize,
    name: String,
}

struct Layer {
    attn_norm: Vec<f32>,
    qkv: Mat,
    q_norm: Vec<f32>,
    k_norm: Vec<f32>,
    wo: Mat,
    post_attn_norm: Vec<f32>,
    ffn_norm: Vec<f32>,
    up: Mat,
    down: Mat,
    post_ffn_norm: Vec<f32>,
    /// true: sliding-window layer (local RoPE base, no YaRN scaling)
    swa: bool,
}

/// A LoRA pair for one weight: y += scale * B (A x).
pub struct LoraPair {
    a: Vec<f32>, // r x k
    b: Vec<f32>, // n x r
    r: usize,
    scale: f32,
}

pub struct Lora {
    pairs: std::collections::HashMap<String, LoraPair>,
}

pub struct Model {
    g: Arc<Gguf>,
    pub n_embd: usize,
    n_head: usize,
    head_dim: usize,
    n_ff: usize,
    pub n_vocab: usize,
    eps: f32,
    embd: Mat,
    output: Mat,
    output_norm: Vec<f32>,
    layers: Vec<Layer>,
    rope_full: Rope,
    rope_swa: Rope,
    n_swa: usize,
    pool: rayon::ThreadPool,
    lora: Option<Lora>,
}

struct Rope {
    base: f32,
    freq_scale: f32,
    ext_factor: f32,
    attn_factor: f32,
    corr: [f32; 2],
}

/// Key/value cache (values rounded to f16, as llama.cpp's cache stores them).
pub struct Cache {
    k: Vec<Vec<f32>>, // per layer: pos * head_dim
    v: Vec<Vec<f32>>,
    pub len: usize,
    cap: usize,
}

impl Cache {
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

fn f32_vec(g: &Gguf, t: &TensorInfo) -> Result<Vec<f32>, String> {
    let n: usize = t.dims.iter().product();
    let mut v = vec![0f32; n];
    if t.dtype != DType::F32 && t.dtype != DType::F16 {
        return Err("norm weight type".into());
    }
    quant::dequant_row(g.data(t), t.dtype, n, 0, &mut v);
    Ok(v)
}

impl Model {
    pub fn load(g: Arc<Gguf>, threads: usize) -> Result<Model, String> {
        if g.s("general.architecture") != Some("plamo3") {
            return Err("not a plamo3 model".into());
        }
        let u = |k: &str| {
            g.u(&format!("plamo3.{k}"))
                .map(|v| v as usize)
                .ok_or(format!("missing plamo3.{k}"))
        };
        let n_layer = u("block_count")?;
        let n_embd = u("embedding_length")?;
        let n_head = u("attention.head_count")?;
        let n_head_kv = u("attention.head_count_kv")?;
        let head_dim = u("attention.key_length")?;
        let n_ff = u("feed_forward_length")?;
        if n_head_kv != 1 || u("attention.value_length")? != head_dim {
            return Err("unsupported attention layout".into());
        }
        let eps = g
            .f("plamo3.attention.layer_norm_rms_epsilon")
            .unwrap_or(1e-6) as f32;
        let mat = |name: &str| -> Result<Mat, String> {
            let t = g
                .tensors
                .get(name)
                .ok_or(format!("missing tensor {name}"))?;
            if !matches!(t.dtype, DType::Q4K | DType::Q6K)
                || t.dims.len() != 2
                || t.dims[0] % quant::QK != 0
            {
                return Err(format!("unsupported tensor {name} ({:?})", t.dtype));
            }
            Ok(Mat {
                dtype: t.dtype,
                k: t.dims[0],
                n: t.dims[1],
                off: t.offset,
                nbytes: t.nbytes,
                name: name.to_string(),
            })
        };
        let vecf = |name: &str| -> Result<Vec<f32>, String> {
            f32_vec(
                &g,
                g.tensors
                    .get(name)
                    .ok_or(format!("missing tensor {name}"))?,
            )
        };
        let n_swa = g.u("plamo3.attention.sliding_window").unwrap_or(0) as usize;
        let pattern = g.u("plamo3.attention.sliding_window_pattern").unwrap_or(8) as usize;
        let mut layers = Vec::with_capacity(n_layer);
        for i in 0..n_layer {
            let p = |s: &str| format!("blk.{i}.{s}");
            layers.push(Layer {
                attn_norm: vecf(&p("attn_norm.weight"))?,
                qkv: mat(&p("attn_qkv.weight"))?,
                q_norm: vecf(&p("attn_q_norm.weight"))?,
                k_norm: vecf(&p("attn_k_norm.weight"))?,
                wo: mat(&p("attn_output.weight"))?,
                post_attn_norm: vecf(&p("post_attention_norm"))?,
                ffn_norm: vecf(&p("ffn_norm.weight"))?,
                up: mat(&p("ffn_up.weight"))?,
                down: mat(&p("ffn_down.weight"))?,
                post_ffn_norm: vecf(&p("post_ffw_norm"))?,
                swa: n_swa > 0 && (pattern == 0 || i % pattern < pattern - 1),
            });
        }
        // The graph below assumes these shapes; another model is refused, not run.
        let (qkv_n, n_q) = ((n_head + 2) * head_dim, n_head * head_dim);
        for (i, l) in layers.iter().enumerate() {
            let ok = l.qkv.k == n_embd
                && l.qkv.n == qkv_n
                && l.wo.k == n_q
                && l.wo.n == n_embd
                && l.up.k == n_embd
                && l.up.n == 2 * n_ff
                && l.down.k == n_ff
                && l.down.n == n_embd
                && l.attn_norm.len() == n_embd
                && l.ffn_norm.len() == n_embd
                && l.post_attn_norm.len() == n_embd
                && l.post_ffn_norm.len() == n_embd
                && l.q_norm.len() == head_dim
                && l.k_norm.len() == head_dim;
            if !ok {
                return Err(format!("unexpected tensor shapes in layer {i}"));
            }
        }
        if head_dim % 2 != 0 || n_layer == 0 {
            return Err("unsupported model layout".into());
        }
        let embd = mat("token_embd.weight")?;
        let output = if g.tensors.contains_key("output.weight") {
            mat("output.weight")?
        } else {
            mat("token_embd.weight")?
        };
        let n_vocab = embd.n;
        if embd.k != n_embd || output.k != n_embd || output.n != n_vocab {
            return Err("unexpected embedding / output shapes".into());
        }
        // YaRN (llama.cpp: ext_factor 1; attn_factor cancels ggml's own mscale, so 1.0 here)
        let base = g.f("plamo3.rope.freq_base").unwrap_or(10000.0) as f32;
        let base_swa = g.f("plamo3.rope.freq_base_swa").unwrap_or(base as f64) as f32;
        let yarn = g.s("plamo3.rope.scaling.type") == Some("yarn");
        let factor = g.f("plamo3.rope.scaling.factor").unwrap_or(1.0) as f32;
        let n_orig = g
            .u("plamo3.rope.scaling.original_context_length")
            .unwrap_or(4096) as f32;
        let beta_fast = g.f("plamo3.rope.scaling.yarn_beta_fast").unwrap_or(32.0) as f32;
        let beta_slow = g.f("plamo3.rope.scaling.yarn_beta_slow").unwrap_or(1.0) as f32;
        let ext = if yarn { 1.0 } else { 0.0 };
        let freq_scale = if yarn && factor > 0.0 {
            1.0 / factor
        } else {
            1.0
        };
        let mscale = |s: f32| if s <= 1.0 { 1.0 } else { 0.1 * s.ln() + 1.0 };
        let attn_factor = if ext != 0.0 {
            mscale(1.0 / freq_scale) / (1.0 + 0.1 * (1.0 / freq_scale).ln())
        } else {
            1.0
        };
        let corr = |b: f32| -> [f32; 2] {
            let d = |rot: f32| {
                head_dim as f32 * (n_orig / (rot * 2.0 * std::f32::consts::PI)).ln()
                    / (2.0 * b.ln())
            };
            // ggml rounds the range outward (its rope "truncate" flag is on by default)
            [
                d(beta_fast).floor().max(0.0),
                d(beta_slow).ceil().min(head_dim as f32 - 1.0),
            ]
        };
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("magi-llm-{i}"))
            .build()
            .map_err(|e| e.to_string())?;
        let output_norm = vecf("output_norm.weight")?;
        if output_norm.len() != n_embd {
            return Err("unexpected output norm".into());
        }
        Ok(Model {
            n_embd,
            n_head,
            head_dim,
            n_ff,
            n_vocab,
            eps,
            embd,
            output,
            output_norm,
            layers,
            rope_full: Rope {
                base,
                freq_scale,
                ext_factor: ext,
                attn_factor,
                corr: corr(base),
            },
            rope_swa: Rope {
                base: base_swa,
                freq_scale: 1.0,
                ext_factor: ext,
                attn_factor,
                corr: corr(base_swa),
            },
            n_swa,
            pool,
            lora: None,
            g,
        })
    }

    pub fn new_cache(&self, cap: usize) -> Cache {
        let n = self.layers.len();
        Cache {
            k: vec![vec![0.0; cap * self.head_dim]; n],
            v: vec![vec![0.0; cap * self.head_dim]; n],
            len: 0,
            cap,
        }
    }

    pub fn set_lora(&mut self, l: Option<Lora>) {
        self.lora = l;
    }

    fn rms(&self, x: &mut [f32], w: &[f32]) {
        let ss: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum();
        let scale = 1.0 / ((ss / x.len() as f64) as f32 + self.eps).sqrt();
        for (v, w) in x.iter_mut().zip(w) {
            *v = *v * scale * w;
        }
    }

    /// out (t x m.n) = m * x (t x m.k), plus the LoRA delta when one is loaded.
    fn matmul(&self, m: &Mat, x: &[f32], t: usize) -> Vec<f32> {
        let qs: Vec<Q8Row> = (0..t)
            .map(|i| quant::quantize_q8k(&x[i * m.k..(i + 1) * m.k]))
            .collect();
        let mut out = vec![0f32; t * m.n];
        let w = &self.g_bytes()[m.off..m.off + m.nbytes];
        // Rows split into chunks; each chunk writes its own rows of every token's output.
        // A few tasks per thread: enough to balance, few enough to keep scheduling cheap.
        let chunk = m.n.div_ceil(self.pool.current_num_threads() * 4).max(16);
        let nchunks = m.n.div_ceil(chunk);
        let dst = quant::Out::new(&mut out, m.n);
        self.pool.install(|| {
            (0..nchunks).into_par_iter().for_each(|c| {
                let r0 = c * chunk;
                let n = chunk.min(m.n - r0);
                // SAFETY: `out` is only written here until the pool returns, and
                // chunks write disjoint rows r0..r0+n.
                unsafe { quant::rows(w, m.dtype, m.k, r0, n, &qs, dst) };
            })
        });
        if let Some(l) = self.lora.as_ref().and_then(|l| l.pairs.get(&m.name)) {
            for ti in 0..t {
                let xi = &x[ti * m.k..(ti + 1) * m.k];
                let ax: Vec<f32> = (0..l.r)
                    .map(|j| {
                        l.a[j * m.k..(j + 1) * m.k]
                            .iter()
                            .zip(xi)
                            .map(|(a, b)| a * b)
                            .sum::<f32>()
                    })
                    .collect();
                let o = &mut out[ti * m.n..(ti + 1) * m.n];
                for (i, oi) in o.iter_mut().enumerate() {
                    let d: f32 = l.b[i * l.r..(i + 1) * l.r]
                        .iter()
                        .zip(&ax)
                        .map(|(a, b)| a * b)
                        .sum();
                    *oi += l.scale * d;
                }
            }
        }
        out
    }

    fn g_bytes(&self) -> &[u8] {
        self.g.raw()
    }

    fn rope(&self, r: &Rope, x: &mut [f32], pos: usize) {
        let nd = self.head_dim;
        let half = nd / 2;
        let theta_scale = r.base.powf(-2.0 / nd as f32);
        let mut theta = pos as f32;
        for i in 0..half {
            let i0 = 2 * i;
            let interp = r.freq_scale * theta;
            let (mut th, mut ms) = (interp, r.attn_factor);
            if r.ext_factor != 0.0 {
                let y = (i0 as f32 / 2.0 - r.corr[0]) / (r.corr[1] - r.corr[0]).max(0.001);
                let ramp = (1.0 - y.clamp(0.0, 1.0)) * r.ext_factor;
                th = interp * (1.0 - ramp) + theta * ramp;
                ms *= 1.0 + 0.1 * (1.0 / r.freq_scale).ln();
            }
            let (c, s) = (th.cos() * ms, th.sin() * ms);
            let (a, b) = (x[i], x[i + half]);
            x[i] = a * c - b * s;
            x[i + half] = a * s + b * c;
            theta *= theta_scale;
        }
    }

    /// Runs `tokens` at positions cache.len.. and returns the logits of the last one.
    pub fn forward(&self, tokens: &[i32], cache: &mut Cache) -> Result<Vec<f32>, String> {
        let t = tokens.len();
        if t == 0 || cache.len + t > cache.cap {
            return Err("context full".into());
        }
        let (e, hd, nh) = (self.n_embd, self.head_dim, self.n_head);
        let mut x = vec![0f32; t * e];
        let ew = &self.g_bytes()[self.embd.off..self.embd.off + self.embd.nbytes];
        for (i, &tok) in tokens.iter().enumerate() {
            if tok < 0 || tok as usize >= self.n_vocab {
                return Err("token out of range".into());
            }
            quant::dequant_row(
                ew,
                self.embd.dtype,
                e,
                tok as usize,
                &mut x[i * e..(i + 1) * e],
            );
        }
        let p0 = cache.len;
        for (li, l) in self.layers.iter().enumerate() {
            let mut h = x.clone();
            for i in 0..t {
                self.rms(&mut h[i * e..(i + 1) * e], &l.attn_norm);
            }
            let qkv = self.matmul(&l.qkv, &h, t);
            let w = l.qkv.n; // nh*hd + 2*hd
            let rope = if l.swa {
                &self.rope_swa
            } else {
                &self.rope_full
            };
            let mut q = vec![0f32; t * nh * hd];
            for i in 0..t {
                let row = &qkv[i * w..(i + 1) * w];
                for hh in 0..nh {
                    let qh = &mut q[(i * nh + hh) * hd..(i * nh + hh + 1) * hd];
                    qh.copy_from_slice(&row[hh * hd..(hh + 1) * hd]);
                    self.rms(qh, &l.q_norm);
                    self.rope(rope, qh, p0 + i);
                    // flash attention converts queries to f16 like the cache
                    for v in qh.iter_mut() {
                        *v = quant::round_f16(*v);
                    }
                }
                let mut k = row[nh * hd..nh * hd + hd].to_vec();
                self.rms(&mut k, &l.k_norm);
                self.rope(rope, &mut k, p0 + i);
                let pos = p0 + i;
                for d in 0..hd {
                    cache.k[li][pos * hd + d] = quant::round_f16(k[d]);
                    cache.v[li][pos * hd + d] = quant::round_f16(row[nh * hd + hd + d]);
                }
            }
            // attention, one task per (token, head)
            let scale = 1.0 / (hd as f32).sqrt();
            let (kc, vc) = (&cache.k[li], &cache.v[li]);
            let n_swa = if l.swa { self.n_swa } else { 0 };
            let mut att = vec![0f32; t * nh * hd];
            self.pool.install(|| {
                att.par_chunks_mut(hd).enumerate().for_each(|(idx, o)| {
                    let (i, hh) = (idx / nh, idx % nh);
                    let pos = p0 + i;
                    let qh = &q[(i * nh + hh) * hd..(i * nh + hh + 1) * hd];
                    let start = if n_swa > 0 && pos + 1 > n_swa {
                        pos + 1 - n_swa
                    } else {
                        0
                    };
                    let mut sc: Vec<f32> = (start..=pos)
                        .map(|p| {
                            kc[p * hd..(p + 1) * hd]
                                .iter()
                                .zip(qh)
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
                    o.iter_mut().for_each(|v| *v = 0.0);
                    for (j, p) in (start..=pos).enumerate() {
                        let wgt = sc[j] / sum;
                        for (ov, vv) in o.iter_mut().zip(&vc[p * hd..(p + 1) * hd]) {
                            *ov += wgt * vv;
                        }
                    }
                })
            });
            let mut o = self.matmul(&l.wo, &att, t);
            for i in 0..t {
                self.rms(&mut o[i * e..(i + 1) * e], &l.post_attn_norm);
            }
            for (xv, ov) in x.iter_mut().zip(&o) {
                *xv += ov;
            }
            let mut h = x.clone();
            for i in 0..t {
                self.rms(&mut h[i * e..(i + 1) * e], &l.ffn_norm);
            }
            let up = self.matmul(&l.up, &h, t);
            let f = self.n_ff;
            let mut act = vec![0f32; t * f];
            let swiglu = |(a, u): (&mut [f32], &[f32])| {
                for j in 0..f {
                    let g = u[j];
                    a[j] = g / (1.0 + (-g).exp()) * u[f + j];
                }
            };
            if t > 1 {
                self.pool.install(|| {
                    act.par_chunks_mut(f)
                        .zip(up.par_chunks(2 * f))
                        .for_each(swiglu)
                });
            } else {
                swiglu((&mut act[..], &up[..]));
            }
            let mut d = self.matmul(&l.down, &act, t);
            for i in 0..t {
                self.rms(&mut d[i * e..(i + 1) * e], &l.post_ffn_norm);
            }
            for (xv, dv) in x.iter_mut().zip(&d) {
                *xv += dv;
            }
        }
        cache.len += t;
        let mut last = x[(t - 1) * e..t * e].to_vec();
        self.rms(&mut last, &self.output_norm);
        Ok(self.matmul(&self.output, &last, 1))
    }

    /// Loads a GGUF LoRA adapter made for this model.
    pub fn load_lora(&self, path: &std::path::Path) -> Result<Lora, String> {
        let g = Gguf::open(path)?;
        if g.s("general.type") != Some("adapter") || g.s("adapter.type") != Some("lora") {
            return Err("not a LoRA adapter".into());
        }
        let alpha = g.f("adapter.lora.alpha").unwrap_or(0.0) as f32;
        let mut pairs = std::collections::HashMap::new();
        for (name, ta) in &g.tensors {
            let Some(base) = name.strip_suffix(".lora_a") else {
                continue;
            };
            let tb = g
                .tensors
                .get(&format!("{base}.lora_b"))
                .ok_or(format!("{base}: lora_b missing"))?;
            let m = self
                .find_mat(base)
                .ok_or(format!("{base}: no such weight"))?;
            // ggml dims: a = [k, r], b = [r, n]
            if ta.dims.len() != 2
                || tb.dims.len() != 2
                || ta.dims[0] != m.k
                || tb.dims[1] != m.n
                || ta.dims[1] != tb.dims[0]
            {
                return Err(format!("{base}: LoRA shape does not match"));
            }
            let r = ta.dims[1];
            // A type this reader cannot decode would silently read as zeros: refused.
            let readable = |t: &TensorInfo, row: usize| {
                t.nbytes > 0
                    && t.dtype
                        .block()
                        .is_some_and(|(be, _)| row.is_multiple_of(be))
            };
            if r == 0 || !readable(ta, m.k) || !readable(tb, r) {
                return Err(format!("{base}: LoRA tensor type not supported"));
            }
            let mut a = vec![0f32; r * m.k];
            for j in 0..r {
                quant::dequant_row(g.data(ta), ta.dtype, m.k, j, &mut a[j * m.k..(j + 1) * m.k]);
            }
            let mut b = vec![0f32; m.n * r];
            for i in 0..m.n {
                quant::dequant_row(g.data(tb), tb.dtype, r, i, &mut b[i * r..(i + 1) * r]);
            }
            let scale = if alpha != 0.0 { alpha / r as f32 } else { 1.0 };
            pairs.insert(base.to_string(), LoraPair { a, b, r, scale });
        }
        if pairs.is_empty() {
            return Err("LoRA has no tensors".into());
        }
        Ok(Lora { pairs })
    }

    fn find_mat(&self, name: &str) -> Option<&Mat> {
        if self.output.name == name {
            return Some(&self.output);
        }
        self.layers
            .iter()
            .flat_map(|l| [&l.qkv, &l.wo, &l.up, &l.down])
            .find(|m| m.name == name)
    }
}
