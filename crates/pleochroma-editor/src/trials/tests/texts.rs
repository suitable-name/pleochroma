//! The Trials view's sentences, word for word.

use crate::trials::{
    ALL_SCORED_TEXT, CURRENT_DESIGN_LABEL, CURRENT_TRIAL_TEXT, EDITOR_BUSY_TEXT, LEGEND_TEXT,
    NO_DESIGN_TEXT, NO_SELECTION_TEXT, NO_STONE_PATTERN_TEXT, NOTE_LIMIT, PATTERN_BUSY_TEXT,
    PICKED_HINT, PICKED_SHOWN_HINT, PREVIEW_OTHER_VIEW_TEXT, PREVIEW_SHOWN_TEXT,
    PREVIEW_SOLVING_TEXT, TRIAL_GONE_TEXT, cannot_take_text, kept_text,
    restore_label, restored_text, selected_label, trial_side_label, unscored_text,
};

#[test]
fn the_legend_names_each_color_once_with_its_meaning() {
    assert_eq!(
        LEGEND_TEXT,
        "Click a trial to see it on the stone. Chips show the change since the Baseline: green \
         is better, red is worse, gray is about the same; the arrow says up or down. The best \
         figure of each column has an outline."
    );
}

#[test]
fn failed_trials_are_named_in_one_sentence() {
    assert_eq!(unscored_text(&[]), "");
    assert_eq!(unscored_text(&[3]), "Trial 3 could not be scored");
    assert_eq!(unscored_text(&[3, 5]), "Trials 3 and 5 could not be scored");
    assert_eq!(
        unscored_text(&[3, 5, 7]),
        "Trials 3, 5 and 7 could not be scored"
    );
    assert_eq!(
        unscored_text(&[1, 2, 3, 4]),
        "Trials 1, 2, 3 and 4 could not be scored"
    );
}

#[test]
fn the_trials_sentences_say_what_the_controls_do() {
    assert_eq!(
        EDITOR_BUSY_TEXT,
        "The editor is busy. Try again in a moment."
    );
    assert_eq!(NO_DESIGN_TEXT, "Open or create a design first.");
    assert_eq!(NO_SELECTION_TEXT, "Click a trial first.");
    assert_eq!(CURRENT_TRIAL_TEXT, "This trial is the current design.");
    assert_eq!(
        NO_STONE_PATTERN_TEXT,
        "This design does not close into a stone, so it has no pattern to measure."
    );
    assert_eq!(
        PATTERN_BUSY_TEXT,
        "A pattern is being measured. Try again when it is done."
    );
    assert_eq!(ALL_SCORED_TEXT, "Every trial is scored already.");
    assert_eq!(PREVIEW_SHOWN_TEXT, "shown on the stone");
    assert_eq!(PREVIEW_SOLVING_TEXT, "being solved");
    assert_eq!(
        PREVIEW_OTHER_VIEW_TEXT,
        "shown in the Solid view and the Diagram"
    );
    assert_eq!(
        PICKED_SHOWN_HINT,
        "Selected. The stone shows this trial. Click it again to put the design back."
    );
    assert_eq!(PICKED_HINT, "Selected. Click it again to clear the selection.");
    assert_eq!(CURRENT_DESIGN_LABEL, "Current design");
    assert_eq!(NOTE_LIMIT, 200);
    assert_eq!(TRIAL_GONE_TEXT, "The trial is not in the list any more.");

    assert_eq!(kept_text(3), "Kept as Trial 3.");
    assert_eq!(restore_label(3), "Restore Trial 3");
    assert_eq!(
        restored_text(3),
        "Restored Trial 3. Undo takes it back in one step."
    );
    assert_eq!(
        cannot_take_text("The concave frame differs."),
        "The design cannot take this trial. The concave frame differs."
    );
    assert_eq!(trial_side_label(3), "Trial 3");
    assert_eq!(
        selected_label(3, "P1 40.75 \u{2192} 41.25"),
        "Trial 3: P1 40.75 \u{2192} 41.25"
    );
}
