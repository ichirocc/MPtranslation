//! The PLaMo 3 tokenizer (a port of llama.cpp's llm_tokenizer_plamo2 with
//! pre-segmentation, and its special-token partitioning).
use super::gguf::{Gguf, Value};
use std::collections::HashMap;

const INVALID_SCORE: i32 = -20_000_000;
const UNKNOWN_SCORE: i32 = -10_000_000;

pub const T_NORMAL: u8 = 1;
pub const T_UNKNOWN: u8 = 2;
pub const T_CONTROL: u8 = 3;
pub const T_USER: u8 = 4;
pub const T_BYTE: u8 = 6;

#[derive(Clone, Copy)]
struct Row {
    len: i32,
    id: i32,
    score: i32,
    piece: i32,
}

pub struct Tokenizer {
    pub tokens: Vec<Vec<u8>>,
    pub types: Vec<u8>,
    bytes: [i32; 256],
    to_suffix: HashMap<i64, i32>,
    table: Vec<Row>,
    /// control / user-defined / unknown tokens, longest text first
    specials: Vec<i32>,
    pub bos: i32,
    eog: Vec<i32>,
}

fn utf8_len(b: u8) -> usize {
    match b >> 4 {
        0xF => 4,
        0xE => 3,
        0xC | 0xD => 2,
        _ => 1,
    }
}

impl Tokenizer {
    pub fn from_gguf(g: &Gguf) -> Result<Tokenizer, String> {
        let toks =
            g.kv.get("tokenizer.ggml.tokens")
                .and_then(Value::as_arr)
                .ok_or("no tokens")?;
        let scores =
            g.kv.get("tokenizer.ggml.scores")
                .and_then(Value::as_arr)
                .ok_or("no scores")?;
        let types =
            g.kv.get("tokenizer.ggml.token_type")
                .and_then(Value::as_arr)
                .ok_or("no token types")?;
        if g.s("tokenizer.ggml.model") != Some("plamo3") {
            return Err("tokenizer is not plamo3".into());
        }
        let tokens: Vec<Vec<u8>> = toks
            .iter()
            .map(|v| v.as_str().unwrap_or("").as_bytes().to_vec())
            .collect();
        let scores: Vec<f32> = scores
            .iter()
            .map(|v| v.as_f64().unwrap_or(0.0) as f32)
            .collect();
        let types: Vec<u8> = types
            .iter()
            .map(|v| v.as_u64().unwrap_or(1) as u8)
            .collect();
        let n = tokens.len();
        if scores.len() != n || types.len() != n {
            return Err("tokenizer arrays differ in length".into());
        }

        let mut bytes = [0i32; 256];
        let mut suffix_score: HashMap<&[u8], f32> = HashMap::with_capacity(n * 4);
        let mut tok_id: HashMap<&[u8], i32> = HashMap::with_capacity(n);
        for (id, t) in tokens.iter().enumerate() {
            tok_id.insert(t, id as i32);
            if types[id] == T_BYTE {
                if t.len() == 6 && t.starts_with(b"<0x") && t[5] == b'>' {
                    if let Ok(v) =
                        u8::from_str_radix(std::str::from_utf8(&t[3..5]).unwrap_or("zz"), 16)
                    {
                        bytes[v as usize] = id as i32;
                    }
                }
                continue;
            }
            suffix_score.insert(t, scores[id]);
            let mut i = if t.is_empty() {
                0
            } else {
                utf8_len(t[0]).min(t.len())
            };
            while i < t.len() {
                suffix_score.entry(&t[i..]).or_insert(f32::NAN);
                i += utf8_len(t[i]).min(t.len() - i);
            }
        }
        if bytes.contains(&0) {
            return Err("byte tokens missing".into());
        }
        let mut suffixes: Vec<&[u8]> = suffix_score.keys().copied().collect();
        suffixes.push(b"");
        suffixes.sort_by(|a, b| a.iter().rev().cmp(b.iter().rev()));

        let prefix_ends = |s: &[u8]| -> Vec<usize> {
            let mut v = Vec::new();
            let mut i = 0;
            while i < s.len() {
                i += utf8_len(s[i]).min(s.len() - i);
                v.push(i);
            }
            v
        };
        let first_cp = |s: &[u8]| -> u32 {
            std::str::from_utf8(s)
                .ok()
                .and_then(|x| x.chars().next())
                .map(|c| c as u32)
                .unwrap_or(s[0] as u32)
        };

        let mut suffix_to_id: HashMap<&[u8], i32> = HashMap::with_capacity(suffixes.len());
        let mut to_suffix: HashMap<i64, i32> = HashMap::with_capacity(suffixes.len());
        let mut num_pieces = 0i32;
        for s in &suffixes {
            suffix_to_id.insert(s, num_pieces);
            if !s.is_empty() {
                let pe = prefix_ends(s);
                let cp = first_cp(&s[..pe[0]]);
                let code = ((cp as i64) << 32) | suffix_to_id[&s[pe[0]..]] as i64;
                to_suffix.insert(code, num_pieces);
                let mut count = 1;
                for &e in &pe {
                    if suffix_score.contains_key(&s[..e]) {
                        count += 1;
                    }
                }
                num_pieces += count;
            } else {
                num_pieces += 1;
            }
        }
        let mut table = Vec::with_capacity(num_pieces as usize);
        for s in &suffixes {
            let pe = prefix_ends(s);
            for plen in (1..=pe.len()).rev() {
                let piece = &s[..pe[plen - 1]];
                let Some(&score) = suffix_score.get(piece) else {
                    continue;
                };
                table.push(Row {
                    len: plen as i32,
                    id: tok_id.get(piece).copied().unwrap_or(-1),
                    score: if score.is_finite() {
                        (score * 1e4).round() as i32
                    } else {
                        INVALID_SCORE
                    },
                    piece: suffix_to_id[piece],
                });
            }
            table.push(Row {
                len: 1,
                id: -1,
                score: UNKNOWN_SCORE,
                piece: 0,
            });
        }

        let mut specials: Vec<i32> = (0..n as i32)
            .filter(|&i| matches!(types[i as usize], T_CONTROL | T_USER | T_UNKNOWN))
            .collect();
        specials.sort_by(|&a, &b| tokens[b as usize].len().cmp(&tokens[a as usize].len()));

        let id = |k: &str| g.u(k).map(|v| v as i32);
        let bos = id("tokenizer.ggml.bos_token_id").unwrap_or(1);
        let eog: Vec<i32> = [
            "tokenizer.ggml.eos_token_id",
            "tokenizer.ggml.eot_token_id",
            "tokenizer.ggml.eom_token_id",
        ]
        .iter()
        .filter_map(|k| id(k))
        .collect();
        Ok(Tokenizer {
            tokens,
            types,
            bytes,
            to_suffix,
            table,
            specials,
            bos,
            eog,
        })
    }

