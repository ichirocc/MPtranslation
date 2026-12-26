//! CAM++ (3D-Speaker, iic/speech_campplus_sv_zh_en_16k-common_advanced, Apache-2.0): how a voice
//! sounds, as 192 numbers. A small 2-D network over the features, then three blocks of layers that
//! see further and further in time, each layer weighing its output by what the whole sound and its
//! second are like. Weights in f32, from the file sherpa-onnx publishes.
//!
//! One call is one thread's work: the caller looks at many pieces of a recording side by side.

use super::onnx::Model;
use super::ops;
use crate::kaldi::N_MELS;

type R<T> = Result<T, String>;

/// channels of the 2-D part
const HEAD: usize = 32;
/// layers and dilation of the three blocks
const BLOCKS: [(usize, usize); 3] = [(12, 1), (24, 2), (16, 2)];
/// frames (of 20 ms) a layer's near context is averaged over
const NEAR: usize = 100;
/// numbers of a voice
pub const SIZE: usize = 192;

/// Rows of channels, every row one value a frame.
struct Rows {
    x: Vec<f32>,
    frames: usize,
}

impl Rows {
    fn channels(&self) -> usize {
        self.x.len() / self.frames
    }
}

/// A convolution over time: weights [out][in * width].
struct Conv {
    w: Vec<f32>,
    bias: Vec<f32>,
    cin: usize,
    cout: usize,
    width: usize,
    dilation: usize,
    stride: usize,
}

impl Conv {
    fn load(m: &Model, name: &str) -> R<Conv> {
        let n = m.node(name)?;
        let w = n.inputs.get(1).ok_or("a convolution without weights")?;
        let dims = m.tensor(w)?.dims.clone();
        let [cout, cin, rest @ ..] = dims.as_slice() else {
            return Err(format!("{name}: weights {dims:?}"));
        };
        let size = |d: &i64| (*d).max(0) as usize;
        Ok(Conv {
            w: m.f32s(w)?,
            bias: match n.inputs.get(2) {
                Some(b) => m.f32s(b)?,
                None => vec![0.0; size(cout)],
            },
            cin: size(cin),
            cout: size(cout),
            width: rest.last().map_or(1, size),
            dilation: n.ints("dilations").last().map_or(1, size),
            stride: n.ints("strides").first().map_or(1, size),
        })
    }

    /// `x` with as many zeros on both sides as keep its length (over the stride).
    fn run(&self, x: &Rows) -> Rows {
        let frames = x.frames.div_ceil(self.stride);
        let moved;
        let input = if self.width == 1 && self.stride == 1 {
            &x.x
        } else {
            let mut m = vec![0f32; self.cin * self.width * frames];
            let pad = self.width / 2 * self.dilation;
            for (i, row) in m.chunks_exact_mut(frames).enumerate() {
                let from = &x.x[i / self.width * x.frames..][..x.frames];
                let ahead = i % self.width * self.dilation;
                for (t, v) in row.iter_mut().enumerate() {
                    let at = (t * self.stride + ahead).checked_sub(pad);
                    *v = at.and_then(|a| from.get(a)).copied().unwrap_or(0.0);
                }
            }
            moved = m;
            &moved
        };
        let mut out: Vec<f32> = vec![0.0; self.cout * frames];
        for (row, b) in out.chunks_exact_mut(frames).zip(&self.bias) {
            row.fill(*b);
        }
        let k = self.cin * self.width;
        ops::gemm(
            self.cout, frames, k, &self.w, k, input, frames, &mut out, frames, true,
        );
        Rows { x: out, frames }
    }
}

/// A 3 x 3 or 1 x 1 convolution of the 2-D part: [channels][bands][frames], `stride` over the bands.
struct Conv2 {
    w: Vec<f32>,
    bias: Vec<f32>,
    cin: usize,
    width: usize,
    stride: usize,
}

impl Conv2 {
    fn load(m: &Model, name: &str) -> R<Conv2> {
        let c = Conv::load(m, name)?;
        if c.cout != HEAD || c.w.len() != HEAD * c.cin * c.width * c.width {
            return Err(format!("{name}: unexpected size"));
        }
        Ok(Conv2 {
            w: c.w,
            bias: c.bias,
            cin: c.cin,
            width: c.width,
            stride: c.stride,
        })
    }

