//! A message and what has to be added to it, joined the same way in every front end.

/// `message` with what has to be added to it; `true` when there is something to warn of.
///
/// Each note is trimmed and put behind the message after one space; empty ones are skipped.
#[must_use]
pub fn with_notes(message: &str, notes: &[&str]) -> (String, bool) {
    let mut said = message.to_owned();
    let mut warns = false;
    for note in notes.iter().map(|note| note.trim()) {
        if note.is_empty() {
            continue;
        }
        said.push(' ');
        said.push_str(note);
        warns = true;
    }
    (said, warns)
}

#[cfg(test)]
mod tests {
    use super::with_notes;

    #[test]
    fn notes_follow_a_message_and_make_it_a_warning() {
        const MESSAGE: &str = "Saved 'x'.";
        let rows: [(&[&str], &str, bool); 6] = [
            (&[], "Saved 'x'.", false),
            (&["", ""], "Saved 'x'.", false),
            (&["A.", ""], "Saved 'x'. A.", true),
            (&["", " B. "], "Saved 'x'. B.", true),
            (&["A.", "B."], "Saved 'x'. A. B.", true),
            (&["  "], "Saved 'x'.", false),
        ];
        for (notes, said, warns) in rows {
            assert_eq!(
                with_notes(MESSAGE, notes),
                (said.to_owned(), warns),
                "{notes:?}"
            );
        }
    }
}
