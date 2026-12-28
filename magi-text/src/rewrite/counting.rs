//! CountingNumbers: counting aloud (十五十六十七十八, 九十十一十二) in digits, not by the model,
//! which lost numbers, read 九十十一 as 90 or added numbers from the conversation. Only a text
//! that is nothing but kanji numerals (1-99) and punctuation. Run together, the reading that
//! counts up by one is chosen; otherwise the fewest numbers.
const ONES: &str = "一二三四五六七八九";
const MARKS: &str = "、。・，．,. \u{3000}!！";
const MAX_CHARS: usize = 40;

fn one(c: char) -> u32 {
    ONES.chars()
        .position(|x| x == c)
        .map_or(0, |i| i as u32 + 1)
}

/// 1-99 in kanji (九, 十, 十五, 二十, 三十五), or 0 when not such a number.
fn value(k: &[char]) -> u32 {
    if let [c] = k {
        return if *c == '十' { 10 } else { one(*c) };
    }
    let Some(ten) = k.iter().position(|&c| c == '十') else {
        return 0;
    };
    let (a, b) = (&k[..ten], &k[ten + 1..]);
    // 一十 is not said
    if b.contains(&'十') || a.len() > 1 || b.len() > 1 || a == ['一'] {
        return 0;
    }
    let tens = a.first().map_or(1, |&c| one(c));
    let ones = b.first().map_or(0, |&c| one(c));
    if tens == 0 || (!b.is_empty() && ones == 0) {
        return 0;
    }
    tens * 10 + ones
}

fn parses(s: &[char], sofar: &mut Vec<u32>, all: &mut Vec<Vec<u32>>) {
    if all.len() > 2000 {
        return;
    }
    if s.is_empty() {
        all.push(sofar.clone());
        return;
    }
    for len in 1..=s.len().min(3) {
        let v = value(&s[..len]);
        if v > 0 {
            sofar.push(v);
            parses(&s[len..], sofar, all);
            sofar.pop();
        }
    }
}

/// The parse of a run of numerals with the most steps of +1 (from the number counted before
/// it), then the fewest numbers.
fn best_parse(s: &[char], before: Option<u32>) -> Option<Vec<u32>> {
    // a part that is one number by itself (九十) stays one number unless its split
    // continues the count (八、九十 -> 8, 9, 10)
    let whole = value(s);
    if whole > 0 && s.len() > 1 && before.is_none_or(|b| value(&s[..1]) != b + 1) {
        return Some(vec![whole]);
    }
    let mut all = Vec::new();
    parses(s, &mut Vec::new(), &mut all);
    let mut best: Option<(usize, Vec<u32>)> = None;
    for p in all {
        let mut steps = 0;
        let mut prev = before;
        for &n in &p {
            steps += usize::from(prev.is_some_and(|b| n == b + 1));
            prev = Some(n);
        }
        // a run counts on only when it continues the number before it; with nothing before,
        // a lone +1 step is not counting (二十一 stays 21)
        if before.map_or(steps < 2, |b| p[0] != b + 1) {
            steps = 0;
        }
        if best
            .as_ref()
            .is_none_or(|(s, b)| steps > *s || (steps == *s && p.len() < b.len()))
        {
            best = Some((steps, p));
        }
    }
    best.map(|(_, p)| p)
}

/// The numbers of a counting-only text.
pub fn numbers(ja: &str) -> Option<Vec<u32>> {
    let t = crate::check::jregex::trim(ja);
    if t.is_empty() || t.chars().count() > MAX_CHARS {
        return None;
    }
    let mut chunks: Vec<Vec<char>> = vec![Vec::new()];
    for c in t.chars() {
        if c == '十' || one(c) > 0 {
            chunks.last_mut()?.push(c);
        } else if MARKS.contains(c) {
            chunks.push(Vec::new());
        } else {
            return None;
        }
    }
    let mut nums: Vec<u32> = Vec::new();
    for ch in chunks.iter().filter(|c| !c.is_empty()) {
        nums.extend(best_parse(ch, nums.last().copied())?);
    }
    (!nums.is_empty()).then_some(nums)
}

/// The Nepali of a counting-only Japanese text (१५, १६।).
pub fn to_ne(ja: &str) -> Option<String> {
    let nums = numbers(ja)?;
    let n: Vec<String> = nums.iter().map(|n| devanagari(&n.to_string())).collect();
    Some(n.join(", ") + "।")
}

/// The Vietnamese of a counting-only Japanese text (83, 5.).
pub fn to_vi(ja: &str) -> Option<String> {
    let n: Vec<String> = numbers(ja)?.iter().map(u32::to_string).collect();
    Some(n.join(", ") + ".")
}

pub fn devanagari(digits: &str) -> String {
    digits
        .chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32('०' as u32 + (c as u32 - '0' as u32)).unwrap_or(c),
            c => c,
        })
        .collect()
}
