//! The Shift arithmetic shared by planning, search and template adaptation, and the pavilion
//! floor the Shift and the optimizer's bounds share.

mod feasibility;

use crate::{retarget::CrownShift, view_model::row_format::representative_pavilion_angle_of};
use pleochroma::geometry::meet_solver::{Block, classify_blocks};
use pleochroma_cut_core::{
    Design, critical_angle_deg,
    optics_hints::{AngleGuard, guard_retargeted_angle_deg, is_valid_index},
    optimize::angle_is_variable,
    retarget_angle_deg, tier_margin_deg,
};

/// One tier's shifted angle, before and after the guard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShiftedAngle {
    /// The shift formula's own result, before the guard.
    pub raw_deg: f64,
    /// The angle the plan uses: `raw_deg` after [`guard_retargeted_angle_deg`].
    pub angle_deg: f64,
    /// What the guard did.
    pub guard: AngleGuard,
}

impl ShiftedAngle {
    /// A tier that is not shifted at all.
    pub(super) const fn held(angle_deg: f64) -> Self {
        Self {
            raw_deg: angle_deg,
            angle_deg,
            guard: AngleGuard::Within,
        }
    }
}

/// A part of the whole critical-angle change this close to all of it is all of it.
const WHOLE_PART_SLACK: f64 = 1e-12;

/// How far over its floor the Shift puts the facet that decides its part, in degrees.
///
/// A billionth of a degree: no reading shows it, and it is far more than the rounding of the
/// arithmetic, which could otherwise leave that facet a hair under its floor, where a margin
/// shown as `2.00` reads Marginal. A facet that is already at least half of it over its floor
/// asks for no move, so the stone an earlier Shift made is left alone.
const FLOOR_SLACK_DEG: f64 = 1e-9;

/// The most margin over the target's critical angle a pavilion floor asks for, in degrees.
///
/// The floor keeps the design's own margin, but never more than this much of it. It is the
/// margin from which a facet reads Safe (`pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG`).
pub const PAVILION_MARGIN_CAP_DEG: f64 = 2.0;

/// The least magnitude a pavilion angle may take in the target material.
///
/// Its critical angle plus the margin the live angle has over the critical angle of the
/// current material, at most [`PAVILION_MARGIN_CAP_DEG`] of it. A pavilion that was safe
/// stays as safe as that in the target, so a search cannot trade a window for brilliance.
/// The Shift moves the pavilion only as far as this floor asks ([`shift_part`]), so its stone
/// lies on the edge of what a search may try.
#[must_use]
pub fn pavilion_floor_deg(live_angle_deg: f64, n_from: f64, n_to: f64) -> f64 {
    critical_angle_deg(n_to) + tier_margin_deg(live_angle_deg, n_from).min(PAVILION_MARGIN_CAP_DEG)
}

/// What [`shift_part_of`] found.
///
/// How far the Shift moves the pavilion, how many pavilion facets that part was decided on,
/// and the pavilion facets that already window in the current material and so decide nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct ShiftPart {
    /// The part of the whole critical-angle change the Shift makes, from `0.0` (no angle moves)
    /// to `1.0` (every pavilion angle moves by the whole change).
    pub part: f64,
    /// How many pavilion facets with a slope the part was decided on: the ones the Shift moves
    /// on its own and the ones that follow a relation, each with a margin of at least zero in
    /// the current material. Zero means no pavilion facet the critical angle governs.
    pub deciding: usize,
    /// The tiers (`design.tiers` positions) of the sloping pavilion facets that already window
    /// in the current material (margin below zero). They move with the part and decide nothing.
    pub windowing: Vec<usize>,
    /// Why the Shift cannot establish a safe part. In this case `part` is for preview only.
    pub floor_error: Option<String>,
}

/// The part of the whole critical-angle change the Shift makes, the `part` of
/// [`shift_part_of`]. Use that function to distinguish a preview from a usable Shift.
#[must_use]
pub fn shift_part(design: &Design, n_from: f64, n_to: f64, crown: CrownShift) -> f64 {
    shift_part_of(design, n_from, n_to, crown).part
}

/// The part of the whole critical-angle change the Shift makes, from `0.0` (no angle moves) to
/// `1.0` (every pavilion angle moves by the whole change), and what it rests on.
///
/// Selects the earliest part that puts every deciding facet over its floor by
/// `FLOOR_SLACK_DEG`. Half that slack suffices to leave the design alone. When the slack
/// cannot fit, a part meeting the exact floors suffices (for example a marginal facet
/// needing the whole change). Windowing facets move with the part but set no floor.
/// Relations read the guarded movers, including crowns moved by `crown`. Their results
/// must be valid together. If no such part can be established, [`ShiftPart::floor_error`]
/// explains why. The whole change is then shown for inspection only.
///
/// When the critical angle stays put or falls, the only part considered is zero.
#[must_use]
pub fn shift_part_of(design: &Design, n_from: f64, n_to: f64, crown: CrownShift) -> ShiftPart {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    shift_part_with_blocks(design, &blocks, n_from, n_to, crown)
}

