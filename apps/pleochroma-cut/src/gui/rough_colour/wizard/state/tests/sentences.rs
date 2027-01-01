//! The sentences that count something, for one thing and for several.

use super::*;
use crate::gui::rough_colour::wizard::test_fixtures::ready_state;

/// The refusal of a fit setup when only the cached views `views` are prepared.
fn cached_refusal(views: &[u32]) -> Option<String> {
    let mut state = ready_state();
    state.prepared.fill(None);
    state.adopt_restored(RestoredColour {
        zoned: one_zone(),
        fit: None,
        views: views.iter().map(|&view| (view, image(4, 3))).collect(),
        problems: Vec::new(),
        revision: ColourRevision::default(),
    });
    state.fit_setup(None, None).err()
}

/// The status sentence after the cached photos of `views` came back.
fn restored(views: &[&str]) -> String {
    RestoreSummary {
        views: views.iter().map(ToString::to_string).collect(),
        fit: false,
        problems: Vec::new(),
    }
    .sentence()
}

#[test]
fn every_count_sentence_is_right_for_one_and_for_several() {
    let mut marks = Marks::default();
    marks.resize(2);
    marks.click(0, [1.0, 1.0]);
    assert_eq!(
        marks.summary(),
        "1 point in 1 view. Mark the same boundary in at least one more view."
    );
    marks.click(0, [2.0, 2.0]);
    assert_eq!(
        marks.summary(),
        "2 points in 1 view. Mark the same boundary in at least one more view."
    );
    marks.undo(0);
    marks.click(1, [2.0, 2.0]);
    assert_eq!(marks.summary(), "2 points in 2 views.");

    assert_eq!(
        cached_refusal(&[0]).as_deref(),
        Some(
            "Prepare at least two views from their original photos first (1 view comes from the saved plan's cache and cannot be fitted again)."
        )
    );
    assert_eq!(
        cached_refusal(&[0, 1]).as_deref(),
        Some(
            "Prepare at least two views from their original photos first (2 views come from the saved plan's cache and cannot be fitted again)."
        )
    );

    assert_eq!(
        restored(&["View 2"]),
        "Restored the rough color stored with this plan. View 2 comes from the cached photo of the plan, not from your original file; load the original and prepare again to change it."
    );
    assert_eq!(
        restored(&["View 2", "View 4"]),
        "Restored the rough color stored with this plan. View 2, View 4 come from the cached photos of the plan, not from your original files; load the originals and prepare again to change them."
    );
}
