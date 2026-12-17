//! GGUF v2/v3 reader: metadata and tensor views over a memory-mapped file.
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

pub enum Value {
    U(u64),
    I(i64),
    F(f64),
    Bool(bool),
    Str(String),
    Arr(Vec<Value>),
}

impl Value {
    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::U(v) => Some(v),
            Value::I(v) if v >= 0 => Some(v as u64),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::F(v) => Some(v),
            Value::U(v) => Some(v as f64),
            Value::I(v) => Some(v as f64),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(a) => Some(a),
            _ => None,
        }
    }
}

/// ggml tensor types used here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DType {
    F32,
    F16,
    Q8_0,
    Q4K,
    Q6K,
    Other(u32),
}

impl DType {
    fn from(t: u32) -> DType {
        match t {
            0 => DType::F32,
            1 => DType::F16,
            8 => DType::Q8_0,
            12 => DType::Q4K,
            14 => DType::Q6K,
            o => DType::Other(o),
        }
    }
    /// (elements per block, bytes per block)
    pub fn block(self) -> Option<(usize, usize)> {
        match self {
            DType::F32 => Some((1, 4)),
            DType::F16 => Some((1, 2)),
            DType::Q8_0 => Some((32, 34)),
            DType::Q4K => Some((256, 144)),
            DType::Q6K => Some((256, 210)),
            DType::Other(_) => None,
        }
    }
}

pub struct TensorInfo {
    /// ggml order: dims[0] is the row length
    pub dims: Vec<usize>,
    pub dtype: DType,
    pub offset: usize,
    pub nbytes: usize,
}

pub struct Gguf {
    map: memmap2::Mmap,
    pub kv: HashMap<String, Value>,
    pub tensors: HashMap<String, TensorInfo>,
}

struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let e = self
            .p
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or("GGUF truncated")?;
        let s = &self.b[self.p..e];
        self.p = e;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.u64()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn value(&mut self, t: u32, depth: u32) -> Result<Value, String> {
        Ok(match t {
            0 => Value::U(self.take(1)?[0] as u64),
            1 => Value::I(self.take(1)?[0] as i8 as i64),
            2 => Value::U(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as u64),
            3 => Value::I(i16::from_le_bytes(self.take(2)?.try_into().unwrap()) as i64),
            4 => Value::U(self.u32()? as u64),
            5 => Value::I(self.u32()? as i32 as i64),
            6 => Value::F(f32::from_le_bytes(self.take(4)?.try_into().unwrap()) as f64),
            7 => Value::Bool(self.take(1)?[0] != 0),
            8 => Value::Str(self.string()?),
            9 => {
                if depth > 2 {
                    return Err("GGUF array nesting".into());
                }
                let et = self.u32()?;
                let n = self.u64()? as usize;
                if n > self.b.len() {
                    return Err("GGUF array too long".into());
                }
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(self.value(et, depth + 1)?);
                }
                Value::Arr(v)
            }
            10 => Value::U(self.u64()?),
            11 => Value::I(self.u64()? as i64),
            12 => Value::F(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            _ => return Err(format!("GGUF value type {t}")),
        })
    }
}

impl Gguf {
    pub fn open(path: &Path) -> Result<Gguf, String> {
        let f = File::open(path).map_err(|e| e.to_string())?;
        // SAFETY: the file is only read; the model files are not changed while loaded.
        let map = unsafe { memmap2::Mmap::map(&f) }.map_err(|e| e.to_string())?;
        let mut r = Rd { b: &map, p: 0 };
        if r.take(4)? != b"GGUF" {
            return Err("not a GGUF file".into());
        }
        let ver = r.u32()?;
        if !(2..=3).contains(&ver) {
            return Err(format!("GGUF version {ver}"));
        }
        let nt = r.u64()? as usize;
        let nkv = r.u64()? as usize;
        let mut kv = HashMap::new();
        for _ in 0..nkv {
            let k = r.string()?;
            let t = r.u32()?;
            kv.insert(k, r.value(t, 0)?);
        }
        let mut infos = Vec::with_capacity(nt.min(100_000));
        for _ in 0..nt {
            let name = r.string()?;
            let nd = r.u32()? as usize;
            if nd > 4 {
                return Err("GGUF tensor dims".into());
            }
            let mut dims = Vec::with_capacity(nd);
            for _ in 0..nd {
                dims.push(r.u64()? as usize);
            }
            let dtype = DType::from(r.u32()?);
            let off = r.u64()? as usize;
            infos.push((name, dims, dtype, off));
        }
        let align = kv
            .get("general.alignment")
            .and_then(Value::as_u64)
            .filter(|&a| a > 0 && a <= 1 << 20)
            .unwrap_or(32) as usize;
        let data_start = r.p.div_ceil(align) * align;
        let mut tensors = HashMap::new();
        for (name, dims, dtype, off) in infos {
            let n = dims
                .iter()
                .try_fold(1usize, |a, &d| a.checked_mul(d))
                .ok_or(format!("GGUF tensor {name} too large"))?;
            let nbytes = match dtype.block() {
                Some((be, bb)) if n.is_multiple_of(be) => n / be * bb,
                _ => 0, // a type this reader does not handle: refused when used
            };
            let offset = data_start
                .checked_add(off)
                .filter(|o| o.checked_add(nbytes).is_some_and(|e| e <= map.len()))
                .ok_or(format!("GGUF tensor {name} out of file"))?;
            tensors.insert(
                name,
                TensorInfo {
                    dims,
                    dtype,
                    offset,
                    nbytes,
                },
            );
        }
        Ok(Gguf { map, kv, tensors })
    }

    pub fn raw(&self) -> &[u8] {
        &self.map
    }

    pub fn data(&self, t: &TensorInfo) -> &[u8] {
        &self.map[t.offset..t.offset + t.nbytes]
    }

    pub fn u(&self, k: &str) -> Option<u64> {
        self.kv.get(k).and_then(Value::as_u64)
    }
    pub fn f(&self, k: &str) -> Option<f64> {
        self.kv.get(k).and_then(Value::as_f64)
    }
    pub fn s(&self, k: &str) -> Option<&str> {
        self.kv.get(k).and_then(Value::as_str)
    }
}
