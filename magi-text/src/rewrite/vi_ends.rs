//! ViEnds: Vietnamese speech is written in small letters and without a mark at its end; the
//! model learnt sentences that have both. A question mark only where the words ask, a full
//! stop only where no word could ask, otherwise the text stays without.

const CALL: &str = "bác ông bà cụ cô chú chị anh em cháu con bạn mẹ bố";
const TAIL: &str = "ạ vậy thế hả ta nhỉ ơi thưa";
/// xem bác có sốt không, không biết ai làm: a question inside a sentence
const INSIDE: &str = "xem liệu biết rõ chắc hỏi hiểu nhớ kể tùy hay dù";
const INSIDE_PAIR: [&str; 6] = [
    "kiểm tra",
    "quan sát",
    "theo dõi",
    "xác nhận",
    "bất kể",
    "quyết định",
];
/// không ai, ai cũng, không đau đâu: no question
const NOT_ASKED: &str = "không chẳng chả chưa đừng chớ đâu cũng dù dẫu miễn cấm bất";
const BEFORE_NO: &str = "thì cũng là nói lời hàng trên số đường hơn ngồi hư";
const BEFORE_YET: &str = "vẫn thì cũng còn là";
const HOW: &str = "tại vì làm ra bị thì";
const MUCH: &str = "nhiêu giờ lâu xa";
const COUNTED: &str =
    "giờ ngày người tuổi lần viên tháng tuần tiếng phút năm cái đứa con bữa ly cốc";
const WHICH: &str = "ca phòng lúc khi ngày hôm giờ bác ông bà cụ thuốc loại cái người thế như chỗ bên giường tầng món bữa tháng năm buổi nơi việc chuyện nước màu cô anh chị bạn số kiểu cách lớp nhà xe tuần thứ";
/// khi nào hạ sốt thì ..., ai đó giúp tôi nhé
const GOES_ON: &str = "thì nếu mà đấy nấy đó hãy sẽ nhé nha đi";
const ASKING: &str = "gì ai đâu nào sao mấy bao hay chăng";
const MIDDLE: [(&str, &str); 5] = [
    ("mấy", "giờ"),
    ("ở", "đâu"),
    ("đi", "đâu"),
    ("tại", "sao"),
    ("đâu", "rồi"),
];
const TOLD: &str = "rồi đã sẽ đang xin dạ vâng tôi";
/// trà hay cà phê, nằm hay ngồi: two of a kind
const CHOICE: [&str; 8] = [
    "trà cà sữa nước cháo cơm mì phở bánh súp thịt cá trứng rau",
    "nóng lạnh ấm nguội",
    "sáng trưa chiều tối nay mai ngày hôm",
    "trái phải trên dưới trong ngoài",
    "trước sau",
    "nằm ngồi đứng",
    "to nhỏ lớn nhiều ít",
    "đặc loãng mềm cứng",
];

fn is(set: &str, w: &str) -> bool {
    set.split(' ').any(|x| x == w)
}

/// `said`: what was heard, `read`: the same after all other rules. The capital letter and
/// the mark for it, or `read` as it is.
pub fn mark(said: &str, read: &str) -> String {
    let written = |c: char| ".,!?;:…\n\"()".contains(c) || c.is_uppercase();
    if said.contains(written) {
        return read.to_string();
    }
    if !read.ends_with(|c: char| c.is_alphanumeric() || c == '%') {
        // ai vẫn chưa tắm?: a rule has put the mark, the capital letter is still missing
        return if read.ends_with(['?', '.']) {
            capital(read)
        } else {
            read.to_string()
        };
    }
    let last = [". ", "? ", "! "]
        .iter()
        .filter_map(|m| read.rfind(m).map(|i| i + m.len()))
        .max()
        .unwrap_or(0);
    let low = read[last..].to_lowercase();
    let end = end(&low.split_whitespace().collect::<Vec<_>>());
    if end.is_empty() && last == 0 {
        return read.to_string();
    }
    capital(read) + end
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    let first: String = c
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    first + c.as_str()
}

