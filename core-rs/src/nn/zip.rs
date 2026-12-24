//! The files of a ZIP archive, read without unpacking it to the disk. The
//! speech models are published as archives, each downloaded and checked as one
//! file. Files stored without compression (Nepali) are read where they are,
//! compressed ones (Japanese) are expanded in memory while they are loaded.

use super::onnx::{map_file, Model};
use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

type R<T> = Result<T, String>;

pub struct Zip {
    map: Arc<memmap2::Mmap>,
    files: Vec<File>,
}

struct File {
    /// without folders
    name: String,
    /// where its bytes are in the archive
    at: Range<usize>,
    /// the size it expands to, None: stored as it is
    expands_to: Option<usize>,
}

fn u16_at(b: &[u8], at: usize) -> R<usize> {
    match b.get(at..at + 2) {
        Some(x) => Ok(u16::from_le_bytes([x[0], x[1]]) as usize),
        None => Err("truncated archive".into()),
    }
}

fn u32_at(b: &[u8], at: usize) -> R<usize> {
    match b.get(at..at + 4) {
        Some(x) => Ok(u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize),
        None => Err("truncated archive".into()),
    }
}

/// The files of the archive `b`, from its central directory.
fn listed(b: &[u8]) -> R<Vec<File>> {
    // the end record: 22 bytes and a comment of at most 65,535
    let last = b.len().checked_sub(22).ok_or("not an archive")?;
    let end = (last.saturating_sub(65_535)..=last)
        .rev()
        .find(|&i| b[i..].starts_with(b"PK\x05\x06"))
        .ok_or("not an archive")?;
    let mut at = u32_at(b, end + 16)?;
    let mut files = Vec::new();
    for _ in 0..u16_at(b, end + 10)? {
        if !b.get(at..).is_some_and(|x| x.starts_with(b"PK\x01\x02")) {
            return Err("damaged directory".into());
        }
        let method = u16_at(b, at + 10)?;
        let (packed, size) = (u32_at(b, at + 20)?, u32_at(b, at + 24)?);
        let (name, extra, comment) = (
            u16_at(b, at + 28)?,
            u16_at(b, at + 30)?,
            u16_at(b, at + 32)?,
        );
        let head = u32_at(b, at + 42)?;
        let path = b.get(at + 46..at + 46 + name).ok_or("damaged directory")?;
        let path = String::from_utf8_lossy(path);
        if matches!(method, 0 | 8) {
            // the file's own header has name and extra lengths of its own
            let from = head + 30 + u16_at(b, head + 26)? + u16_at(b, head + 28)?;
            if from + packed > b.len() || (method == 0 && packed != size) {
                return Err(format!("{path}: outside the archive"));
            }
            let name = path.rsplit('/').next().unwrap_or_default();
            files.push(File {
                name: name.to_string(),
                at: from..from + packed,
                expands_to: (method == 8).then_some(size),
            });
        }
        at += 46 + name + extra + comment;
    }
    Ok(files)
}

/// Expands `packed` (deflate) into `out`, which it has to fill.
fn expand(packed: &[u8], out: &mut [u8]) -> R<()> {
    let n = miniz_oxide::inflate::decompress_slice_iter_to_slice(
        out,
        std::iter::once(packed),
        false,
        true,
    );
    match n {
        Ok(n) if n == out.len() => Ok(()),
        _ => Err("damaged file in the archive".into()),
    }
}

impl Zip {
    pub fn open(path: &str) -> R<Zip> {
        let map = map_file(path)?;
        let files = listed(&map).map_err(|e| format!("{path}: {e}"))?;
        Ok(Zip { map, files })
    }

