//! The question "Custom RI..." of the Material list: when it is asked and what a typed index
//! answers.

use std::cell::RefCell;

use pleochroma_cut_core::{Design, MaterialSelection};

use super::picked_selection;
use crate::{HistoryDesignId, material::with_typed_index};

/// The question "Custom RI..." of the Material list: the design it was asked for.
#[derive(Debug, Default)]
pub struct CustomRiQuestion(RefCell<Option<HistoryDesignId>>);

impl CustomRiQuestion {
    /// Opens the question for `design`.
    pub fn ask(&self, design: HistoryDesignId) {
        *self.0.borrow_mut() = Some(design);
    }

    /// Ends the question.
    pub fn withdraw(&self) {
        *self.0.borrow_mut() = None;
    }

    /// Whether it is open for `design`. A question asked for another design is dropped, so an
    /// Undo cannot open it again.
    #[must_use]
    pub fn is_open_for(&self, design: &HistoryDesignId) -> bool {
        let mut asked = self.0.borrow_mut();
        if asked.as_ref() == Some(design) {
            return true;
        }
        *asked = None;
        false
    }

    /// Notes what a pick of `row` means for the question, the last row of `options`. `true`: the
    /// pick only asks (or repeats what the design is), so no edit follows. `false`: an ordinary
    /// pick; an open question ends.
    pub fn note_pick(
        &self,
        design: &Design,
        now: &HistoryDesignId,
        row: i32,
        options: &[String],
    ) -> bool {
        let asks = usize::try_from(row).is_ok_and(|row| options.len().checked_sub(1) == Some(row));
        if !asks {
            self.withdraw();
            return false;
        }
        let material = &design.material;
        if material.name.is_some() || material.refractive_index_override.is_none() {
            self.ask(now.clone());
        }
        true
    }
}

/// The selection an index typed in the RI field makes. While the list asks for a custom index
/// (`asked`) the material's name goes with it, and a blank text changes nothing (`None`).
///
/// # Errors
///
/// The sentence of [`with_typed_index`] for a text that is no index above 1.
pub fn typed_index_selection(
    design: &Design,
    asked: bool,
    text: &str,
) -> Result<Option<MaterialSelection>, String> {
    if !asked {
        return with_typed_index(&design.material, text).map(Some);
    }
    if text.trim().is_empty() {
        return Ok(None);
    }
    with_typed_index(&picked_selection(design, None), text).map(Some)
}

#[cfg(test)]
mod tests;
