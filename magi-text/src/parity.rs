//! The rules by the kind names of `tools/Parity.java` (the Java of the phone app): one entry the app calls
//! through JNI (rtranslator-native `jni_text.rs`), and the test that compares every kind with the Java's
//! outputs (`rewrite/java_parity.tsv`). `a` holds the kind's fields after the kind, as in a parity line.
use crate::alternatives;
use crate::check::jregex::nfc;
use crate::given_phrases;
use crate::glossary::Term;
use crate::prep::Meant;
use crate::retry::{self, Person};
use crate::rewrite::*;
use crate::sentences;

/// between the pieces of a text, which may hold line breaks
const BETWEEN: &str = "\u{1f}";

fn yes(b: bool) -> String {
    if b { "1" } else { "" }.to_string()
}

/// The turns of a conversation: source, translation, source ...
fn turns<'a>(a: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    a.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect()
}

/// A person by the name JaPerson.Person has.
fn person(name: &str) -> Option<Person> {
    match name {
        "ME" => Some(Person::Me),
        "YOU" => Some(Person::You),
        "NOT_ME" => Some(Person::NotMe),
        _ => None,
    }
}

fn person_name(p: Person) -> &'static str {
    match p {
        Person::Me => "ME",
        Person::You => "YOU",
        Person::NotMe => "NOT_ME",
    }
}

fn terms(t: Vec<Term>) -> String {
    let t: Vec<String> = t
        .iter()
        .map(|t| format!("{}={}", t.source, t.target))
        .collect();
    t.join("|")
}

/// `terms` as MagiTerms.pick gives them after a rule's own fields: source, target, "1" for one the
/// translation must hold.
fn given(a: &[&str]) -> Option<Vec<(Term, bool)>> {
    let (terms, []) = a.as_chunks::<3>() else {
        return None;
    };
    let term = |t: &[&str; 3]| {
        let (source, target) = (t[0].to_string(), t[1].to_string());
        (Term { source, target }, t[2] == "1")
    };
    Some(terms.iter().map(term).collect())
}

/// A line for each term, in the same three fields. A rule adds hints only: what must be held is among the given.
fn with_flags(out: Vec<Term>, given: &[(Term, bool)]) -> String {
    let line = |t: Term| {
        let same = |g: &&(Term, bool)| g.0.source == t.source && g.0.target == t.target;
        let required = given.iter().find(same).is_some_and(|g| g.1);
        let flag = if required { "1" } else { "" };
        format!("{}\t{}\t{flag}\n", t.source, t.target)
    };
    out.into_iter().map(line).collect()
}

/// A line for each issue: its kind, "1" for a hard one, and "+" before its detail when it has one
fn issues(found: Vec<crate::check::Issue>) -> String {
    let line = |i: crate::check::Issue| {
        let hard = if i.hard { "1" } else { "" };
        let detail = i.detail.map(|d| format!("+{d}")).unwrap_or_default();
        format!("{}\t{hard}\t{detail}\n", i.kind.name())
    };
    found.into_iter().map(line).collect()
}

/// The issues NumberRepair reads: "lost" or "added", "1" for a hard one, the number
fn number_issues(a: &[&str]) -> Option<Vec<crate::check::Issue>> {
    use crate::check::{Issue, Kind};
    let (issues, []) = a.as_chunks::<3>() else {
        return None;
    };
    let issue = |i: &[&str; 3]| Issue {
        kind: match i[0] {
            "lost" => Kind::NUMBER_LOST,
            _ => Kind::NUMBER_ADDED,
        },
        hard: i[1] == "1",
        detail: Some(i[2].to_string()),
    };
    Some(issues.iter().map(issue).collect())
}

