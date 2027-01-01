//! Re-anchoring masts after the angles move.
//!
//! An imported design pins every tier with a `ScaleReference` mast, so changing a
//! facet's angle and leaving its mast alone tilts the facet about the stone's centre
//! line, not about the edge where it meets the girdle: a steeper crown drops its girdle
//! edge, a steeper pavilion lifts its own, and the girdle band can shrink to nothing.
//!
//! A cutter re-cutting a facet at a new angle does the opposite: the facet turns about its
//! girdle corners, which stay where they are. [`anchored_candidate`] does the same in the
//! model. It reads the pivot of every moving facet from the original solved stone
//! (`pleochroma_cut_core::design::hinge`) and gives each `ScaleReference` tier the mast that
//! keeps that pivot on its new plane. Tiers that meet other tiers (`MeetExisting`,
//! `MeetNamed`) re-solve from those meets as usual, and the girdle's own masts never change.
//!
//! # Following the neighbour
//!
//! A main facet does not meet the girdle itself but the girdle-breaking facets between it
//! and the girdle, and those turn too. So tiers are anchored nearest-the-girdle first, and a
//! pivot that lies on the plane of an already re-anchored neighbour slides straight up or
//! down onto that neighbour's new plane before the mast is computed. The two facets keep
//! meeting along an edge at the same place on the stone's outline, instead of the main
//! facet swinging through the girdle. A pivot lies on a neighbour's plane when it is within
//! the stone's corner resolution of it ([`corner_resolution`]), the tolerance the hinge was
//! read with: the plane noise grows with the stone's size, so a fixed length would miss
//! pivots on a large stone.
//!
//! [`apply_with_anchors`] then turns a proposal plus those masts into one `Edit::Batch`,
//! so the whole retarget is a single undo step.

use super::{RetargetProposal, plan::RetargetPlan, validity::StoneAnalysis};
use glam::DVec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    Design, Edit,
    design::{
        RelationError,
        girdle_band::corner_resolution,
        hinge::{FacetSide, TierHinge, mast_through},
    },
};
use std::collections::BTreeMap;

/// A neighbour plane this close to vertical cannot carry a pivot up or down.
const MIN_VERTICAL_COMPONENT: f64 = 1e-9;

/// One `ScaleReference` mast a retarget changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnchorChange {
    /// The tier's position in `design.tiers`.
    pub tier_index: usize,
    /// The mast before the retarget.
    pub old_mast: f64,
    /// The mast after it.
    pub new_mast: f64,
}

/// The signed `ScaleReference` mast of tier `index`, if it has one.
///
/// A tier with a `TierTarget` has none: its `ScaleReference(0.0)` is a placeholder and the
/// target resolves the real mast, so the tier is not anchored or refit here.
#[must_use]
pub fn scale_reference_mast(design: &Design, index: usize) -> Option<f64> {
    match crate::depth_rule::depth_source(design, index)? {
        crate::depth_rule::DepthSource::Depth(mast) => Some(mast),
        _ => None,
    }
}

/// The geometry uses positive plane offsets. Keep the authored sign when storing
/// a depth, and never reflect an invalid offset across the stone's centre.
pub(super) fn mast_for_offset(old_mast: f64, offset: f64, resolution: f64) -> Option<f64> {
    (old_mast.is_finite()
        && old_mast != 0.0
        && offset.is_finite()
        && offset > 0.0
        && offset >= resolution)
        .then(|| offset.copysign(old_mast))
}

/// A tier that has already been re-anchored: what its planes became.
#[derive(Debug, Clone, Copy)]
struct MovedPlane {
    angle_deg: f64,
    side: FacetSide,
    mast: f64,
}

/// The order tiers are anchored in: first the facets that bound the girdle band (they have
/// a whole edge on a wall and depend on nothing), then the rest, nearest the girdle first.
fn anchor_order(a: &TierHinge, b: &TierHinge) -> std::cmp::Ordering {
    let distance = |hinge: &TierHinge| match hinge.side {
        FacetSide::Crown => hinge.point.y,
        FacetSide::Pavilion => -hinge.point.y,
    };
    (!a.wall_edge)
        .cmp(&!b.wall_edge)
        .then_with(|| distance(a).total_cmp(&distance(b)))
}

