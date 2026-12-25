//! Pure-Rust inference of the speech models (Parakeet TDT, IndicConformer
//! and Whisper), with the int8 weights of their ONNX exports and the team's
//! threads.

pub mod campplus;
pub mod onnx;
pub mod ops;
pub mod parakeet;
pub mod qgemm;
pub mod whisper;
pub mod zip;
pub mod zipformer;

use crate::team::Parts;
use crate::team::Team;
use onnx::Model;
use qgemm::{Kernel, QWeight};

/// Returns true when the work in progress should stop (checked between layers and steps).
pub type Cancel<'a> = &'a (dyn Fn() -> bool + Sync);

/// The work was cancelled (or the model cannot run this input).
#[derive(Debug)]
pub struct Stop;

/// Weight and bias of a LayerNormalization (initializers BASE.weight, BASE.bias).
pub(crate) fn ln_params(m: &Model, base: &str) -> Result<(Vec<f32>, Vec<f32>), String> {
    Ok((
        m.f32s(&format!("{base}.weight"))?,
        m.f32s(&format!("{base}.bias"))?,
    ))
}

/// A MatMulInteger (K x N) or ConvInteger ([cout][cin][k..]) weight by node name.
pub(crate) fn load_q(
    m: &Model,
    team: &Team,
    kernel: Kernel,
    node: &str,
) -> Result<QWeight, String> {
    let s = m.qweight(node)?;
    let raw = m.raw(&s.name)?;
    let d: Vec<usize> = s.dims.iter().map(|&x| x.max(0) as usize).collect();
    let scale = s.scale.first().copied().unwrap_or(1.0);
    let w = match d.as_slice() {
        [k, n] => QWeight::from_kn(team, kernel, raw, *k, *n, s.signed, s.zp, scale, s.bias),
        [cout, rest @ ..] if !rest.is_empty() => {
            let k: usize = rest.iter().product();
            QWeight::from_nk(team, kernel, raw, k, *cout, s.signed, s.zp, scale, s.bias)
        }
        _ => return Err(format!("{node}: weight dims {:?}", s.dims)),
    };
    match s.scale.len() {
        1 => Ok(w),
        n if n == w.n => Ok(w.with_scales(&s.scale)),
        n => Err(format!("{node}: {n} scales for {} columns", w.n)),
    }
}

/// x += y over the team.
pub(crate) fn add_par(team: &Team, x: &mut [f32], y: &[f32]) {
    let n = x.len().min(y.len());
    let px = Parts::new(&mut x[..]);
    team.for_chunks(n.div_ceil(16384), &|c| {
        let (s, e) = (c * 16384, ((c + 1) * 16384).min(n));
        // SAFETY: chunk c owns [s, e)
        let xs = unsafe { px.range(s, e - s) };
        ops::add_into(xs, &y[s..e]);
    });
}

/// Developer aid: with MAGI_NN_TRACE=DIR set, writes `x` to DIR/NAME.f32
/// (little-endian f32), for comparing intermediate tensors with ONNX Runtime.
pub fn trace(name: &str, x: &[f32]) {
    static DIR: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if let Some(d) = DIR.get_or_init(|| std::env::var("MAGI_NN_TRACE").ok()) {
        let b: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
        let _ = std::fs::write(format!("{d}/{name}.f32"), b);
    }
}
