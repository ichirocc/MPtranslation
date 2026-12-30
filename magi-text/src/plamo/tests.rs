//! The way of a sentence with a made-up model (sentences of our own); the Java's answers are compared by
//! tools/plamo_parity.sh.
use super::asked::{self, Ask};
use super::*;
use std::collections::VecDeque;

/// Answers in turn; what was asked of it, "slot max_tokens prompt".
#[derive(Default)]
struct Model {
    answers: VecDeque<Result<String, Fail>>,
    asked: Vec<String>,
    rescue: Option<String>,
    waits: bool,
    now: i64,
}

impl Model {
    fn saying(answers: &[&str]) -> Model {
        Model {
            answers: answers.iter().map(|a| Ok(a.to_string())).collect(),
            now: 1_000_000,
            ..Model::default()
        }
    }
}

impl Host for Model {
    fn now(&mut self) -> i64 {
        self.now
    }
    fn complete(&mut self, c: &Call) -> Result<String, Fail> {
        self.asked
            .push(format!("{} {} {}", c.slot, c.max_tokens, c.prompt));
        self.answers.pop_front().unwrap_or(Ok(String::new()))
    }
    fn unread(&mut self, _: i32, _: &str) -> i32 {
        -1
    }
    fn backlog(&mut self) -> bool {
        self.waits
    }
    fn far(&mut self, _: &str, _: &str, _: &str, _: &[Turn]) -> Option<String> {
        None
    }
    fn alone(&mut self, _: &str, _: &str, text: &str) -> Option<String> {
        self.asked.push(format!("alone {text}"));
        Some("पानी पर्छ।".to_string())
    }
    fn rescue(&mut self, _: &str, _: &str, _: &str) -> Result<Option<String>, Fail> {
        Ok(self.rescue.take())
    }
    fn parts(&mut self, _: &str) {}
    fn draw(&mut self, slot: i32, prompt: &str, _: usize) -> Result<String, Fail> {
        self.asked.push(format!("draw {slot} {prompt}"));
        self.answers.pop_front().unwrap_or(Ok(String::new()))
    }
    fn read_ahead(&mut self, _: i32, _: &str) -> Result<bool, Fail> {
        Ok(false)
    }
    fn stop(&mut self) -> bool {
        false
    }
}

fn books() -> Books {
    Books {
        ja_ne: Arc::default(),
        ne_ja: Arc::default(),
        phrases: Arc::default(),
        mine: None,
    }
}

fn say(state: &mut State, model: &mut Model, text: &str, ja: bool) -> Answer {
    state
        .translate(model, &books(), text, ja, Way::default())
        .unwrap()
}

#[test]
fn the_conversation_goes_with_the_next_sentence() {
    let (mut state, mut model) = (
        State::default(),
        Model::saying(&["आज पानी पर्छ।", "छाता लिनुहोस्।"]),
    );
    let first = say(&mut state, &mut model, "今日は雨が降ります。", true);
    assert_eq!(first.text, "आज पानी पर्छ।");
    say(&mut state, &mut model, "傘を持ってください。", true);
    let [one, two] = &model.asked[..] else {
        panic!("{:?}", model.asked)
    };
    assert!(!one.contains("आज पानी पर्छ।"), "{one}");
    assert!(two.contains("आज पानी पर्छ।"), "{two}");
    // and back again by its names, as the app keeps it
    let mut again = State::default();
    for (name, value) in state.parts() {
        assert!(again.set(name, &value), "{name}");
    }
    assert_eq!(again.parts(), state.parts());
}

#[test]
fn an_answer_with_another_number_is_asked_without_the_conversation() {
    let mut state = State::default();
    let mut model = Model::saying(&["आज पानी पर्छ।", "9 बजे आउनुहोस्।", "3 बजे आउनुहोस्।"]);
    say(&mut state, &mut model, "今日は雨が降ります。", true);
    let a = say(&mut state, &mut model, "3時に来てください。", true);
    assert_eq!(a.text, "3 बजे आउनुहोस्।");
    assert!(a.issues.is_empty(), "{:?}", a.issues);
    let again = &model.asked[2];
    assert!(again.starts_with("2 ") && !again.contains("आज पानी"));
}

#[test]
fn a_cancelled_sentence_ends_and_is_not_remembered() {
    let mut model = Model::saying(&[]);
    model.answers.push_back(Err(Fail {
        io: true,
        message: "cancelled".to_string(),
    }));
    let mut state = State::default();
    let way = Way::default();
    let e = state.translate(&mut model, &books(), "今日は雨です。", true, way);
    assert_eq!(e.unwrap_err().message, "cancelled");
    assert!(state.turns.is_empty());
}

#[test]
fn a_line_of_a_photo_stays_out_of_the_conversation() {
    let mut state = State::default();
    let mut model = Model::saying(&["आज पानी पर्छ।"]);
    let way = Way {
        apart: true,
        ..Way::default()
    };
    let a = state.translate(&mut model, &books(), "今日は雨が降ります。", true, way);
    assert_eq!(a.unwrap().text, "आज पानी पर्छ।");
    assert!(state.turns.is_empty());
}