/// `hinge.point`, slid vertically onto the new plane of every already re-anchored tier whose
/// original plane passed through it. Crown-side neighbours bound the point from above and
/// pavilion-side neighbours from below, so it stays inside every neighbour; neighbours that
/// contradict leave it where it is. Unchanged when no re-anchored tier touched it.
///
/// A pivot lies on a neighbour's plane when it is within the stone's corner resolution of it
/// (`corner_resolution`, the tolerance the hinge was read with).
fn follow_neighbours(
    hinge: &TierHinge,
    own_tier: usize,
    original: &StoneAnalysis,
    moved: &BTreeMap<usize, MovedPlane>,
    resolution: f64,
) -> DVec3 {
    let mut heights = Vec::new();
    for (&tier, plane) in moved {
        if tier == own_tier {
            continue;
        }
        let Some(range) = original.ranges.get(tier) else {
            continue;
        };
        let (sin_t, cos_t) = plane.angle_deg.abs().to_radians().sin_cos();
        let vertical = match plane.side {
            FacetSide::Crown => cos_t,
            FacetSide::Pavilion => -cos_t,
        };
        if vertical.abs() < MIN_VERTICAL_COMPONENT {
            continue;
        }
        for index in range.clone() {
            let Some(&(normal, offset)) = original.planes.get(index) else {
                continue;
            };
            if (normal.dot(hinge.point) - offset).abs() > resolution {
                continue;
            }
            let azimuth = normal.z.atan2(normal.x);
            let radial = azimuth
                .cos()
                .mul_add(hinge.point.x, azimuth.sin() * hinge.point.z);
            heights.push((
                plane.side,
                sin_t.mul_add(-radial, plane.mast.abs()) / vertical,
            ));
        }
    }
    followed_height(hinge.side, &heights)
        .map_or(hinge.point, |y| DVec3::new(hinge.point.x, y, hinge.point.z))
}

/// The height a pivot slides to among the new planes of its `heights`, each with the side of
/// the neighbour it belongs to: the lowest crown-side plane is the ceiling, the highest
/// pavilion-side plane is the floor. A crown hinge takes the ceiling when there is one and the
/// floor otherwise; a pavilion hinge takes the floor, otherwise the ceiling. `None` when the
/// floor is above the ceiling: the neighbours contradict each other and the pivot is not slid.
fn followed_height(side: FacetSide, heights: &[(FacetSide, f64)]) -> Option<f64> {
    let ceiling = heights
        .iter()
        .filter(|&&(neighbour, _)| matches!(neighbour, FacetSide::Crown))
        .map(|&(_, height)| height)
        .reduce(f64::min);
    let floor = heights
        .iter()
        .filter(|&&(neighbour, _)| matches!(neighbour, FacetSide::Pavilion))
        .map(|&(_, height)| height)
        .reduce(f64::max);
    match (ceiling, floor) {
        (Some(top), Some(bottom)) if bottom > top => None,
        _ => match side {
            FacetSide::Crown => ceiling.or(floor),
            FacetSide::Pavilion => floor.or(ceiling),
        },
    }
}

/// Sets every tier of `design` that follows a relation to the angle its relation gives.
/// Returns the positions of the followers whose angle changed.
///
/// A design without relations is left alone.
///
/// # Errors
///
/// The relation engine's error when a relation cannot be satisfied (the result is not a
/// facet angle, or relations read each other in a loop). `design` is not changed then.
pub fn fold_relations(design: &mut Design) -> Result<Vec<usize>, RelationError> {
    let updates = crate::session::checked_relations(design)?;
    let mut changed = Vec::new();
    for (index, angle) in updates {
        if let Some(tier) = design.tiers.get_mut(index)
            && tier.angle_deg.to_bits() != angle.to_bits()
        {
            tier.angle_deg = angle;
            changed.push(index);
        }
    }
    Ok(changed)
}

/// `design` with `moves` (`(tier_index, new_angle)`) applied and every moving
/// `ScaleReference` tier re-anchored to its pivot, plus the masts that changed.
///
/// The tiers that follow a relation are never in `moves`; they take the angle their relation
/// gives once the others have moved ([`fold_relations`]), and are re-anchored like any other
/// moving tier.
///
/// A tier with an unchanged angle keeps its mast unless a moving neighbour on
/// the turning side takes its pivot along. It need not appear in `moves`.
///
/// A moving tier with no pivot (it has no live facet in the original stone) keeps its mast,
/// and so does any tier whose re-anchored mast would be non-finite or under the stone's
/// corner resolution ([`corner_resolution`]).
///
/// # Errors
///
/// The relation engine's error when the relations cannot be satisfied after the move.
pub fn anchored_candidate_for(
    design: &Design,
    moves: &[(usize, f64)],
    original: &StoneAnalysis,
) -> Result<(Design, Vec<AnchorChange>), RelationError> {
    anchored_candidate_with(design, moves, original, false)
}

