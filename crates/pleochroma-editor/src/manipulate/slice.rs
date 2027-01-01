//! Mouse-driven slicing: the plane through a line dragged across the stone and the eye,
//! snapped to the gear, and the provisional tier it becomes, named after its free block
//! name and its shown code.

use super::{
    dependents::{check_generated_insertion, meet_references},
    drag::snap_to_step,
    frame::{facet_normal, offset_as_planes_see_it},
    projection::{ScreenPoint, ScreenSize, unproject},
};
use crate::{
    loading::{name_collides, next_free_block_name},
    session::check_tier_capacity,
    tier_save::{names_for_flat_insertion, other_tier_names_excluding},
};
use glam::Vec3;
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::raytracer::Camera};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, ScheduleMeta, expected_orbit};

/// A drag shorter than this many pixels does not define a line.
const MIN_SLICE_DRAG_PX: f32 = 4.0;

/// How far (pixels) beside the line's midpoint the side probe is taken.
const SIDE_PROBE_PX: f32 = 10.0;

/// A cross product shorter than this is a degenerate (parallel-ray) plane.
const MIN_NORMAL_LENGTH: f32 = 1e-6;

/// Which side of the dragged `a -> b` screen line is cut away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliceSide {
    /// The part to the right of the drag direction (screen y grows down, so dragging
    /// left to right removes what is below the line). The default.
    #[default]
    Right,
    /// The part to the left of the drag direction.
    Left,
}

impl SliceSide {
    /// The other side (what the Flip action switches to).
    #[must_use]
    pub const fn flipped(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
        }
    }
}

/// The outward normal of the cutting plane through the eye and the screen line
/// `a -> b`, oriented so the removed half-space `{x : n . x > m}` lies on `which_side`.
///
/// `normal = normalize(cross(dir_a, dir_b))` with `dir_*` the camera rays through the
/// two pixels. The side is decided by a probe 10 px to the right of the line's midpoint
/// (the drag direction rotated by +90 degrees in screen space, y down): its ray must
/// point along `normal` for [`SliceSide::Right`]; [`SliceSide::Left`] flips the result.
///
/// `None` when the drag is shorter than 4 px or the two rays are (nearly) parallel.
#[must_use]
pub fn slice_normal(
    camera: &Camera,
    a: ScreenPoint,
    b: ScreenPoint,
    size: ScreenSize,
    which_side: SliceSide,
) -> Option<Vec3> {
    let (dx, dy) = a.delta_to(b);
    let length = dx.hypot(dy);
    if !length.is_finite() || length < MIN_SLICE_DRAG_PX {
        return None;
    }
    let dir_a = unproject(camera, a, size).dir;
    let dir_b = unproject(camera, b, size).dir;
    let cross = dir_a.cross(dir_b);
    if !cross.is_finite() || cross.length() < MIN_NORMAL_LENGTH {
        return None;
    }
    let normal = cross.normalize();
    // Rotate the drag direction by +90 degrees in screen space (y down): (dx, dy) -> (-dy, dx).
    let (rx, ry) = (-dy / length, dx / length);
    let mid = a.midpoint(b);
    let probe = ScreenPoint::new(
        SIDE_PROBE_PX.mul_add(rx, mid.x),
        SIDE_PROBE_PX.mul_add(ry, mid.y),
    );
    let probe_dir = unproject(camera, probe, size).dir;
    let right_oriented = if probe_dir.dot(normal) > 0.0 {
        normal
    } else {
        -normal
    };
    Some(match which_side {
        SliceSide::Right => right_oriented,
        SliceSide::Left => -right_oriented,
    })
}

/// A cutting-plane normal snapped to the gear: what a new facet's tier will hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnappedFacet {
    /// The tier's signed angle in degrees, rounded to the angle step (`+0.0` for a
    /// crown-side facet at 0, `-0.0` for a pavilion-side one).
    pub angle_deg: f64,
    /// The nearest whole index-wheel tooth, in `0..gear`, of the stored wheel before the
    /// gear index offset.
    pub index: f64,
}

impl SnappedFacet {
    /// The unit normal this snapped facet has on a `gear_teeth` gear whose wheel carries
    /// `gear_index_offset` teeth of offset: rebuilt from the snapped angle and stored index
    /// as [`FacetFrame::from_tier_with_offset`](super::FacetFrame::from_tier_with_offset)
    /// builds it, so it is the plane the tier will have.
    #[must_use]
    pub fn normal(&self, gear_teeth: u32, gear_index_offset: f64) -> Vec3 {
        facet_normal(
            self.angle_deg,
            self.index,
            gear_index_offset,
            gear_teeth.max(1),
        )
    }
}

