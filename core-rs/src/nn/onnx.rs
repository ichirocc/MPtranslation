//! Weights and graph of an ONNX model file, read without running the model.
//!
//! The speech models are written out in Rust (nn::whisper, nn::parakeet) and
//! take their weights from the published .onnx files through this reader.
//! Only the protobuf fields those files use are read: the graph's nodes (with
//! their attributes, including Constant values) and its initializers. Tensor
//! bytes are read from the memory-mapped file when a model copies them into
//! its own layout; the file is closed when the reader is dropped.

use std::collections::HashMap;
use std::ops::Range;

pub const FLOAT: i32 = 1;
pub const UINT8: i32 = 2;
pub const INT8: i32 = 3;
pub const INT32: i32 = 6;
pub const INT64: i32 = 7;

/// One tensor value: dims, element type and where its values are.
#[derive(Clone, Debug, Default)]
pub struct Tensor {
    pub dtype: i32,
    pub dims: Vec<i64>,
    /// raw_data: byte range in the file
    raw: Option<Range<usize>>,
    /// float_data
    floats: Vec<f32>,
    /// int64_data / int32_data
    ints: Vec<i64>,
}

impl Tensor {
    pub fn numel(&self) -> usize {
        self.dims.iter().map(|&d| d.max(0) as usize).product()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Attr {
    pub name: String,
    pub i: i64,
    pub f: f32,
    pub ints: Vec<i64>,
    pub floats: Vec<f32>,
    pub t: Option<Tensor>,
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub op: String,
    pub name: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub attrs: Vec<Attr>,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }
    pub fn ints(&self, name: &str) -> Vec<i64> {
        self.attr(name).map(|a| a.ints.clone()).unwrap_or_default()
    }
    pub fn int(&self, name: &str, default: i64) -> i64 {
        self.attr(name).map(|a| a.i).unwrap_or(default)
    }
}

/// A quantized weight matrix found in the graph, with what dequantizes it.
#[derive(Clone, Debug)]
pub struct QSpec {
    /// the weight initializer's name
    pub name: String,
    pub dims: Vec<i64>,
    pub signed: bool,
    pub zp: i32,
    /// one scale for the whole weight, or one per output column
    pub scale: Vec<f32>,
    /// the float bias added after the product, if any
    pub bias: Option<Vec<f32>>,
}

pub struct Model {
    map: std::sync::Arc<memmap2::Mmap>,
    /// initializers and Constant outputs
    tensors: HashMap<String, Tensor>,
    pub nodes: Vec<Node>,
    by_name: HashMap<String, usize>,
    producer: HashMap<String, usize>,
    consumers: HashMap<String, Vec<usize>>,
}

type R<T> = Result<T, String>;

enum Val {
    Int(u64),
    /// a skipped 64-bit field
    Fixed64,
    Bytes(usize, usize),
    Fixed32(u32),
}

/// Protobuf wire-format reader over map[start..end); offsets are absolute.
struct Pb<'a> {
    b: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Pb<'a> {
    fn new(b: &'a [u8], start: usize, end: usize) -> Pb<'a> {
        Pb { b, pos: start, end }
    }

    fn varint(&mut self) -> R<u64> {
        let mut v = 0u64;
        let mut shift = 0u32;
        loop {
            if self.pos >= self.end {
                return Err("truncated varint".into());
            }
            let byte = self.b[self.pos];
            self.pos += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
            if shift > 63 {
                return Err("bad varint".into());
            }
        }
    }

    fn fixed<const N: usize>(&mut self) -> R<[u8; N]> {
        if self.end - self.pos < N {
            return Err("truncated field".into());
        }
        let mut a = [0u8; N];
        a.copy_from_slice(&self.b[self.pos..self.pos + N]);
        self.pos += N;
        Ok(a)
    }

    fn next(&mut self) -> R<Option<(u32, Val)>> {
        if self.pos >= self.end {
            return Ok(None);
        }
        let key = self.varint()?;
        let field = (key >> 3) as u32;
        let v = match key & 7 {
            0 => Val::Int(self.varint()?),
            1 => {
                self.fixed::<8>()?;
                Val::Fixed64
            }
            2 => {
                let n = usize::try_from(self.varint()?).map_err(|_| "bad length")?;
                let s = self.pos;
                let e = s.checked_add(n).filter(|&e| e <= self.end);
                let e = e.ok_or("length past end")?;
                self.pos = e;
                Val::Bytes(s, e)
            }
            5 => Val::Fixed32(u32::from_le_bytes(self.fixed::<4>()?)),
            w => return Err(format!("unsupported wire type {w}")),
        };
        Ok(Some((field, v)))
    }
}

fn string(b: &[u8], s: usize, e: usize) -> String {
    String::from_utf8_lossy(&b[s..e]).into_owned()
}

/// Appends a repeated varint field (packed or not).
fn push_ints(b: &[u8], v: Val, out: &mut Vec<i64>) -> R<()> {
    match v {
        Val::Int(x) => out.push(x as i64),
        Val::Bytes(s, e) => {
            let mut p = Pb::new(b, s, e);
            while p.pos < p.end {
                out.push(p.varint()? as i64);
            }
        }
        _ => return Err("bad repeated int".into()),
    }
    Ok(())
}

fn push_floats(b: &[u8], v: Val, out: &mut Vec<f32>) -> R<()> {
    match v {
        Val::Fixed32(x) => out.push(f32::from_bits(x)),
        Val::Bytes(s, e) => {
            if (e - s) % 4 != 0 {
                return Err("bad packed floats".into());
            }
            out.extend(
                b[s..e]
                    .chunks_exact(4)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])),
            );
        }
        _ => return Err("bad repeated float".into()),
    }
    Ok(())
}

