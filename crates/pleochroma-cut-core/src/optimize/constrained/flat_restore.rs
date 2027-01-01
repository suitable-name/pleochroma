//! A start for a projection in which every pinned flat facet that may move still cuts.
//!
//! A turn about the girdle can carry the point of the stone past a flat facet, the pavilion's
//! past the culet. A facet that cuts nothing gives the corrections no residual that leads back
//! to it, so its depth is first moved with the point it flattens.

use super::FeasibleSpace;
use crate::{
    design::{AlignedMasts, Design, is_horizontal_angle},
    meet_preservation::{Assessment, solve_checked_controlled},
};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::{MeetConstraint, SolveControl},
    stone_metrics::{SolidStatus, build_solid_mesh_and_measure_with_vertices},
};

/// How close to `1` the cosine between two normals is for the planes to face the same way.
const SAME_FACING: f64 = 1.0 - 1e-6;

impl FeasibleSpace {
    /// The gate's assessment of `seed`; when it refuses a seed in which a movable flat facet
    /// no longer cuts, of the seed with that facet moved back onto the stone. The design
    /// returned is the one assessed.
    pub(super) fn assessed_seed(
        &self,
        seed: Design,
        control: &SolveControl<'_>,
        turn: &[f64],
    ) -> (Design, Assessment) {
        let assess = |design: &Design| {
            self.baseline
                .assess_authored(design, self.policy, control, Some(turn))
        };
        let first = assess(&seed);
        if first.verdict.is_ok() {
            return (seed, first);
        }
        let Some(restored) = self.with_flats_restored(&seed, control) else {
            return (seed, first);
        };
        let again = assess(&restored);
        (restored, again)
    }

    /// `seed` with each movable flat facet it lost moved to where it cuts as deep below the
    /// point of the stone as in the original. That keeps the facet's size where the facets
    /// around the point keep their slopes. `None` when no such facet was lost, or the stone
    /// cannot be measured.
    fn with_flats_restored(&self, seed: &Design, control: &SolveControl<'_>) -> Option<Design> {
        let original = self.baseline.original();
        let flats: Vec<usize> = self
            .masts
            .iter()
            .copied()
            .filter(|&i| is_horizontal_angle(original.tiers[i].angle_deg))
            .collect();
        if flats.is_empty() {
            return None;
        }
        let before = uncut_reach(original, &flats, control)?;
        let after = uncut_reach(seed, &flats, control)?;
        let mut restored = seed.clone();
        let mut moved = false;
        for ((&tier, before), after) in flats.iter().zip(before).zip(after) {
            let (MeetConstraint::ScaleReference(was), MeetConstraint::ScaleReference(mast)) = (
                &original.tiers[tier].constraint,
                &mut restored.tiers[tier].constraint,
            ) else {
                return None;
            };
            let cut = before - was.abs();
            let depth = after - cut;
            // A facet still inside the stone's reach cuts, and is left to the corrections.
            if mast.abs() < after || cut <= 0.0 || depth <= 0.0 {
                continue;
            }
            *mast = depth.copysign(*mast);
            moved = true;
        }
        moved.then_some(restored)
    }
}

/// How far the stone of `design` reaches in the direction each of its `flats` faces when no
/// plane facing that way cuts it: the height of the point the facet flattens.
fn uncut_reach(design: &Design, flats: &[usize], control: &SolveControl<'_>) -> Option<Vec<f64>> {
    let solved = solve_checked_controlled(design, control).ok()?;
    let planes = design.planes_from_aligned(&AlignedMasts::new(design, &solved)?);
    flats
        .iter()
        .map(|&tier| {
            let facing = if design.tiers[tier].angle_deg.is_sign_negative() {
                DVec3::NEG_Y
            } else {
                DVec3::Y
            };
            let others: Vec<_> = planes
                .iter()
                .copied()
                .filter(|(normal, _)| normal.normalize().dot(facing) < SAME_FACING)
                .collect();
            let (SolidStatus::Closed(_), Some((_, vertices))) =
                build_solid_mesh_and_measure_with_vertices(&others)
            else {
                return None;
            };
            vertices
                .iter()
                .map(|vertex| vertex.dot(facing))
                .max_by(f64::total_cmp)
        })
        .collect()
}
