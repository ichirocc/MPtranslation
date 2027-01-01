//! One sentence through the rules and the model.
use super::named;
use super::prompt::{build, clean, prefix, Turn};
use super::*;
use crate::check::jregex as j;
use crate::check::{pieces, severity_of, traps, zeros};
use crate::glossary::{Term, MAX_TERMS};
use crate::neg_request;
use crate::post;
use crate::retry;
use crate::rewrite::{self, bans, counting, hints, subject, surnames};
use fancy_regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// Longest input sent in one piece (UTF-16 units): Nepali of it stays under the token cap.
const MAX_PIECE_CHARS: usize = 150;
/// Hints for words in more than this share of the phrase book are dropped: the model knows them, and one started a loop.
const COMMON_TERM_SHARE: f64 = 0.005;
/// A problem at least this severe is critical (a wrong number, a lost negation, an empty output).
const RESCUE_SEVERITY: i64 = 250;
/// How much of PLaMo's text a rescue must share: unrelated text can pass the checks by chance.
const RESCUE_MIN_OVERLAP: f64 = 0.3;
const COUNT_FOLLOW_MS: i64 = 10_000;

type Terms = [(Term, bool)];
type Tried = Result<Candidate, Fail>;

struct Run<'a, H> {
    s: &'a mut State,
    host: &'a mut H,
    books: &'a Books,
    ja: bool,
    src: &'static str,
    tgt: &'static str,
    way: Way,
    /// the conversation is left out as it was not read ahead, not as the caller asked
    cold: bool,
    /// a line of a text of several lines: not a turn of its own
    in_lines: bool,
    /// what stands before the line in the text shown
    lines_before: String,
    /// the first model call of a sentence is shown as it is written, with `shown` before it
    showing: bool,
    shown: String,
    /// calls go to the retry slot, so that the direction's slot keeps the conversation
    retrying: bool,
    why: String,
    /// turns of the conversation at the head of a prompt of the retry slot
    retry_turns: usize,
    /// what the larger model has answered: it would say the same again
    answered: HashSet<String>,
    far_answer: bool,
    /// a text and its first sentences as the phrase book has them: the start of the first answer to it, not of a retry
    lead: Option<(String, String)>,
}

/// The same text without punctuation, symbols and spaces is empty: nothing for the model.
fn punct_only(t: &str) -> bool {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| j::p(r"[\p{P}\p{S}\s।॥]"));
    !j::blank(t) && j::replace(&MARKS, t, "", 0).is_empty()
}

fn required(terms: &Terms) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (t, required) in terms {
        if *required && !out.contains(&t.target) {
            out.push(t.target.clone());
        }
    }
    out
}

/// The name of a call in the log: `last` tells the turn just before from the examples.
fn retry_label(turns: usize, last: usize) -> String {
    let last = last.min(turns);
    let examples = if turns > last { "+examples" } else { "" };
    format!("plamo{}{examples}", if last > 0 { "+last" } else { "" })
}

fn pairs(turns: &[Turn]) -> Vec<(&str, &str)> {
    turns.iter().map(|(a, b)| (&a[..], &b[..])).collect()
}

/// The turn whose translation came back for another sentence.
fn copied(text: &str, output: &str, turns: &[Turn]) -> bool {
    let turns = pairs(turns);
    retry::copied_turn(text, output, &turns).is_some()
        || !turns.is_empty() && retry::repeats_last_short(text, output, &turns)
}

impl State {
    /// `text` from Japanese into Nepali (`ja`) or back.
    pub fn translate(
        &mut self,
        host: &mut impl Host,
        books: &Books,
        text: &str,
        ja: bool,
        way: Way,
    ) -> Result<Answer, Fail> {
        self.notes.history_expired = self.expire(host.now());
        self.notes.history_unread = -1;
        let cold_at = self.way(ja).unused;
        if !way.alone {
            // a kept sentence leaves the conversation's own counts as they are
            let this = self.way(ja);
            this.unused = if way.no_history { this.unused + 1 } else { 0 };
            this.since = 0;
            self.way(!ja).since += 1;
        }
        let asked = self.question.clone();
        let (src, tgt) = if ja { ("ja", "ne") } else { ("ne", "ja") };
        let mut run = Run {
            s: self,
            host,
            books,
            ja,
            src,
            tgt,
            way,
            cold: false,
            in_lines: false,
            lines_before: String::new(),
            showing: false,
            shown: String::new(),
            retrying: false,
            why: String::new(),
            retry_turns: 0,
            answered: HashSet::new(),
            far_answer: false,
            lead: None,
        };
        if run.s.set.cold_no_history && !way.no_history {
            run.leave_out_if_unread(text, cold_at);
        }
        if way.apart {
            run.s.question = None;
        }
        let out = match lines::split(text, ja) {
            Some(lines) => run.by_line(text, &lines),
            None => run.sentence(text),
        };
        if way.apart {
            self.question = asked;
        }
        out
    }
}