fn parse_tensor(b: &[u8], s: usize, e: usize) -> R<(String, Tensor)> {
    let mut p = Pb::new(b, s, e);
    let mut t = Tensor::default();
    let mut name = String::new();
    while let Some((f, v)) = p.next()? {
        match (f, v) {
            (1, v) => push_ints(b, v, &mut t.dims)?,
            (2, Val::Int(x)) => t.dtype = x as i32,
            (4, v) => push_floats(b, v, &mut t.floats)?,
            (5, v) | (7, v) => push_ints(b, v, &mut t.ints)?,
            (8, Val::Bytes(s, e)) => name = string(b, s, e),
            (9, Val::Bytes(s, e)) => t.raw = Some(s..e),
            (14, Val::Int(x)) if x != 0 => {
                return Err(format!("tensor {name}: external data is not supported"))
            }
            _ => {}
        }
    }
    Ok((name, t))
}

fn parse_attr(b: &[u8], s: usize, e: usize) -> R<Attr> {
    let mut p = Pb::new(b, s, e);
    let mut a = Attr::default();
    while let Some((f, v)) = p.next()? {
        match (f, v) {
            (1, Val::Bytes(s, e)) => a.name = string(b, s, e),
            (2, Val::Fixed32(x)) => a.f = f32::from_bits(x),
            (3, Val::Int(x)) => a.i = x as i64,
            (5, Val::Bytes(s, e)) => a.t = Some(parse_tensor(b, s, e)?.1),
            (7, v) => push_floats(b, v, &mut a.floats)?,
            (8, v) => push_ints(b, v, &mut a.ints)?,
            _ => {}
        }
    }
    Ok(a)
}

fn parse_node(b: &[u8], s: usize, e: usize) -> R<Node> {
    let mut p = Pb::new(b, s, e);
    let mut n = Node::default();
    while let Some((f, v)) = p.next()? {
        match (f, v) {
            (1, Val::Bytes(s, e)) => n.inputs.push(string(b, s, e)),
            (2, Val::Bytes(s, e)) => n.outputs.push(string(b, s, e)),
            (3, Val::Bytes(s, e)) => n.name = string(b, s, e),
            (4, Val::Bytes(s, e)) => n.op = string(b, s, e),
            (5, Val::Bytes(s, e)) => n.attrs.push(parse_attr(b, s, e)?),
            _ => {}
        }
    }
    Ok(n)
}

