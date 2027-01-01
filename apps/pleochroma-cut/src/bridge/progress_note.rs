//! The text an export says while it runs.

/// What an export says while it runs: one or more whole sentences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressNote(String);

impl ProgressNote {
    /// `text` as a note: white space at its end is removed, and "." is added unless it ends
    /// with ".", "!", "?" or "…". An empty text stays empty.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        let mut text = text.into();
        text.truncate(text.trim_end().len());
        if !text.is_empty() && !text.ends_with(['.', '!', '?', '…']) {
            text.push('.');
        }
        Self(text)
    }

    /// Both notes, with one blank between them.
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        Self([self.0, next.0].join(" "))
    }

    /// Both notes in this order, or the one that exists.
    #[must_use]
    pub fn joined(first: Option<Self>, second: Option<Self>) -> Option<Self> {
        match (first, second) {
            (Some(first), Some(second)) => Some(first.then(second)),
            (first, second) => first.or(second),
        }
    }

    /// The text of the note, for comparisons in tests.
    #[cfg(test)]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The note as its text.
    #[must_use]
    pub fn into_text(self) -> String {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_always_ends_its_sentence_and_two_notes_are_two_sentences() {
        for (input, text) in [
            ("a", "a."),
            ("a.", "a."),
            ("a!", "a!"),
            ("a?", "a?"),
            ("a…", "a…"),
            ("a \n", "a."),
            ("a. ", "a."),
            ("", ""),
        ] {
            assert_eq!(ProgressNote::new(input).as_str(), text, "{input:?}");
        }
        let n = |text: &str| ProgressNote::new(text);
        for (first, second, joined) in [
            (Some(n("a")), Some(n("b")), Some("a. b.")),
            (Some(n("a")), None, Some("a.")),
            (None, Some(n("b")), Some("b.")),
            (None, None, None),
        ] {
            assert_eq!(
                ProgressNote::joined(first, second)
                    .as_ref()
                    .map(ProgressNote::as_str),
                joined
            );
        }
        assert_eq!(n("a").then(n("b")).into_text(), "a. b.");
    }
}