impl<H: Host> Run<'_, H> {
    fn sentence(&mut self, text: &str) -> Result<Answer, Fail> {
        if self.ja {
            self.ja_to_ne(text)
        } else {
            self.ne_to_ja(text)
        }
    }

    /// A conversation the cache does not hold is left out instead of being read while someone waits; a short sentence
    /// still gets the turn just before it.
    fn leave_out_if_unread(&mut self, text: &str, cold_at: u32) {
        let history = self.s.history(self.ja);
        let unread = match history.is_empty() {
            true => 0,
            false => {
                let slot = self.slot();
                let n = self
                    .host
                    .unread(slot, &prefix(self.src, self.tgt, &history));
                self.s.counts_unread = n >= 0;
                n
            }
        };
        let last_only = len16(text) < LONG_CHARS;
        let leave = match unread {
            // not known: by the busy ones before it
            ..0 => cold_at >= UNUSED_BEFORE_NO_WARM,
            _ => unread > UNREAD_MAX && unread > self.retry_unread(last_only),
        };
        if leave {
            (self.way.no_history, self.way.last_turn) = (true, last_only);
            self.cold = true;
            self.s.notes.history_unread = unread.max(0);
        }
    }

    /// What the retry slot would read of the turn before: the slot with the longest common prefix is taken.
    fn retry_unread(&mut self, last_only: bool) -> i32 {
        if !last_only {
            return 0;
        }
        let last = self.recent_turn();
        if last.is_empty() {
            return 0;
        }
        let prefix = prefix(self.src, self.tgt, &last);
        self.host.unread(SLOT_RETRY, &prefix).max(0)
    }

    /// The conversation's last turn, when it was said just before.
    fn recent_turn(&mut self) -> Vec<Turn> {
        let now = self.host.now();
        if !recent(now, self.s.last_turn_at) {
            return Vec::new();
        }
        self.s.history(self.ja).pop().into_iter().collect()
    }

    fn slot(&self) -> i32 {
        if self.ja {
            SLOT_JA_NE
        } else {
            SLOT_NE_JA
        }
    }

    /// Each line on its own, with its mark and line break put back as they were.
    fn by_line(&mut self, text: &str, lines: &[lines::Line]) -> Result<Answer, Fail> {
        let mut out = String::new();
        let mut issues = Vec::new();
        self.in_lines = true;
        for l in lines {
            out += &l.mark;
            if !l.text.is_empty() {
                self.lines_before.clone_from(&out);
                let r = self.sentence(&l.text)?;
                let fillers = self.ja && prep::normalize(&l.text).is_empty();
                if j::blank(&r.text) && !fillers {
                    return Ok(Answer::default()); // never a text with a line silently missing
                }
                out += &r.text;
                issues.extend(r.issues);
            }
            out += &l.end;
        }
        self.in_lines = false;
        static SPACES: LazyLock<Regex> = LazyLock::new(|| j::p("\\s+"));
        let flat = |s: &str| j::replace(&SPACES, j::trim(s), " ", 0);
        let (from, to) = (flat(text), flat(&out));
        let c = Candidate {
            label: "plamo-by-line".to_string(),
            input: text.to_string(),
            output: out,
            issues,
        };
        Ok(match self.ja {
            true => self.remember(&from, &to, Answer::of(c)),
            false => self.remember(&to, &from, Answer::of(c)),
        })
    }

    fn remember(&mut self, ja: &str, ne: &str, r: Answer) -> Answer {
        if !self.way.apart && !self.in_lines {
            self.s.remember(ja, ne, &r.issues, || self.host.now());
        }
        r
    }

    /// An answer without the model.
    fn phrase(&self, source: &str, output: &str) -> Answer {
        Answer::of(self.checked("phrase", source, output, &[]))
    }

    fn checked(&self, label: &str, source: &str, output: &str, required: &[String]) -> Candidate {
        Candidate {
            label: label.to_string(),
            input: source.to_string(),
            output: output.to_string(),
            issues: problems(source, output, required, self.tgt),
        }
    }

    fn ja_to_ne(&mut self, raw: &str) -> Result<Answer, Fail> {
        let norm = prep::normalize(raw);
        if norm.is_empty() {
            return Ok(Answer::default());
        }
        let now = self.host.now();
        // the question just asked is used up by this sentence, whatever translates it
        let (q, before) = {
            let s = &mut *self.s;
            let q = s.question.take().filter(|_| s.keep > 0);
            let follows = s.set.counting_fix && now - s.counted_at <= COUNT_FOLLOW_MS;
            let before = std::mem::replace(&mut s.counted, -1);
            (q, if follows { before } else { -1 })
        };
        if let Some(next) = words::follow(&norm, before) {
            self.counted(before + 1, now);
            let r = self.phrase(&norm, &next);
            return Ok(self.remember(&norm, &next, r));
        }
        // 大丈夫です after 袋は要りますか is "no, thank you": not the phrase book's ठिक छ
        let plain = q.as_ref().is_none_or(|q| prep::clarify(q, &norm) == norm);
        let hit = plain.then(|| self.books.phrases.lookup_ja_ne(&norm));
        if let Some(hit) = hit.flatten().or_else(|| self.named(&norm)) {
            let out = post::finish_ne(&hit, &norm);
            if !out.is_empty() {
                let r = self.phrase(&norm, &out);
                return Ok(self.remember(&norm, &out, r));
            }
        }
        // counting aloud (十五十六十七): the model lost and added numbers
        if let Some(out) = counting::to_ne(&norm) {
            let last = counting::numbers(&norm).and_then(|n| n.last().copied());
            self.counted(last.map_or(-1, |n| n as i32), now);
            let r = self.phrase(&norm, &out);
            return Ok(self.remember(&norm, &out, r));
        }
        let mut m = prep::ja_model_input(&norm, q.as_deref());
        if self.s.set.below_zero {
            m = words::below_zero(&m);
        }
        let said = words::closed(&subject::who(&bans::ne(&rewrite::ja_input_ne(&m))));
        // 元気です。あなたは？ came out as "where are you?": "and you?" is written after the rest
        let m = subject::without_back(&said);
        let back = m.len() < said.len();
        let m = {
            let s = &mut *self.s;
            let none = Vec::new();
            let turns = if self.way.apart { &none } else { &s.turns };
            let m = subject::add(&m, q.as_deref(), &pairs(turns));
            if !self.way.no_history {
                s.nano = false; // PLaMo translates this way with the conversation again
            }
            m
        };
        let terms = self.terms(&m);
        let required = required(&terms);
        let first = (q.is_none() && !m.contains('\n')).then(|| self.books.phrases.leading(&norm));
        self.lead = first.flatten().map(|l| (m.clone(), l));
        let best = self.run(&m, &terms);
        self.lead = None;
        let mut best = best?;
        let who = retry::ja_person(&m);
        if retry::contradicts(who, &best.output) {
            best = self.with_ja_subject(&m, who, &terms, best)?;
        }
        best = self.rescued(best, &m)?;
        self.s.notes.number_repaired = None;
        if let Some(fixed) = zeros::replaced(&best.output, &best.issues, self.s.set.number_repair) {
            let c = self.checked(&format!("{}+num-repair", best.label), &m, &fixed, &required);
            if c.hard() == 0 {
                let lost = best.issues.iter().rfind(|i| i.kind == Kind::NUMBER_LOST);
                self.s.notes.number_repaired = lost.and_then(|i| i.detail.clone());
                best = c;
            }
        }
        // the negation put at the end as the particle न (माफी माग्नुहोला न)
        if let Some(fixed) = neg_request::repair(&m, &best.output) {
            best = self.checked(&format!("{}+neg-repair", best.label), &m, &fixed, &required);
        }
        if back {
            best.output = subject::with_back(&best.output);
        }
        let out = best.output.clone();
        Ok(self.remember(&norm, &out, Answer::of(best)))
    }

    fn counted(&mut self, n: i32, now: i64) {
        (self.s.counted, self.s.counted_at) = (n, now);
    }

    fn ne_to_ja(&mut self, raw: &str) -> Result<Answer, Fail> {
        let said = prep::ne_model_input(raw);
        let written = rewrite::ne_written(&said);
        let t = rewrite::ne_said_numbers(&written);
        if t.is_empty() {
            return Ok(Answer::default());
        }
        // as it was said first: an entry may be written with the number words
        let books = self.books;
        let look = |ne: &str| books.phrases.lookup_ne_ja(ne);
        let hit = look(&said)
            .or_else(|| (written != said).then(|| look(&written))?)
            .or_else(|| (t != written).then(|| look(&t))?);
        if let Some(out) = hit.map(|h| post::finish_ja(&h)).filter(|o| !o.is_empty()) {
            return Ok(self.phrase_ja(&out, &t));
        }
        let (call, rest) = rewrite::ne_call(&t);
        if !call.is_empty() {
            // only a call (दिदी!), or a set phrase after it
            let out = match rest.is_empty() {
                true => post::finish_ja(&call.replace('、', "。")),
                false => {
                    look(&rest).map_or(String::new(), |k| post::finish_ja(&(call.clone() + &k)))
                }
            };
            if !out.is_empty() {
                return Ok(self.phrase_ja(&out, &t));
            }
        }
        let q = rewrite::ne_quotes(&rewrite::ne_input(&prep::deliberative(&rest)));
        let terms = self.terms(&q);
        let mut best = self.run(&q, &terms)?;
        if retry::first_person_past_without_subject(&q) && retry::tense_lost(&q, &best.output) {
            best = self.with_subject(&q, &terms, best)?;
        }
        if pieces::lost(&q, &best.output).is_some() {
            best = self.with_pieces(&q, &terms, best)?;
        }
        best = self.rescued(best, &q)?;
        if !call.is_empty() && !best.output.starts_with(&call) {
            let out = call + &best.output;
            let mut c = self.checked(
                &best.label,
                &rewrite::not_without(&t),
                &out,
                &required(&terms),
            );
            c.input.clone_from(&t);
            best = c;
        }
        self.asked_ja(&best.output);
        let out = best.output.clone();
        Ok(self.remember(&out, &t, Answer::of(best)))
    }

    fn phrase_ja(&mut self, out: &str, ne: &str) -> Answer {
        self.asked_ja(out);
        let r = self.phrase(ne, out);
        self.remember(out, ne, r)
    }

    /// A question of the other speaker: a short answer to it is read against it.
    fn asked_ja(&mut self, ja: &str) {
        self.s.question = prep::is_question_ja(ja).then(|| ja.to_string());
    }

    /// A line of the phrase book said with somebody's name.
    fn named(&self, norm: &str) -> Option<String> {
        if !named::may(norm) {
            return None;
        }
        let names = words::with_user_names(norm, &self.s.set.user_names, Vec::new());
        let names = names.into_iter().map(|(t, _)| t).collect();
        let names = rewrite::names::add("ja", "ne", norm, surnames::add(norm, names));
        let look = |t: &str| self.books.phrases.lookup_ja_ne(t);
        named::ne(norm, look, &names, &self.terms(norm))
    }

    /// The hints a sentence is translated with.
    fn terms(&self, read: &str) -> Vec<(Term, bool)> {
        let b = self.books;
        let mut found = match read.is_empty() {
            true => Vec::new(),
            false => if self.ja { &b.ja_ne } else { &b.ne_ja }.terms(read, MAX_TERMS),
        };
        if self.ja {
            // too small a book cannot tell everyday words
            if b.phrases.len() >= 200 {
                found.retain(|(t, _)| b.phrases.ja_share(&t.source) <= COMMON_TERM_SHARE);
            }
            found = words::with_user_names(read, &self.s.set.user_names, found);
            found = surnames::to_given(read, found);
        }
        let found = hints::to_given(self.src, self.tgt, read, found);
        match &b.mine {
            Some(mine) => mine.before_given(self.src, self.tgt, read, found),
            None => found,
        }
    }

    /// Phrase-book sentences like `text`, the closest last, next to the input. From Japanese only: from Nepali they
    /// brought in words that were not said.
    fn examples(&self, text: &str) -> Vec<Turn> {
        if !self.s.set.examples || self.way.no_examples || !self.ja {
            return Vec::new();
        }
        let (most, min) = (self.s.set.most_examples, self.s.set.example_similarity);
        let bank = self.books.phrases.examples();
        let mut out = bank.similar(text, "ja", most, min, true);
        out.reverse();
        out
    }

    /// A call in the retry slot.
    fn in_retry_slot<T>(&mut self, why: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        self.retrying = true;
        self.why = why.to_string();
        let r = f(self);
        self.retrying = false;
        r
    }

    /// A report in the first person past with its subject left out was read as a request or in the present: once more with
    /// मैले, whose 私は is dropped again. Kept only when the tense is then right.
    fn with_subject(&mut self, t: &str, terms: &Terms, first: Candidate) -> Tried {
        let required = required(terms);
        let c = self.in_retry_slot("subject", |r| {
            r.candidate("plamo+subject", &format!("मैले {t}"), &[], terms, &required)
        })?;
        let out = post::finish_ja(&retry::strip_leading_watashi(&c.output));
        if out.is_empty() || retry::tense_lost(t, &out) {
            return Ok(first);
        }
        Ok(self.unless_better(first, "plamo+subject", t, &out, &required))
    }

    fn unless_better(
        &self,
        first: Candidate,
        label: &str,
        source: &str,
        out: &str,
        required: &[String],
    ) -> Candidate {
        let fixed = self.checked(label, source, out, required);
        if first.better(&fixed) {
            first
        } else {
            fixed
        }
    }

    /// दुईवटा (two of them) came out as two days: once more with the count as a figure.
    fn with_pieces(&mut self, t: &str, terms: &Terms, first: Candidate) -> Tried {
        let digits = rewrite::ne_pieces(&j::nfc(t));
        let written = rewrite::ne_counts(&digits);
        if written == t {
            return Ok(first);
        }
        let required = required(terms);
        let c = self.in_retry_slot("pieces", |r| {
            r.candidate("plamo+pieces", &written, &[], terms, &required)
        })?;
        let out = rewrite::ja_unnamed(&digits, &c.output);
        if out.is_empty() || pieces::lost(t, &out).is_some() {
            return Ok(first);
        }
        Ok(self.unless_better(first, "plamo+pieces", t, &out, &required))
    }

    /// The Japanese ending fixes who acts but the Nepali says someone else: once more with the subject written out.
    fn with_ja_subject(
        &mut self,
        ja: &str,
        who: Option<retry::Person>,
        terms: &Terms,
        first: Candidate,
    ) -> Tried {
        let explicit = retry::with_subject(ja, who);
        if explicit == ja {
            return Ok(first);
        }
        let required = required(terms);
        let c = self.in_retry_slot("subject", |r| {
            r.candidate("plamo+subject", &explicit, &[], terms, &required)
        })?;
        if c.output.is_empty() || retry::contradicts(who, &c.output) {
            return Ok(first);
        }
        Ok(self.unless_better(first, "plamo+subject", ja, &c.output, &required))
    }

    /// The second translator's answer for one with a critical problem, when it has none itself and is about the same.
    fn rescued(&mut self, best: Candidate, source: &str) -> Tried {
        let worst = best.issues.iter().filter(|i| i.hard);
        if worst.map(|i| severity_of(i.kind)).max().unwrap_or(0) < RESCUE_SEVERITY {
            return Ok(best);
        }
        let alt = match self.host.rescue(source, self.src, self.tgt) {
            Err(e) if e.io && e.cancelled() => return Err(e),
            Err(_) | Ok(None) => return Ok(best),
            Ok(Some(alt)) if j::blank(&alt) => return Ok(best),
            Ok(Some(alt)) => alt,
        };
        let out = self.finish(source, j::trim(&alt));
        if retry::dice(&best.output, &out) < RESCUE_MIN_OVERLAP {
            return Ok(best);
        }
        let c = self.checked("madlad-rescue", source, &out, &[]);
        Ok(if c.hard() == 0 { c } else { best })
    }

    /// JaNeTranslator.finishNe, finishJa with the source
    fn finish(&self, source: &str, out: &str) -> String {
        if self.ja {
            return post::finish_ne(out, source);
        }
        let ja = check::units::without_added_day(source, &post::finish_ja(out));
        post::finish_ja_from_ne(&ja, source)
    }

    /// The model's text made ready to be checked.
    fn polished(&self, source: &str, out: &str) -> String {
        let out = self.finish(source, out);
        match self.ja {
            true => post::care_fix(source, &prep::ne_particles(source, &out)),
            false => out,
        }
    }

    /// The examples can carry the model away from the input: a translation with a hard problem, or one that lost a
    /// request not to do something, is made once more without them.
    fn run(&mut self, text: &str, terms: &Terms) -> Tried {
        let c = self.run_once(text, terms)?;
        let c = self.list_items_kept(text, terms, c)?;
        if !self.ja {
            return Ok(c);
        }
        let lost = neg_request::lost(text, &c.output);
        let fine = c.hard() == 0 && !lost;
        if fine || self.examples(text).is_empty() || self.answered.contains(text) {
            return Ok(c);
        }
        let required = required(terms);
        let no = self.in_retry_slot("noExamples", |r| r.retry(text, terms, &required, &[], None));
        let mut no = match no {
            Err(e) if !e.io || e.cancelled() => return Err(e),
            Err(_) => return Ok(c),
            Ok(no) => no,
        };
        let no_lost = neg_request::lost(text, &no.output);
        let take = match lost != no_lost {
            true => !no_lost && !j::blank(&no.output),
            false => no.better(&c),
        };
        if !take {
            return Ok(c);
        }
        no.label += "+examples-dropped";
        Ok(no)
    }

    /// A list sentence that lost an item: once more, taken only when it has every item and no hard problem. Without the
    /// conversation, or when it was made so already, without the examples (the same prompt gives the same answer).
    fn list_items_kept(&mut self, text: &str, terms: &Terms, c: Candidate) -> Tried {
        if !self.ja || c.hard() > 0 || !words::item_dropped(text, &c.output) {
            return Ok(c);
        }
        let mut examples = self.examples(text);
        if !c.label.starts_with("plamo+history") {
            if examples.is_empty() {
                return Ok(c);
            }
            examples.clear();
        }
        let required = required(terms);
        let again = self.in_retry_slot("listItem", |r| {
            r.candidate("plamo+list", text, &examples, terms, &required)
        });
        self.showing = false;
        match again {
            Err(e) if !e.io || e.cancelled() => Err(e),
            Ok(again) if again.hard() == 0 && !words::item_dropped(text, &again.output) => {
                Ok(again)
            }
            _ => Ok(c),
        }
    }

    /// The model with the conversation, and once more without it when the first translation has a hard problem.
    fn run_once(&mut self, text: &str, terms: &Terms) -> Tried {
        let required = required(terms);
        let examples = self.examples(text);
        let conversation = match self.way.no_history {
            true => Vec::new(),
            false => self.s.history(self.ja),
        };
        let mut first = None;
        let mut again = false;
        let notes = &mut self.s.notes;
        (notes.retry_skipped, notes.history_copied) = (false, false);
        self.showing = self.way.draft;
        self.shown.clear();
        if !conversation.is_empty() {
            // the examples after it: they change with each sentence, the conversation only grows at its end, so the
            // model's cache holds it
            let history = [&conversation[..], &examples].concat();
            match self.candidate("plamo+history", text, &history, terms, &required) {
                Ok(c) => {
                    self.showing = false;
                    if copied(text, &c.output, &conversation) {
                        self.s.notes.history_copied = true;
                        again = true;
                    } else {
                        let label = "plamo+history-by-sentence";
                        let c =
                            self.by_sentence_if_dropped(label, text, &history, terms, &required, c);
                        match c {
                            Ok(c) => {
                                if c.hard() == 0
                                    || self.skip_retry(&c)
                                    || self.answered.contains(text)
                                {
                                    return Ok(c);
                                }
                                first = Some(c);
                            }
                            Err(e) => self.too_long(e)?,
                        }
                    }
                }
                Err(e) => self.too_long(e)?,
            }
        }
        self.retrying = !conversation.is_empty() || self.way.no_history;
        self.why = match &first {
            Some(c) => format!("hard{}", c.hard()),
            None if again => "copied".to_string(),
            None if !conversation.is_empty() => "tooLong".to_string(),
            None if self.cold => "notReadAhead".to_string(),
            None if len16(text) >= LONG_CHARS => "long".to_string(),
            None => "noHistory".to_string(),
        };
        let r = self.without_conversation(text, terms, &required, &examples, first);
        self.retrying = false;
        r
    }

    /// A prompt over the context budget: the sentence goes without the conversation. A cancelled request stays cancelled.
    fn too_long(&mut self, e: Fail) -> Result<(), Fail> {
        if !e.io || e.message.contains("cancelled") {
            return Err(e);
        }
        self.shown.clear();
        Ok(())
    }

    fn without_conversation(
        &mut self,
        text: &str,
        terms: &Terms,
        required: &[String],
        examples: &[Turn],
        first: Option<Candidate>,
    ) -> Tried {
        let last = match self.way.no_history && self.way.last_turn {
            true => self.recent_turn(),
            false => Vec::new(),
        };
        if last.is_empty() {
            return self.retry(text, terms, required, examples, first);
        }
        let with_last = [&last[..], examples].concat();
        self.retry_turns = last.len();
        let c = self.retry(text, terms, required, &with_last, first.clone());
        self.retry_turns = 0;
        let c = c?;
        if !copied(text, &c.output, &last) {
            return Ok(c);
        }
        self.retry(text, terms, required, examples, first)
    }

    /// With two or more sentences waiting, a first translation whose only problem is a lost number (often a false alarm)
    /// or a missing term is kept, still marked. Not a number of five digits and more.
    fn skip_retry(&mut self, first: &Candidate) -> bool {
        if !self.host.backlog() {
            return false;
        }
        let big = |n: &str| {
            let whole = n.split('.').next().unwrap_or_default();
            whole.bytes().filter(u8::is_ascii_digit).count() >= 5
        };
        let keep = first
            .issues
            .iter()
            .filter(|i| i.hard)
            .all(|i| match i.kind {
                Kind::NUMBER_LOST => !i.detail.as_deref().is_some_and(big),
                Kind::TERM_MISSING => true,
                _ => false,
            });
        if keep {
            self.s.notes.retry_skipped = true;
        }
        keep
    }

    fn retry(
        &mut self,
        text: &str,
        terms: &Terms,
        required: &[String],
        examples: &[Turn],
        first: Option<Candidate>,
    ) -> Tried {
        // a long turn of several sentences looped twice as a whole: by sentence first
        let sentences = || retry::sentences(text, true).len();
        if first.is_none() && self.ja && text.chars().count() >= 50 && sentences() >= 3 {
            let split = self.by_sentence("plamo-by-sentence", text, examples, terms, required)?;
            if let Some(split) = split.filter(|c| c.hard() == 0) {
                return Ok(split);
            }
        }
        let plain = self.within_budget(text, terms, required, examples);
        self.showing = false;
        let label = "plamo-by-sentence";
        let mut plain =
            self.by_sentence_if_dropped(label, text, examples, terms, required, plain?)?;
        let loops = plain.issues.iter().any(|i| i.kind == Kind::REPETITION);
        if !terms.is_empty() && loops {
            // a hint can start the model on a loop
            let bare = self.candidate("plamo-noterms", text, &[], &[], required)?;
            if bare.better(&plain) {
                plain = bare;
            }
        }
        Ok(match first {
            Some(first) if !plain.better(&first) => first,
            _ => plain,
        })
    }

    /// With the examples; when that is over the context budget without them, then without the hints too.
    fn within_budget(
        &mut self,
        text: &str,
        terms: &Terms,
        required: &[String],
        examples: &[Turn],
    ) -> Tried {
        let label = retry_label(examples.len(), self.retry_turns);
        let mut r = self.candidate(&label, text, examples, terms, required);
        let over = |r: &Tried| matches!(r, Err(e) if e.io && !e.cancelled());
        if over(&r) && !examples.is_empty() {
            self.shown.clear();
            r = self.candidate("plamo", text, &[], terms, required);
        }
        if over(&r) && !terms.is_empty() {
            self.shown.clear();
            r = self.candidate("plamo-noterms", text, &[], &[], required);
        }
        r
    }

    /// The model sometimes stops after the first sentence: then each on its own, unless that is worse.
    fn by_sentence_if_dropped(
        &mut self,
        label: &str,
        text: &str,
        history: &[Turn],
        terms: &Terms,
        required: &[String],
        c: Candidate,
    ) -> Tried {
        if !retry::dropped_sentence(text, &c.output, self.ja) {
            return Ok(c);
        }
        Ok(
            match self.by_sentence(label, text, history, terms, required)? {
                Some(split) if !c.better(&split) => split,
                _ => c,
            },
        )
    }

    /// Each sentence translated alone and joined; None when one came back empty (it would be silently missing).
    fn by_sentence(
        &mut self,
        label: &str,
        text: &str,
        history: &[Turn],
        terms: &Terms,
        required: &[String],
    ) -> Result<Option<Candidate>, Fail> {
        let joined = self.sentences_joined(text, history, terms);
        self.shown.clear();
        let Some(joined) = joined? else {
            return Ok(None);
        };
        let out = self.polished(text, &joined);
        Ok(Some(self.checked(label, text, &out, required)))
    }

    fn sentences_joined(
        &mut self,
        text: &str,
        history: &[Turn],
        terms: &Terms,
    ) -> Result<Option<String>, Fail> {
        let gap = if self.ja { " " } else { "" };
        let mut joined = String::new();
        for sentence in retry::sentences(text, self.ja) {
            if punct_only(sentence) {
                // a closing bracket after the last full stop
                let kept = |c: &char| !self.ja || !"」』】〉》、。・".contains(*c);
                let marks: String = sentence.chars().filter(kept).collect();
                joined += &if self.ja { j::nfkc(&marks) } else { marks };
                continue;
            }
            let o = self.complete(sentence, history, terms)?;
            let o = j::trim(&o);
            if o.is_empty() {
                return Ok(None);
            }
            if !joined.is_empty() {
                joined += gap;
            }
            joined += o;
            if self.showing {
                self.shown = joined.clone() + gap;
            }
        }
        Ok(Some(joined))
    }

    fn candidate(
        &mut self,
        label: &str,
        text: &str,
        history: &[Turn],
        terms: &Terms,
        required: &[String],
    ) -> Tried {
        self.far_answer = false;
        let c = self.asked(label, text, history, terms, required)?;
        if self.far_answer {
            self.second_look(c, text, terms, required)
        } else {
            Ok(c)
        }
    }

    /// The larger model's answer has a hard problem: the phone's own model translates the sentence too, and its answer is
    /// taken only when it has fewer.
    fn second_look(
        &mut self,
        mut c: Candidate,
        text: &str,
        terms: &Terms,
        required: &[String],
    ) -> Tried {
        if let Some(fixed) = self
            .ja
            .then(|| neg_request::repair(text, &c.output))
            .flatten()
        {
            c = self.checked(&format!("{}+neg-repair", c.label), text, &fixed, required);
        }
        let lost = self.ja && neg_request::lost(text, &c.output);
        if c.hard() == 0 && !lost || self.skip_retry(&c) {
            return Ok(c);
        }
        let before = (self.showing, self.retrying, self.why.clone());
        (self.showing, self.retrying, self.why) = (false, true, "second".to_string());
        let examples = self.examples(text);
        let label = retry_label(examples.len(), 0) + "+own";
        let own = self.asked(&label, text, &examples, terms, required);
        (self.showing, self.retrying, self.why) = before;
        let own = match own {
            Err(e) if !e.io || e.cancelled() => return Err(e),
            Err(_) => return Ok(c),
            Ok(own) => own,
        };
        let own_lost = self.ja && neg_request::lost(text, &own.output);
        let take = match lost != own_lost {
            true => !own_lost && !j::blank(&own.output),
            false => own.better(&c),
        };
        Ok(if take { own } else { c })
    }

    fn asked(
        &mut self,
        label: &str,
        text: &str,
        history: &[Turn],
        terms: &Terms,
        required: &[String],
    ) -> Tried {
        let raw = self.in_pieces(text, history, terms)?;
        let out = self.polished(text, &raw);
        Ok(self.checked(label, text, &out, required))
    }

    fn in_pieces(&mut self, text: &str, history: &[Turn], terms: &Terms) -> Result<String, Fail> {
        if len16(text) <= MAX_PIECE_CHARS {
            return self.complete(text, history, terms);
        }
        let gap = if self.ja { " " } else { "" };
        let mut out = String::new();
        for piece in sentences::for_model(text, self.ja) {
            let o = self.complete(&piece, history, terms)?;
            if j::blank(&o) {
                return Ok(String::new()); // that part of the text would be silently missing
            }
            if !out.is_empty() {
                out += gap;
            }
            out += &o;
            if self.showing {
                self.shown = out.clone() + gap;
            }
        }
        Ok(out)
    }

    /// The turns of the conversation `history` begins with: the examples follow them.
    fn conversation_turns(&self, history: &[Turn]) -> usize {
        let now = self.s.history(self.ja);
        let same = history.iter().zip(&now).take_while(|(a, b)| a == b);
        same.count()
    }

    fn complete(&mut self, text: &str, history: &[Turn], terms: &Terms) -> Result<String, Fail> {
        self.s.way(self.ja).used = true;
        let (src, tgt) = (self.src, self.tgt);
        let read = |s: String| clean(&j::nfc(&s));
        if self.way.alone {
            let got = self.host.alone(src, tgt, text);
            let none = || Fail {
                io: false,
                message: "no answer".to_string(),
            };
            return got.filter(|g| !j::blank(g)).map(read).ok_or_else(none);
        }
        let of_conversation = self.conversation_turns(history);
        if !self.answered.contains(text) {
            let got = self.host.far(src, tgt, text, &history[..of_conversation]);
            if let Some(got) = got.filter(|g| !j::blank(g)) {
                self.answered.insert(text.to_string());
                self.far_answer = true;
                return Ok(read(got));
            }
        }
        let slot = match self.retrying {
            true => SLOT_RETRY,
            false => self.slot(),
        };
        if !self.retrying {
            self.s.way(self.ja).cached = of_conversation;
        }
        let mut begun = String::new();
        if let Some((_, l)) = self.lead.take_if(|(of, _)| of == text) {
            begun = l + " ";
        }
        let prompt = build(src, tgt, text, history, terms, self.s.set.polite) + &begun;
        if self.s.set.parts {
            let turns = match self.retrying {
                true => self.retry_turns,
                false => of_conversation,
            };
            let mut line = parts_line(slot, history, turns, terms, text, &prompt);
            if self.retrying {
                line = format!("{line} retrySlot=1 why={}", self.why);
            }
            self.host.parts(&line);
        }
        let draft = self.lines_before.clone() + &self.shown + &begun;
        let call = Call {
            slot,
            prompt: &prompt,
            max_tokens: max_tokens(text, self.ja, self.s.set.tight_ja_cap),
            repeats: if self.ja { traps::ja_repeats(text) } else { 0 },
            draft: self.showing.then_some(&draft[..]),
        };
        self.host.complete(&call).map(|out| read(begun + &out))
    }
}

