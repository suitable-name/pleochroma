//! Small solids and a phase-one driver shared by the pipeline's child tests.

use std::collections::BTreeMap;

use glam::DVec3;

use super::{Run, SolveContext};
use crate::geometry::meet_solver::{MeetConstraint, MeetTierInput, SolveControl};

/// One tier with a single name.
pub(super) fn tier(
    angle_deg: f64,
    indices: &[f64],
    constraint: MeetConstraint,
    name: &str,
) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: vec![name.to_owned()],
        pick: None,
    }
}

/// An anchored tier.
pub(super) fn anchor(angle_deg: f64, indices: &[f64], mast: f64, name: &str) -> MeetTierInput {
    tier(
        angle_deg,
        indices,
        MeetConstraint::ScaleReference(mast),
        name,
    )
}

/// A `"Meet <names>"` constraint.
pub(super) fn meet(refs: &[&str]) -> MeetConstraint {
    MeetConstraint::MeetNamed(refs.iter().map(|r| (*r).to_owned()).collect())
}

/// The unit normal of a facet, written out from its angle and azimuth, independently of
/// the solver's own construction.
pub(super) fn normal(angle_deg: f64, azimuth_deg: f64, crown: bool) -> DVec3 {
    let (sin_t, cos_t) = angle_deg.to_radians().sin_cos();
    let (sin_p, cos_p) = azimuth_deg.to_radians().sin_cos();
    let y = if crown { cos_t } else { -cos_t };
    DVec3::new(sin_t * cos_p, y, sin_t * sin_p)
}

/// Phase one alone: the state before the estimates and the refinement sweeps.
pub(super) fn phase_one(
    ctx: &SolveContext<'_>,
    overrides: &BTreeMap<usize, usize>,
    anchor_values: &BTreeMap<usize, f64>,
    control: &SolveControl<'_>,
) -> Run {
    let mut run = ctx.start_run(anchor_values);
    ctx.constructive_phase(&mut run, overrides, control)
        .expect("an unused control never cancels");
    run
}
