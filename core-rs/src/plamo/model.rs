//! The PLaMo 3 network (llama.cpp's plamo3 graph) on the CPU: RMSNorm
//! sandwich blocks, one shared key/value head, YaRN RoPE (NeoX layout) on the
//! full-attention layers, SwiGLU. Matrix products run in parallel over output
//! rows on the model's thread team; attention runs in parallel over
//! (token, head). Splitting work over threads never changes a result.
use super::attn::KvLayer;
use super::gguf::{DType, Gguf, TensorInfo};
use super::lora::LoraPair;
use super::quant::{self, Q8Row};
use crate::team::{Parts, Team};
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    /// Attention scores of the head being computed on this thread.
    static SCORES: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// Rows of the vocabulary projection kept for one output language.
pub struct HeadSubset {
    ids: Vec<u32>,
    w: Vec<u8>,
    mat: Mat,
}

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

/// Column blocks of the gated activation per token (tasks for the team).
const ACT_SPLIT: usize = 4;

/// A LoRA pair for one weight: y += scale * B (A x).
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
    team: Team,
    lora: Option<Lora>,
    /// The vocabulary projection limited to these rows (`set_head`); None: all.
    head: Option<Arc<HeadSubset>>,
}

struct Rope {
    base: f32,
    freq_scale: f32,
    ext_factor: f32,
    attn_factor: f32,
    corr: [f32; 2],
}

/// Buffers of a forward pass, kept between passes (a long prompt needs some
/// megabytes; allocating them anew each time costs page faults).
#[derive(Default)]
pub struct Scratch {
    x: Vec<f32>,
    h: Vec<f32>,
    qkv: Vec<f32>,
    q: Vec<f32>,
    kn: Vec<f32>,
    att: Vec<f32>,
    o: Vec<f32>,
    up: Vec<f32>,
    act: Vec<f32>,
    d: Vec<f32>,
    cs_full: Vec<f32>,
    cs_swa: Vec<f32>,
    last: Vec<f32>,
    qs: Vec<Q8Row>,
}

/// Key/value cache, one per layer (f16, as llama.cpp's cache stores them).
pub struct Cache {
    kv: Vec<KvLayer>,
    pub len: usize,
    cap: usize,
}

