//! Designs that the tests of the view folder share.

use super::state::EditorState;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design};

/// A fresh design with one pavilion tier at 40 degrees per name; it does not solve.
pub(super) fn design_with_named_tiers(names: &[&str]) -> Design {
    let mut state = EditorState::fresh();
    for &name in names {
        state.design.tiers.push(ConstraintTier {
            angle_deg: -40.0,
            name: name.to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
    }
    state.session.design
}
