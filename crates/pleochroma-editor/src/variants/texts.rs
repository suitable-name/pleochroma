//! The sentences the Variants view shows and the labels of its compared pictures.

use super::rows::CURRENT_LABEL;
use crate::session::SessionEditError;

/// Said when there is no design to save or open a variant of.
pub const NO_DESIGN_TEXT: &str = "Open or create a design first.";
/// Said while a save, rename, delete, open or comparison is still being worked out.
pub const WAIT_TEXT: &str = "Wait a moment. The last action is still being worked out.";
/// Said when the editor state is busy and cannot be read now.
pub const EDITOR_BUSY_TEXT: &str = "The editor is busy. Try again in a moment.";
/// Said when the chosen history step is no longer listed.
pub const STEP_GONE_TEXT: &str = "That step is not in the history any more.";
/// Said when the chosen history step has been replaced since it was chosen.
pub const STEP_CHANGED_TEXT: &str =
    "The history changed since you chose this step. Choose the step again.";
/// Said when the design was opened again, or another one opened, while the save form was up.
pub const FORM_DESIGN_CHANGED_TEXT: &str =
    "The design changed since this form was opened. Choose Save as a Variant again.";
/// Said when a variant of the list is no longer there.
pub const VARIANT_GONE_TEXT: &str = "That variant is no longer in the list.";
/// Shown after a variant is renamed.
pub const RENAMED_TEXT: &str = "Renamed the variant.";
/// Shown after a variant's note is saved.
pub const NOTE_SAVED_TEXT: &str = "Saved the note.";
/// Shown after a variant's note is cleared.
pub const NOTE_CLEARED_TEXT: &str = "Cleared the note.";
/// Shown after a variant is deleted.
pub const DELETED_TEXT: &str = "Deleted the variant.";

/// Said when the design changed while a comparison with it was being worked out.
pub const STALE_COMPARE_TEXT: &str = "The design changed while comparing. Compare again.";

/// Said when the design was opened again, or another one opened, while a variant was loading.
pub const OPEN_DESIGN_CHANGED_TEXT: &str =
    "The design changed while the variant was loading. Open the variant again.";
/// Said when the design was edited while a variant was loading.
pub const OPEN_DESIGN_EDITED_TEXT: &str =
    "The design was edited while the variant was loading. Open the variant again.";

/// What the loader set aside on the compared sides, each as its label and its notes: a side
/// with notes gives `"{label}": {notes}`, two are joined by a space; `None` when neither has
/// any.
#[must_use]
pub fn side_notes(sides: [(&str, &str); 2]) -> Option<String> {
    let said: Vec<String> = sides
        .iter()
        .filter_map(|(label, notes)| {
            let notes = notes.trim();
            (!notes.is_empty()).then(|| format!("\"{label}\": {notes}"))
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// What the cutter reads for an action that succeeded (`message`) after the design changed
/// under it.
#[must_use]
pub fn changed_since(message: &str) -> String {
    format!("{message} The design has changed since you chose it.")
}

/// The refusal for an edit the session turned down.
///
/// A variant brings its own relations with it, so a tier that follows a relation in the open
/// design is no obstacle: the variant's relations replace the open design's. What is left to
/// refuse is a variant whose relations cannot hold (a loop, an angle out of range).
#[must_use]
pub fn refusal_text(error: &SessionEditError) -> String {
    format!("The design cannot take this variant. {error}")
}

/// The sentence shown after `name` is saved as a variant.
#[must_use]
pub fn saved_text(name: &str) -> String {
    format!("Saved \"{name}\" as a variant.")
}

/// The sentence shown after the variant `name` is opened into the design.
#[must_use]
pub fn opened_text(name: &str) -> String {
    format!("Opened \"{name}\". Undo takes it back in one step.")
}

/// The sentence shown when opening the variant `name` found the design already the same.
#[must_use]
pub fn already_same_text(name: &str) -> String {
    format!("The design is already the same as \"{name}\".")
}

/// The label the compare window puts over one picture: `Current Design` for `None`, otherwise
/// `Variant "<name>"`.
#[must_use]
pub fn picture_label(name: Option<&str>) -> String {
    name.map_or_else(
        || CURRENT_LABEL.to_owned(),
        |name| format!("Variant \"{name}\""),
    )
}
