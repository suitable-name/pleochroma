//! Helpers shared by the direct-manipulation tests: the crate's tier builder under its
//! short name, a pinned tier, a solved mast and a design of tiers.

use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

pub(super) use crate::test_support::tier_with_indices as tier;

/// A tier pinned by a scale reference at `mast`.
pub(super) fn pinned(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// One solved tier with `mast`, solved by dependency order.
pub(super) fn solved(mast: f64) -> SolvedTier {
    SolvedTier {
        mast,
        strategy: SolveStrategy::DependencyOrder,
        detail: String::new(),
    }
}

/// A standard round brilliant design (96 teeth, 8-fold, RI 1.54) holding `tiers`, with a
/// stable identity for each.
pub(super) fn design_of(tiers: Vec<ConstraintTier>) -> Design {
    let mut design = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    design.ensure_tier_ids();
    design
}