/// A file mapped for reading.
pub(super) fn map_file(path: &str) -> R<std::sync::Arc<memmap2::Mmap>> {
    let f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    // SAFETY: the file is opened read-only; models are not rewritten while the app runs
    // (a changed file is a corrupt download, which every read here bounds-checks).
    let map = unsafe { memmap2::Mmap::map(&f) }.map_err(|e| format!("{path}: {e}"))?;
    Ok(std::sync::Arc::new(map))
}

impl Model {
    pub fn open(path: &str) -> R<Model> {
        let map = map_file(path)?;
        let all = 0..map.len();
        Self::read(map, all)
    }

    /// The model stored in `at`, a byte range of a mapped file.
    pub(super) fn read(map: std::sync::Arc<memmap2::Mmap>, at: Range<usize>) -> R<Model> {
        let b: &[u8] = &map;
        if at.start > at.end || at.end > b.len() {
            return Err("model outside its file".into());
        }
        let mut graph = None;
        let mut p = Pb::new(b, at.start, at.end);
        while let Some((f, v)) = p.next()? {
            if let (7, Val::Bytes(s, e)) = (f, v) {
                graph = Some((s, e));
            }
        }
        let (gs, ge) = graph.ok_or("no graph in the model")?;
        let mut tensors = HashMap::new();
        let mut nodes = Vec::new();
        let mut p = Pb::new(b, gs, ge);
        while let Some((f, v)) = p.next()? {
            match (f, v) {
                (1, Val::Bytes(s, e)) => nodes.push(parse_node(b, s, e)?),
                (5, Val::Bytes(s, e)) => {
                    let (name, t) = parse_tensor(b, s, e)?;
                    tensors.insert(name, t);
                }
                _ => {}
            }
        }
        let mut by_name = HashMap::new();
        let mut producer = HashMap::new();
        let mut consumers: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            if !n.name.is_empty() {
                by_name.insert(n.name.clone(), i);
            }
            for o in &n.outputs {
                producer.insert(o.clone(), i);
            }
            for x in &n.inputs {
                if !x.is_empty() {
                    consumers.entry(x.clone()).or_default().push(i);
                }
            }
            if n.op == "Constant" {
                if let (Some(o), Some(t)) =
                    (n.outputs.first(), n.attr("value").and_then(|a| a.t.clone()))
                {
                    tensors.insert(o.clone(), t);
                }
            }
        }
        Ok(Model {
            map,
            tensors,
            nodes,
            by_name,
            producer,
            consumers,
        })
    }

    pub fn tensor(&self, name: &str) -> R<&Tensor> {
        self.tensors
            .get(name)
            .ok_or_else(|| format!("missing tensor {name}"))
    }

    pub fn has(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    /// Raw bytes of a tensor stored as raw_data.
    pub fn raw(&self, name: &str) -> R<&[u8]> {
        let t = self.tensor(name)?;
        let r = t
            .raw
            .clone()
            .ok_or_else(|| format!("{name}: no raw data"))?;
        let size = match t.dtype {
            FLOAT | INT32 => 4,
            INT64 => 8,
            UINT8 | INT8 => 1,
            d => return Err(format!("{name}: element type {d}")),
        };
        if r.end - r.start != t.numel() * size {
            return Err(format!("{name}: size does not match its dims"));
        }
        Ok(&self.map[r])
    }

    pub fn f32s(&self, name: &str) -> R<Vec<f32>> {
        let t = self.tensor(name)?;
        if t.dtype != FLOAT {
            return Err(format!("{name}: not float"));
        }
        if t.raw.is_some() {
            Ok(self
                .raw(name)?
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect())
        } else if t.floats.len() == t.numel() {
            Ok(t.floats.clone())
        } else {
            Err(format!("{name}: no float data"))
        }
    }

    pub fn i64s(&self, name: &str) -> R<Vec<i64>> {
        let t = self.tensor(name)?;
        match t.dtype {
            INT64 if t.raw.is_some() => Ok(self
                .raw(name)?
                .chunks_exact(8)
                .map(|c| i64::from_le_bytes(c.try_into().unwrap_or([0; 8])))
                .collect()),
            INT32 if t.raw.is_some() => Ok(self
                .raw(name)?
                .chunks_exact(4)
                .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as i64)
                .collect()),
            INT64 | INT32 if t.ints.len() == t.numel() => Ok(t.ints.clone()),
            _ => Err(format!("{name}: not an integer tensor")),
        }
    }

    /// A one-element float tensor.
    pub fn scalar_f32(&self, name: &str) -> R<f32> {
        match self.f32s(name)?.as_slice() {
            [x] => Ok(*x),
            _ => Err(format!("{name}: not a scalar")),
        }
    }

    /// A uint8/int8 zero point, as i32: one element, or one per output
    /// column when all of them are the same.
    pub fn zero_point(&self, name: &str) -> R<(i32, bool)> {
        let t = self.tensor(name)?;
        let signed = match t.dtype {
            UINT8 => false,
            INT8 => true,
            d => return Err(format!("{name}: zero point of type {d}")),
        };
        let all: Vec<u8> = if t.raw.is_some() {
            self.raw(name)?.to_vec()
        } else {
            t.ints.iter().map(|&x| x as u8).collect()
        };
        let v = match all.split_first() {
            Some((x, rest)) if rest.iter().all(|y| y == x) => *x,
            _ => return Err(format!("{name}: not one zero point")),
        };
        Ok((if signed { v as i8 as i32 } else { v as i32 }, signed))
    }

    pub fn node(&self, name: &str) -> R<&Node> {
        self.by_name
            .get(name)
            .map(|&i| &self.nodes[i])
            .ok_or_else(|| format!("missing node {name}"))
    }

    pub fn producer(&self, tensor: &str) -> Option<&Node> {
        self.producer.get(tensor).map(|&i| &self.nodes[i])
    }

    pub fn consumers(&self, tensor: &str) -> Vec<&Node> {
        self.consumers
            .get(tensor)
            .map(|v| v.iter().map(|&i| &self.nodes[i]).collect())
            .unwrap_or_default()
    }

    /// The single consumer of `tensor` with op type `op`.
    fn next_op(&self, tensor: &str, op: &str) -> Option<&Node> {
        let c: Vec<&Node> = self
            .consumers(tensor)
            .into_iter()
            .filter(|n| n.op == op)
            .collect();
        (c.len() == 1).then(|| c[0])
    }

    /// The bias added after an integer product: follows Cast -> Mul (scale) ->
    /// Add, whose other input is the bias (directly or through a Reshape).
    fn bias_after(&self, int_out: &str) -> R<Option<Vec<f32>>> {
        let Some(cast) = self.next_op(int_out, "Cast") else {
            return Ok(None);
        };
        let Some(mul) = self.next_op(&cast.outputs[0], "Mul") else {
            return Ok(None);
        };
        let Some(add) = self.next_op(&mul.outputs[0], "Add") else {
            return Ok(None);
        };
        let other = add
            .inputs
            .iter()
            .find(|x| **x != mul.outputs[0])
            .cloned()
            .unwrap_or_default();
        let name = if self.has(&other) && self.tensor(&other)?.dtype == FLOAT {
            other
        } else if let Some(r) = self.producer(&other).filter(|n| n.op == "Reshape") {
            r.inputs[0].clone()
        } else {
            return Ok(None);
        };
        if !self.has(&name) || self.tensor(&name)?.dtype != FLOAT {
            return Ok(None);
        }
        Ok(Some(self.f32s(&name)?))
    }

    /// The weight, zero point, scale and bias of a MatMulInteger or
    /// ConvInteger node (weights named X_quantized / X_zero_point / X_scale).
    pub fn qweight(&self, node: &str) -> R<QSpec> {
        let n = self.node(node)?;
        if n.op != "MatMulInteger" && n.op != "ConvInteger" {
            return Err(format!("{node}: {} is not an integer product", n.op));
        }
        if n.inputs.len() < 4 {
            return Err(format!("{node}: weight zero point missing"));
        }
        let w = &n.inputs[1];
        let base = w
            .strip_suffix("_quantized")
            .ok_or_else(|| format!("{node}: unexpected weight name {w}"))?;
        let (zp, signed) = self.zero_point(&n.inputs[3])?;
        let t = self.tensor(w)?;
        if t.dtype != if signed { INT8 } else { UINT8 } {
            return Err(format!("{w}: weight and zero point types differ"));
        }
        Ok(QSpec {
            name: w.clone(),
            dims: t.dims.clone(),
            signed,
            zp,
            scale: self.f32s(&format!("{base}_scale"))?,
            bias: self.bias_after(&n.outputs[0])?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }
    fn field_bytes(f: u32, data: &[u8], out: &mut Vec<u8>) {
        varint(((f as u64) << 3) | 2, out);
        varint(data.len() as u64, out);
        out.extend_from_slice(data);
    }
    fn field_int(f: u32, v: u64, out: &mut Vec<u8>) {
        varint((f as u64) << 3, out);
        varint(v, out);
    }

    #[test]
    fn reads_initializers_nodes_and_constants() {
        // tensor "w": int8 [2,3] raw
        let mut w = Vec::new();
        field_int(1, 2, &mut w);
        field_int(1, 3, &mut w);
        field_int(2, INT8 as u64, &mut w);
        field_bytes(8, b"w_quantized", &mut w);
        field_bytes(9, &[1, 2, 3, 0xff, 0xfe, 0xfd], &mut w);
        // scale: float scalar via float_data (packed)
        let mut sc = Vec::new();
        field_int(2, FLOAT as u64, &mut sc);
        field_bytes(8, b"w_scale", &mut sc);
        field_bytes(4, &0.5f32.to_le_bytes(), &mut sc);
        // zero point int8 scalar raw
        let mut zp = Vec::new();
        field_int(2, INT8 as u64, &mut zp);
        field_bytes(8, b"w_zero_point", &mut zp);
        field_bytes(9, &[0], &mut zp);
        // Constant node with int64 [-1] (negative varint, packed)
        let mut ct = Vec::new();
        field_int(1, 1, &mut ct);
        field_int(2, INT64 as u64, &mut ct);
        let mut packed = Vec::new();
        varint(-1i64 as u64, &mut packed);
        field_bytes(7, &packed, &mut ct);
        let mut attr = Vec::new();
        field_bytes(1, b"value", &mut attr);
        field_bytes(5, &ct, &mut attr);
        let mut cnode = Vec::new();
        field_bytes(2, b"c", &mut cnode);
        field_bytes(4, b"Constant", &mut cnode);
        field_bytes(5, &attr, &mut cnode);
        let mut mm = Vec::new();
        for x in ["a_q", "w_quantized", "a_zp", "w_zero_point"] {
            field_bytes(1, x.as_bytes(), &mut mm);
        }
        field_bytes(2, b"y", &mut mm);
        field_bytes(3, b"mm", &mut mm);
        field_bytes(4, b"MatMulInteger", &mut mm);
        let mut g = Vec::new();
        field_bytes(1, &cnode, &mut g);
        field_bytes(1, &mm, &mut g);
        for t in [&w, &sc, &zp] {
            field_bytes(5, t, &mut g);
        }
        let mut model = Vec::new();
        field_int(1, 8, &mut model);
        field_bytes(7, &g, &mut model);
        let dir = std::env::temp_dir().join(format!("magi_onnx_test_{}", std::process::id()));
        std::fs::write(&dir, &model).unwrap();
        let m = Model::open(dir.to_str().unwrap()).unwrap();
        assert_eq!(m.raw("w_quantized").unwrap(), &[1, 2, 3, 0xff, 0xfe, 0xfd]);
        assert_eq!(m.i64s("c").unwrap(), vec![-1]);
        let q = m.qweight("mm").unwrap();
        assert_eq!(
            (q.signed, q.zp, q.scale.clone(), q.dims.clone()),
            (true, 0, vec![0.5], vec![2, 3])
        );
        assert!(q.bias.is_none());
        drop(m);
        let _ = std::fs::remove_file(dir);
    }
}
