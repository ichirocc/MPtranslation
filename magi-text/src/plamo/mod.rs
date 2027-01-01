//! Japanese <-> Nepali with PLaMo 3 Translate, one sentence at a time (jane/PlamoTranslator): what is asked of the model
//! (the phrase book first, the conversation, examples, hints), which answers are asked again, and which is kept.
//! The conversation is a [`State`], carried from one sentence to the next. Everything outside the rules (the model, the clock, the larger model of the
//! high-accuracy mode, the log) is the caller's: [`Host`].
//!
//! The Java is the same by tools/plamo_parity.sh, call for call.
use crate::check::{self, Issue, Kind};
use crate::given_phrases;
use crate::given_terms::{self, List};
use crate::phrases::PhraseBook;
use crate::prep;
use crate::sentences;
use crate::word_table::{self, WordTable};
use prompt::{prefix, Turn};
use std::sync::Arc;

pub mod asked;
mod lines;
mod named;
pub mod prompt;
mod run;
pub mod vi;
mod words;

#[cfg(test)]
mod tests;

/// Cache slots of the model: one for each direction, with its conversation, and one for what is asked without it.
pub const SLOT_JA_NE: i32 = 0;
pub const SLOT_NE_JA: i32 = 1;
pub const SLOT_RETRY: i32 = 2;

/// From this length (UTF-16 units) a sentence is long: it does not wait for the conversation to be read.
const LONG_CHARS: usize = 40;
/// One or two turns are read with the sentence (about 0.3 s on the phone), more are not waited for.
const UNREAD_MAX: i32 = 64;
/// A direction not spoken in this many translations is not read ahead.
const OTHER_WAY_MAX: u32 = 4;
/// After this many translations in a row without the conversation it is not read ahead.
const UNUSED_BEFORE_NO_WARM: u32 = 2;
/// After this long without a turn the conversation is over.
const HISTORY_IDLE_MS: i64 = 5 * 60 * 1000;
/// The last turn alone is given only when it was kept this recently.
const LAST_TURN_RECENT_MS: i64 = 30_000;
/// between the two sides of a turn given by `State::set`
const BETWEEN: char = '\u{1f}';

/// Why the caller could not do what was asked: the message, and whether it is Java's IOException (a prompt too long for
/// the model, a cancelled request), the only one a sentence is asked again after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fail {
    pub io: bool,
    pub message: String,
}

impl Fail {
    fn cancelled(&self) -> bool {
        self.message.contains("cancel")
    }
}

/// One request to the model.
pub struct Call<'a> {
    pub slot: i32,
    pub prompt: &'a str,
    pub max_tokens: usize,
    /// the times the Japanese says one phrase in a row: the loop guard lets the output repeat it as often
    pub repeats: usize,
    /// what stands before the text of this call when it is shown while it is written; None: not shown
    pub draft: Option<&'a str>,
}

/// What the rules ask of the app.
pub trait Host {
    /// milliseconds
    fn now(&mut self) -> i64;
    fn complete(&mut self, call: &Call) -> Result<String, Fail>;
    /// The tokens of `prefix` that `slot` would still have to read; negative: not known.
    fn unread(&mut self, slot: i32, prefix: &str) -> i32;
    /// Two or more translations wait.
    fn backlog(&mut self) -> bool;
    /// The larger model outside the phone; None: no answer from it, or there is none.
    fn far(&mut self, src: &str, tgt: &str, text: &str, conversation: &[Turn]) -> Option<String>;
    /// The answer that stands in the place of every model for a sentence translated `alone`.
    fn alone(&mut self, src: &str, tgt: &str, text: &str) -> Option<String>;
    /// The second translator, asked after a critical problem.
    fn rescue(&mut self, text: &str, src: &str, tgt: &str) -> Result<Option<String>, Fail>;
    /// A line for the log: sizes, no text.
    fn parts(&mut self, line: &str);
    /// Another answer to the prompt, drawn with a little chance (ja <-> vi only).
    fn draw(&mut self, slot: i32, prompt: &str, max_tokens: usize) -> Result<String, Fail>;
    /// Reads `prefix` into `slot` in small pieces; false: this model cannot.
    fn read_ahead(&mut self, slot: i32, prefix: &str) -> Result<bool, Fail>;
    /// A translation waits: reading ahead ends.
    fn stop(&mut self) -> bool;
}