/// [`shift_part_of`] for a caller that already classified `design`'s tiers with
/// [`classify_blocks`], so the meet inputs are not read a second time.
pub(super) fn shift_part_with_blocks(
    design: &Design,
    blocks: &[Block],
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
) -> ShiftPart {
    let turn = critical_angle_deg(n_to) - critical_angle_deg(n_from);
    let mut floors = Vec::new();
    let mut windowing = Vec::new();
    for (index, tier) in design.tiers.iter().enumerate() {
        if blocks[index] != Block::Pavilion || !angle_is_variable(tier.angle_deg) {
            continue;
        }
        if tier_margin_deg(tier.angle_deg, n_from) < 0.0 {
            windowing.push(index);
        } else {
            floors.push((index, pavilion_floor_deg(tier.angle_deg, n_from, n_to)));
        }
    }
    let choice = if !is_valid_index(n_from) || !is_valid_index(n_to) {
        Err("The material indices do not give a usable pavilion floor.".to_owned())
    } else if design.tiers.iter().any(|tier| !tier.angle_deg.is_finite()) {
        Err("The Shift cannot verify the pavilion floors with a nonfinite source angle.".to_owned())
    } else if design.tier_relations.is_empty() {
        independent_part(design, &floors, n_from, n_to, turn)
    } else {
        feasibility::first_part(design, blocks, (n_from, n_to), crown, &floors, turn > 0.0)
    };
    let (part, floor_error) = match choice {
        Ok(part) => (part, None),
        Err(error) => (if turn > 0.0 { 1.0 } else { 0.0 }, Some(error)),
    };
    ShiftPart {
        part,
        deciding: floors.len(),
        windowing,
        floor_error,
    }
}

/// Without relations each deciding tier steepens by the same amount, up to its guard.
/// Keep the closed form and check that the guard can actually deliver the floor.
fn independent_part(
    design: &Design,
    floors: &[(usize, f64)],
    n_from: f64,
    n_to: f64,
    turn: f64,
) -> Result<f64, String> {
    if turn <= 0.0 {
        return Ok(0.0);
    }
    let mut part = 0.0_f64;
    for &(index, floor) in floors {
        let short = floor - design.tiers[index].angle_deg.abs();
        if short > -0.5 * FLOOR_SLACK_DEG {
            part = part.max((short + FLOOR_SLACK_DEG) / turn);
        }
    }
    if part >= 1.0 - WHOLE_PART_SLACK {
        part = 1.0;
    }
    for &(index, floor) in floors {
        let shifted = shift_angle_at(
            design.tiers[index].angle_deg,
            Block::Pavilion,
            (n_from, n_to),
            CrownShift::fixed(),
            1.0,
            part,
        );
        if shifted.angle_deg.abs() < floor {
            let name = super::tier_display_name(design, index);
            return Err(format!(
                "{name} cannot reach its pavilion floor of {floor:.6}° within the angle limits."
            ));
        }
    }
    Ok(part)
}

/// `part` of the way from `old` to `whole`: exactly `whole` at a part of 1 and `old` at 0.
fn part_way(old: f64, whole: f64, part: f64) -> f64 {
    if part.to_bits() == 1.0_f64.to_bits() {
        whole
    } else if part <= 0.0 {
        old
    } else {
        (whole - old).mul_add(part, old)
    }
}

/// The pavilion's vertical stretch `s = tan(|P'|) / tan(|P|)` for the whole change of the
/// critical angle: [`pavilion_stretch_at`] at a part of 1.
#[must_use]
pub fn pavilion_stretch(design: &Design, n_from: f64, n_to: f64) -> f64 {
    pavilion_stretch_at(design, n_from, n_to, 1.0)
}

/// The pavilion's vertical stretch `s = tan(|P'|) / tan(|P|)`.
///
/// `P` is the design's representative pavilion angle (the main tier, else the steepest) and
/// `P'` the angle `part` of the critical-angle change gives it after the guard. A pavilion
/// turning about its girdle edge reaches `s` times as deep, so a crown that scales its tangents
/// by the same `s` keeps the stone's silhouette (see [`CrownShift`]).
///
/// `1.0` when the design has no pavilion, when the representative pavilion angle is not one
/// a retarget may vary (horizontal, or 89.5 degrees or steeper), when the pavilion does not
/// move (a part of 0, the two indices are the same, or `P'` is bitwise `P`), or when
/// `tan(|P|)` is not a finite positive number. Pure arithmetic: nothing is solved.
#[must_use]
pub fn pavilion_stretch_at(design: &Design, n_from: f64, n_to: f64, part: f64) -> f64 {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    pavilion_stretch_at_with_blocks(design, &blocks, n_from, n_to, part)
}

