//! NeQuotes: what somebody says, put in quotation marks before the model reads it. Nepali passes
//! on the person's own words (तानाका सान म घर जान्छु भन्नुहुन्छ), and without the marks the model took
//! "I" for the speaker, or a refusal for an order.
use super::tables;
use crate::check::jregex as j;
use fancy_regex::Regex;
use std::sync::LazyLock;

struct Tables {
    sentence: Regex,
    tells: Regex,
    mine: Regex,
    order: Regex,
    whole: Regex,
    to: Regex,
    give: Regex,
    no_quote: Regex,
    asks: Regex,
    asks_for: Regex,
    staff: Regex,
    of_me: Regex,
    pronoun: Regex,
    two: Regex,
    again: Regex,
    i_do: Regex,
    i: Regex,
}

static T: LazyLock<Tables> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("NeQuotes.{n}"));
    Tables {
        sentence: p("SENTENCE"),
        tells: p("TELLS"),
        mine: p("MINE"),
        order: p("ORDER"),
        whole: p("WHOLE"),
        to: p("TO"),
        give: p("GIVE"),
        no_quote: p("NO_QUOTE"),
        asks: p("ASKS"),
        asks_for: p("ASKS_FOR"),
        staff: p("STAFF"),
        of_me: p("OF_ME"),
        pronoun: p("PRONOUN"),
        two: p("TWO"),
        again: p("AGAIN"),
        i_do: p("I_DO"),
        i: p("I"),
    }
});

pub fn mark(ne: &str) -> String {
    if !ne.contains("भन") && !ne.contains("सोध") {
        return ne.to_string();
    }
    j::split(ne, &T.sentence)
        .into_iter()
        .map(|s| one(s).unwrap_or_else(|| s.to_string()))
        .collect()
}

fn one(s: &str) -> Option<String> {
    let t = &*T;
    let c = j::captures(&t.tells, s)?;
    let text = |i: usize| c.get(i).map(|m| m.as_str());
    let (who, words, end) = (j::group(&c, 1), j::group(&c, 4), j::group(&c, 7));
    let (said, asked) = (text(5), text(6));
    let to = text(3).map_or(String::new(), |x| format!(" {x}"));
    let by = text(2).is_some();
    let is = j::is_match;
    let asks = is(&t.asks, words);
    if is(&t.no_quote, words) || !is(&t.whole, words) || (is(&t.to, words) && !is(&t.give, words)) {
        return None;
    }
    let own = if asked.is_some() {
        asks
    } else {
        is(&t.mine, words)
            || (by && is(&t.order, words))
            || (is(&t.asks_for, words) && !is(&t.staff, who))
    };
    if !own
        || (said.is_some()
            && is(&t.of_me, who)
            && !is(&t.i_do, words)
            && !is(&t.order, words))
        // two things told, only the last one said
        || is(&t.two, words)
        || (is(&t.pronoun, who) && is(&t.again, words))
    {
        return None;
    }
    // आज नुहाउँदिन alone was read as 今日はお風呂に入らないで
    let i = if is(&t.i_do, words) && !is(&t.i, words) {
        "म "
    } else {
        ""
    };
    let said = said.map(|x| {
        if x == "भन्नुहुन्छ" {
            "भन्दै हुनुहुन्छ"
        } else {
            x
        }
    });
    let le = if by || !said.is_some_and(|x| x.starts_with("भन्दै")) {
        "ले"
    } else {
        ""
    };
    let verb = match asked {
        Some(a) => format!("भनेर {a}"),
        None => said?.to_string(),
    };
    Some(format!(
        "{who}{le}{to} \"{i}{words}{}\" {verb}{}",
        if asks { "?" } else { "" },
        end.replace('?', "।")
    ))
}
