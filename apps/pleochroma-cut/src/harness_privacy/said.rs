//! A text of the program as a harness may hold it.

use std::path::Path;

use super::{safe_text, without_folder};

/// A text the program said. It can be compared, and shown only without private words.
///
/// It has no `Debug` and no `Display`, and nothing gives the text itself: a derived `Debug`
/// would print it in every `{:?}`.
#[derive(Clone, PartialEq, Eq)]
pub struct Said {
    place: &'static str,
    text: String,
}

impl Said {
    /// The text seen in `place` ("a toast"); `None` for an empty text.
    #[must_use]
    pub fn new(place: &'static str, text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        (!text.is_empty()).then_some(Self { place, text })
    }

    /// Whether the text is exactly `sentence`.
    #[must_use]
    pub fn is(&self, sentence: &str) -> bool {
        self.text == sentence
    }

    /// Whether the text holds `part`.
    #[must_use]
    pub fn holds(&self, part: &str) -> bool {
        self.text.contains(part)
    }

    /// The text for a diagnostic: the finding for its place when it holds one of `words`.
    #[must_use]
    pub fn safe(&self, words: &[String]) -> String {
        safe_text(words, &self.text, self.place)
    }

    /// The text with `folder`, in both spellings, written as `<profile>`; for a start that
    /// failed before there is a list of private words.
    #[must_use]
    pub fn without(&self, folder: &Path) -> String {
        without_folder(&self.text, folder)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Said, without_folder};

    #[test]
    fn a_said_text_is_shown_without_private_words() {
        let words = vec!["zq7marker9x".to_owned()];
        let raw = "Saved to C:/Users/ZQ7Marker9X/a.asc";
        for place in [
            "a toast",
            "a message",
            "a panic message",
            "a file dialog failure",
        ] {
            let private = Said::new(place, raw).expect("a text");
            let clean = Said::new(place, "Design saved").expect("a text");
            assert_eq!(private.safe(&words), format!("private text in {place}"));
            assert_eq!(clean.safe(&words), "Design saved");
            assert_eq!(private.safe(&[]), raw);
            assert_eq!(clean.safe(&[]), "Design saved");
            assert!(clean.is("Design saved"));
            assert!(!clean.is("Design"));
            assert!(clean.holds("Design"));
            assert!(!clean.holds("design"));
            assert!(Said::new(place, "Design saved") == Some(clean.clone()));
            let elsewhere = if place == "a toast" {
                "a message"
            } else {
                "a toast"
            };
            assert!(Said::new(elsewhere, "Design saved") != Some(clean));
        }
        assert!(Said::new("a toast", "").is_none());
    }

    #[test]
    fn a_failed_start_names_no_profile_folder() {
        let text = r"at C:\tmp\p1\db and C:/tmp/p1/db";
        let said = Said::new("a panic message", text).expect("a text");
        let root = Path::new(r"C:\tmp\p1");
        assert_eq!(said.without(root), r"at <profile>\db and <profile>/db");
        assert_eq!(said.without(Path::new("")), text);
        assert_eq!(without_folder("nothing here", root), "nothing here");
    }
}