/// [`anchored_candidate_for`] against a stone whose girdle band was thickened.
///
/// The band is thickened by [`StoneAnalysis::split_at_girdle`], which moves every hinge. So
/// every tier with a hinge is re-anchored, not only the ones that change angle. The table
/// and culet masts move by `flat_shift`, the half-thickness the caller translated each half
/// by; the flats are the split stone's. Hinges of tiers `design` does not have are ignored.
///
/// # Errors
///
/// The relation engine's error when the relations cannot be satisfied after the move.
pub fn anchored_candidate_split(
    design: &Design,
    moves: &[(usize, f64)],
    split: &StoneAnalysis,
    flat_shift: f64,
) -> Result<(Design, Vec<AnchorChange>), RelationError> {
    let resolution = corner_resolution(&split.planes);
    let (mut candidate, mut anchors) =
        anchored_candidate_with(design, moves, split, flat_shift != 0.0)?;
    // The table rose and the culet fell by the same half-thickness, so both
    // mast magnitudes grow by it. The refit that follows finds the exact height.
    for flat in &split.flats {
        let Some(old_mast) = scale_reference_mast(design, flat.tier_index) else {
            continue;
        };
        let offset = old_mast.abs() + flat_shift;
        let Some(new_mast) = mast_for_offset(old_mast, offset, resolution) else {
            continue;
        };
        if new_mast.to_bits() == old_mast.to_bits() {
            continue;
        }
        candidate.tiers[flat.tier_index].constraint = MeetConstraint::ScaleReference(new_mast);
        anchors.retain(|anchor| anchor.tier_index != flat.tier_index);
        anchors.push(AnchorChange {
            tier_index: flat.tier_index,
            old_mast,
            new_mast,
        });
    }
    anchors.sort_by_key(|anchor| anchor.tier_index);
    Ok((candidate, anchors))
}

/// Only an independent turn on this side can enlist its unchanged neighbours or
/// its flats. A cross-girdle relation may still turn the follower itself.
pub(super) fn turns_side(design: &Design, requested: &Design, side: FacetSide) -> bool {
    design
        .tiers
        .iter()
        .zip(&requested.tiers)
        .enumerate()
        .any(|(index, (before, after))| {
            before.angle_deg.to_bits() != after.angle_deg.to_bits()
                && FacetSide::of_angle_deg(before.angle_deg) == side
                && !design.is_tier_driven(index)
        })
}

fn anchored_candidate_with(
    design: &Design,
    moves: &[(usize, f64)],
    original: &StoneAnalysis,
    reanchor_all: bool,
) -> Result<(Design, Vec<AnchorChange>), RelationError> {
    // One scale-relative resolution for the whole re-anchoring pass: the tolerance the hinges
    // were read with (`corner_resolution`). For a split stone the planes were moved
    // consistently, so it is the resolution of the stone the hinges come from.
    let resolution = corner_resolution(&original.planes);
    let mut candidate = design.clone();
    for &(index, angle) in moves {
        if let Some(tier) = candidate.tiers.get_mut(index) {
            tier.angle_deg = angle;
        }
    }
    fold_relations(&mut candidate)?;

    // Include neighbours omitted from the angle list. Process each hinge once,
    // nearest the girdle first, using the final angle after folding relations.
    let mut order: Vec<_> = original.hinges.iter().collect();
    order.sort_by(|a, b| anchor_order(a.1, b.1));

    let mut placed = BTreeMap::new();
    let mut anchors = Vec::new();
    for (&tier_index, hinge) in order {
        let Some(old_mast) = scale_reference_mast(design, tier_index) else {
            continue;
        };
        let new_angle = candidate.tiers[tier_index].angle_deg;
        let turned = new_angle.to_bits() != design.tiers[tier_index].angle_deg.to_bits();
        let pivot = follow_neighbours(hinge, tier_index, original, &placed, resolution);
        // Reconstructing a stationary plane from a mesh corner can change its
        // stored depth by rounding alone. Only follow a resolvable displacement.
        if !turned
            && !reanchor_all
            && ((pivot.y - hinge.point.y).abs() <= resolution
                || !turns_side(design, &candidate, hinge.side))
        {
            continue;
        }
        let offset = mast_through(new_angle, hinge.azimuth_rad, hinge.side, pivot);
        let Some(new_mast) = mast_for_offset(old_mast, offset, resolution) else {
            continue;
        };
        placed.insert(
            tier_index,
            MovedPlane {
                angle_deg: new_angle,
                side: hinge.side,
                mast: new_mast,
            },
        );
        // A turned plane still carries neighbours even if its own mast stayed put.
        if new_mast.to_bits() == old_mast.to_bits() {
            continue;
        }
        candidate.tiers[tier_index].constraint = MeetConstraint::ScaleReference(new_mast);
        anchors.push(AnchorChange {
            tier_index,
            old_mast,
            new_mast,
        });
    }
    anchors.sort_by_key(|anchor| anchor.tier_index);
    Ok((candidate, anchors))
}