/// The glossaries, phrases and own words of the app, by the stamps it gave them with.
pub struct Books {
    ja_ne: Arc<List>,
    ne_ja: Arc<List>,
    phrases: Arc<PhraseBook>,
    mine: Option<Arc<WordTable>>,
}

impl Books {
    /// None: one of them is not here (any more). `mine` is empty when the user has no words.
    pub fn given(ja_ne: &str, ne_ja: &str, phrases: &str, mine: &str) -> Option<Books> {
        Some(Books {
            ja_ne: given_terms::list("given_ja_ne", ja_ne)?,
            ne_ja: given_terms::list("given_ne_ja", ne_ja)?,
            phrases: given_phrases::book(phrases)?,
            mine: match mine {
                "" => None,
                stamp => Some(word_table::given(stamp)?),
            },
        })
    }
}

/// How the next sentence is translated (TurnRule's answer, and where it comes from).
#[derive(Clone, Copy, Default, Debug)]
pub struct Way {
    /// without the conversation
    pub no_history: bool,
    /// ... but with its last turn
    pub last_turn: bool,
    pub no_examples: bool,
    /// a line of a photo: not of the conversation, and it does not use up the question just asked
    pub apart: bool,
    /// only `Host::alone` answers
    pub alone: bool,
    /// it is shown while it is written
    pub draft: bool,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub label: String,
    pub input: String,
    pub output: String,
    pub issues: Vec<Issue>,
}

impl Candidate {
    fn hard(&self) -> usize {
        check::hard_count(&self.issues)
    }

