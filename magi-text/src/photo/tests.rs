use super::page::{read, read_rows, write_grid, write_rows};
use super::*;

/// A line of characters `size` wide; "_" is an empty place.
fn row(block: i32, text: &str, left: i32, top: i32, size: i32) -> Row {
    let at = |i: usize| left + i as i32 * size;
    let one = |(i, c): (usize, char)| Char {
        text: c.to_string(),
        left: at(i),
        top,
        right: at(i + 1),
        bottom: top + size,
        sure: 0.9,
        struck: false,
        maybe: false,
    };
    let chars = text.chars().enumerate().filter(|(_, c)| *c != '_');
    let chars: Vec<Char> = chars.map(one).collect();
    let place = [left, top, at(text.chars().count()), top + size];
    Row::new(block, Line::new(&text.replace('_', ""), place, chars))
}

fn strike(r: &Row, places: std::ops::Range<usize>, sure: bool) -> Row {
    let mut line = Line::clone(&r.line);
    for c in &mut line.chars[places] {
        (c.struck, c.maybe) = (sure, !sure);
    }
    Row::new(r.block, line)
}

fn text(rows: &[Row]) -> String {
    lines::join(&lines::blocks(rows)).replace('\n', "/")
}

/// Three columns, each a block of the recogniser.
fn table() -> Vec<Row> {
    let columns = [
        (0, ["時刻", "7:30", "12:00", "18:00"]),
        (200, ["血圧", "138/82", "120/70", "125/80"]),
        (450, ["薬", "朝の薬", "昼の薬", "夕の薬"]),
    ];
    let mut out = Vec::new();
    for (block, (left, cells)) in (0..).zip(columns) {
        for (y, cell) in (0..).zip(cells) {
            out.push(row(block, cell, left, y * 50, 30));
        }
    }
    out
}

#[test]
fn a_table_read_column_by_column_comes_row_by_row() {
    let rows = order::order(&table()).expect("a table");
    let want = "時刻/血圧/薬/7:30/138/82/朝の薬/12:00/120/70/昼の薬/18:00/125/80/夕の薬";
    assert_eq!(text(&rows), want);
    // already row by row: left as it is
    assert!(order::order(&rows).is_none());
    let cells = order::cells(&rows).expect("a table to copy");
    assert_eq!(cells[1], ["7:30", "138/82", "朝の薬"]);
}

#[test]
fn a_wrapped_sentence_is_one_line_and_a_list_is_not() {
    let wrapped = [
        row(1, "夕方にもう一度確かめて、変わりが", 0, 0, 30),
        row(1, "あれば伝えてください", 0, 40, 30),
    ];
    assert_eq!(
        text(&wrapped),
        "夕方にもう一度確かめて、変わりがあれば伝えてください"
    );
    let list = [
        row(1, "①手洗いとうがい", 0, 0, 30),
        row(1, "②お部屋の換気", 0, 40, 30),
    ];
    assert_eq!(text(&list), "①手洗いとうがい/②お部屋の換気");
}

#[test]
fn a_correction_takes_the_place_of_what_was_crossed_out() {
    let rows = [
        strike(&row(1, "入浴は火曜日です", 0, 40, 30), 3..4, true),
        row(2, "水", 95, 20, 16),
    ];
    let kept = marks::apply(&rows);
    assert_eq!(text(&kept.rows), "入浴は水曜日です");
    assert_eq!(kept.removed, ["火→水"]);
}

#[test]
fn furigana_are_no_sentence_and_doubtful_words_are_asked_about() {
    let rows = [
        row(1, "にゅうよく", 0, 24, 12),
        strike(&row(2, "入浴は明日です", 0, 40, 30), 3..5, false),
    ];
    assert_eq!(text(&marks::apply(&rows).rows), "入浴は明日です");
    assert_eq!(marks::maybe(&rows), ["明日"]);
    let less = marks::with_maybe(&rows).expect("doubtful");
    let less = marks::apply(&less);
    assert_eq!(less.removed, ["明日"]);
    assert!(text(&less.rows).ends_with("入浴はです"));
}

#[test]
fn the_words_of_two_cells_stay_apart() {
    let (w, h) = (600, 400);
    let mut grey = vec![240u8; w * h];
    for y in [40, 140, 240] {
        grey[y * w + 40..y * w + 560].fill(90);
    }
    for x in [40, 200, 560] {
        (40..=240).for_each(|y| grey[y * w + x] = 90);
    }
    let grid = grid::find(&grey, w, h);
    assert_eq!((grid.across.len(), grid.down.len()), (3, 3));
    // one line of the recogniser over both cells
    let rows = [
        row(1, "05:30おやつを召し上がる", 50, 60, 30),
        row(1, "16:00夕食を召し上がる", 50, 160, 30),
    ];
    let scale = 1f64.to_bits().to_string();
    let out = read(&write_rows(&rows), true, &write_grid(&grid), &scale).expect("read");
    let parts: Vec<&str> = out.split('\u{1d}').collect();
    assert_eq!(parts[0], "1");
    assert_eq!(parts[2], "1,0,0;2,0,1;3,1,0;4,1,1;");
    assert_eq!(
        parts[6],
        "05:30\nおやつを召し上がる\n16:00\n夕食を召し上がる"
    );
}

