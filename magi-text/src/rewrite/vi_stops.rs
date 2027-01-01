//! ViStops: full stops for Vietnamese speech, which comes without a single mark. A gap is weighed
//! by the words around it: vi_stops.bin holds one signed byte for each of 2^20 boxes (CRC-32 of
//! the clue). The table is a copy of app/src/main/resources/jane/vi_stops.bin.

static TABLE: &[u8; 1 << 20] = include_bytes!("../rules/vi_stops.bin");
const LINE: i32 = 44;
const ASKED_FOR: i32 = 32;
const LONGEST: usize = 24;
const PERSON: &str =
    "bà ông cụ bác cô chú anh chị em con cháu tôi mình chúng mẹ bố ba má họ nó cậu tớ ta";
const GOES_ON_AFTER: &str = "đỡ cho giúp mời tới ơi và của là thì nếu khi để đừng đã đang sẽ phải bị mà kẻo dìu nhờ xin bảo báo";
const GOES_ON_WITH: &str = "nên và nhưng mà để kẻo thì là rồi hoặc hay vì do khi nếu ạ nhé nha à đấy đó sau quá một hai ba bốn năm sáu bảy tám chín mười trăm nghìn lại khoảng vậy thấp";
const POLITE: &str = "ạ nhé à ơi nha";
const CANNOT_ENDS: &str = "# nữa luôn ạ nên vì do tại chỉ toàn phải hả à đâu chị anh";
const ASKED: &str = "chưa à hả nhỉ";
const DO: &str = "báo lấy gọi đỡ dìu dọn rót lau đo xoa thay nhắc mang đưa đắp bật tắt mở đóng cho ra xem kiểm giữ đừng để cởi mặc rửa đút mau chờ";
const REQUEST_ENDS: &str = "đi với nhé em giùm ngay liền";
const HELPER: &str = "chị anh em cô chú bạn cháu con";
const AND_THEN: &str = "uống ăn ngủ về đi mới hãy tắm nằm ngồi ép thổi";
const NUMBER: &str = "không một hai ba bốn năm sáu bảy tám chín mười mươi trăm nghìn";
/// never the first word of a sentence, and what a number counts
const IN_NUMBER: &str = "lăm nhăm mốt mươi chục rưỡi rưởi phẩy phảy linh lẻ ngàn";
const COUNTED: &str = "tư chấm phết đơn mi mili mililít mililit miligam miligram microgam micro xi cc ml mg mcg gam gram li lít ly ký kí ki kg cân tạ độ phần xăng centimet cm mm mét phân viên giọt gói ống lọ muỗng thìa cốc chén bát tô miếng cái chiếc mũi liều bước vòng cây tấm lần lượt người tuổi tiếng giờ phút giây ngày tuần tháng đồng triệu tỷ phòng giường nhịp yên đô xê gờ trên hộp vỉ chai túi lon ca lượt ngụm bữa";
const DATE: &str = "năm tháng ngày thứ lúc hôm sáng trưa chiều tối đêm";
const BEWARE: &str = "cẩn coi chào thành";
const LAID: &str = "nằm ngồi uống ăn đi dậy đứng nghỉ mặc xuống ngủ";
const HARM: &str = "ngã té cảm sặc nghẹn trượt bỏng";
const SIDED: &str = "ngực tay chân mắt tai bên vai hông mông đùi sườn";
const HEARD: &str = "hiểu rõ nghe thấy";
const MEAL: &str = "trước sau giữa mỗi từng các";
const MEDICINE: &str = "hạ giảm kháng an nhỏ bổ xịt huyết tiểu";
const READ: &str = "mạch spo2 oxy huyết nhịp đường nhiệt thân cân";
const WHOSE: &str = "của áp huyết tim thở độ nhiệt nặng ấy này kia nội ngoại";
const BED: &str = "phòng giường";
const OF_SHIFT: &str = "ai mấy khi bao có thiếu đến đã";
const SPEAKER: &str = "em cháu con tôi mình";
const SAID_ALL: &str = "quá rồi lắm xong";
const MY_TURN: &str = "làm lo dọn rửa lau";
const OF_TIME: &str = "ngày hôm tiếng giờ buổi bữa tuần tháng";
const WAY: &str = "ra vào lên xuống";
const HOLD: &str = "vịn bám nắm cầm tựa giữ";
const FEELS: &str = "nóng lạnh rét mệt run khát đói ướt bẩn lệch đau";
const WENT_WRONG: &str = "lệch ướt bẩn rơi tuột nguội đổ tràn";
const TO_DO: &str = "bỏ đắp lấy mở bật tắt thay chỉnh kéo cởi mặc lau dọn";
const ANY: &str = "nào gì đâu mấy ai sao";
const FOR_ME: &str = "giúp hộ giùm dùm";
const DONE_TO: &str =
    "đỡ dìu lau rửa cắt thay xoa chải gãi bế nâng kê kéo cởi mặc đắp gội sấy cạo bôi dán băng mang đeo tháo giữ nhấc đút đẩy";
