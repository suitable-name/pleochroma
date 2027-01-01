//! The form above the variants list: what it is for and the words it shows.
//!
//! The form's state is [`Form`] and the words it opens with are a [`FormView`]; a front end
//! maps both to its own view.

use super::rows::{self, VariantEntry};

/// What the form is asking for. `Closed` is the form not showing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Form {
    /// The form is not showing.
    #[default]
    Closed,
    /// Save a new variant: of the design as it is now (`position` is `None`), or as it was at
    /// a history step. `revision` is the step's revision when the form was opened, so a step
    /// that has since been replaced is not saved under the old words. `design` is the UUID and
    /// the design epoch the form was opened for: revisions count from zero in every new
    /// history, so a step number and revision alone can name a step of another design.
    Save {
        /// The history step saved, or `None` for the design as it is now.
        position: Option<usize>,
        /// The step's revision when the form opened; `None` for the design as it is now.
        revision: Option<u64>,
        /// The design's UUID and its design epoch.
        design: (String, u64),
        /// The name the form was opened with, or the one it offered since.
        offered: String,
    },
    /// Rename the variant with this id.
    Rename(i64),
    /// Change the note of the variant with this id.
    Note(i64),
    /// Ask before deleting the variant with this id.
    Delete(i64),
}

impl Form {
    /// The form mode number the view shows: 0 closed, 1 save, 2 rename, 3 note, 4 delete.
    #[must_use]
    pub const fn code(&self) -> i32 {
        match self {
            Self::Closed => 0,
            Self::Save { .. } => 1,
            Self::Rename(_) => 2,
            Self::Note(_) => 3,
            Self::Delete(_) => 4,
        }
    }

    /// The name an open save form should offer for the list `entries` that was just read.
    /// `None`: another form, a name the cutter has changed (`typed`), or the offer still holds.
    pub fn corrected_offer(&mut self, typed: &str, entries: &[VariantEntry]) -> Option<String> {
        let Self::Save { offered, .. } = self else {
            return None;
        };
        if typed != offered {
            return None;
        }
        let name = rows::default_name(entries);
        if name == *offered {
            return None;
        }
        offered.clone_from(&name);
        Some(name)
    }
}

/// What the form shows when it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormView {
    /// The heading over the form.
    pub title: String,
    /// One sentence under the title; empty for none.
    pub hint: String,
    /// The label of the confirm button.
    pub ok: &'static str,
    /// The text the name field starts with.
    pub name: String,
    /// The text the note field starts with.
    pub note: String,
}

/// The save form. `step` names the history step being saved (its number and what it did),
/// `None` for the design as it is now. `name` is the name offered.
#[must_use]
pub fn save_view(step: Option<(usize, &str)>, name: String) -> FormView {
    let hint = match step {
        None => "Keeps the design as it is now.".to_owned(),
        Some((0, _)) => {
            "Keeps the design as it was at the start, before your first change.".to_owned()
        }
        Some((number, label)) => {
            format!("Keeps the design as it was after step {number}: {label}.")
        }
    };
    FormView {
        title: "Save as a Variant".to_owned(),
        hint,
        ok: "Save",
        name,
        note: String::new(),
    }
}

/// The rename form for `variant`.
#[must_use]
pub fn rename_view(variant: &VariantEntry) -> FormView {
    FormView {
        title: "Rename Variant".to_owned(),
        hint: String::new(),
        ok: "Rename",
        name: variant.name.clone(),
        note: String::new(),
    }
}

/// The note form for `variant`.
#[must_use]
pub fn note_view(variant: &VariantEntry) -> FormView {
    FormView {
        title: format!("Note for \"{}\"", variant.name),
        hint: String::new(),
        ok: "Save Note",
        name: String::new(),
        note: variant.note.clone().unwrap_or_default(),
    }
}

/// The question before deleting `variant`.
#[must_use]
pub fn delete_view(variant: &VariantEntry) -> FormView {
    FormView {
        title: "Delete This Variant?".to_owned(),
        hint: format!(
            "\"{}\" will be removed from your library. This cannot be undone. Your current design is not changed.",
            variant.name
        ),
        ok: "Delete",
        name: String::new(),
        note: String::new(),
    }
}
