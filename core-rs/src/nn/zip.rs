//! The files of a ZIP archive that are stored without compression, read where
//! they are. The Nepali model is published as such an archive: it is
//! downloaded and checked as one file, and nothing has to be unpacked.

use super::onnx::{map_file, Model};
use std::ops::Range;
use std::sync::Arc;

type R<T> = Result<T, String>;

pub struct Zip {
    map: Arc<memmap2::Mmap>,
    /// file name (without folders) and where its bytes are
    files: Vec<(String, Range<usize>)>,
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

/// Every stored file of the archive `b`, from its central directory.
fn stored(b: &[u8]) -> R<Vec<(String, Range<usize>)>> {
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
        let (method, size) = (u16_at(b, at + 10)?, u32_at(b, at + 24)?);
        let (name, extra, comment) = (
            u16_at(b, at + 28)?,
            u16_at(b, at + 30)?,
            u16_at(b, at + 32)?,
        );
        let head = u32_at(b, at + 42)?;
        let path = b.get(at + 46..at + 46 + name).ok_or("damaged directory")?;
        let path = String::from_utf8_lossy(path);
        if method == 0 {
            // the file's own header has name and extra lengths of its own
            let from = head + 30 + u16_at(b, head + 26)? + u16_at(b, head + 28)?;
            if from + size > b.len() {
                return Err(format!("{path}: outside the archive"));
            }
            let name = path.rsplit('/').next().unwrap_or_default();
            files.push((name.to_string(), from..from + size));
        }
        at += 46 + name + extra + comment;
    }
    Ok(files)
}

impl Zip {
    pub fn open(path: &str) -> R<Zip> {
        let map = map_file(path)?;
        let files = stored(&map).map_err(|e| format!("{path}: {e}"))?;
        Ok(Zip { map, files })
    }

    fn at(&self, name: &str) -> R<Range<usize>> {
        self.files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r.clone())
            .ok_or_else(|| format!("no {name} in the archive"))
    }

    pub fn bytes(&self, name: &str) -> R<&[u8]> {
        Ok(&self.map[self.at(name)?])
    }

    pub fn model(&self, name: &str) -> R<Model> {
        Model::read(self.map.clone(), self.at(name)?).map_err(|e| format!("{name}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive of stored files, as Python's zipfile writes it.
    fn archive(files: &[(&str, &[u8])], method: u8) -> Vec<u8> {
        let (mut b, mut dir) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let head = b.len() as u32;
            let sizes = [(data.len() as u32).to_le_bytes(); 2].concat();
            let lens = [name.len() as u8, 0, 3, 0]; // name, and an extra field of 3 bytes
            b.extend(b"PK\x03\x04\x14\0\0\0");
            b.extend([method, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            b.extend(&sizes);
            b.extend(lens);
            b.extend(name.as_bytes());
            b.extend([9, 9, 9]);
            b.extend(*data);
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
    fn finds_stored_files() {
        let b = archive(&[("m/a.txt", b"first"), ("m/b.bin", b"PK\x05\x06")], 0);
        let f = stored(&b).unwrap();
        assert_eq!(f[0].0, "a.txt");
        assert_eq!(&b[f[0].1.clone()], b"first");
        assert_eq!(
            (f[1].0.as_str(), &b[f[1].1.clone()]),
            ("b.bin", &b"PK\x05\x06"[..])
        );
        // a compressed file cannot be read in place
        assert!(stored(&archive(&[("a", b"x")], 8)).unwrap().is_empty());
    }

    #[test]
    fn damaged_archives_are_refused() {
        let b = archive(&[("m/a.txt", b"first")], 0);
        assert!(stored(&b[..b.len() - 30]).is_err());
        assert!(stored(b"PK").is_err());
        let mut c = b.clone();
        let dir = b.len() - 24 - 46 - 7;
        c[dir + 24] = 0xff; // a size past the end
        assert!(stored(&c).is_err());
    }
}