/// Snaps `normal` to the nearest facet the gear can cut on a wheel with
/// `gear_index_offset` teeth of offset.
///
/// `theta = acos(|n.y|)` in degrees, rounded to `angle_step_deg` (no rounding for a
/// non-positive step). Sign: `n.y >= 0` is a crown facet (positive angle, `+0.0` at 0);
/// `n.y < 0` a pavilion facet (negative, `-0.0` at 0). The wheel turns every facet by the
/// offset: `index = round(atan2(n.z, n.x) * gear / 2 pi - offset)` wrapped into `0..gear`
/// (a gear of 0 teeth counts as 1), the offset taken rounded to `f32` as the wheel-position
/// sum takes it. `index` is the stored tooth before the offset. The facet's unit normal,
/// rebuilt from the snapped angle and that index with the offset by
/// [`SnappedFacet::normal`], is the plane [`FacetFrame`](super::FacetFrame) builds.
#[must_use]
pub fn snap_to_gear(
    normal: Vec3,
    gear_teeth: u32,
    gear_index_offset: f64,
    angle_step_deg: f64,
) -> SnappedFacet {
    let gear = gear_teeth.max(1);
    let gear_f = f64::from(gear);
    let theta = f64::from(normal.y.abs().clamp(0.0, 1.0))
        .acos()
        .to_degrees();
    let theta = snap_to_step(theta, angle_step_deg);
    let angle_deg = if normal.y >= 0.0 { theta } else { -theta };
    let azimuth = f64::from(normal.z).atan2(f64::from(normal.x));
    let wrapped = (azimuth * gear_f / std::f64::consts::TAU
        - offset_as_planes_see_it(gear_index_offset))
    .round()
    .rem_euclid(gear_f);
    // `rem_euclid` can hand back `-0.0`; an index is never negative zero.
    let index = if wrapped == 0.0 { 0.0 } else { wrapped };
    SnappedFacet { angle_deg, index }
}

/// The mast at which the plane with unit `normal` just touches the stone from outside:
/// `max(n . p)` over the stone's corner points, `1.0` when there are none (or the
/// maximum is not finite).
#[must_use]
pub fn tangency_mast(normal: Vec3, corner_points: &[Vec3]) -> f64 {
    let max = corner_points
        .iter()
        .map(|&p| normal.dot(p))
        .max_by(f32::total_cmp);
    max.filter(|m| m.is_finite()).map_or(1.0, f64::from)
}

/// The index positions a slice tier takes on `meta`'s wheel.
///
/// None at angle 0 (`+0.0` table or `-0.0` culet, one plane whatever `symmetric` says, as
/// a table has no index positions), else the whole symmetric orbit of `snapped.index`
/// under `meta`'s symmetry order, mirror and gear when `symmetric`, or just that one
/// index.
#[must_use]
pub fn slice_indices(snapped: &SnappedFacet, meta: &ScheduleMeta, symmetric: bool) -> Vec<f64> {
    if snapped.angle_deg == 0.0 {
        return Vec::new();
    }
    if symmetric {
        expected_orbit(
            snapped.index,
            meta.symmetry_order,
            meta.mirror,
            meta.gear_teeth_abs(),
        )
    } else {
        vec![snapped.index]
    }
}

/// The mast a provisional tier takes when the same line is flipped to the other side.
///
/// `current_mast` is the tier's scale-reference mast on its side, `tangent_before` that
/// side's tangency mast and `tangent_after` the other side's.
///
/// The cut depth the cutter dragged in (`tangent_before - current_mast`) is kept on the
/// other side: the flipped plane sits the same distance inside its own tangency, never
/// past the stone's axis (`mast` 0). A tier still at its tangency keeps the other side's
/// tangency mast, so flipping twice returns to the same depth.
#[must_use]
pub fn flipped_mast(current_mast: f64, tangent_before: f64, tangent_after: f64) -> f64 {
    let depth = tangent_before - current_mast;
    (tangent_after - depth).max(0.0)
}