impl Cache {
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Positions still free.
    pub fn free(&self) -> usize {
        self.cap - self.len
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
        let team = Team::new(threads.max(1), "magi-llm").map_err(|e| e.to_string())?;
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
            team,
            lora: None,
            head: None,
            g,
        })
    }

    pub fn new_cache(&self, cap: usize) -> Cache {
        Cache {
            kv: (0..self.layers.len())
                .map(|_| KvLayer::new(cap, self.head_dim))
                .collect(),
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
    /// `qs` holds the quantized activations (reused buffers).
    fn matmul(&self, m: &Mat, x: &[f32], t: usize, qs: &mut Vec<Q8Row>, out: &mut Vec<f32>) {
        let w = &self.g_bytes()[m.off..m.off + m.nbytes];
        self.matmul_w(m, w, x, t, qs, out)
    }

    /// `matmul` with the weights of `m` read from `w`.
    fn matmul_w(
        &self,
        m: &Mat,
        w: &[u8],
        x: &[f32],
        t: usize,
        qs: &mut Vec<Q8Row>,
        out: &mut Vec<f32>,
    ) {
        if qs.len() < t {
            qs.resize_with(t, Q8Row::default);
        }
        let qs = &mut qs[..t];
        // The LoRA delta rides along in the same tasks (no extra hand-outs):
        // its A x next to the quantizing, its B rows right after each chunk of
        // rows. Same sums in the same order as a separate pass.
        let lora = self.lora.as_ref().and_then(|l| l.pairs.get(&m.name));
        let (rank, parts) = lora.map_or((0, 0), |l| (l.rank(), l.parts()));
        let mut ax = vec![0f32; t * rank];
        let axp = Parts::new(&mut ax);
        let per = 1 + parts;
        let parts_q = Parts::new(qs);
        self.team.for_chunks(t * per, &|idx| {
            let (i, g) = (idx / per, idx % per);
            let xi = &x[i * m.k..(i + 1) * m.k];
            match (g, lora) {
                (0, _) => {
                    // SAFETY: chunk (i, 0) writes row i only.
                    let slot = unsafe { parts_q.range(i, 1) };
                    quant::quantize_q8k_into(xi, &mut slot[0]);
                }
                (g, Some(l)) => {
                    let j0 = (g - 1) * LoraPair::LANES;
                    let len = LoraPair::LANES.min(rank - j0);
                    // SAFETY: chunk (i, g) writes ranks j0..j0+len of token i only.
                    let dst = unsafe { axp.range(i * rank + j0, len) };
                    l.down_part(xi, g - 1, dst);
                }
                _ => {}
            }
        });
        let qs = &*qs;
        let ax = &ax;
        out.clear();
        out.resize(t * m.n, 0.0);
        // Rows split into chunks; each chunk writes its own rows of every token's output.
        // A few chunks per thread: enough to balance, few enough to keep handing out cheap.
        let chunk = m.n.div_ceil(self.team.threads() * 4).max(16);
        let nchunks = m.n.div_ceil(chunk);
        let dst = quant::Out::new(out, m.n);
        self.team.for_chunks(nchunks, &|c| {
            let r0 = c * chunk;
            let n = chunk.min(m.n - r0);
            // SAFETY: `out` is only written here until the team returns, and
            // chunks write disjoint rows r0..r0+n.
            unsafe { quant::rows(w, m.dtype, m.k, r0, n, qs, dst) };
            if let Some(l) = lora {
                for ti in 0..t {
                    // SAFETY: as above, rows r0..r0+n of token ti belong to this chunk.
                    let o = unsafe { dst.span(ti, r0, n) };
                    l.up_rows(&ax[ti * rank..(ti + 1) * rank], r0, o);
                }
            }
        });
    }

    fn g_bytes(&self) -> &[u8] {
        self.g.raw()
    }

    /// Cosines then sines of the rotation at `pos` (the same for every head).
    fn rope_table(&self, r: &Rope, pos: usize, cs: &mut [f32]) {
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
            cs[i] = th.cos() * ms;
            cs[half + i] = th.sin() * ms;
            theta *= theta_scale;
        }
    }

    /// Runs `tokens` at positions cache.len.. and puts the logits of the last one
    /// in `logits`. Each token's numbers depend only on the tokens before it,
    /// never on how the tokens are split into calls (so a cached prefix can be kept).
    pub fn forward(
        &self,
        tokens: &[i32],
        cache: &mut Cache,
        sc: &mut Scratch,
        logits: &mut Vec<f32>,
    ) -> Result<(), String> {
        self.forward_rows(tokens, cache, sc, logits, 1)
    }

    /// As `forward`, with the logits of the last `rows` tokens (`[rows][n_vocab]`,
    /// in token order; at most all of them, none for 0: only the cache is
    /// filled). Each row is the one a call with that token last would give,
    /// bit for bit: every step works on one token's numbers alone (the matrix
    /// products share only the weights).
    pub fn forward_rows(
        &self,
        tokens: &[i32],
        cache: &mut Cache,
        sc: &mut Scratch,
        logits: &mut Vec<f32>,
        rows: usize,
    ) -> Result<(), String> {
        self.forward_until(tokens, cache, sc, logits, rows, &|| false)
            .map(|_| ())
    }

    /// As `forward_rows`, asking `stop` before each layer: Ok(false) when it
    /// stopped. The cache then holds what it held before the call: the
    /// keys/values already written past its length are written again by the
    /// next pass before anything reads them.
    pub fn forward_until(
        &self,
        tokens: &[i32],
        cache: &mut Cache,
        sc: &mut Scratch,
        logits: &mut Vec<f32>,
        rows: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let t = tokens.len();
        if rows > t {
            return Err("logit rows out of range".into());
        }
        if t == 0 || cache.len + t > cache.cap {
            return Err("context full".into());
        }
        if tokens
            .iter()
            .any(|&tok| tok < 0 || tok as usize >= self.n_vocab)
        {
            return Err("token out of range".into());
        }
        let done = self.forward_checked(tokens, cache, sc, logits, rows, stop);
        if !done {
            logits.clear();
        }
        Ok(done)
    }

    fn forward_checked(
        &self,
        tokens: &[i32],
        cache: &mut Cache,
        sc: &mut Scratch,
        logits: &mut Vec<f32>,
        rows: usize,
        stop: &dyn Fn() -> bool,
    ) -> bool {
        let t = tokens.len();
        let (e, hd, nh) = (self.n_embd, self.head_dim, self.n_head);
        let Scratch {
            x,
            h,
            qkv,
            q,
            kn,
            att,
            o,
            up,
            act,
            d,
            cs_full,
            cs_swa,
            last,
            qs,
        } = sc;
        // every element of these is written before it is read
        let fit = |v: &mut Vec<f32>, n: usize| {
            v.clear();
            v.resize(n, 0.0);
        };
        fit(x, t * e);
        let ew = &self.g_bytes()[self.embd.off..self.embd.off + self.embd.nbytes];
        for (i, &tok) in tokens.iter().enumerate() {
            quant::dequant_row(
                ew,
                self.embd.dtype,
                e,
                tok as usize,
                &mut x[i * e..(i + 1) * e],
            );
        }
        let p0 = cache.len;
        // rotations per position, for both kinds of layer
        for (cs, r) in [
            (&mut *cs_full, &self.rope_full),
            (&mut *cs_swa, &self.rope_swa),
        ] {
            fit(cs, t * hd);
            for (i, c) in cs.chunks_mut(hd).enumerate() {
                self.rope_table(r, p0 + i, c);
            }
        }
        let rotate = |v: &mut [f32], cs: &[f32]| {
            let half = hd / 2;
            for i in 0..half {
                let (c, s) = (cs[i], cs[half + i]);
                let (a, b) = (v[i], v[i + half]);
                v[i] = a * c - b * s;
                v[i + half] = a * s + b * c;
            }
        };
        let scale = 1.0 / (hd as f32).sqrt();
        fit(q, t * nh * hd);
        fit(kn, t * hd);
        fit(att, t * nh * hd);
        fit(act, t * self.n_ff);
        for (li, l) in self.layers.iter().enumerate() {
            if stop() {
                return false;
            }
            h.clear();
            h.extend_from_slice(x);
            for i in 0..t {
                self.rms(&mut h[i * e..(i + 1) * e], &l.attn_norm);
            }
            self.matmul(&l.qkv, h, t, qs, qkv);
            let qkv = &*qkv;
            let w = l.qkv.n; // nh*hd + 2*hd
            let cs_all: &[f32] = if l.swa { cs_swa } else { cs_full };
            // queries and the key of each token: norm, rotation, f16 rounding;
            // one task per (token, head) and per token's key (a generated token
            // alone still has 17 of them)
            let (qp, kp) = (Parts::new(q), Parts::new(kn));
            self.team.for_chunks(t * (nh + 1), &|idx| {
                let (i, hh) = (idx / (nh + 1), idx % (nh + 1));
                let row = &qkv[i * w..(i + 1) * w];
                let cs = &cs_all[i * hd..(i + 1) * hd];
                if hh < nh {
                    // SAFETY: task (i, hh) owns query head hh of token i.
                    let qh = unsafe { qp.range((i * nh + hh) * hd, hd) };
                    qh.copy_from_slice(&row[hh * hd..(hh + 1) * hd]);
                    self.rms(qh, &l.q_norm);
                    rotate(qh, cs);
                    // flash attention converts queries to f16 like the cache
                    for v in qh.iter_mut() {
                        *v = quant::round_f16(*v);
                    }
                } else {
                    // SAFETY: task (i, nh) owns the key of token i.
                    let ki = unsafe { kp.range(i * hd, hd) };
                    ki.copy_from_slice(&row[nh * hd..nh * hd + hd]);
                    self.rms(ki, &l.k_norm);
                    rotate(ki, cs);
                }
            });
            let kvl = &mut cache.kv[li];
            for i in 0..t {
                let row = &qkv[i * w..(i + 1) * w];
                kvl.store(
                    p0 + i,
                    &kn[i * hd..(i + 1) * hd],
                    &row[nh * hd + hd..nh * hd + 2 * hd],
                );
            }
            // attention, one task per (token, head)
            let kvl = &cache.kv[li];
            let n_swa = if l.swa { self.n_swa } else { 0 };
            let q = &*q;
            let ap = Parts::new(att);
            self.team.for_chunks(t * nh, &|idx| {
                let (i, hh) = (idx / nh, idx % nh);
                let pos = p0 + i;
                let start = if n_swa > 0 && pos + 1 > n_swa {
                    pos + 1 - n_swa
                } else {
                    0
                };
                let qh = &q[(i * nh + hh) * hd..(i * nh + hh + 1) * hd];
                // SAFETY: (token, head) idx owns output idx.
                let o = unsafe { ap.range(idx * hd, hd) };
                SCORES.with(|sc| kvl.head(qh, start, pos, scale, &mut sc.borrow_mut(), o));
            });
            self.matmul(&l.wo, att, t, qs, o);
            for i in 0..t {
                self.rms(&mut o[i * e..(i + 1) * e], &l.post_attn_norm);
            }
            for (xv, ov) in x.iter_mut().zip(o.iter()) {
                *xv += ov;
            }
            h.clear();
            h.extend_from_slice(x);
            for i in 0..t {
                self.rms(&mut h[i * e..(i + 1) * e], &l.ffn_norm);
            }
            self.matmul(&l.up, h, t, qs, up);
            let f = self.n_ff;
            let up = &*up;
            let actp = Parts::new(act);
            // gate x up in column blocks, so that a generated token alone is
            // shared out too
            let cb = f.div_ceil(ACT_SPLIT);
            self.team.for_chunks(t * ACT_SPLIT, &|idx| {
                let (i, c) = (idx / ACT_SPLIT, idx % ACT_SPLIT);
                let (j0, j1) = ((c * cb).min(f), ((c + 1) * cb).min(f));
                // SAFETY: task (i, c) owns columns j0..j1 of token i.
                let a = unsafe { actp.range(i * f + j0, j1 - j0) };
                let u = &up[i * 2 * f..(i + 1) * 2 * f];
                for (j, aj) in (j0..j1).zip(a.iter_mut()) {
                    let g = u[j];
                    *aj = g / (1.0 + (-g).exp()) * u[f + j];
                }
            });
            self.matmul(&l.down, act, t, qs, d);
            for i in 0..t {
                self.rms(&mut d[i * e..(i + 1) * e], &l.post_ffn_norm);
            }
            for (xv, dv) in x.iter_mut().zip(d.iter()) {
                *xv += dv;
            }
        }
        cache.len += t;
        if rows == 0 {
            logits.clear();
            return true;
        }
        last.clear();
        last.extend_from_slice(&x[(t - rows) * e..t * e]);
        for r in last.chunks_mut(e) {
            self.rms(r, &self.output_norm);
        }
        match &self.head {
            Some(hs) => {
                // the rows of the kept tokens, the others -inf (never chosen)
                self.matmul_w(&hs.mat, &hs.w, last, rows, qs, o);
                let (nv, nk) = (self.n_vocab, hs.ids.len());
                logits.clear();
                logits.resize(rows * nv, f32::NEG_INFINITY);
                for r in 0..rows {
                    for (j, &id) in hs.ids.iter().enumerate() {
                        logits[r * nv + id as usize] = o[r * nk + j];
                    }
                }
            }
            None => self.matmul(&self.output, last, rows, qs, logits),
        }
        true
    }

    /// The vocabulary projection's rows of `ids` (ascending token ids), copied
    /// out so that a pass reads only those.
    pub fn head_subset(&self, ids: Vec<u32>) -> HeadSubset {
        let m = &self.output;
        let row = m.nbytes / m.n;
        let src = &self.g_bytes()[m.off..m.off + m.nbytes];
        let mut w = Vec::with_capacity(ids.len() * row);
        for &i in &ids {
            w.extend_from_slice(&src[i as usize * row..(i as usize + 1) * row]);
        }
        let mat = Mat {
            dtype: m.dtype,
            k: m.k,
            n: ids.len(),
            off: 0,
            nbytes: w.len(),
            // no LoRA applies to it (they are keyed by the weight names)
            name: format!("{}#subset", m.name),
        };
        HeadSubset { ids, w, mat }
    }

    /// Rows of the limited vocabulary projection (None: the whole one).
    pub fn head_rows(&self) -> Option<usize> {
        self.head.as_ref().map(|h| h.ids.len())
    }

    /// Limits the vocabulary projection to a subset (None: the whole vocabulary).
    /// A LoRA on the projection itself keeps the whole vocabulary.
    pub fn set_head(&mut self, head: Option<Arc<HeadSubset>>) {
        let lora_on_output = self
            .lora
            .as_ref()
            .is_some_and(|l| l.pairs.contains_key(&self.output.name));
        self.head = head.filter(|_| !lora_on_output);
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
            pairs.insert(base.to_string(), LoraPair::new(&a, &b, r, m.k, m.n, scale));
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