/// [`pavilion_stretch_at`] for a caller that already classified `design`'s tiers with
/// [`classify_blocks`].
pub(super) fn pavilion_stretch_at_with_blocks(
    design: &Design,
    blocks: &[Block],
    n_from: f64,
    n_to: f64,
    part: f64,
) -> f64 {
    let Some(magnitude) = representative_pavilion_angle_of(design, blocks, &[]) else {
        return 1.0;
    };
    if !angle_is_variable(magnitude) {
        return 1.0;
    }
    // `critical + (theta - critical)` need not give `theta` back to the last bit, so the
    // same-index case is told apart by the indices themselves.
    if n_from.to_bits() == n_to.to_bits() || part <= 0.0 {
        return 1.0;
    }
    let raw = part_way(
        -magnitude,
        retarget_angle_deg(-magnitude, n_from, n_to),
        part,
    );
    let (guarded, _) = guard_retargeted_angle_deg(-magnitude, raw);
    if guarded.abs().to_bits() == magnitude.to_bits() {
        return 1.0;
    }
    let before = magnitude.to_radians().tan();
    let after = guarded.abs().to_radians().tan();
    let stretch = after / before;
    if before.is_finite() && before > 0.0 && stretch.is_finite() && stretch > 0.0 {
        stretch
    } else {
        1.0
    }
}

/// The crown counterpart to the pavilion critical-angle shift -- see [`CrownShift`].
///
/// `stretch` is [`pavilion_stretch_at`] for the same `part`; only the follow-the-pavilion rule
/// reads it, and it holds the part already. The other two rules go `part` of their way.
fn raw_crown_angle(
    old_angle: f64,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
    part: f64,
) -> f64 {
    if crown.scale_by_ratio {
        part_way(
            old_angle,
            old_angle * critical_angle_deg(n_to) / critical_angle_deg(n_from),
            part,
        )
    } else if crown.follow_pavilion {
        // Nothing to stretch: hand the angle back as it was, not through `atan(tan(..))`.
        if stretch.to_bits() == 1.0_f64.to_bits() {
            return old_angle;
        }
        // Keep the side the way `retarget_angle_deg` does: `-0.0` is a pavilion marker.
        let sign = if old_angle.is_sign_negative() {
            -1.0
        } else {
            1.0
        };
        sign * (stretch * old_angle.abs().to_radians().tan())
            .atan()
            .to_degrees()
    } else {
        part_way(
            old_angle,
            crown.fraction.mul_add(
                critical_angle_deg(n_to) - critical_angle_deg(n_from),
                old_angle,
            ),
            part,
        )
    }
}

/// The shifted angle for one tier of `block` at the whole change of the critical angle:
/// [`shift_angle_at`] at a part of 1. `stretch` is the design's [`pavilion_stretch`] (pass
/// `1.0` for none).
#[must_use]
pub fn shift_angle(
    old_angle: f64,
    block: Block,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
) -> ShiftedAngle {
    shift_angle_at(old_angle, block, (n_from, n_to), crown, stretch, 1.0)
}

/// The shifted angle for one tier of `block` at `part` of the change of the critical angle
/// (`indices` is `(n_from, n_to)`).
///
/// Girdle tiers, flat tiers and tiers at 89.5 degrees or steeper come back unchanged: none of
/// them is ever shifted (the optimizer's `angle_is_variable` rule, applied to the old angle).
/// At a part of 0 nothing is: the angle comes back as it is, without the guard. `stretch` is
/// the design's [`pavilion_stretch_at`] for the same part (pass `1.0` for none).
#[must_use]
pub fn shift_angle_at(
    old_angle: f64,
    block: Block,
    indices: (f64, f64),
    crown: CrownShift,
    stretch: f64,
    part: f64,
) -> ShiftedAngle {
    let (n_from, n_to) = indices;
    if block == Block::Girdle || !angle_is_variable(old_angle) || part <= 0.0 {
        return ShiftedAngle::held(old_angle);
    }
    let raw_deg = if block == Block::Pavilion {
        part_way(old_angle, retarget_angle_deg(old_angle, n_from, n_to), part)
    } else {
        raw_crown_angle(old_angle, n_from, n_to, crown, stretch, part)
    };
    let (angle_deg, guard) = guard_retargeted_angle_deg(old_angle, raw_deg);
    ShiftedAngle {
        raw_deg,
        angle_deg,
        guard,
    }
}
