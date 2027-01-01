//! Japanese <-> Vietnamese, one sentence without a conversation (jane/JaViTranslator).
use super::prompt::build;
use super::{words, Call, Fail, Host, SLOT_RETRY};
use crate::check::{jregex as j, safety, traps, units};
use crate::given_terms::{self, List};
use crate::prep;
use crate::rewrite::{self, bans, hints, subject};
use crate::word_table::{self, WordTable};
use fancy_regex::Regex;
use std::sync::{Arc, LazyLock};

/// The Japanese -> Vietnamese terms and the user's own words, by the stamps the app gave them with.
pub struct Books {
    pub(super) terms: Arc<List>,
    pub(super) mine: Option<Arc<WordTable>>,
}

impl Books {
    /// None: one of them is not here (any more). `mine` is empty when the user has no words.
    pub fn given(terms: &str, mine: &str) -> Option<Books> {
        Some(Books {
            terms: given_terms::list("given_ja_vi", terms)?,
            mine: match mine {
                "" => None,
                stamp => Some(word_table::given(stamp)?),
            },
        })
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Way {
    pub from_ja: bool,
    /// fewer tokens into Japanese
    pub tight_ja_cap: bool,
    /// an answer with a sentence too few is kept: no other engine is asked
    pub keep_shorter: bool,
    /// a changed unit or a lost "not" is drawn once more
    pub safety_check: bool,
    /// only `Host::alone` answers
    pub alone: bool,
    /// it is shown while it is written
    pub draft: bool,
}

/// What the model reads.
fn read(text: &str, from_ja: bool) -> String {
    if !from_ja {
        return rewrite::vi_read(text);
    }
    let t = rewrite::ja_input_vi(&prep::normalizer::drop_unread(text));
    words::closed(&subject::who(&bans::vi(&t)))
}

fn sentences(t: &str) -> usize {
    static END: LazyLock<Regex> = LazyLock::new(|| j::p("(?<=[。？！?!])|(?<=[^.]\\.)(?![\\d.])"));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| j::full("[\\d.]+"));
    let said = |s: &&str| !j::blank(s) && !j::is_match(&NUMBER, j::trim(s));
    j::split(t, &END).into_iter().filter(said).count()
}

/// None: not by this model (the app asks another engine).
pub fn translate(
    host: &mut impl Host,
    books: &Books,
    text: &str,
    way: Way,
) -> Result<Option<String>, Fail> {
    let ja = way.from_ja;
    let (src, tgt) = if ja { ("ja", "vi") } else { ("vi", "ja") };
    let read = read(text, ja);
    let terms = if ja {
        books.terms.terms(&read, 0)
    } else {
        Vec::new()
    };
    let terms = hints::to_given(src, tgt, &read, terms);
    let terms = match &books.mine {
        Some(mine) => mine.before_given(src, tgt, &read, terms),
        None => terms,
    };
    let prompt = build(src, tgt, &read, &[], &terms, !ja);
    let max_tokens = match !ja && way.tight_ja_cap {
        true => super::run::max_tokens(&read, false, true),
        false => 48 + 2 * read.len(),
    };
    let wrong = |out: &str| safety::wrong(ja, text, out).is_some();
    let lost = |out: &str| safety::number_lost(&read, out).filter(|_| ja);
    let of_this_day = |out: &str| match ja {
        true => j::trim(out).to_string(),
        false => units::without_added_day(text, j::trim(out)),
    };

    let far = match way.alone {
        true => host.alone(src, tgt, &read),
        false => host.far(src, tgt, &read, &[]),
    };
    let mut far = far.filter(|out| !j::blank(out));
    if way.alone && far.is_none() {
        return Ok(None);
    }
    // the larger model would say the same again
    if !way.alone
        && far
            .as_ref()
            .is_some_and(|out| wrong(out) || lost(out).is_some())
    {
        host.parts("the larger model's answer failed a check: the phone's own used");
        far = None;
    }
    let out = match far {
        Some(out) => out,
        None => host.complete(&Call {
            slot: SLOT_RETRY,
            prompt: &prompt,
            max_tokens,
            repeats: if ja { traps::ja_repeats(text) } else { 0 },
            draft: way.draft.then_some(""),
        })?,
    };
    let mut out = of_this_day(&out);
    if out.is_empty() {
        return Ok(None);
    }
    let said = sentences(text);
    if said >= 2 && sentences(&out) < said {
        host.parts(match way.keep_shorter {
            true => "sentence dropped: PLaMo's answer kept (latencyGuards)",
            false => "sentence dropped: HY-MT used",
        });
        return Ok(way.keep_shorter.then_some(out));
    }
    if let Some(n) = lost(&out) {
        host.parts(&format!("rejected (number {n} lost): HY-MT used"));
        return Ok(None);
    }
    if way.alone {
        return Ok(Some(out));
    }
    let used = |yes| if yes { "used" } else { "no better" };
    if ja && words::vi_item_dropped(text, &out) {
        let again = j::trim(&host.draw(SLOT_RETRY, &prompt, max_tokens)?).to_string();
        let all = !again.is_empty() && !words::vi_item_dropped(text, &again);
        let line = format!("list item lost: translated once more, {}", used(all));
        host.parts(&line);
        if all {
            out = again;
        }
    }
    if way.safety_check && wrong(&out) {
        let again = of_this_day(&host.draw(SLOT_RETRY, &prompt, max_tokens)?);
        let right = !again.is_empty()
            && sentences(&again) >= sentences(&out)
            && !wrong(&again)
            && lost(&again).is_none();
        let line = format!("safety check: translated once more, {}", used(right));
        host.parts(&line);
        if right {
            out = again;
        } else if safety::other_script(text, &out) {
            return Ok(None);
        }
    }
    Ok(Some(out))
}