/// The provisional tier a slice becomes.
///
/// `indices` are [`slice_indices`]: none for a tier at angle 0 (a table or culet), else the
/// whole symmetric orbit of `snapped.index` under `meta`'s symmetry order, mirror and gear
/// when `symmetric`, else just that one index. The constraint is
/// `ScaleReference(mast)`, the name the next free block name among `existing_names` -- `G<n>`
/// or `C<n>`/`P<n>` for a facet's block, `Table` or `Culet` for a horizontal one. `existing_names`
/// may hold every reserved name for an appended row, such as flat aliases, concave labels,
/// shown codes and meet references; no imported meet or notes, nothing detached.
#[must_use]
pub fn slice_tier(
    snapped: &SnappedFacet,
    mast: f64,
    meta: &ScheduleMeta,
    symmetric: bool,
    existing_names: &[String],
) -> ConstraintTier {
    let indices = slice_indices(snapped, meta, symmetric);
    ConstraintTier {
        angle_deg: snapped.angle_deg,
        name: next_free_block_name(snapped.angle_deg, existing_names),
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// Choose the final name before validating the insertion. Flat cutting-order codes
/// only need the proposed flat rows. No scratch edit or new tier identity is needed.
pub(super) fn planned_slice_tier(
    design: &Design,
    snapped: &SnappedFacet,
    mast: f64,
    symmetric: bool,
) -> Option<ConstraintTier> {
    let mut proposed = design.tiers.clone();
    proposed.push(slice_tier(snapped, mast, &design.meta, symmetric, &[]));
    let code = crate::tier_label::flat_labels(&proposed).pop()?.code;
    let mut tier = proposed.pop()?;
    let at = design.tiers.len();
    let mut reserved = names_for_flat_insertion(design, at, std::slice::from_ref(&tier));
    tier.name = if name_collides(&code, &reserved) {
        next_free_block_name(tier.angle_deg, &reserved)
    } else {
        code
    };
    if !has_room_for_tier(design, &tier) {
        return None;
    }
    // A numeric reference such as 2 can also bind P2. Try a fresh name for
    // each possible alias, stopping even if the geometry itself captures a meet.
    for _ in 0..=meet_references(design).count() {
        if check_generated_insertion(design, at, std::slice::from_ref(&tier)).is_ok() {
            return Some(tier);
        }
        reserved.push(tier.name);
        tier.name = next_free_block_name(tier.angle_deg, &reserved);
    }
    None
}

/// Renames the tier at `index`, which `design` must already hold, to the code the tables
/// show for it where that name is free.
///
/// The code is `design.tier_codes().flat[index].code`. The existing names it must avoid are
/// those of every other tier ([`other_tier_names_excluding`]): flat name tokens and aliases,
/// literal concave labels, the codes the table shows for those tiers, and the tokens of
/// live and stored meets that other tiers name ([`meet_references`]). Where
/// [`name_collides`] finds the code free the tier takes it as its name; where the code
/// collides it gets the next free block name for its angle ([`next_free_block_name`], which
/// keeps `Table`/`Culet` for horizontal tiers) over those names. A name equal to the code
/// ignoring case is left as it is. Only that tier's name is written: the tier list, its
/// length and every tier identity stay as they are, and an `index` outside `design.tiers`
/// changes nothing.
pub fn name_like_its_code(design: &mut Design, index: usize) {
    let Some(code) = design
        .tier_codes()
        .flat
        .get(index)
        .map(|label| label.code.clone())
    else {
        return;
    };
    let Ok(excluded) = i32::try_from(index) else {
        return;
    };
    let mut reserved = other_tier_names_excluding(design, excluded);
    reserved.extend(
        meet_references(design)
            .filter(|&(source, _)| source != index)
            .map(|(_, token)| token.to_owned()),
    );
    let Some(tier) = design.tiers.get_mut(index) else {
        return;
    };
    if name_collides(&code, &reserved) {
        tier.name = next_free_block_name(tier.angle_deg, &reserved);
    } else if !code.eq_ignore_ascii_case(&tier.name) {
        tier.name = code;
    }
}

/// Whether `tier` can be appended to `design` as its last flat tier: the tier identity counter
/// has room for it and every live and stored meet keeps its target. `design` is not changed.
#[must_use]
pub(crate) fn can_append_tier(design: &Design, tier: &ConstraintTier) -> bool {
    has_room_for_tier(design, tier)
        && check_generated_insertion(design, design.tiers.len(), std::slice::from_ref(tier)).is_ok()
}

fn has_room_for_tier(design: &Design, tier: &ConstraintTier) -> bool {
    let edit = Edit::AddTier {
        index: design.tiers.len(),
        tier: tier.clone(),
    };
    check_tier_capacity(design, &edit).is_ok()
}