fn end(w: &[&str]) -> &'static str {
    let n = w.len();
    if n == 0 {
        return "";
    }
    let any = |r: std::ops::Range<usize>, set: &str| w[r].iter().any(|x| is(set, x));
    let inside = |r: std::ops::Range<usize>| {
        let s = &w[r];
        s.iter().any(|x| is(INSIDE, x))
            || s.windows(2)
                .any(|p| INSIDE_PAIR.contains(&p.join(" ").as_str()))
    };
    let trail = |tail: &dyn Fn(&str) -> bool| n - w.iter().rev().take_while(|x| tail(x)).count();
    let k = trail(&|x| x == "ạ" || is(CALL, x));
    if n >= 3 && k > 0 && matches!(w[k - 1], "à" | "hả" | "hử" | "hở" | "ư") {
        return "?";
    }
    let e = trail(&|x| is(TAIL, x) || is(CALL, x));
    if e == 0 {
        return "";
    }
    let asks = |yes: bool| if yes { "?" } else { "" };
    // em không, dạ chưa: an answer; đau không, ăn chưa asks
    let alone = e == 2 && (is(CALL, w[0]) || is("tôi mình dạ vâng", w[0]));
    if w[e - 1] == "không" {
        return asks(e >= 2 && !alone && !inside(0..e - 1) && !is(BEFORE_NO, w[e - 2]));
    }
    if w[e - 1] == "chưa" {
        return asks(e >= 2 && !alone && !inside(0..e - 1) && !is(BEFORE_YET, w[e - 2]));
    }
    if let Some(a) = asking(w, e) {
        return asks(!any(0..a, NOT_ASKED) && !inside(0..a));
    }
    let at = |i: usize| w.get(i).copied().unwrap_or("#");
    // bác ơi, chị Lan ơi
    let f = match (is(CALL, w[0]), at(1), at(2)) {
        (true, "ơi", _) => 2,
        (true, _, "ơi") => 3,
        _ => 0,
    };
    let (x, y) = (at(f), at(f + 1));
    let first = matches!(x, "ai" | "sao")
        || x == "bao" && is(MUCH, y)
        || matches!(
            (x, y),
            ("mấy", "giờ") | ("khi", "nào") | ("tại" | "vì", "sao") | ("có", "phải")
        );
    if first && !any(f + 1..n, NOT_ASKED) && !any(f + 1..n, GOES_ON) && !inside(f..n) {
        return "?";
    }
    let middle = |i: usize| {
        MIDDLE.contains(&(w[i], w[i + 1])) || (w[i], w[i + 1], at(i + 2)) == ("từ", "bao", "giờ")
    };
    if let Some(i) = (0..n - 1).find(|&i| middle(i)) {
        return asks(!any(0..i, NOT_ASKED) && !any(i + 2..n, NOT_ASKED) && !inside(0..n));
    }
    if either(w) {
        return "?";
    }
    if any(0..n, ASKING) || is("chứ nhỉ sao không chưa à hả hử hở ư", w[n - 1]) {
        return "";
    }
    // con trai ông sống ở Osaka ạ: told or asked, nobody can say; em làm rồi ạ is told
    if w[n - 1] == "ạ" && !any(0..n, TOLD) && !matches!(w[0], "em" | "cháu" | "con") {
        return "";
    }
    "."
}

/// trà nóng hay trà lạnh, uống trước ăn hay sau ăn: a short sentence with the same word on both sides of hay
fn either(w: &[&str]) -> bool {
    let e = w.len()
        - w.iter()
            .rev()
            .take_while(|x| **x == "ạ" || is(CALL, x))
            .count();
    if w.len() > 12 || e < 3 {
        return false;
    }
    let Some(i) = (1..e - 1).rev().find(|&i| w[i] == "hay") else {
        return false;
    };
    let not = |x: &&str| {
        *x == "hay" || is(NOT_ASKED, x) || is("liệu biết rõ luận cần nếu khi để các những", x)
    };
    e - i <= 5
        && !w[..i].iter().any(not)
        && !w[i + 1..e].iter().any(|x| matches!(*x, "cũng" | "đều"))
        && w[i.saturating_sub(4)..i]
            .iter()
            .any(|x| *x == w[i + 1] || CHOICE.iter().any(|c| is(c, x) && is(c, w[i + 1])))
}

/// Where the question word at the end begins (mấy giờ, bao lâu rồi, ca nào).
fn asking(w: &[&str], e: usize) -> Option<usize> {
    let before = |k: usize| if e > k { w[e - 1 - k] } else { "^" };
    let (x, p, b) = (w[e - 1], before(1), before(2));
    if x == "rồi" && p == "lâu" && b == "bao" {
        return Some(e - 3);
    }
    if p == "bao" && is(MUCH, x) || p == "khi" && x == "nào" {
        return Some(e - 2);
    }
    if b == "bao" && p == "nhiêu" {
        return Some(e - 3);
    }
    if p == "mấy" && is(COUNTED, x) {
        return Some(e - 2);
    }
    match x {
        "nào" => is(WHICH, p).then(|| e - 2),
        "sao" => is(HOW, p).then(|| e - 2),
        // có gì đâu, có đau đâu
        "đâu" => (p != "gì" && !w[..e - 1].contains(&"có")).then(|| e - 1),
        "gì" | "ai" | "mấy" => Some(e - 1),
        _ => None,
    }
}
