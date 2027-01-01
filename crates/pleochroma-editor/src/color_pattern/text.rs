//! The Color Pattern window's sentences, shared by every front end so that both front ends draw
//! the same words.
//!
//! Each front end shows these constants in its own window and Slint literals; this module is
//! their one Rust home.

/// The note under the pattern preview: where a pattern shows.
pub const PREVIEW_NOTE: &str = "Patterns show in the Path-Traced and Ray-Traced views.";

/// The footer status while the picked colors are being solved.
pub const SOLVING_COLORS: &str = "Solving colors...";

/// The footer status when the pattern has edits that are not saved yet.
pub const UNSAVED_CHANGES: &str = "Unsaved changes";

/// The question asked when Cancel is pressed with unsaved edits.
pub const DISCARD_CHANGES: &str = "Discard the changes to this pattern?";

/// The note of a pattern opened on a design stone: its edits are undoable and need a save.
pub const STONE_NOTE: &str =
    "Changes apply only to this stone and can be undone. Save the design to keep them.";

/// The note of a pattern opened on a library or material preview: nothing is saved.
pub const PREVIEW_ONLY_NOTE: &str =
    "Preview only: changes apply to this library or material preview, not to a saved design.";

/// The toast after Done on a preview: nothing was saved.
pub const SHOWN_ON_PREVIEW: &str = "The pattern is shown on this preview. It is not saved.";

/// The toast after a pattern was saved to a stone.
pub const SAVED_TO_STONE: &str = "Saved the color pattern to this stone.";

/// The toast after a pattern was saved to the material called `name`.
#[must_use]
pub fn saved_to_material(name: &str) -> String {
    format!("Saved the color pattern of '{name}'.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_texts_are_the_shared_sentences() {
        assert_eq!(
            PREVIEW_NOTE,
            "Patterns show in the Path-Traced and Ray-Traced views."
        );
        assert_eq!(SOLVING_COLORS, "Solving colors...");
        assert_eq!(UNSAVED_CHANGES, "Unsaved changes");
        assert_eq!(DISCARD_CHANGES, "Discard the changes to this pattern?");
        assert_eq!(
            STONE_NOTE,
            "Changes apply only to this stone and can be undone. Save the design to keep them."
        );
        assert_eq!(
            PREVIEW_ONLY_NOTE,
            "Preview only: changes apply to this library or material preview, not to a saved design."
        );
        assert_eq!(
            SHOWN_ON_PREVIEW,
            "The pattern is shown on this preview. It is not saved."
        );
        assert_eq!(SAVED_TO_STONE, "Saved the color pattern to this stone.");
        assert_eq!(
            saved_to_material("Ametrine"),
            "Saved the color pattern of 'Ametrine'."
        );
    }
}
