//! A trial of the PC's GPU for the speed check (速さの測定): the matrix product that reading a
//! sentence in (the prompt) and the first part of hearing are made of, once on the GPU (wgpu: DirectX
//! 12 on Windows, Vulkan elsewhere) and once on all CPU cores, with the same numbers. Nothing of the
//! app runs on the GPU yet; this only tells whether it would be faster on this PC.

use std::time::Instant;

/// rows (tokens of a prompt), inner and output size of one product: about one layer's projection
const M: usize = 64;
const K: usize = 2048;
const N: usize = 2048;
const RUNS: usize = 20;

const SHADER: &str = r#"
struct Dims { m: u32, n: u32, k: u32, pad: u32 }
@group(0) @binding(0) var<uniform> d: Dims;
@group(0) @binding(1) var<storage, read> a: array<f32>;
@group(0) @binding(2) var<storage, read> b: array<f32>;
@group(0) @binding(3) var<storage, read_write> c: array<f32>;
var<workgroup> ta: array<array<f32, 16>, 16>;
var<workgroup> tb: array<array<f32, 16>, 16>;
@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) g: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let row = g.y;
    let col = g.x;
    var s = 0.0;
    var t = 0u;
    loop {
        if (t >= d.k) { break; }
        let ak = t + l.x;
        let bk = t + l.y;
        ta[l.y][l.x] = select(0.0, a[row * d.k + ak], row < d.m && ak < d.k);
        tb[l.y][l.x] = select(0.0, b[bk * d.n + col], col < d.n && bk < d.k);
        workgroupBarrier();
        for (var i = 0u; i < 16u; i++) { s = fma(ta[l.y][i], tb[i][l.x], s); }
        workgroupBarrier();
        t += 16u;
    }
    if (row < d.m && col < d.n) { c[row * d.n + col] = s; }
}
"#;

/// numbers that look like activations and weights, the same on every run
fn numbers(len: usize, seed: u32) -> Vec<f32> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 - 0.5) * 0.1
        })
        .collect()
}

/// GFLOPS on all CPU cores, and the product
fn on_cpu(a: &[f32], b: &[f32], cores: usize) -> (f64, Vec<f32>) {
    let mut c = vec![0f32; M * N];
    let per = N.div_ceil(cores);
    let mut best = f64::MAX;
    for _ in 0..RUNS / 4 {
        let t = Instant::now();
        // each core one band of output columns
        let mut parts: Vec<Vec<f32>> = vec![vec![]; cores];
        std::thread::scope(|s| {
            for (i, part) in parts.iter_mut().enumerate() {
                s.spawn(move || {
                    let (from, to) = (i * per, ((i + 1) * per).min(N));
                    if from >= to {
                        return;
                    }
                    let w = to - from;
                    let mut out = vec![0f32; M * w];
                    magi_core::nn::ops::gemm(M, w, K, a, K, &b[from..], N, &mut out, w, false);
                    *part = out;
                });
            }
        });
        for (i, part) in parts.iter().enumerate() {
            let (from, w) = (i * per, part.len() / M);
            for r in 0..M {
                c[r * N + from..r * N + from + w].copy_from_slice(&part[r * w..(r + 1) * w]);
            }
        }
        best = best.min(t.elapsed().as_secs_f64());
    }
    (2.0 * (M * N * K) as f64 / best / 1e9, c)
}

struct Gpu {
    name: String,
    gflops: f64,
    worst: f32,
}

fn on_gpu(a: &[f32], b: &[f32], want: &[f32]) -> Result<Gpu, String> {
    use wgpu::util::DeviceExt;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| format!("GPU が見つかりません（{e}）"))?;
    let info = adapter.get_info();
    // MAGI_GPU_ANY=1: a software adapter too (the shader checked on a machine without a GPU)
    if info.device_type == wgpu::DeviceType::Cpu && std::env::var_os("MAGI_GPU_ANY").is_none() {
        return Err(format!(
            "GPU がありません（{} はソフトウェアの代わり）",
            info.name
        ));
    }
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("GPU を使えません（{e}）"))?;
    let bytes = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let storage = |v: &[f32]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &bytes(v),
            usage: wgpu::BufferUsages::STORAGE,
        })
    };
    let (ba, bb) = (storage(a), storage(b));
    let size = (M * N * 4) as u64;
    let bc = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let back = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let dims: Vec<u8> = [M as u32, N as u32, K as u32, 0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let bd = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &dims,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[&bd, &ba, &bb, &bc]
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect::<Vec<_>>(),
    });
    let run = |times: usize| {
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            for _ in 0..times {
                pass.dispatch_workgroups(N.div_ceil(16) as u32, M.div_ceil(16) as u32, 1);
            }
        }
        queue.submit([enc.finish()]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    };
    run(1); // the shader is made ready on the first run
    let t = Instant::now();
    run(RUNS);
    let secs = t.elapsed().as_secs_f64() / RUNS as f64;
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(&bc, 0, &back, 0, size);
    queue.submit([enc.finish()]);
    back.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let got: Vec<f32> = back
        .slice(..)
        .get_mapped_range()
        .map_err(|e| format!("GPU の答えを読めません（{e:?}）"))?
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let scale = want.iter().fold(0f32, |m, x| m.max(x.abs())).max(1e-6);
    let worst = got
        .iter()
        .zip(want)
        .fold(0f32, |m, (g, w)| m.max((g - w).abs()))
        / scale;
    Ok(Gpu {
        name: format!("{}（{:?}）", info.name, info.backend),
        gflops: 2.0 * (M * N * K) as f64 / secs / 1e9,
        worst,
    })
}

/// the lines for the speed check
pub fn report(cores: usize) -> Vec<String> {
    let (a, b) = (numbers(M * K, 7), numbers(K * N, 11));
    let (cpu, want) = on_cpu(&a, &b, cores);
    let mut out = vec![
        "GPU の試し（文を読み込む計算と同じ形の掛け算、64×2048×2048）".to_string(),
        format!("  CPU {cores} コア: {cpu:.1} GFLOPS"),
    ];
    match on_gpu(&a, &b, &want) {
        Ok(g) => {
            out.push(format!(
                "  GPU {}: {:.1} GFLOPS（CPU の {:.2} 倍）",
                g.name,
                g.gflops,
                g.gflops / cpu
            ));
            out.push(format!(
                "  答えの差: 最大 {:.1e}（CPU との丸めの違い）",
                g.worst
            ));
        }
        Err(e) => out.push(format!("  {e}")),
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cpu_product_is_right() {
        use super::*;
        let (a, b) = (numbers(M * K, 7), numbers(K * N, 11));
        let (_, c) = on_cpu(&a, &b, 3);
        for (r, col) in [(0, 0), (5, 1000), (63, 2047)] {
            let s: f32 = (0..K).map(|k| a[r * K + k] * b[k * N + col]).sum();
            assert!((c[r * N + col] - s).abs() < 1e-4, "{r} {col}");
        }
    }
}

#[cfg(test)]
mod trial {
    /// prints what the speed check would write: cargo test --release gpu_probe -- --ignored --nocapture
    #[test]
    #[ignore]
    fn print_report() {
        for l in super::report(4) {
            println!("{l}");
        }
    }
}
