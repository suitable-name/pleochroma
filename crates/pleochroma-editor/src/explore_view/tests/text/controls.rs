//! The texts of the Paths view's controls and toasts, pinned to their exact words.

use crate::explore_view::{
    RockLayer,
    text::{
        BUSY_TEXT, GONE_TEXT, KEPT_AS_TRIAL_TEXT, NOT_LOOKED_AT, OPEN_A_DESIGN_TEXT,
        PREVIEW_FAILED_TEXT, STALE_TEXT, applied_text, disabled_while, previewing_text,
        refused_text, showing_layer_text,
    },
};

#[test]
fn the_bar_names_what_the_picture_shows() {
    assert_eq!(previewing_text("Culet facets"), "Previewing: Culet facets");
    assert_eq!(
        showing_layer_text(RockLayer::ViewerReflection),
        "Showing: Viewer's Reflection"
    );
    assert_eq!(
        showing_layer_text(RockLayer::StaticWhenRocked),
        "Showing: Static When Rocked"
    );
    assert_eq!(RockLayer::None.label(), "");
}

#[test]
fn the_titles_and_summaries_keep_their_words() {
    assert_eq!(OPEN_A_DESIGN_TEXT, "Open a design that solves first.");
    assert_eq!(
        refused_text("no room"),
        "The design cannot take this path. no room"
    );
}

#[test]
fn the_paths_control_texts_keep_their_words() {
    assert_eq!(
        NOT_LOOKED_AT, "This design could not be looked at.",
        "the sentence of a look that found nothing"
    );
    assert_eq!(
        STALE_TEXT,
        "The design changed since this run. Undo the change, or run Explore Paths again."
    );
    assert_eq!(
        BUSY_TEXT, "The editor is busy. Try again in a moment.",
        "the sentence of a borrowed editor state"
    );
    assert_eq!(GONE_TEXT, "That path or step is no longer in the result.");
    assert_eq!(PREVIEW_FAILED_TEXT, "The preview could not be started.");
    assert_eq!(KEPT_AS_TRIAL_TEXT, "Kept as a trial.");
    assert_eq!(applied_text("Culet facets"), "Applied \"Culet facets\".");
    assert_eq!(
        disabled_while("Design Paths"),
        "Disabled while Design Paths is running."
    );
}
