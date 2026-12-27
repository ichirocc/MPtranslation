//! Vietnamese numbers told digit by digit, in a sentence that says it is a number.
//! số điện thoại là năm một chín ba hai came out as "1年1月3日2", 51932 as itself
//! (public model, 2026-12-26). Not in the Android app.
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

const DIGIT: &str = "(?:không|một|hai|ba|bốn|tư|năm|sáu|bảy|bẩy|tám|chín)(?!\\p{L})";

/// What counts something or tells a time: the digit before it is no part of the number.
const COUNTS: &str = "(?! (?:mươi|mốt|lăm|nhăm|trăm|nghìn|ngàn|triệu|tỷ|tỉ|chục|linh|lẻ|rưỡi|phẩy|nay|sau|\
    trước|tới|ngoái|giờ|phút|giây|tiếng|ngày|tuần|tháng|năm(?= (?:nay|nữa|rồi|trước|sau))|tuổi|lần|người|viên|gói|\
    ống|giọt|liều|mũi|bữa|ly|cốc|ml|mg|cc|độ|bà|ông|cô|chú|bác|cái|con|chiếc)(?!\\p{L}))";

/// What is told, then its digits, at least three. After a comma only two digits or more go on
/// (as in the Android app, magi.533): in ba không hai, hai viên thuốc the room is 302 and the
/// tablets are two; it came out as room 3022.
static TOLD: LazyLock<Regex> = LazyLock::new(|| {
    j::p(&format!(
        "(?i)(?<!\\p{{L}})((?:điện thoại|số (?:đt|phòng|máy|nhà|hồ sơ|thẻ|bảo hiểm|tài khoản)|mã số|phòng số)\
         (?!\\p{{L}})[^.,!?;\\n]{{0,40}}? là(?: số)?:? |gọi [^.,!?;\\n0-9]{{0,30}}?(?<!\\p{{L}})số )\
         ({DIGIT}(?: {DIGIT}){{2,14}}+{COUNTS}(?:, {DIGIT}(?: {DIGIT}){{1,14}}+{COUNTS})*+)"
    ))
});

fn digit(w: &str) -> char {
    match w {
        "không" => '0',
        "một" => '1',
        "hai" => '2',
        "ba" => '3',
        "bốn" | "tư" => '4',
        "năm" => '5',
        "sáu" => '6',
        "bảy" | "bẩy" => '7',
        "tám" => '8',
        _ => '9',
    }
}

pub fn numbers(vi: &str) -> String {
    let t = j::nfc(vi);
    let mut out = String::with_capacity(t.len());
    let mut from = 0;
    for c in TOLD.captures_iter(&t).flatten() {
        let (Some(all), Some(said)) = (c.get(0), c.get(2)) else {
            continue;
        };
        let low = said.as_str().to_lowercase();
        let mut words: Vec<&str> = low.split(' ').collect();
        let mut end = all.end();
        // số phòng là ba không hai không?: a question
        if words.last() == Some(&"không") && t[end..].trim_start().starts_with('?') {
            words.pop();
            end -= " không".len();
        }
        if words.len() < 3 {
            continue;
        }
        out.push_str(&t[from..said.start()]);
        for w in words {
            out.push(digit(w.trim_end_matches(',')));
            if w.ends_with(',') {
                out.push('-'); // 090-1234-5678
            }
        }
        from = end;
    }
    if from == 0 {
        return vi.to_string();
    }
    out.push_str(&t[from..]);
    out
}