#[test]
fn only_the_larger_model_when_it_is_to_answer_alone() {
    let mut model = Model::saying(&[]);
    let way = Way {
        alone: true,
        ..Way::default()
    };
    let a = State::default().translate(&mut model, &books(), "雨です。", true, way);
    assert_eq!(a.unwrap().text, "पानी पर्छ।");
    assert!(model.asked.iter().all(|a| a.starts_with("alone ")));
}

#[test]
fn the_conversation_is_read_ahead_a_turn_at_a_time() {
    let mut state = State::default();
    let mut model = Model::saying(&["आज पानी पर्छ।", "छाता लिनुहोस्।"]);
    say(&mut state, &mut model, "今日は雨が降ります。", true);
    say(&mut state, &mut model, "傘を持ってください。", true);
    model.asked.clear();
    state.warm_up(&mut model).unwrap();
    // the first turn is in the cache since the second sentence
    assert_eq!(model.asked.len(), 1, "{:?}", model.asked);
    assert!(model.asked[0].starts_with("0 1 "));
    model.asked.clear();
    state.warm_up(&mut model).unwrap();
    assert!(model.asked.is_empty());
}

/// Japanese (`from_ja`) or Vietnamese, with the safety check on: the translation and how often the model was asked.
fn vietnamese(from_ja: bool, text: &str, answers: &[&str]) -> (Option<String>, usize) {
    let mut model = Model::saying(answers);
    let books = vi::Books {
        terms: Arc::default(),
        mine: None,
    };
    let way = vi::Way {
        from_ja,
        safety_check: true,
        ..vi::Way::default()
    };
    let out = vi::translate(&mut model, &books, text, way).unwrap();
    (out, model.asked.len())
}

#[test]
fn vietnamese_answers_checked() {
    let to_vi = |text, answers: &[&str]| vietnamese(true, text, answers);
    let said = |s: &str| Some(s.to_string());
    assert_eq!(
        to_vi("今日は雨です。", &[" Hôm nay trời mưa. "]),
        (said("Hôm nay trời mưa."), 1)
    );
    // a lost "not" is drawn once more, a lost number or sentence is for the other engine
    assert_eq!(
        to_vi("立たないでください。", &["Hãy đứng dậy.", "Đừng đứng dậy."]),
        (said("Đừng đứng dậy."), 2)
    );
    assert_eq!(
        to_vi("立たないでください。", &["Hãy đứng dậy.", "Hãy đứng lên."]),
        (said("Hãy đứng dậy."), 2)
    );
    assert_eq!(
        to_vi("7時に来てください。", &["Hãy đến lúc 8 giờ."]).0,
        None
    );
    assert_eq!(
        to_vi("雨です。傘を持ってください。", &["Trời mưa."]).0,
        None
    );
    assert_eq!(to_vi("今日は雨です。", &[""]).0, None);
    let list = ["Cà chua, pizza.", "Cà chua, pizza và bánh."];
    assert_eq!(
        to_vi("トマト、ピザ、ケーキ。", &list),
        (said("Cà chua, pizza và bánh."), 2)
    );
    let to_ja = vietnamese(false, "Hôm nay trời mưa.", &["今日は雨です。"]);
    assert_eq!(to_ja, (said("今日は雨です。"), 1));
}

#[test]
fn small_rules() {
    assert!(words::item_dropped(
        "トマト、ピザ、ケーキ。",
        "टमाटर, पिज्जा।"
    ));
    assert!(!words::item_dropped(
        "トマト、ピザ、ケーキ。",
        "टमाटर, पिज्जा र केक।"
    ));
    assert_eq!(words::below_zero("外は氷点下五度です"), "外は-5度です");
    assert_eq!(words::below_zero("氷点下5度から8度"), "氷点下5度から8度");
    assert_eq!(words::follow("に。", 1).as_deref(), Some("२।"));
    assert_eq!(words::follow("に。", 4), None);
    let names = words::user_names("空=そら/くう, =x、海=");
    assert_eq!(names, [("空".to_string(), "ソラ".to_string())]);
    assert_eq!(prompt::clean(" a<|plamo:tag|>b "), "ab");
}

struct Nobody;
impl Ask for Nobody {
    fn ask(&mut self, what: &str, _: &[&str]) -> String {
        match what {
            "now" => "=5",
            "complete" => "!closed",
            _ => "-",
        }
        .to_string()
    }
}

#[test]
fn what_is_not_known_is_left_to_the_app() {
    assert_eq!(asked::run(&mut Nobody, &["text"]), None);
    assert_eq!(asked::run(&mut Nobody, &["a new setting", "1"]), None);
    let unknown_book = ["text", "雨です。", "from", "ja", "books", "x x x "];
    assert_eq!(asked::run(&mut Nobody, &unknown_book), None);
    let warm = asked::run(&mut Nobody, &["warm", ""]).unwrap();
    assert!(warm.ends_with("\u{1e}\u{1e}=\u{1e}"), "{warm:?}");
}