const BODY: &str = "chân tay lưng đầu bụng vai cổ người";
const NOT_TOLD: &str = "bỏ_ăn bỏ_bữa bỏ_cơm bỏ_uống bỏ_thuốc bỏ_đi bỏ_về bỏ_ngủ bỏ_làm bỏ_cuộc bỏ_dở lấy_tay lấy_cớ bật_khóc tắt_thở kéo_dài kéo_đến kéo_theo mặc_kệ";
const WHEN: &str = "hôm sáng trưa chiều tối đêm bây lúc";
const HOW_IT_IS: &str = "cao thấp tốt ổn tăng giảm tụt bình yếu nhanh chậm hơi rồi vẫn xuống lên đo đều đẹp kém được có không chưa đã đang";

fn is(set: &str, w: &str) -> bool {
    set.split(' ').any(|x| x == w)
}

fn capital(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

pub fn restore(t: &str) -> String {
    if t.contains(|c| ".,!?;:…\n\"()".contains(c)) {
        return t.to_string();
    }
    let said: Vec<&str> = t.split(' ').filter(|w| !w.is_empty()).collect();
    if said.len() < 4 || said.len() > LONGEST {
        return t.to_string();
    }
    let lower: Vec<String> = said.iter().map(|w| w.to_lowercase()).collect();
    let w: Vec<&str> = lower.iter().map(String::as_str).collect();
    let mut out = said[0].to_string();
    let mut last = 0;
    for i in 1..w.len() {
        let told = told_to(&w, i);
        let line = if told || asked_for(&w, i, last) {
            LINE - ASKED_FOR
        } else {
            LINE
        };
        if may_end(&w, i, last)
            && (to_do(&w, i, last)
                || weight(&w, i, last) >= line
                || told && weight(&w, i + 1, last) >= line)
        {
            out.push_str(if is(ASKED, w[i - 1]) { "? " } else { ". " });
            out.push_str(&capital(said[i]));
            last = i;
        } else {
            out.push(' ');
            out.push_str(said[i]);
        }
    }
    if last == 0 {
        t.to_string()
    } else {
        out
    }
}

/// bà lạnh | đắp thêm chăn, bác nằm lệch rồi | chỉnh lại: how he is, then what to do
fn to_do(w: &[&str], i: usize, last: usize) -> bool {
    // bà mệt bỏ ăn, bác đau kéo dài: what he does and how it goes on, no request
    let next = w.get(i + 1).copied().unwrap_or("");
    let bad = matches!(w[last], "bác" | "ông" | "bà" | "cụ")
        && (i - last == 2 && is(FEELS, w[i - 1])
            || i - last == 3 && is(FEELS, w[last + 1]) && is(BODY, w[i - 1]))
        && !is(NOT_TOLD, &format!("{}_{next}", w[i]));
    is(TO_DO, w[i])
        && (bad
            || i - last >= 3 && w[i - 1] == "rồi" && is(WENT_WRONG, w[i - 2])
            || i - last >= 2 && w[i - 1] == "lệch" && w[i] == "chỉnh")
}

fn may_end(w: &[&str], i: usize, last: usize) -> bool {
    let (left, right) = (i - last, w.len() - i);
    let (before, next, first) = (w[i - 1], w[i], w[last]);
    if left < 2 || right < 2 || is(GOES_ON_AFTER, before) || is(GOES_ON_WITH, next) {
        return false;
    }
    if goes_on(w, i, last) || per_week(w, i, last) || value_to_come(w, i, last) {
        return false;
    }
    // tiêm hai mươi | lăm đơn vị insulin: 25 units came out as "the 20th injection"
    let number = is(NUMBER, before)
        || is(IN_NUMBER, before)
        || before == "tư"
        || before.starts_with(char::is_numeric);
    if is(IN_NUMBER, next) || is(COUNTED, next) && number {
        return false;
    }
    // hẹn khám ngày mười hai tháng | tư có hẹn: April, Wednesday
    if next == "tư" && matches!(before, "tháng" | "thứ") {
        return false;
    }
    // trước | bữa ăn, thuốc | hạ sốt
    if next == "bữa" && is(MEAL, before) || before == "thuốc" && is(MEDICINE, next) {
        return false;
    }
    // năm xê | xê, năm gờ | ram; a telephone number: ba | không năm
    if next == "xê" && before == "xê"
        || next == "ram" && before == "gờ"
        || next == "không" && is(NUMBER, before) && w.get(i + 1).is_some_and(|y| is(NUMBER, y))
    {
        return false;
    }
    // chưa bà chưa uống thuốc: cut behind chưa it becomes "drink it"
    if matches!(before, "chưa" | "không") && !is(PERSON, next) {
        return false;
    }
    let zero = next == "không" && matches!(w.get(i + 1), Some(&("trăm" | "phẩy" | "phảy")));
    if next.starts_with(char::is_numeric) || zero {
        return false;
    }
    // bác nào huyết áp trên một trăm sáu mươi thì nghỉ tắm: whoever ...; cut behind nào it becomes a question with the answer "no"
    if before == "nào" && w[i..].contains(&"thì") {
        return false;
    }
    // năm hai nghìn không trăm mười bà bị ngã
    if is(DATE, first) && (is(NUMBER, before) || before.starts_with(char::is_numeric)) {
        return false;
    }
    // phòng 2 | hôm nay có khách: the room alone is no sentence; phòng 3 | bác Lan bị ngã is
    if is(BED, w[last]) && left <= 3 && is_number(before) && !is(PERSON, next) {
        return false;
    }
    // gọi cấp cứu rồi ép tim: call, then press
    if before == "rồi" && w[(last + 2).min(i)..i].contains(&"gọi") {
        return false;
    }
    // bà ăn rồi uống thuốc: "and then"
    if before == "rồi" && is(AND_THEN, next) && w.get(i + 1) != Some(&"nhanh") {
        return false;
    }
    if first == "để" {
        return false;
    }
    if left == 2 {
        // bác đi đứng cẩn thận, bác thôi hút thuốc đi
        let person = is(PERSON, first);
        if is(BEWARE, first)
            || person && (is(PERSON, before) || matches!(before, "ta" | "đi" | "thôi"))
        {
            return false;
        }
    }
    !(right == 2 && is(PERSON, next) && is(POLITE, w[i + 1]))
}

/// tay em bẩn, chị mở cửa giúp em; tôi ở đây, anh hãy gọi: the one who is asked begins the next sentence
fn told_to(w: &[&str], i: usize) -> bool {
    let next = w.get(i + 1).copied().unwrap_or("#");
    is(HELPER, w[i])
        && (i == 0 || w[i - 1] != "ơn")
        && (next == "hãy" || is(DO, next) && is(REQUEST_ENDS, w[w.len() - 1]))
}

/// một tuần đi | bệnh viện 3 lần: three times a week, cut behind đi it came out as "a week in
/// hospital".
fn per_week(w: &[&str], i: usize, last: usize) -> bool {
    let k = if is(PERSON, w[last]) { last + 1 } else { last };
    let at = |k: usize| w.get(k).copied().unwrap_or("#");
    if !matches!(at(k), "một" | "1")
        || !matches!(at(k + 1), "ngày" | "tuần" | "tháng" | "năm")
        || matches!(
            at(k + 2),
            "nay" | "qua" | "trước" | "sau" | "nữa" | "rồi" | "này" | "tới" | "đầu"
        )
    {
        return false;
    }
    (i..w.len().saturating_sub(1).min(last + 12)).any(|j| {
        w[j + 1] == "lần"
            && (is(NUMBER, w[j]) || w[j] == "mấy" || w[j].starts_with(char::is_numeric))
    })
}

/// huyết áp của bác | hôm nay trăm hai, đường huyết | bác Hà 180: the reading's number is still to come.
fn value_to_come(w: &[&str], i: usize, last: usize) -> bool {
    let at = |k: usize| w.get(k).copied().unwrap_or("#");
    if !is(READ, w[last]) {
        return false;
    }
    let mut k = last + 1;
    while k < w.len()
        && (is(WHOSE, w[k])
            || is(PERSON, w[k])
            || is(PERSON, w[k - 1]) && ![HOW_IT_IS, WHEN, BED].iter().any(|s| is(s, w[k])))
    {
        k += 1;
    }
    if k - last > 6 {
        return false;
    }
    if is(BED, at(k)) {
        k += if at(k + 1) == "số" { 3 } else { 2 };
        // giường mười lăm | một trăm tám
        while is(IN_NUMBER, at(k)) && at(k) != "trăm" {
            k += 1;
        }
    } else if is(WHEN, at(k)) {
        k += 2;
    }
    if at(k) == "là" {
        k += 1;
    }
    i <= k && is_number(at(k)) && at(k + 1) != "người"
}

fn is_number(x: &str) -> bool {
    is(NUMBER, x) || x.starts_with(char::is_numeric)
}
/// The two words around the gap belong together.
fn goes_on(w: &[&str], i: usize, last: usize) -> bool {
    let at = |k: usize| w.get(k).copied().unwrap_or("#");
    let b = if i >= last + 2 { w[i - 2] } else { "^" };
    let (a, x, y) = (w[i - 1], w[i], at(i + 1));
    let number = |v: &str| is(NUMBER, v) || v.starts_with(char::is_numeric);
    // không được đứng dậy kẻo ngã: cut behind được it becomes "stand up"
    if i - last == 2 && b == "không" && a == "được" || is(NUMBER, w[last]) && a == "sau" {
        return true;
    }
    if told_to(w, i - 1) {
        return true;
    }
    // ca sáng ai làm, ca của em mấy giờ bắt đầu, ca nào em cũng làm được: the shift that is asked about is no sentence
    if w[last] == "ca"
        && i - last <= 7
        && !is(SAID_ALL, a)
        && (is(OF_SHIFT, x) || a == "nào" && (y == "cũng" || at(i + 2) == "cũng"))
    {
        return true;
    }
    // anh tuấn xin lỗi em rồi, ông kato cảm ơn em nhiều, bà suzuki xin em một cốc nước; tôi xin lỗi chị ấy rồi; đi một mình được không ạ
    let thanks = matches!(x, "cảm" | "cám") && y == "ơn" || x == "xin" && y == "lỗi";
    if i - last <= 3
        && (x == "xin" && is(SPEAKER, y)
            || thanks
                && (is(SPEAKER, at(i + 2)) || w[w.len() - 1] == "chưa" && is(PERSON, at(i + 2))))
    {
        return true;
    }
    // chị ơi để đó | em làm: leave it to me; con trai | bác nhờ em: your son
    if b == "để"
        && matches!(a, "đó" | "đấy" | "đây")
        && (is(SPEAKER, x) || is(PERSON, x))
        && is(MY_TURN, y)
        || b == "con" && matches!(a, "trai" | "gái" | "dâu" | "rể") && is(PERSON, x)
    {
        return true;
    }
    if a == "lỗi" && is(PERSON, x) && y == "ấy" || a == "được" && x == "không" && is(POLITE, y)
    {
        return true;
    }
    // chưa đi | đại tiện; dùng khung tập đi | hãy quan sát: the walker
    if a == "đi"
        && (x == "đại" && y == "tiện" || b == "tập" && i - last >= 3 && w[i - 3] == "khung")
    {
        return true;
    }
    // ba ngày rồi | bác chưa đi ngoài: it became "after three days"
    let not_yet = |k: usize| matches!(at(k), "chưa" | "không");
    if a == "rồi"
        && is(PERSON, x)
        && (3..=4).contains(&(i - last))
        && is(OF_TIME, b)
        && (number(w[i - 3]) || matches!(w[i - 3], "mấy" | "vài"))
        && (not_yet(i + 1) || not_yet(i + 2))
    {
        return true;
    }
    // bác nhổ | ra đi ạ, đeo tạp dề | vào đi em; vịn thanh này | đứng lên nào
    if is(WAY, x)
        && y == "đi"
        && !is(SAID_ALL, a)
        && (i + 2 == w.len() || i + 3 == w.len() && (is(POLITE, w[i + 2]) || is(PERSON, w[i + 2])))
    {
        return true;
    }
    if x == "đứng"
        && matches!(y, "lên" | "dậy")
        && (is(HOLD, w[last]) || is(HOLD, at(last + 1)))
        && !is(SAID_ALL, a)
    {
        return true;
    }
    // bà ngã rồi, đi nhanh lên; chào bà, hôm nay bà khỏe không
    if a == "đi" && x == "nhanh" || b == "hôm" && matches!(a, "nay" | "qua") && is(PERSON, x) {
        return true;
    }
    // không là ngã đấy: a sentence that begins with không is read as the answer "no"
    if x == "không" && matches!(y, "lại" | "là" | "thì") {
        return true;
    }
    // bà đứng dậy | không được, em mở cửa | không được nên gọi thợ: cannot; cut, it became "stand up. No!"
    if x == "không"
        && y == "được"
        && is(CANNOT_ENDS, at(i + 2))
        && !matches!(w[last], "đừng" | "thôi")
    {
        return true;
    }
    // tối nào | ông cũng mất ngủ, cái gì | bà cũng ăn: every night, anything; thịt này | ôi rồi: gone bad; đỡ lưng | bà giúp em: do it to her for me
    if is(ANY, a) && (y == "cũng" || at(i + 2) == "cũng" || at(i + 3) == "cũng")
        || x == "ôi" && y == "rồi"
    {
        return true;
    }
    if is(PERSON, x)
        && is(FOR_ME, y)
        && i + 3 == w.len()
        && (is(SPEAKER, w[i + 2]) || is(PERSON, w[i + 2]))
        && is(DONE_TO, w[last])
    {
        return true;
    }
    // cho bà nằm xuống; đường huyết có bốn mươi, bà lơ mơ rồi
    if is(PERSON, a) && a != "mình" && (b == "cho" && is(LAID, x) || number(b)) {
        return true;
    }
    // dán vào ngực phải; ngã bây giờ; bà hiểu con nói gì không
    if is(SIDED, a) && matches!(x, "phải" | "trái") || is(HARM, a) && x == "bây" {
        return true;
    }
    if is(HEARD, a) && b != "không" && (y == "nói" || at(i + 2) == "nói") {
        return true;
    }
    if x == "giúp" && !matches!(a, "rồi" | "quá") {
        return true;
    }
    matches!((a, x), ("phanh", "xe") | ("người", "tránh"))
        || matches!((x, y), ("từ", "từ") | ("xin", "nghe") | ("không", "quá"))
        || x == "còn" && number(y)
}

/// bà lạnh lấy chăn cho bà đi: how she is, then what to do
fn asked_for(w: &[&str], i: usize, last: usize) -> bool {
    is(DO, w[i])
        && (w[i] == "đừng" || is(REQUEST_ENDS, w[w.len() - 1]))
        && !is(HELPER, w[last])
        && !is(DO, w[last])
}

fn weight(w: &[&str], i: usize, last: usize) -> i32 {
    let at = |k: usize| w.get(k).copied().unwrap_or("#");
    let back = |n: usize| if i >= last + n { w[i - n] } else { "^" };
    let (a, b, c) = (w[i - 1], back(2), back(3));
    let (x, y, z, s) = (at(i), at(i + 1), at(i + 2), at(last));
    let d = i - last;
    [
        format!("a {a}"),
        format!("x {x}"),
        format!("ba {b} {a}"),
        format!("xy {x} {y}"),
        format!("cba {c} {b} {a}"),
        format!("xyz {x} {y} {z}"),
        format!("ax {a} {x}"),
        format!("bax {b} {a} {x}"),
        format!("axy {a} {x} {y}"),
        format!("b {b}"),
        format!("y {y}"),
        format!("d {}", d.min(8)),
        format!("e {}", (w.len() - i).min(6)),
        format!("ad {a} {}", d.min(4)),
        format!("s {s} {}", d.min(6)),
        format!("sx {s} {x}"),
    ]
    .iter()
    .map(|clue| TABLE[(crc32(clue.as_bytes()) & ((1 << 20) - 1)) as usize] as i8 as i32)
    .sum()
}

/// java.util.zip.CRC32
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}
