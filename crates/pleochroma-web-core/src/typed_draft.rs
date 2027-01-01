//! A text typed into a field and not applied yet, with the thing it was typed for.
//!
//! The text lives here and not in the component that shows the field, so it outlives a card
//! that leaves the screen.

use pleochroma_editor::trials::{TrialBook, checked_note};

/// A text typed into a field and not applied yet, with the thing (`K`) it was typed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedDraft<K> {
    held: Option<(K, String)>,
    problem: String,
}

impl<K> Default for TypedDraft<K> {
    fn default() -> Self {
        Self {
            held: None,
            problem: String::new(),
        }
    }
}

impl<K: PartialEq> TypedDraft<K> {
    /// The cutter typed `text` for `owner`; `stored` is what is kept now.
    ///
    /// Typing the kept text again ends the draft.
    pub fn typed(&mut self, owner: K, text: &str, stored: &str) {
        self.problem.clear();
        self.held = (text != stored).then(|| (owner, text.to_owned()));
    }

    /// The typed text, when it was typed for `owner`.
    #[must_use]
    pub fn text_for(&self, owner: &K) -> Option<&str> {
        self.held
            .as_ref()
            .filter(|(held, _)| held == owner)
            .map(|(_, text)| text.as_str())
    }

    /// The typed text and what it was typed for.
    #[must_use]
    pub fn held(&self) -> Option<(&K, &str)> {
        self.held
            .as_ref()
            .map(|(owner, text)| (owner, text.as_str()))
    }

    /// Why the text for `owner` was refused, "" when it was not.
    #[must_use]
    pub fn problem_for(&self, owner: &K) -> &str {
        if self.text_for(owner).is_some() {
            &self.problem
        } else {
            ""
        }
    }

    /// Applies the held text. Nothing held is `Ok`. A refused text stays, with its reason.
    ///
    /// `apply` must not reach this draft again: a refresh from inside it finds the draft
    /// borrowed.
    ///
    /// # Errors
    /// The reason `apply` refused the text with.
    pub fn settle(
        &mut self,
        apply: impl FnOnce(&K, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some((owner, text)) = self.held.as_ref() else {
            return Ok(());
        };
        match apply(owner, text) {
            Ok(()) => {
                self.discard();
                Ok(())
            }
            Err(reason) => {
                self.problem.clone_from(&reason);
                Err(reason)
            }
        }
    }

    /// Drops the held text and its reason.
    pub fn discard(&mut self) {
        self.held = None;
        self.problem.clear();
    }
}

/// Keeps the note held in `draft` in `book`. `Ok(false)`: its trial is gone, the text was
/// dropped.
///
/// # Errors
/// The sentence of [`checked_note`] for a note that is too long; the text stays.
pub fn settle_trial_note(
    draft: &mut TypedDraft<u32>,
    book: &mut TrialBook,
) -> Result<bool, String> {
    let mut kept = true;
    draft.settle(|number, text| {
        let note = checked_note(text)?;
        kept = book.set_note(*number, &note);
        Ok(())
    })?;
    Ok(kept)
}

#[cfg(test)]
mod tests;