    fn run(&self, x: &[f32], frames: usize) -> Vec<f32> {
        let bands = x.len() / self.cin / frames;
        let (n, pad) = (bands.div_ceil(self.stride), self.width / 2);
        let k = self.cin * self.width * self.width;
        let mut out = vec![0f32; HEAD * n * frames];
        for (row, b) in out.chunks_exact_mut(n * frames).zip(&self.bias) {
            row.fill(*b);
        }
        // the inputs of one output band, moved by one frame for each column of the kernel
        let mut near = vec![0f32; k * frames];
        for band in 0..n {
            for (i, row) in near.chunks_exact_mut(frames).enumerate() {
                let (rest, dt) = (i / self.width, i % self.width);
                let (c, df) = (rest / self.width, rest % self.width);
                row.fill(0.0);
                let Some(b) = (band * self.stride + df)
                    .checked_sub(pad)
                    .filter(|&b| b < bands)
                else {
                    continue;
                };
                let from = &x[(c * bands + b) * frames..][..frames];
                let (to, at) = (pad.saturating_sub(dt), dt.saturating_sub(pad));
                let len = frames - to - at;
                row[to..to + len].copy_from_slice(&from[at..at + len]);
            }
            let c = &mut out[band * frames..];
            ops::gemm(
                HEAD,
                frames,
                k,
                &self.w,
                k,
                &near,
                frames,
                c,
                n * frames,
                true,
            );
        }
        out
    }
}

fn relu(x: &mut [f32]) {
    for v in x {
        *v = v.max(0.0);
    }
}

/// Batch normalisation with what was learnt: a factor and an offset a channel.
struct Norm(Vec<(f32, f32)>);

impl Norm {
    fn load(m: &Model, name: &str) -> R<Norm> {
        let n = m.node(name)?;
        let [_, w, b, mean, var, ..] = n.inputs.as_slice() else {
            return Err(format!("{name}: inputs"));
        };
        let (w, b, mean, var) = (m.f32s(w)?, m.f32s(b)?, m.f32s(mean)?, m.f32s(var)?);
        let eps = n.attr("epsilon").map_or(1e-5, |a| a.f);
        let scale = w.iter().zip(&var).map(|(w, v)| w / (v + eps).sqrt());
        let one = |(s, (b, m)): (f32, (&f32, &f32))| (s, b - m * s);
        Ok(Norm(scale.zip(b.iter().zip(&mean)).map(one).collect()))
    }

    fn run(&self, x: &[f32], each: usize) -> Vec<f32> {
        let rows = x.chunks_exact(each).zip(&self.0);
        rows.flat_map(|(r, &(s, o))| r.iter().map(move |v| v * s + o))
            .collect()
    }
}

/// A residual unit of the 2-D part.
struct Unit {
    a: Conv2,
    b: Conv2,
    shortcut: Option<Conv2>,
}

/// One layer of a block; its output is put behind its input.
struct Layer {
    norm: Norm,
    narrow: Conv,
    local: Conv,
    squeeze: Conv,
    weigh: Conv,
}

impl Layer {
    fn load(m: &Model, base: &str) -> R<Layer> {
        let conv = |n: &str| Conv::load(m, &format!("{base}/{n}/Conv"));
        Ok(Layer {
            norm: Norm::load(
                m,
                &format!("{base}/nonlinear1/batchnorm/BatchNormalization"),
            )?,
            narrow: conv("linear1")?,
            local: conv("cam_layer/linear_local")?,
            squeeze: conv("cam_layer/linear1")?,
            weigh: conv("cam_layer/linear2")?,
        })
    }

    fn run(&self, x: &Rows) -> Rows {
        let t = x.frames;
        let mut h = Rows {
            x: self.norm.run(&x.x, t),
            frames: t,
        };
        relu(&mut h.x);
        let mut h = self.narrow.run(&h);
        relu(&mut h.x);
        // what the whole sound is like, and what each stretch of NEAR frames is: a column a stretch
        let parts = t.div_ceil(NEAR);
        let mean = |r: &[f32]| r.iter().sum::<f32>() / r.len() as f32;
        let context = h.x.chunks_exact(t).flat_map(|row| {
            let all = mean(row);
            row.chunks(NEAR).map(move |p| all + mean(p))
        });
        let context = Rows {
            x: context.collect(),
            frames: parts,
        };
        let mut s = self.squeeze.run(&context);
        relu(&mut s.x);
        let mut s = self.weigh.run(&s);
        ops::sigmoid_slice(&mut s.x);
        let mut out = self.local.run(&h);
        for (row, w) in out.x.chunks_exact_mut(t).zip(s.x.chunks_exact(parts)) {
            for (part, &w) in row.chunks_mut(NEAR).zip(w) {
                ops::scale(part, w);
            }
        }
        out
    }
}

