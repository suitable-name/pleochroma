//! Positive coverage of the outcome preview.
//!
//! A certified outcome (one carrying provenance) rebuilds exactly the accepted state, and
//! is refused once the design it was computed against has changed. The certified fixture
//! comes from `optimize_view::test_support::certified_fixture`.
use super::*;
use crate::optimize_view::test_support::certified_fixture;

#[test]
fn build_optimize_preview_design_reproduces_a_certified_outcome() {
    let (original, accepted, candidate) = certified_fixture();
    // The outcome the candidate stands for: its changes and provenance in the best result's
    // place, which is what the preview, the compare window and the change table read.
    let outcome = candidate_outcome(&sample_outcome(true, false), &candidate);
    assert_eq!(outcome.changes, candidate.changes);
    assert!(outcome.provenance.is_some());

    let preview =
        build_optimize_preview_design(&original, &outcome).expect("a certified outcome previews");
    assert_eq!(
        preview, accepted,
        "the preview is the accepted state, masts and followers included"
    );
    assert_ne!(preview, original, "and it is not the design as it was");
}

#[test]
fn a_certified_outcome_is_refused_once_the_design_has_moved_on() {
    let (original, _, candidate) = certified_fixture();
    let outcome = candidate_outcome(&sample_outcome(true, false), &candidate);
    let mut moved = original;
    moved.tiers[4].name = "Edited since search".into();
    let before = moved.clone();
    assert!(
        build_optimize_preview_design(&moved, &outcome).is_err(),
        "an untouched tier's name is part of the source identity"
    );
    assert_eq!(moved, before, "the design is never mutated");
}

#[test]
fn a_stale_outcome_preview_names_the_tier_that_moved() {
    let (original, _, candidate) = certified_fixture();
    let outcome = candidate_outcome(&sample_outcome(true, false), &candidate);
    let mut moved = original;
    moved.tiers[0].angle_deg = 46.0;
    let name = crate::tier_label::shown_tier_name(&moved, 0);
    assert_eq!(
        build_optimize_preview_design(&moved, &outcome).unwrap_err(),
        format!("The angle of tier #1 ({name}) has changed. Run Optimize again.")
    );
}