/// [`anchored_candidate_for`] for a plan's moving rows.
///
/// # Errors
///
/// Returns the relation error before exposing any partial move.
pub fn anchored_candidate(
    design: &Design,
    plan: &RetargetPlan,
    original: &StoneAnalysis,
) -> Result<(Design, Vec<AnchorChange>), RelationError> {
    anchored_candidate_for(design, &plan.moving_angles(), original)
}

/// Changed explicit masts in two designs with the same tiers in the same order.
/// A target on either side excludes its storage placeholder from the change list.
#[must_use]
pub fn mast_differences(before: &Design, after: &Design) -> Vec<AnchorChange> {
    (0..before.tiers.len())
        .filter_map(|tier_index| {
            let old_mast = scale_reference_mast(before, tier_index)?;
            let new_mast = scale_reference_mast(after, tier_index)?;
            (old_mast.to_bits() != new_mast.to_bits()).then_some(AnchorChange {
                tier_index,
                old_mast,
                new_mast,
            })
        })
        .collect()
}

/// `(tier_index, new_angle)` of every tier whose angle differs between `before` and `after`.
///
/// Both designs have the same tiers in the same order. The tiers that follow a relation in
/// `before` are left out: the editor session works those out again, in the same undo step,
/// and refuses a direct change.
#[must_use]
pub fn angle_differences(before: &Design, after: &Design) -> Vec<(usize, f64)> {
    before
        .tiers
        .iter()
        .zip(&after.tiers)
        .enumerate()
        .filter(|&(index, (was, now))| {
            was.angle_deg.to_bits() != now.angle_deg.to_bits() && !before.is_tier_driven(index)
        })
        .map(|(index, (_, now))| (index, now.angle_deg))
        .collect()
}

/// Turns `proposal`'s angles and `anchors`' masts into ONE atomic `Edit::Batch` (one
/// `ModifyTier` per tier that changes, relation followers included).
///
/// It captures the original meet network of `design`, materialises the angles and masts on
/// a scratch copy, settles the relations, and validates the result under the Retarget
/// preservation policy. Nothing is written to `design`; the returned edit is what the caller
/// pushes through `History`, and its inverse restores every angle and mast together, so one
/// Undo reverts the entire retarget.
///
/// With no anchors it is the angle-only change [`super::apply`] makes, and a pinned design
/// refuses it (turning a pinned facet without moving its mast splits its meets).
///
/// # Errors
///
/// The [`PreservationViolation`](pleochroma_cut_core::meet_preservation::PreservationViolation)
/// that refuses the change. A row or anchor that no longer matches `design` (a tier that is
/// gone, an angle or mast that is not the one the proposal started from, relations that
/// cannot be satisfied) is `StaleCandidate`; nothing is silently dropped. A row for a tier
/// that follows a relation is `Relation`.
#[must_use = "an edit that is not applied changes nothing"]
pub fn apply_with_anchors(
    design: &Design,
    proposal: &RetargetProposal,
    anchors: &[AnchorChange],
) -> Result<Edit, pleochroma_cut_core::meet_preservation::PreservationViolation> {
    if anchors
        .iter()
        .any(|change| scale_reference_mast(design, change.tier_index).is_none())
    {
        return Err(pleochroma_cut_core::meet_preservation::PreservationViolation::StaleCandidate);
    }
    let angles: Vec<_> = proposal
        .rows
        .iter()
        .map(|row| pleochroma_cut_core::AngleChange {
            index: row.tier_index,
            from_deg: row.old_angle,
            to_deg: row.new_angle,
        })
        .collect();
    let masts: Vec<_> = anchors
        .iter()
        .map(|anchor| pleochroma_cut_core::MastChange {
            index: anchor.tier_index,
            from_mast: anchor.old_mast,
            to_mast: anchor.new_mast,
        })
        .collect();
    let baseline =
        pleochroma_cut_core::meet_preservation::MeetPreservationBaseline::capture(design)?;
    pleochroma_cut_core::optimize::materialize_preserved_changes(
        design,
        &angles,
        &masts,
        Some(&baseline),
        pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
    )
    .and_then(|(delivered, edit, _)| {
        crate::session::check_delivered_relations(&delivered).map_err(|error| {
            pleochroma_cut_core::optimize::MaterializeError::Preservation(
                pleochroma_cut_core::meet_preservation::PreservationViolation::Relation(
                    crate::edit_error_text::materialize_error_text(&delivered, &error),
                ),
            )
        })?;
        Ok(edit)
    })
    .map_err(|error| match error {
        pleochroma_cut_core::optimize::MaterializeError::Preservation(reason) => reason,
        // A stale or invalid parameter (`MaterializeError::Edit`), and any refusal added later.
        _ => pleochroma_cut_core::meet_preservation::PreservationViolation::StaleCandidate,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod follow_tests;
