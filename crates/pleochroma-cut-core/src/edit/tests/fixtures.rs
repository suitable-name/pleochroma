//! Shared test fixtures for [`super`]'s topic modules: a tiny [`ConstraintTier`]
//! builder, a fresh, tier-less [`Design`] to build test schedules on top of, a small
//! three-tier design and a cylinder-groove concave tier.

use crate::{
    design::{ConcaveTier, ConcaveTool, ConstraintTier, Design, ToolMotion},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

pub(super) fn tier(
    name: &str,
    angle_deg: f64,
    constraint: MeetConstraint,
    indices: &[f64],
) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

pub(super) fn fresh_design() -> Design {
    Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62)
}

/// Three tiers, P1 (-41), P2 (-35) and C1 (30), with ids 0, 1 and 2, a note on P2 and a
/// cheater offset on C1.
pub(super) fn three_tier_design() -> Design {
    let mut design = fresh_design();
    for (name, angle) in [("P1", -41.0), ("P2", -35.0), ("C1", 30.0)] {
        design.tiers.push(tier(
            name,
            angle,
            MeetConstraint::ScaleReference(0.5),
            &[0.0, 24.0],
        ));
    }
    design.ensure_tier_ids();
    design.tier_notes.insert(1, "check the meet".to_owned());
    design.cheater_offsets_deg.insert(2, 1.5);
    design
}

/// A cylinder-groove concave tier named "Groove" with the given index-wheel positions.
pub(super) fn groove(indices: &[f64]) -> ConcaveTier {
    ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -40.0,
        indices: indices.to_vec(),
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.0, 0.1],
        diameter_ratio: 0.5,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    }
}