    pub fn is_eog(&self, t: i32) -> bool {
        self.eog.contains(&t)
    }

    /// The token's text (byte tokens give their byte); empty for control and
    /// unknown tokens unless `special`.
    pub fn piece(&self, t: i32, special: bool) -> Vec<u8> {
        let Some(tt) = self.types.get(t as usize) else {
            return Vec::new();
        };
        if !special && matches!(*tt, T_CONTROL | T_UNKNOWN) {
            return Vec::new();
        }
        let text = &self.tokens[t as usize];
        if *tt == T_BYTE && text.len() == 6 && text.starts_with(b"<0x") {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&text[3..5]).unwrap_or("zz"), 16)
            {
                return vec![v];
            }
        }
        text.clone()
    }

    /// llama_tokenize: optional BOS, special tokens (when `special`), then text.
    pub fn tokenize(&self, text: &str, add_bos: bool, special: bool) -> Vec<i32> {
        enum Frag<'a> {
            Text(&'a str),
            Tok(i32),
        }
        let mut frags = vec![Frag::Text(text)];
        for &sid in &self.specials {
            if !special && matches!(self.types[sid as usize], T_CONTROL | T_UNKNOWN) {
                continue;
            }
            let Ok(st) = std::str::from_utf8(&self.tokens[sid as usize]) else {
                continue;
            };
            if st.is_empty() {
                continue;
            }
            let mut next = Vec::with_capacity(frags.len());
            for f in frags {
                match f {
                    Frag::Text(t) => {
                        let mut rest = t;
                        while let Some(p) = rest.find(st) {
                            if p > 0 {
                                next.push(Frag::Text(&rest[..p]));
                            }
                            next.push(Frag::Tok(sid));
                            rest = &rest[p + st.len()..];
                        }
                        if !rest.is_empty() {
                            next.push(Frag::Text(rest));
                        }
                    }
                    tok => next.push(tok),
                }
            }
            frags = next;
        }
        let mut out = Vec::new();
        if add_bos {
            out.push(self.bos);
        }
        for f in frags {
            match f {
                Frag::Tok(t) => out.push(t),
                Frag::Text(t) => self.encode(t, &mut out),
            }
        }
        out
    }

    /// Pre-segmentation (<|plamo:...|> runs, repeated characters, spaces) then encode.
    fn encode(&self, text: &str, out: &mut Vec<i32>) {
        let cps: Vec<u32> = text.chars().map(|c| c as u32).collect();
        let n = cps.len();
        let mut cut = vec![false; n + 1];
        // pass 1: <|plamo:...|>
        const PFX: [u32; 8] = [
            b'<' as u32,
            b'|' as u32,
            b'p' as u32,
            b'l' as u32,
            b'a' as u32,
            b'm' as u32,
            b'o' as u32,
            b':' as u32,
        ];
        let mut i = 0;
        while i + PFX.len() <= n {
            if cps[i..i + PFX.len()] != PFX {
                i += 1;
                continue;
            }
            let mut j = i + PFX.len();
            while j < n
                && j - (i + PFX.len()) < 64
                && cps[j] != b'|' as u32
                && !(0x1C..=0x1F).contains(&cps[j])
                && !char::from_u32(cps[j]).is_some_and(char::is_whitespace)
            {
                j += 1;
            }
            if j + 1 < n && cps[j] == b'|' as u32 && cps[j + 1] == b'>' as u32 {
                cut[i] = true;
                cut[j + 2] = true;
                i = j + 2;
            } else {
                i += 1;
            }
        }
        // pass 2: runs of repeated characters / spaces
        let mut i = 0;
        while i < n {
            let c = cps[i];
            let mut run = 1;
            while i + run < n && cps[i + run] == c && !cut[i + run] {
                run += 1;
            }
            if (c != b'\n' as u32 && run >= 4) || (c == b' ' as u32 && run >= 2) {
                cut[i] = true;
                cut[i + run] = true;
            }
            i += run;
        }
        let mut seg_start = 0;
        for seg_end in 0..=n {
            let boundary = seg_end < n && cps[seg_end] == 0xEE00;
            if seg_end == n || cut[seg_end] || boundary {
                if seg_start < seg_end {
                    self.encode_cpts(&cps[seg_start..seg_end], out);
                }
                seg_start = seg_end + boundary as usize;
            }
        }
    }

    fn encode_cpts(&self, cps: &[u32], out: &mut Vec<i32>) {
        let n = cps.len();
        if n == 0 {
            return;
        }
        let mut scores = vec![1i64 << 60; n + 1];
        scores[n] = 0;
        let mut path = vec![[0i32; 3]; n + 1]; // [len, id, num_tokens]
        let mut suffix_id = 0usize;
        for i in (0..n).rev() {
            let c = cps[i] as i64;
            let mut p = suffix_id;
            while p < self.table.len() {
                let code = (c << 32) | self.table[p].piece as i64;
                suffix_id = self.to_suffix.get(&code).copied().unwrap_or(0) as usize;
                if suffix_id > 0 || self.table[p].score == UNKNOWN_SCORE {
                    break;
                }
                p += 1;
            }
            let mut p = suffix_id;
            while p < self.table.len() {
                let r = self.table[p];
                if r.score > INVALID_SCORE {
                    let s = scores[i + r.len as usize] - r.score as i64;
                    if s < scores[i] {
                        scores[i] = s;
                        path[i][0] = r.len;
                        path[i][1] = r.id;
                        path[i][2] = path[i + r.len as usize][2] + 1;
                        if r.score == UNKNOWN_SCORE {
                            let c = cps[i];
                            path[i][2] +=
                                (c >= 0x80) as i32 + (c >= 0x800) as i32 + (c >= 0x10000) as i32;
                        }
                    }
                }
                if r.score == UNKNOWN_SCORE {
                    break;
                }
                p += 1;
            }
        }
        let mut pos = 0;
        while pos < n {
            if path[pos][1] >= 0 {
                out.push(path[pos][1]);
            } else {
                let mut buf = [0u8; 4];
                let s = char::from_u32(cps[pos])
                    .unwrap_or('\u{FFFD}')
                    .encode_utf8(&mut buf);
                for b in s.bytes() {
                    out.push(self.bytes[b as usize]);
                }
            }
            pos += path[pos][0].max(1) as usize;
        }
    }
}
