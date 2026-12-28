//! The scripts a Whisper transcript may use for the partner's language,
//! checked on the token bytes while decoding.
//!
//! Whisper large-v3-turbo sometimes leaves Devanagari for Gujarati or
//! Bengali in the middle of a Nepali sentence ("૧रै અવ સ્થા..."), and such
//! text cannot be translated. While decoding, a token that would add a
//! character outside the language's scripts (or break UTF-8) is passed over
//! for the best token that does not. When the most likely token is allowed,
//! which is almost always, nothing changes.

/// Code point ranges (inclusive) the language's text may contain; None: no limit.
pub fn ranges(lang: &str) -> Option<&'static [(u32, u32)]> {
    // ASCII, Latin-1 signs, general punctuation and currency signs for every language.
    const NE: &[(u32, u32)] = &[
        (0x0000, 0x007F),
        (0x00A0, 0x00FF),
        (0x0900, 0x097F), // Devanagari
        (0x1CD0, 0x1CFF), // Vedic extensions
        (0x2000, 0x206F),
        (0x20A0, 0x20CF),
        (0xA8E0, 0xA8FF), // Devanagari extended
    ];
    const VI: &[(u32, u32)] = &[
        (0x0000, 0x007F),
        (0x00A0, 0x024F), // Latin-1, Latin extended A and B
        (0x0300, 0x036F), // combining diacritics
        (0x1E00, 0x1EFF), // Latin extended additional (ạ ả ấ ầ ...)
        (0x2000, 0x206F),
        (0x20A0, 0x20CF),
    ];
    match lang {
        "ne" => Some(NE),
        "vi" => Some(VI),
        _ => None,
    }
}

/// Bytes of a UTF-8 sequence that starts with `b`; 0 for a byte that cannot start one.
fn seq_len(b: u8) -> usize {
    match b {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    }
}

/// The code points an unfinished sequence `p` can still become.
fn reachable(p: &[u8]) -> (u32, u32) {
    let n = seq_len(p[0]);
    let lead = match n {
        2 => p[0] & 0x1F,
        3 => p[0] & 0x0F,
        _ => p[0] & 0x07,
    } as u32;
    let (mut lo, mut hi) = (lead, lead);
    for i in 1..n {
        let (a, b) = if i < p.len() {
            (p[i], p[i])
        } else if i == 1 {
            // the second byte's range depends on the lead (no overlong forms or surrogates)
            match p[0] {
                0xE0 => (0xA0, 0xBF),
                0xED => (0x80, 0x9F),
                0xF0 => (0x90, 0xBF),
                0xF4 => (0x80, 0x8F),
                _ => (0x80, 0xBF),
            }
        } else {
            (0x80, 0xBF)
        };
        lo = lo << 6 | (a & 0x3F) as u32;
        hi = hi << 6 | (b & 0x3F) as u32;
    }
    (lo, hi)
}

/// Checks tokens against the language's scripts; keeps the bytes of a
/// character that the tokens so far have not finished.
pub struct Filter<'a> {
    ranges: &'static [(u32, u32)],
    /// every token's bytes, by id
    bytes: &'a [Vec<u8>],
    tail: Vec<u8>,
}

