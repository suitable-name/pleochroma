//! Tier and session fixtures shared by editor tests.

use crate::session::{ANGLE_NUDGE_COALESCE_WINDOW, EditorSession};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, FreshDesignSpec, History, PickCorner, PreformSpec, ScheduleMeta,
    TierTarget,
};
use std::time::Duration;

pub fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

pub fn flat(name: &str, angle_deg: f64) -> ConstraintTier {
    tier_with_indices(name, angle_deg, &[], MeetConstraint::ScaleReference(0.5))
}

pub fn add_flat(index: usize, name: &str, angle: f64) -> Edit {
    Edit::AddTier {
        index,
        tier: flat(name, angle),
    }
}

/// A session with one free tier added as its first step.
pub fn one_tier() -> EditorSession {
    let mut session = EditorSession::fresh();
    session.apply(add_flat(0, "P1", -40.0)).unwrap();
    session
}

/// Alternates the first tier's angle between -40 and -41 degrees as one independent step.
pub fn push_step(session: &mut EditorSession) {
    let old = session.design.tiers[0].angle_deg;
    let new = if old < -40.0 { -40.0 } else { -41.0 };
    session
        .apply(Edit::RetargetAngles {
            changes: vec![(0, old, new)],
        })
        .unwrap();
}

pub fn tier_with_indices(
    name: &str,
    angle_deg: f64,
    indices: &[f64],
    constraint: MeetConstraint,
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

pub fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    tier_with_indices(
        name,
        angle_deg,
        &[0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0],
        constraint,
    )
}

pub fn named(names: &[&str]) -> MeetConstraint {
    MeetConstraint::MeetNamed(names.iter().map(|name| (*name).to_string()).collect())
}

pub fn imported(mut tier: ConstraintTier, meet: MeetConstraint) -> ConstraintTier {
    tier.imported_meet = Some(meet);
    tier
}

pub fn fresh_spec() -> FreshDesignSpec {
    FreshDesignSpec {
        gear_teeth: 96,
        symmetry_order: 8,
        mirror: true,
        material: pleochroma_cut_core::MaterialSelection::none(),
        preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
    }
}

pub const GIRDLE: usize = 4;
pub const PAVILION_MAIN: usize = 5;
pub const LOWER_GIRDLE: usize = 6;

/// The standard round brilliant, every tier pinned.
pub fn brilliant_session() -> EditorSession {
    EditorSession::with_history(
        Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        ),
        History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
    )
}

/// The corner of the girdle and the pavilion mains the lower girdle can be cut to.
pub fn girdle_main_corner(session: &EditorSession) -> PickCorner {
    let solved = session.design.solve().expect("every tier is pinned");
    session
        .design
        .pick_corners(&solved, LOWER_GIRDLE)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN])
        .expect("the girdle and the mains form a corner")
}

pub fn with_target(session: &mut EditorSession, index: usize, target: TierTarget) {
    if matches!(
        target,
        TierTarget::DepthMm(_) | TierTarget::GirdleThicknessMm(_) | TierTarget::TableWidthMm(_)
    ) {
        session.design.girdle_diameter_mm = Some(6.5);
    }
    let id = session
        .design
        .tier_id_at(index)
        .expect("fixture tier has an ID");
    session.design.tiers[index].constraint = MeetConstraint::ScaleReference(0.0);
    session.design.tier_targets.insert(id, target);
}