    fn file(&self, name: &str) -> R<&File> {
        self.files
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| format!("no {name} in the archive"))
    }

    pub fn bytes(&self, name: &str) -> R<Cow<'_, [u8]>> {
        let f = self.file(name)?;
        let there = &self.map[f.at.clone()];
        let Some(size) = f.expands_to else {
            return Ok(there.into());
        };
        let mut out = vec![0; size];
        expand(there, &mut out).map_err(|e| format!("{name}: {e}"))?;
        Ok(out.into())
    }

    pub fn model(&self, name: &str) -> R<Model> {
        let f = self.file(name)?;
        let read = || match f.expands_to {
            None => Model::read(self.map.clone(), f.at.clone()),
            Some(size) => {
                let mut m = memmap2::MmapMut::map_anon(size).map_err(|e| e.to_string())?;
                expand(&self.map[f.at.clone()], &mut m)?;
                let m = m.make_read_only().map_err(|e| e.to_string())?;
                Model::read(Arc::new(m), 0..size)
            }
        };
        read().map_err(|e| format!("{name}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive as Python's zipfile writes it.
    fn archive(files: &[(&str, &[u8])], method: u8) -> Vec<u8> {
        let (mut b, mut dir) = (Vec::new(), Vec::new());
        for (name, whole) in files {
            let packed = miniz_oxide::deflate::compress_to_vec(whole, 6);
            let data = if method == 8 { &packed[..] } else { *whole };
            let head = b.len() as u32;
            let sizes = [data, *whole]
                .map(|x| (x.len() as u32).to_le_bytes())
                .concat();
            let lens = [name.len() as u8, 0, 3, 0]; // name, and an extra field of 3 bytes
            b.extend(b"PK\x03\x04\x14\0\0\0");
            b.extend([method, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            b.extend(&sizes);
            b.extend(lens);
            b.extend(name.as_bytes());
            b.extend([9, 9, 9]);
            b.extend(data);
            dir.extend(b"PK\x01\x02\x14\0\x14\0\0\0");
            dir.extend([method, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            dir.extend(&sizes);
            dir.extend([name.len() as u8, 0, 0, 0, 0, 0]); // no extra field here
            dir.extend([0u8; 8]);
            dir.extend(head.to_le_bytes());
            dir.extend(name.as_bytes());
        }
        let at = b.len() as u32;
        b.extend(&dir);
        b.extend(b"PK\x05\x06\0\0\0\0");
        b.extend([files.len() as u8, 0, files.len() as u8, 0]);
        b.extend((dir.len() as u32).to_le_bytes());
        b.extend(at.to_le_bytes());
        b.extend([2, 0, b'h', b'i']); // a comment
        b
    }

    #[test]
    fn reads_stored_and_compressed_files() {
        let long = b"PK\x05\x06".repeat(999);
        for method in [0, 8] {
            let path =
                std::env::temp_dir().join(format!("magi_zip_{}_{method}", std::process::id()));
            let files = [("m/a.txt", &b"first"[..]), ("m/b.bin", &long)];
            std::fs::write(&path, archive(&files, method)).unwrap();
            let z = Zip::open(&path.to_string_lossy()).unwrap();
            assert_eq!(z.bytes("a.txt").unwrap(), &b"first"[..]);
            assert_eq!(z.bytes("b.bin").unwrap(), &long[..]);
            assert!(z.bytes("m/a.txt").is_err());
            drop(z);
            let _ = std::fs::remove_file(&path);
        }
        // a way of compressing that is not known here
        assert!(listed(&archive(&[("a", b"x")], 9)).unwrap().is_empty());
    }

    #[test]
    fn damaged_compressed_files_are_refused() {
        let packed = miniz_oxide::deflate::compress_to_vec(b"first first first", 6);
        let mut out = [0; 17];
        assert!(expand(&packed, &mut out).is_ok());
        assert_eq!(&out, b"first first first");
        assert!(expand(&packed, &mut [0; 16]).is_err());
        assert!(expand(&packed, &mut [0; 18]).is_err());
        assert!(expand(&packed[..packed.len() / 2], &mut out).is_err());
    }

    #[test]
    fn damaged_archives_are_refused() {
        let b = archive(&[("m/a.txt", b"first")], 0);
        assert!(listed(&b[..b.len() - 30]).is_err());
        assert!(listed(b"PK").is_err());
        let mut c = b.clone();
        let dir = b.len() - 24 - 46 - 7;
        c[dir + 24] = 0xff; // a size past the end
        assert!(listed(&c).is_err());
    }
}