impl<'a> Filter<'a> {
    /// None when the language has no limit or the vocabulary has no bytes.
    pub fn new(lang: &str, bytes: &'a [Vec<u8>]) -> Option<Filter<'a>> {
        if bytes.is_empty() {
            return None;
        }
        Some(Filter {
            ranges: ranges(lang)?,
            bytes,
            tail: Vec::new(),
        })
    }

    fn in_ranges(&self, lo: u32, hi: u32) -> bool {
        self.ranges.iter().any(|&(a, b)| a <= hi && lo <= b)
    }

    /// Feeds `b` after `tail`; false when a character leaves the scripts or
    /// the bytes are not UTF-8. `tail` keeps an unfinished character.
    fn feed(&self, tail: &mut Vec<u8>, b: &[u8]) -> bool {
        for &x in b {
            if tail.is_empty() && seq_len(x) == 0 {
                return false; // a continuation byte (or a byte UTF-8 never uses) at a character start
            }
            tail.push(x);
            match std::str::from_utf8(tail) {
                Ok(s) => {
                    let c = s.chars().next().map_or(0, |c| c as u32);
                    if !self.in_ranges(c, c) {
                        return false;
                    }
                    tail.clear();
                }
                // unfinished: it must still be able to become an allowed character
                Err(e) if e.error_len().is_none() => {
                    let (lo, hi) = reachable(tail);
                    if !self.in_ranges(lo, hi) {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
        true
    }

    /// True when token `id` may come next.
    pub fn allows(&self, id: usize) -> bool {
        let Some(b) = self.bytes.get(id) else {
            return true;
        };
        let mut tail = self.tail.clone();
        self.feed(&mut tail, b)
    }

    /// Records the token chosen.
    pub fn push(&mut self, id: usize) {
        if let Some(b) = self.bytes.get(id) {
            let mut tail = std::mem::take(&mut self.tail);
            if !self.feed(&mut tail, b) {
                tail.clear(); // not reached: only allowed tokens are pushed
            }
            self.tail = tail;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab(toks: &[&[u8]]) -> Vec<Vec<u8>> {
        toks.iter().map(|t| t.to_vec()).collect()
    }

    #[test]
    fn nepali_keeps_devanagari_and_passes_over_gujarati() {
        let v = vocab(&[
            "धेरै".as_bytes(),
            "૧".as_bytes(),   // Gujarati digit one
            " ok".as_bytes(), // ASCII
            &[0xE0],          // a lead byte alone
            &[0xA4, 0xA7],    // ...finished as ध (U+0927)
            &[0xAB, 0xA7],    // ...finished as ૧ (U+0AE7)
            &[0xA7],          // a continuation byte alone
            "日".as_bytes(),
            "।".as_bytes(), // danda
        ]);
        let mut f = Filter::new("ne", &v).unwrap();
        assert!(f.allows(0) && f.allows(2) && f.allows(3) && f.allows(8));
        assert!(!f.allows(1) && !f.allows(7));
        assert!(!f.allows(6), "a continuation byte cannot start a character");
        f.push(3); // E0 pending
        assert!(f.allows(4), "E0 A4 A7 is Devanagari");
        assert!(!f.allows(5), "E0 AB A7 is Gujarati");
        assert!(!f.allows(2), "ASCII cannot finish E0");
        f.push(4);
        assert!(f.allows(2) && !f.allows(6));
    }

    #[test]
    fn vietnamese_keeps_latin_with_diacritics() {
        let v = vocab(&[
            "Người".as_bytes(),
            "ạ".as_bytes(),
            "日本".as_bytes(),
            "Ебола".as_bytes(),
            "₫".as_bytes(),
        ]);
        let f = Filter::new("vi", &v).unwrap();
        assert!(f.allows(0) && f.allows(1) && f.allows(4));
        assert!(!f.allows(2) && !f.allows(3));
    }

    #[test]
    fn no_limit_without_a_language_or_bytes() {
        let v = vocab(&["x".as_bytes()]);
        assert!(Filter::new("ja", &v).is_none());
        assert!(Filter::new("ne", &[]).is_none());
        let f = Filter::new("ne", &v).unwrap();
        assert!(
            f.allows(99),
            "ids without bytes (special tokens) are not limited"
        );
    }

    #[test]
    fn reachable_ranges_follow_the_lead_byte() {
        assert_eq!(reachable(&[0xE0]), (0x0800, 0x0FFF));
        assert_eq!(reachable(&[0xE0, 0xA4]), (0x0900, 0x093F));
        assert_eq!(reachable(&[0xC3]), (0x00C0, 0x00FF));
        assert_eq!(reachable(&[0xF0]), (0x10000, 0x3FFFF));
    }
}