/// The output of `kind` for the fields `a`, as Parity.java writes it; None for a kind it does not know or too
/// few fields.
pub fn run(kind: &str, a: &[&str]) -> Option<String> {
    let f = |i: usize| a.get(i).copied();
    Some(match kind {
        "phr" => ja_input(f(0)?),
        "spell" => ne_spelling(f(0)?),
        "punct" => ne_punctuation(f(0)?),
        "nenum" => ne_numbers(f(0)?),
        "nereq" => ne_input(f(0)?),
        "viin" => vi_input(f(0)?),
        "call" => {
            let (call, rest) = ne_call(f(0)?);
            format!("{call}|{rest}")
        }
        "last" => ne_without_last(f(0)?),
        "quote" => ne_quotes(f(0)?),
        // all of JaNumberPhrases.forNepali, as the translator calls it
        "phrne" => ja_input_ne(f(0)?),
        // JaNumberPhrases.forNepali and forVietnamese: with the bans rewritten and who it is about
        "whone" => subject::who(&bans::ne(&ja_input_ne(f(0)?))),
        "withback" => subject::with_back(f(0)?),
        "phrvi" => ja_input_vi(f(0)?),
        "whovi" => subject::who(&bans::vi(&ja_input_vi(f(0)?))),
        "back" => subject::without_back(f(0)?),
        "subj" => {
            // question, the other's last words (empty: none), then turns as pairs; a parity line ends with the
            // Java's output, which the caller has cut off
            let turns = turns(a.get(2..)?);
            subject::add(f(0)?, Some(f(1)?).filter(|q| !q.is_empty()), &turns)
        }
        "usual" => crate::phrases::phrase_key(f(0)?),
        "near" => crate::phrases::near_key(f(0)?),
        "count" => counting::to_ne(f(0)?).unwrap_or("-".to_string()),
        "neg" => crate::neg_request::repair(f(0)?, f(1)?).unwrap_or("-".to_string()),
        "hint" => {
            let (s, x, y) = (f(0)?, f(1)?, f(2)?);
            terms(hints::everyday(
                s,
                x,
                y,
                names::add(s, x, y, hints::fixed(s, x, y, vec![])),
            ))
        }
        // with fixed_terms_own.tsv
        "own" => {
            let (s, x, y) = (f(0)?, f(1)?, f(2)?);
            let t = hints::all_fixed(s, x, y, vec![]);
            terms(hints::everyday(s, x, y, names::add(s, x, y, t)))
        }
        // what was heard: JaCareAsrFix.fixRules and fixWithContext, NameHints.fix
        "care" => crate::heard::by_words(f(0)?),
        "context" => crate::heard::by_context(f(0)?, f(1)?),
        "name" => crate::name_hints::fix(f(0)?, f(1)?),
        // all of FixedTerms.add but the user's own words
        "hints" => {
            let (s, x, y) = (f(0)?, f(1)?, f(2)?);
            let given = given(&a[3..])?;
            let t = given.iter().flat_map(|(t, required)| match required {
                true => vec![t.clone()],
                false => hints::skip(s, x, y, vec![t.clone()]),
            });
            let t = hints::all_fixed(s, x, y, t.collect());
            let t = hints::everyday(s, x, y, names::add(s, x, y, t));
            with_flags(t, &given)
        }
        // PhraseBook.lookupJaNe, lookupNeJa: the text, the book's stamp, the language of the text
        "phrase" => {
            let (text, book) = (f(0)?, given_phrases::book(f(1)?)?);
            let hit = match f(2)? {
                "ja" => book.lookup_ja_ne(text),
                _ => book.lookup_ne_ja(text),
            };
            hit.unwrap_or("-".into())
        }
        "phrase_vi" => {
            let hit = given_phrases::vi(f(1)?)?.lookup_ja_vi(f(0)?);
            hit.unwrap_or("-".into())
        }
        // ExampleBank.similar: the text, the book's stamp, the language, the most, the least alike
        "examples" => {
            let bank = given_phrases::book(f(1)?)?.examples();
            let (k, min) = (f(3)?.parse().ok()?, f(4)?.parse().ok()?);
            let found = bank.similar(f(0)?, f(2)?, k, min, true).into_iter();
            found.map(|(s, t)| format!("{s}\t{t}\n")).collect()
        }
        // Glossary.termsJaNe, termsNeJa, longestHints: the list, its stamp, the most terms, the text
        "terms" => {
            let max = f(2)?.parse().ok()?;
            let flag = |(t, required): (Term, bool)| {
                let flag = if required { "1" } else { "" };
                format!("{}\t{}\t{flag}\n", t.source, t.target)
            };
            let found = crate::given_terms::find(f(0)?, f(1)?, f(3)?, max)?;
            found.into_iter().map(flag).collect()
        }
        "surnames" => {
            let given = given(&a[1..])?;
            let t = given.iter().map(|g| g.0.clone()).collect();
            with_flags(surnames::add(f(0)?, t), &given)
        }
        // TranslationValidator.validateJaToNe, validateNeToJa: the source, the translation, the terms it must hold
        "check_ne" => {
            let required: Vec<String> = a.get(2..)?.iter().map(|t| t.to_string()).collect();
            issues(crate::check::validate_ja_to_ne(f(0)?, f(1)?, &required))
        }
        "check_ja" => issues(crate::check::validate_ne_to_ja(f(0)?, f(1)?)),
        "norm" => crate::prep::normalize(f(0)?),
        "modern" => crate::prep::modernize(f(0)?),
        // the text, what it was translated from: JaNeTranslator.finishJa, finishNe, AddedDay.without
        "finish_ja" => {
            let (ja, ne) = (crate::post::finish_ja(f(0)?), f(1)?);
            crate::post::finish_ja_from_ne(&crate::check::units::without_added_day(ne, &ja), ne)
        }
        "finish_ne" => crate::post::finish_ne(f(0)?, f(1)?),
        "day" => crate::check::units::without_added_day(f(1)?, f(0)?),
        "unsaid" => crate::post::vi_unsaid::drop(f(1)?, f(0)?),
        "unsaid_ja" => crate::post::ja_unsaid::drop(f(1)?, f(0)?),
        // JaTone.fit: the Japanese, what it was translated from, in which language
        "tone" => crate::post::ja_tone::fit(f(1)?, f(2)?, f(0)?),
        "declines" => crate::prep::declines(f(0)?),
        // JaAnswer.clarify: the question, the answer
        "clarify" => crate::prep::clarify(f(0)?, f(1)?),
        "idioms" => crate::prep::rewrite(f(0)?),
        "hindi" => crate::prep::hindi_to_ne(f(0)?),
        // JaIdioms.neParticles: the Japanese, the Nepali
        "particles" => crate::prep::ne_particles(f(0)?, f(1)?),
        "dialect" => crate::prep::standard(f(0)?),
        // CareRegister.fix: the Japanese, the Nepali
        "care_ne" => crate::post::care_fix(f(0)?, f(1)?),
        // JaPerson.of; contradicts: the person, the Nepali; withSubject: the person, the Japanese
        "person" => retry::ja_person(f(0)?).map_or("-", person_name).to_string(),
        "contradicts" => yes(retry::contradicts(person(f(0)?), f(1)?)),
        "with_subject" => retry::with_subject(f(1)?, person(f(0)?)),
        // PlamoTranslator: firstPersonPastWithoutSubject, tenseLost (the Nepali, the Japanese)
        "first_past" => yes(retry::first_person_past_without_subject(f(0)?)),
        "tense_lost" => yes(retry::tense_lost(f(0)?, f(1)?)),
        // copiedTurn, repeatsLastShort: the input, the output, then turns as pairs
        "copied" => {
            let at = retry::copied_turn(f(0)?, f(1)?, &turns(a.get(2..)?));
            at.map_or("-".to_string(), |i| i.to_string())
        }
        "copied_short" => yes(retry::repeats_last_short(f(0)?, f(1)?, &turns(a.get(2..)?))),
        // droppedSentence: the source, the translation, the source's language
        "dropped" => yes(retry::dropped_sentence(f(0)?, f(1)?, f(2)? == "ja")),
        // NePieces.lost: the Nepali, the Japanese; forModel; unnamed: the Nepali, the Japanese
        "pieces" => crate::check::pieces::lost(f(0)?, f(1)?).unwrap_or("-".to_string()),
        "pieces_in" => ne_counts(&ne_pieces(&nfc(f(0)?))),
        "pieces_out" => ja_unnamed(&ne_pieces(&nfc(f(0)?)), f(1)?),
        "deliberative" => crate::prep::deliberative(f(0)?),
        "not_without" => requests::not_without(f(0)?),
        // NumberRepair.repair: the Nepali, "1" for small numbers too, then the numbers lost and added
        "zeros" => {
            let out = crate::check::zeros::replaced(f(0)?, &number_issues(&a[2..])?, f(1)? == "1");
            out.unwrap_or("-".to_string())
        }
        // QualityScorer.chrF, score: the bits of the double
        "chrf" => format!("{:x}", crate::quality::chrf(f(0)?, f(1)?).to_bits()),
        "score" => {
            let s = crate::quality::score(f(0)?, f(1)?, f(2)?, a.get(3..)?);
            format!("{:x}", s.to_bits())
        }
        // Alternatives.wordProblem: the source, the target language, the word, the one chosen for it
        "alt_word" => {
            use alternatives::WordProblem::*;
            match alternatives::word_problem(f(0)?, f(1)?, f(2)?, f(3)?) {
                None => "-",
                Some(Empty) => "EMPTY",
                Some(NotInSentence) => "NOT_IN_SENTENCE",
                Some(WrongScript) => "WRONG_SCRIPT",
            }
            .to_string()
        }
        // numbersKept: what was read, the wording, the two languages; reordered: the wording, the shown one; newlyI: the
        // wording, the shown one, what was read; agrees: the Japanese, then those it may agree with
        "alt_numbers" => yes(alternatives::numbers_kept(f(0)?, f(1)?, f(2)?, f(3)?)),
        "alt_order" => yes(alternatives::reordered(f(0)?, f(1)?)),
        "alt_i" => yes(alternatives::newly_i(f(0)?, f(1)?, f(2)?)),
        "alt_agrees" => {
            let right: Vec<String> = a.get(1..)?.iter().map(|r| r.to_string()).collect();
            yes(alternatives::agrees(f(0)?, &right))
        }
        // UserGlossary: the stamp of the table, the two languages, the text, then the hints (first) or the translation
        // (missing)
        "my_first" => {
            let given = given(&a[4..])?;
            let t = given.iter().map(|g| g.0.clone()).collect();
            let mine = crate::word_table::given(f(0)?)?;
            // the user's rows stand in front as hints, also one that is a given term to hold
            let own = mine.first(f(1)?, f(2)?, f(3)?, Vec::new()).len();
            let mut out = mine.first(f(1)?, f(2)?, f(3)?, t);
            let rest = out.split_off(own.min(out.len()));
            with_flags(out, &[]) + &with_flags(rest, &given)
        }
        "my_whole" => {
            let mine = crate::word_table::given(f(0)?)?;
            mine.whole(f(1)?, f(2)?, f(3)?).unwrap_or("-").to_string()
        }
        "my_missing" => {
            let mine = crate::word_table::given(f(0)?)?;
            mine.missing(f(1)?, f(2)?, f(3)?, f(4)?).to_string()
        }
        // TranslationValidator.answerDirection: JaAnswer.Kind, the translation, its language
        "flipped" => {
            let meant = match f(0)? {
                "DECLINE" => Meant::Decline,
                "CONSENT" => Meant::Consent,
                _ => return None,
            };
            yes(crate::check::answer::flipped(meant, f(1)?, f(2)?))
        }
        "asks_ja" => yes(crate::prep::is_question_ja(f(0)?)),
        "fragment" => yes(sentences::fragment(f(0)?)),
        "show_pieces" => sentences::to_show(f(0)?).join(BETWEEN),
        // PlamoTranslator.pieces: the text, its language
        "model_pieces" => sentences::for_model(f(0)?, f(1)? == "ja").join(BETWEEN),
        // SentenceEnd.complete: the text, its language
        "over" => yes(sentences::over(f(0)?, f(1)?)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::run;

    /// JaNumberPhrases.forNepali and forVietnamese end with who it is about: the app asks for whone and whovi, not for
    /// phrne and phrvi, which stop before that.
    #[test]
    fn the_japanese_for_the_model_says_who() {
        let ne = run("whone", &["目薬をさしてあげてください。"]);
        assert_eq!(
            ne.as_deref(),
            Some("利用者さんに目薬をさしてあげてください。")
        );
        let vi = run("whovi", &["浴室でうずくまっていました。"]);
        assert_eq!(
            vi.as_deref(),
            Some("利用者さんが浴室でうずくまっていました。")
        );
    }
}