pub struct CamPlus {
    first: Conv2,
    units: Vec<Unit>,
    last: Conv2,
    tdnn: Conv,
    /// the layers of each block, and what narrows the block's output
    blocks: Vec<(Vec<Layer>, Norm, Conv)>,
    dense: Conv,
    norm: Norm,
}

impl CamPlus {
    pub fn load(path: &str) -> R<CamPlus> {
        let m = &Model::open(path)?;
        let conv2 = |n: &str| Conv2::load(m, &format!("/head/{n}/Conv"));
        let unit = |layer: usize, i: usize| -> R<Unit> {
            let base = format!("layer{layer}/layer{layer}.{i}");
            let shortcut = format!("{base}/shortcut/shortcut.0");
            Ok(Unit {
                a: conv2(&format!("{base}/conv1"))?,
                b: conv2(&format!("{base}/conv2"))?,
                shortcut: (i == 0).then(|| conv2(&shortcut)).transpose()?,
            })
        };
        let block = |(b, (n, dilation)): (usize, (usize, usize))| {
            let b = b + 1;
            let layers = (1..=n)
                .map(|i| Layer::load(m, &format!("/xvector/block{b}/tdnnd{i}")))
                .collect::<R<Vec<Layer>>>()?;
            if layers.iter().any(|l| l.local.dilation != dilation) {
                return Err("not the CAM++ this code was written for".to_string());
            }
            let base = format!("/xvector/transit{b}");
            let norm = Norm::load(m, &format!("{base}/nonlinear/batchnorm/BatchNormalization"))?;
            Ok((layers, norm, Conv::load(m, &format!("{base}/linear/Conv"))?))
        };
        let net = CamPlus {
            first: conv2("conv1")?,
            units: vec![unit(1, 0)?, unit(1, 1)?, unit(2, 0)?, unit(2, 1)?],
            last: conv2("conv2")?,
            tdnn: Conv::load(m, "/xvector/tdnn/linear/Conv")?,
            blocks: BLOCKS
                .into_iter()
                .enumerate()
                .map(block)
                .collect::<R<_>>()?,
            dense: Conv::load(m, "/xvector/dense/linear/Conv")?,
            norm: Norm::load(m, "/xvector/dense/nonlinear/batchnorm/BatchNormalization")?,
        };
        if net.dense.cout != SIZE {
            return Err("not the CAM++ this code was written for".into());
        }
        Ok(net)
    }

    /// The voice in features [frames][80], each band without its mean.
    pub fn run(&self, feats: &[f32]) -> Vec<f32> {
        let frames = feats.len() / N_MELS;
        if frames < 4 {
            return vec![0.0; SIZE]; // no spread over time
        }
        let mut x = vec![0f32; feats.len()];
        for (b, row) in x.chunks_exact_mut(frames).enumerate() {
            for (v, f) in row.iter_mut().zip(feats.chunks_exact(N_MELS)) {
                *v = f[b];
            }
        }
        x = self.first.run(&x, frames);
        relu(&mut x);
        for u in &self.units {
            let mut y = u.a.run(&x, frames);
            relu(&mut y);
            y = u.b.run(&y, frames);
            let short = u.shortcut.as_ref().map(|s| s.run(&x, frames));
            ops::add_into(&mut y, short.as_ref().unwrap_or(&x));
            relu(&mut y);
            x = y;
        }
        x = self.last.run(&x, frames);
        relu(&mut x);
        let mut h = self.tdnn.run(&Rows { x, frames });
        relu(&mut h.x);
        for (layers, norm, narrow) in &self.blocks {
            for l in layers {
                let more = l.run(&h);
                h.x.extend(more.x);
            }
            h.x = norm.run(&h.x, h.frames);
            relu(&mut h.x);
            h = narrow.run(&h);
        }
        relu(&mut h.x);
        // the mean and the spread of every channel over time
        let (t, n) = (h.frames as f32, h.channels());
        let mut stats = vec![0f32; 2 * n];
        for (c, row) in h.x.chunks_exact(h.frames).enumerate() {
            let mean = row.iter().sum::<f32>() / t;
            let square = row.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>();
            stats[c] = mean;
            stats[n + c] = (square / (t - 1.0)).sqrt();
        }
        let out = self.dense.run(&Rows {
            x: stats,
            frames: 1,
        });
        self.norm.run(&out.x, 1)
    }
}