    /// JaNeTranslator.better: PLaMo's candidates have no score, so only the problems decide.
    fn better(&self, other: &Candidate) -> bool {
        let severity = |c: &Candidate| (check::severity(&c.issues), c.hard());
        match (self.hard(), other.hard()) {
            (0, b) => b > 0,
            (_, 0) => false,
            _ => severity(self) < severity(other),
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct Answer {
    pub text: String,
    /// None: nothing was there to translate
    pub chosen: Option<Candidate>,
    pub issues: Vec<Issue>,
}

impl Answer {
    fn of(c: Candidate) -> Answer {
        Answer {
            text: c.output.clone(),
            issues: c.issues.clone(),
            chosen: Some(c),
        }
    }
}

/// What the app logs of the last translation (PlamoTranslator's public fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notes {
    pub history_expired: usize,
    /// -1: the conversation was not left out for being unread
    pub history_unread: i32,
    pub retry_skipped: bool,
    pub history_copied: bool,
    pub number_repaired: Option<String>,
}

#[derive(Clone, Debug)]
struct Settings {
    tight_ja_cap: bool,
    read_ahead: bool,
    cold_no_history: bool,
    counting_fix: bool,
    number_repair: bool,
    polite: bool,
    examples: bool,
    most_examples: usize,
    example_similarity: f64,
    below_zero: bool,
    parts: bool,
    user_names: Vec<(String, String)>,
}

/// A direction of the conversation.
#[derive(Clone, Debug, Default)]
struct Direction {
    /// translated in this conversation: only then it is read ahead
    used: bool,
    /// translations in a row without the conversation
    unused: u32,
    /// translations the other way since the last one of this
    since: u32,
    /// how many turns, from the first, the cache holds
    cached: usize,
}

/// The conversation, with the settings of its translator.
#[derive(Clone, Debug)]
pub struct State {
    set: Settings,
    /// cut back to `keep` turns when over `max` or `max_chars`
    keep: usize,
    max: usize,
    max_chars: usize,
    /// Japanese, Nepali; oldest first
    turns: Vec<Turn>,
    last_turn_at: i64,
    /// the Japanese of the other speaker's question just translated
    question: Option<String>,
    ja: Direction,
    ne: Direction,
    /// Gemini Nano translates from Japanese: PLaMo's conversation that way is not read ahead
    nano: bool,
    counts_unread: bool,
    counted: i32,
    counted_at: i64,
    pub notes: Notes,
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

fn recent(now: i64, last_turn_at: i64) -> bool {
    last_turn_at > 0 && now - last_turn_at <= LAST_TURN_RECENT_MS
}

impl Default for State {
    fn default() -> State {
        State {
            set: Settings {
                tight_ja_cap: false,
                read_ahead: false,
                cold_no_history: false,
                counting_fix: false,
                number_repair: false,
                polite: true,
                examples: true,
                most_examples: 3,
                example_similarity: 0.3,
                below_zero: false,
                parts: false,
                user_names: Vec::new(),
            },
            keep: 3,
            max: 6,
            max_chars: 500,
            turns: Vec::new(),
            last_turn_at: 0,
            question: None,
            ja: Direction::default(),
            ne: Direction::default(),
            nano: false,
            counts_unread: false,
            counted: -1,
            counted_at: 0,
            notes: Notes {
                history_expired: 0,
                history_unread: -1,
                retry_skipped: false,
                history_copied: false,
                number_repaired: None,
            },
        }
    }
}

impl State {
    fn way(&mut self, ja: bool) -> &mut Direction {
        if ja {
            &mut self.ja
        } else {
            &mut self.ne
        }
    }

    /// The conversation in the direction of a request.
    fn history(&self, ja: bool) -> Vec<Turn> {
        let turn = |(a, b): &Turn| match ja {
            true => (a.clone(), b.clone()),
            false => (b.clone(), a.clone()),
        };
        self.turns.iter().map(turn).collect()
    }

    /// Drops the turns when the last one is too old; how many.
    fn expire(&mut self, now: i64) -> usize {
        if self.turns.is_empty() || now - self.last_turn_at <= HISTORY_IDLE_MS {
            return 0;
        }
        self.question = None;
        (self.ja.cached, self.ne.cached) = (0, 0);
        std::mem::take(&mut self.turns).len()
    }

    fn cut_if_over(&mut self) {
        let chars =
            |turns: &[Turn]| -> usize { turns.iter().map(|(a, b)| len16(a) + len16(b)).sum() };
        if self.turns.len() <= self.max && chars(&self.turns) <= self.max_chars {
            return;
        }
        // the turns move: no cached prefix holds them
        (self.ja.cached, self.ne.cached) = (0, 0);
        let over = self.turns.len().saturating_sub(self.keep);
        self.turns.drain(..over);
        while !self.turns.is_empty() && chars(&self.turns) > self.max_chars {
            self.turns.remove(0);
        }
    }

    /// A turn joins the conversation; not one marked for review, whose wording would steer the next ones, nor a cut piece.
    fn remember(&mut self, ja: &str, ne: &str, issues: &[Issue], now: impl FnOnce() -> i64) {
        let unfit = check::hard_count(issues) > 0 || ja.is_empty() || ne.is_empty();
        if self.keep == 0 || unfit || sentences::fragment(ja) {
            return;
        }
        self.turns.push((ja.to_string(), ne.to_string()));
        self.last_turn_at = now();
        self.cut_if_over();
    }

    fn warms(&self, ja: bool) -> bool {
        let way = if ja { &self.ja } else { &self.ne };
        way.used
            && !(ja && self.nano)
            && way.unused < UNUSED_BEFORE_NO_WARM
            && !(self.set.cold_no_history && way.since >= OTHER_WAY_MAX)
    }
}

impl State {
    /// A setting or a part of the conversation by its name; false: there is none of that name.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        let on = value == "1";
        let set = &mut self.set;
        let mut n = value.split(' ').map(|n| n.parse::<i64>().unwrap_or(0));
        let mut n = || n.next().unwrap_or(0);
        match name {
            "tight_ja_cap" => set.tight_ja_cap = on,
            "read_ahead" => set.read_ahead = on,
            "cold_no_history" => set.cold_no_history = on,
            "counting_fix" => set.counting_fix = on,
            "number_repair" => set.number_repair = on,
            "polite" => set.polite = on,
            "examples" => set.examples = on,
            "most_examples" => set.most_examples = n() as usize,
            "example_similarity" => set.example_similarity = value.parse().unwrap_or(0.3),
            "below_zero" => set.below_zero = on,
            "parts" => set.parts = on,
            "user_names" => set.user_names = words::user_names(value),
            "history" => {
                (self.keep, self.max, self.max_chars) = (n() as usize, n() as usize, n() as usize)
            }
            "turn" => {
                let (ja, ne) = value.split_once(BETWEEN).unwrap_or((value, ""));
                self.turns.push((ja.to_string(), ne.to_string()));
            }
            "last_turn_at" => self.last_turn_at = n(),
            "question" => self.question = Some(value.to_string()),
            "ja" | "ne" => {
                *self.way(name == "ja") = Direction {
                    used: n() == 1,
                    unused: n() as u32,
                    since: n() as u32,
                    cached: n() as usize,
                }
            }
            "nano" => self.nano = on,
            "counts_unread" => self.counts_unread = on,
            "counted" => (self.counted, self.counted_at) = (n() as i32, n()),
            "history_expired" => self.notes.history_expired = n() as usize,
            "history_unread" => self.notes.history_unread = n() as i32,
            "retry_skipped" => self.notes.retry_skipped = on,
            "history_copied" => self.notes.history_copied = on,
            "number_repaired" => self.notes.number_repaired = Some(value.to_string()),
            _ => return false,
        }
        true
    }

    /// The conversation and the notes by the names of `set`; not the settings, but for `read_ahead`, which the model may
    /// not have.
    pub fn parts(&self) -> Vec<(&'static str, String)> {
        let flag = |b: bool| if b { "1" } else { "" }.to_string();
        let way = |d: &Direction| {
            let used = d.used as u8;
            format!("{used} {} {} {}", d.unused, d.since, d.cached)
        };
        let turns = self.turns.iter();
        let mut out: Vec<(&str, String)> = turns
            .map(|(ja, ne)| ("turn", format!("{ja}{BETWEEN}{ne}")))
            .collect();
        out.extend([
            ("last_turn_at", self.last_turn_at.to_string()),
            ("ja", way(&self.ja)),
            ("ne", way(&self.ne)),
            ("nano", flag(self.nano)),
            ("read_ahead", flag(self.set.read_ahead)),
            ("counts_unread", flag(self.counts_unread)),
            ("counted", format!("{} {}", self.counted, self.counted_at)),
            ("history_expired", self.notes.history_expired.to_string()),
            ("history_unread", self.notes.history_unread.to_string()),
            ("retry_skipped", flag(self.notes.retry_skipped)),
            ("history_copied", flag(self.notes.history_copied)),
        ]);
        out.extend(self.question.clone().map(|q| ("question", q)));
        let repaired = self.notes.number_repaired.clone();
        out.extend(repaired.map(|n| ("number_repaired", n)));
        out
    }

    /// Reads the conversation into the model's cache in the idle time after a translation, in both directions, a turn at
    /// a time, until `Host::stop`.
    pub fn warm_up(&mut self, host: &mut impl Host) -> Result<(), Fail> {
        let (ja, ne) = (self.history(true), self.history(false));
        if self.keep == 0 || ja.is_empty() {
            return Ok(());
        }
        let of = |from_ja: bool| match from_ja {
            true => (SLOT_JA_NE, "ja", "ne", &ja),
            false => (SLOT_NE_JA, "ne", "ja", &ne),
        };
        if self.set.read_ahead {
            for from_ja in [true, false] {
                if self.warms(from_ja) && !host.stop() {
                    let (slot, src, tgt, turns) = of(from_ja);
                    let can = host.read_ahead(slot, &prefix(src, tgt, turns))?;
                    if from_ja && !can {
                        self.set.read_ahead = false; // not this library: as before
                        break;
                    }
                }
            }
            if self.set.read_ahead {
                return Ok(());
            }
        }
        for k in 1..=ja.len() {
            for from_ja in [true, false] {
                if !self.warms(from_ja) || k <= self.way(from_ja).cached {
                    continue;
                }
                if host.stop() {
                    return Ok(());
                }
                let (slot, src, tgt, turns) = of(from_ja);
                host.complete(&Call {
                    slot,
                    prompt: &prefix(src, tgt, &turns[..k]),
                    max_tokens: 1,
                    repeats: 0,
                    draft: None,
                })?;
                self.way(from_ja).cached = k;
            }
        }
        Ok(())
    }
}

/// JaNeTranslator.validate: the problems of a translation, a required hint that is missing among them.
fn problems(source: &str, output: &str, required: &[String], tgt: &str) -> Vec<Issue> {
    if tgt == "ne" {
        return check::validate_ja_to_ne(source, output, required);
    }
    let mut found = check::validate_ne_to_ja(source, output);
    let missing = |t: &&String| !check::contains_term_loose(output, t);
    found.extend(required.iter().filter(missing).map(|t| Issue {
        kind: Kind::TERM_MISSING,
        hard: true,
        detail: Some(t.clone()),
    }));
    found
}