/// The size of each part of a prompt (characters, no text): the conversation is in the cache, the rest is read anew.
fn parts_line(
    slot: i32,
    history: &[Turn],
    turns: usize,
    terms: &Terms,
    text: &str,
    prompt: &str,
) -> String {
    let chars = |a: &str, b: &str| len16(a) + len16(b);
    let of = |t: &[Turn]| -> usize { t.iter().map(|(a, b)| chars(a, b)).sum() };
    let turns = turns.min(history.len());
    let (conversation, examples) = history.split_at(turns);
    let glossary: usize = terms.iter().map(|(t, _)| chars(&t.source, &t.target)).sum();
    format!(
        "parts slot={slot} conversation={turns}/{}c examples={}/{}c glossary={}/{glossary}c input={}c prompt={}c",
        of(conversation),
        examples.len(),
        of(examples),
        terms.len(),
        len16(text),
        len16(prompt)
    )
}

/// The most tokens a translation may take; it bounds a loop. Japanese is short: `tight` allows a token a character.
pub(super) fn max_tokens(text: &str, into_nepali: bool, tight: bool) -> usize {
    let each = match (into_nepali, tight) {
        (true, _) => 5,
        (_, false) => 3,
        (_, true) => 1,
    };
    (48 + each * len16(text)).min(512)
}
