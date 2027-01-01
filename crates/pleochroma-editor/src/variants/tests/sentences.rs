//! The sentences and picture labels of the Variants view.

use crate::{notes::with_notes, session::SessionEditError, variants::texts};
use pleochroma_cut_core::design::RelationError;

#[test]
fn a_refusal_is_explained_in_plain_words() {
    let error =
        SessionEditError::Relation(RelationError::Cycle(vec!["C1".to_owned(), "C2".to_owned()]));
    assert_eq!(
        texts::refusal_text(&error),
        "The design cannot take this variant. C1 and C2 refer to each other in a loop."
    );
}

#[test]
fn a_refused_replacement_speaks_of_the_action_that_asked() {
    use crate::variants::{ReplacementRefusal as Reason, ReplacementSource as Source};

    const COUNT: &str = "Each tier must have exactly one identity. Check the tier lists.";
    const SHARED: &str = "Two tiers share an identity. Check the tier lists.";
    const UNSAFE: &str = "The next tier identity is unsafe. Check the open design.";
    const USED_UP: &str = "The design has used up its tier identities, so nothing was changed. \
                           Save it, close it and open it again.";
    const FRAME: &str = "The concave frame differs, so nothing was changed.";
    const NOT_EXACT: &str =
        "The design cannot be changed to exactly this result, so nothing was changed.";

    let sources = [
        Source::Variant,
        Source::Trial,
        Source::DesignPath,
        Source::TierCommand,
    ];
    // One row per reason, one sentence per source, in the order of `sources`.
    let table = [
        (Reason::IdentityMissing, [COUNT; 4]),
        (Reason::IdentityShared, [SHARED; 4]),
        (Reason::UnsafeCounter, [UNSAFE; 4]),
        (
            Reason::IdentitiesExhausted,
            [
                "No new tier identity is available. Open the variant as its own design.",
                USED_UP,
                USED_UP,
                USED_UP,
            ],
        ),
        (
            Reason::OtherConcaveFrame,
            [
                "The concave frame differs; open the variant as its own design instead.",
                FRAME,
                FRAME,
                FRAME,
            ],
        ),
        (
            Reason::Inexact,
            [
                "The design cannot be put back exactly as this variant was saved.",
                NOT_EXACT,
                NOT_EXACT,
                NOT_EXACT,
            ],
        ),
        (
            Reason::Refused("Gear 0.".into()),
            [
                "The design cannot take this variant. Gear 0.",
                "The design cannot take this trial. Gear 0.",
                "The design cannot take this path. Gear 0.",
                "The design cannot take this change. Gear 0.",
            ],
        ),
    ];
    for (reason, sentences) in table {
        for (source, expected) in sources.into_iter().zip(sentences) {
            let said = reason.sentence(source);
            assert_eq!(said, expected, "{reason:?} {source:?}");
            if source != Source::Variant {
                assert!(!said.to_lowercase().contains("variant"), "{said}");
            }
        }
    }
}

#[test]
fn the_view_sentences_keep_their_exact_wording() {
    assert_eq!(texts::NO_DESIGN_TEXT, "Open or create a design first.");
    assert_eq!(
        texts::WAIT_TEXT,
        "Wait a moment. The last action is still being worked out."
    );
    assert_eq!(
        texts::EDITOR_BUSY_TEXT,
        "The editor is busy. Try again in a moment."
    );
    assert_eq!(
        texts::STEP_GONE_TEXT,
        "That step is not in the history any more."
    );
    assert_eq!(
        texts::STEP_CHANGED_TEXT,
        "The history changed since you chose this step. Choose the step again."
    );
    assert_eq!(
        texts::FORM_DESIGN_CHANGED_TEXT,
        "The design changed since this form was opened. Choose Save as a Variant again."
    );
    assert_eq!(
        texts::VARIANT_GONE_TEXT,
        "That variant is no longer in the list."
    );
    assert_eq!(texts::RENAMED_TEXT, "Renamed the variant.");
    assert_eq!(texts::NOTE_SAVED_TEXT, "Saved the note.");
    assert_eq!(texts::NOTE_CLEARED_TEXT, "Cleared the note.");
    assert_eq!(texts::DELETED_TEXT, "Deleted the variant.");
}

#[test]
fn the_success_sentences_name_the_variant() {
    assert_eq!(
        texts::saved_text("Steeper crown"),
        "Saved \"Steeper crown\" as a variant."
    );
    assert_eq!(
        texts::opened_text("Steeper crown"),
        "Opened \"Steeper crown\". Undo takes it back in one step."
    );
    assert_eq!(
        texts::already_same_text("Steeper crown"),
        "The design is already the same as \"Steeper crown\"."
    );
}

#[test]
fn a_warning_is_shown_when_something_was_not_read() {
    let said = |notes: &[&str]| with_notes("Opened.", notes);
    assert_eq!(
        said(&["", " Notes: x."]),
        ("Opened. Notes: x.".to_owned(), true)
    );
    assert_eq!(
        said(&[" Notes: x.", " 'A' could not be restored (y)."]),
        (
            "Opened. Notes: x. 'A' could not be restored (y).".to_owned(),
            true
        )
    );
    assert_eq!(
        said(&["'A' could not be restored (y)."]),
        ("Opened. 'A' could not be restored (y).".to_owned(), true)
    );
    assert_eq!(said(&["", ""]), ("Opened.".to_owned(), false));
    assert_eq!(said(&[]), ("Opened.".to_owned(), false));

    assert_eq!(
        texts::side_notes([("Steeper", " Notes: x."), ("Current Design", "")]),
        Some("\"Steeper\": Notes: x.".to_owned())
    );
    assert_eq!(
        texts::side_notes([("A", " Notes: x."), ("B", " Notes: y.")]),
        Some("\"A\": Notes: x. \"B\": Notes: y.".to_owned())
    );
    assert_eq!(texts::side_notes([("A", ""), ("B", "")]), None);
}

#[test]
fn a_picture_label_names_the_current_design_or_the_variant() {
    assert_eq!(texts::picture_label(None), "Current Design");
    assert_eq!(
        texts::picture_label(Some("Steeper crown")),
        "Variant \"Steeper crown\""
    );
}