#[test]
fn rows_are_read_as_written() {
    let rows = [strike(&row(3, "138/82", 5, 7, 20), 1..3, true)];
    let written = write_rows(&rows);
    let back = read_rows(&written).expect("rows");
    assert_eq!(back[0].line, rows[0].line);
    assert!(read_rows("3\u{1f}a").is_none());
}

/// What is offered for a text, as "place before>after".
fn offers(found: &[fix::Candidate]) -> Vec<String> {
    let one = |c: &fix::Candidate| format!("{} {}>{}", c.start, c.before, c.after);
    found.iter().map(one).collect()
}

#[test]
fn shapes_that_give_a_misreading_away() {
    let found = |text: &str| offers(&shapes::find(text, &[], None));
    assert_eq!(found("7:30\n13|15"), ["5 13|15>13:15"]);
    assert_eq!(found("7:30\n0645"), ["5 0645>0645"]);
    assert_eq!(found("SpO2 9336"), ["5 9336>9336"]);
    assert_eq!(found("05mg"), ["0 05>0.5"]);
    assert_eq!(found("触らなでください"), ["0 触らな>触らない"]);
    assert_eq!(found("ひらがなでください"), Vec::<String>::new());
    assert_eq!(found("血圧138/82 体温36.5"), Vec::<String>::new());
    // a room number of a table is no time
    let cells = [["時刻", "部屋"], ["7:30", "1012"]].map(|r| r.map(str::to_string).to_vec());
    let text = "時刻\n部屋\n7:30\n1012";
    assert_eq!(offers(&shapes::find(text, &[], Some(&cells))).len(), 0);
}

#[test]
fn an_answer_becomes_small_changes_and_no_new_wording() {
    let text = "専問の先生に相談する\nお茶を飲まない";
    let (chunks, short) = fix::chunks(text);
    assert_eq!((chunks.len(), chunks[0].to, short), (1, 2, false));
    let of = |answer: &str| offers(&fix::candidates(text, 0, 2, answer).expect("lines"));
    assert_eq!(
        of("1: 専門の先生に相談する\n2: お茶を飲まない"),
        ["1 問>門"]
    );
    // a "not" is never left out, and a new wording is no misreading
    assert!(of("2: お茶を飲ま\n1: 病院の人に聞いてみましょう").is_empty());
    // numbered anew
    assert_eq!(of("(5) 専門の先生に相談する"), ["1 問>門"]);
    assert!(fix::candidates(text, 0, 3, "").is_none());
}

#[test]
fn a_second_reading_is_offered_for_numbers_and_what_was_read_badly_is_shown() {
    let r = row(1, "朝食後に15mg", 0, 0, 30);
    let mut chars: Vec<(usize, Char)> = r.line.chars.iter().map(|c| (1, c.clone())).collect();
    let text = &r.line.text;
    let found = second::find(text, &chars, &[Some("朝食後に75mg")], &[]);
    assert_eq!(offers(&found), ["4 1>7"]);
    assert!(second::find(text, &chars, &[Some("朝食后に15mg")], &[]).is_empty());
    chars[1].1.sure = 0.3;
    let only: Vec<Char> = chars.into_iter().map(|c| c.1).collect();
    assert_eq!(offers(&fix::doubtful(text, &only, &found)), ["1 食>食"]);
}

#[test]
fn no_change_leaves_half_a_character() {
    let found = fix::candidates("𠮷野さんは専問", 0, 1, "1: 𠮟野さんは専門").expect("lines");
    assert_eq!(offers(&found), ["7 問>門"]);
}

#[test]
fn a_phrase_misread_by_a_few_letters() {
    let books = "決めずに、管理者へ相談してください。\n日誌に名前を書かないでください\n二人で介助してください";
    let fixed = |text: &str| {
        let found = phrases::find(text, books.split('\n'));
        found
            .iter()
            .map(|c| format!("{} {}>{}", c.start, c.before, c.after))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        fixed("・決めすに管理者へ相談してくたさい"),
        "3 すに管理者へ相談してくた>ずに、管理者へ相談してくだ"
    );
    assert_eq!(
        fixed("日誌に名前を書いてください\n一人で介助してください"),
        ""
    );
    assert_eq!(phrases::mark_end("① 手を洗う"), "① ".len());
    assert_eq!(phrases::mark_end("①の薬"), 0);
}
