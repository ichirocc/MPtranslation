//! The phrase books the app has loaded (jane/PhraseBook, ViPhrases: the user's file, then the built-in table), given
//! whole by MagiTerms.java, for PhraseBook.lookupJaNe, lookupNeJa, ExampleBank.similar and ViPhrases.lookupJaVi.
use crate::phrases::{PhraseBook, ViPhrases};
use std::sync::{Arc, PoisonError, RwLock};

/// A book and the stamp of the app's it is a copy of
type Given<T> = RwLock<Option<(String, Arc<T>)>>;
static BOOK: Given<PhraseBook> = RwLock::new(None);
static VI: Given<ViPhrases> = RwLock::new(None);

/// `text`: the stamp, then the lines. For Nepali: Japanese, Nepali, "ja", "ne" or "" for a line of one direction, "1" for an
/// example too; an empty line is where the book asked next begins. For Vietnamese: the lines of its file.
pub(crate) fn give(id: &str, text: Option<&str>) -> bool {
    let parts = text.map(|t| t.split_once('\n').unwrap_or((t, "")));
    match id {
        "given_phrases" => set(&BOOK, parts.map(|(stamp, t)| (stamp, read(t)))),
        "given_phrases_vi" => set(&VI, parts.map(|(stamp, t)| (stamp, ViPhrases::load(t)))),
        _ => return false,
    }
    true
}

fn set<T>(given: &Given<T>, book: Option<(&str, T)>) {
    let book = book.map(|(stamp, book)| (stamp.to_string(), Arc::new(book)));
    *given.write().unwrap_or_else(PoisonError::into_inner) = book;
}

fn get<T>(given: &Given<T>, stamp: &str) -> Option<Arc<T>> {
    let now = given.read().unwrap_or_else(PoisonError::into_inner);
    now.as_ref().filter(|g| g.0 == stamp).map(|g| g.1.clone())
}

fn read(text: &str) -> PhraseBook {
    let one = |lines: &str| {
        let mut book = PhraseBook::default();
        for l in lines.lines() {
            if let [ja, ne, only, example] = l.split('\t').collect::<Vec<_>>()[..] {
                book.add_line(ja, ne, only == "ja", only == "ne", example == "1");
            }
        }
        book
    };
    let mut books = text.rsplit("\n\n").map(one);
    let last = books.next().unwrap_or_default();
    books.fold(last, |next, book| book.with_fallback(Arc::new(next)))
}

/// The book with this stamp; None: it is not here (any more).
pub(crate) fn book(stamp: &str) -> Option<Arc<PhraseBook>> {
    get(&BOOK, stamp)
}

pub(crate) fn vi(stamp: &str) -> Option<Arc<ViPhrases>> {
    get(&VI, stamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_books_the_app_gives() {
        assert!(!give("given_words", None));
        let text = "3\nお茶です\tचिया हो।\t\t1\n水です\tपानी हो।\tja\t\n\nお茶です\tचिया।\t\t1\n薬です\tऔषधि हो।\t\t1";
        assert!(give("given_phrases", Some(text)));
        assert!(book("2").is_none());
        let b = book("3").unwrap();
        assert_eq!(b.lookup_ja_ne("お茶です。").as_deref(), Some("चिया हो।"));
        assert_eq!(b.lookup_ja_ne("薬です").as_deref(), Some("औषधि हो।"));
        assert_eq!(b.lookup_ne_ja("औषधि हो").as_deref(), Some("薬です"));
        assert_eq!(b.lookup_ne_ja("पानी हो"), None);
        assert_eq!(b.examples().len(), 3);
        assert!(give(
            "given_phrases_vi",
            Some("4\n#\n薬です\tĐây là thuốc.")
        ));
        let v = vi("4").unwrap();
        assert_eq!(v.lookup_ja_vi("薬です。").as_deref(), Some("Đây là thuốc."));
        assert!(give("given_phrases_vi", None));
        assert!(vi("4").is_none());
    }
}
