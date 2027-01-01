//! The orbit column and detached teeth of a tier row.

use crate::{EditorSession, view_model::rows::tier_items_stale};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit};

#[test]
fn the_orbit_column_counts_members() {
    // Four rotations of tooth 3 and their reflections on a 96-tooth gear.
    let mut state = EditorSession::fresh();
    state.design.meta.symmetry_order = 4;
    state.design.meta.mirror = true;
    let indices = vec![3.0, 21.0, 27.0, 45.0, 51.0, 69.0, 75.0, 93.0];
    let gaps: Vec<_> = indices.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(gaps, [18.0, 6.0, 18.0, 6.0, 18.0, 6.0, 18.0]);
    let shorthand = crate::loading::parse_index_list("12 x8", 96).unwrap();
    assert_eq!(shorthand, [12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0, 0.0]);
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -41.0,
                name: "P1".into(),
                indices,
                constraint: MeetConstraint::ScaleReference(0.65),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .unwrap();

    let rows = |design: &Design| tier_items_stale(design, design.effective_refractive_index());
    let complete = rows(&state.design);
    assert_eq!(complete[0].indices, "3, 21, 27, 45, 51, 69, 75, 93");
    assert_eq!(complete[0].orbit_status, "orbit x8");
    assert!(!complete[0].orbit.incomplete);
    assert!(!complete[0].orbit.detached);

    let mut partial = state.design.clone();
    assert_eq!(partial.tiers[0].indices.pop(), Some(93.0));
    let incomplete = rows(&partial);
    assert_eq!(incomplete[0].orbit_status, "7/8 orbit");
    assert!(incomplete[0].orbit.incomplete);

    let edit = state.design.detach_all_in_tier(0).unwrap();
    state.apply(edit).unwrap();
    let detached = rows(&state.design);
    assert!(detached[0].orbit.detached);
    assert_eq!(detached[0].orbit_status, "orbit x8");
    assert!(!detached[0].orbit.incomplete);
}

/// A complete orbit reads "orbit x8" and is never flagged incomplete. Detaching it
/// must flip [`crate::view_model::TierRow::orbit`] `detached` without changing the orbit shape
/// shown.
#[test]
fn tier_items_reports_orbit_status_and_detached_state() {
    let mut state = EditorSession::fresh(); // symmetry_order 8, see `EditorSession::fresh`
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -41.0,
                name: "P1".to_string(),
                indices: vec![0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0],
                constraint: MeetConstraint::ScaleReference(0.65),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .unwrap();
    let items = tier_items_stale(&state.design, state.design.effective_refractive_index());
    assert_eq!(items[0].orbit_status.as_str(), "orbit x8");
    assert!(!items[0].orbit.incomplete);
    assert!(!items[0].orbit.detached);

    let edit = state.design.detach_all_in_tier(0).unwrap();
    state.apply(edit).unwrap();
    let items = tier_items_stale(&state.design, state.design.effective_refractive_index());
    assert!(items[0].orbit.detached);
    assert_eq!(
        items[0].orbit_status.as_str(),
        "orbit x8",
        "detaching must not change the reported orbit shape, only orbit.detached"
    );
}
