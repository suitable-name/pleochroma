//! The cheap, synchronous half of a retarget: which tiers move, where to, and what risk
//! the new angle carries in the target material.
//!
//! Nothing here solves the design, so the dialog can rebuild a [`RetargetPlan`] on every
//! slider tick. Everything that needs a solved stone (are the facets still valid, which
//! masts keep the girdle in place) is in [`super::check`].
//!
//! # How far the Shift goes
//!
//! The Shift moves the pavilion only as far as safety asks ([`shift_part_of`]). The change of
//! the critical angle is what every pavilion angle would move by to keep its margin exactly;
//! the Shift makes the smallest part of that change which leaves every pavilion facet with a
//! slope, the ones that follow a relation included, at or over its floor
//! ([`pavilion_floor_deg`]): the target's critical angle plus the facet's own margin, at most
//! 2 degrees of it. A follower can get flatter as a driver steepens. A Shift that cannot
//! establish all the floors is for inspection only ([`RetargetPlan::floor_error`]).
//! A facet that already windows in the current material
//! (margin below zero) does not decide the part: it moves with the part, keeps its Windows
//! row, and the part note names it. So a move to a material with a smaller critical angle
//! changes no angle at all ([`RetargetPlan::changes_nothing`]): every margin only grows.
//! Brilliance is the search's work, not the Shift's.
//!
//! That is the plan. The check that follows ([`super::check`]) puts the stone back on its
//! meets and can leave a facet a little short of its planned angle (over the design library
//! the deciding facet can end a few thousandths of a degree under its floor). So the check
//! of a Shift plan ([`RetargetPlan::holds_floor`]) asks
//! again, for that much more, until the checked stone holds the floor, and a front end shows
//! the checked angles ([`RetargetPlan::with_checked`]).
//!
//! The whole change is [`build_plan`] (the arithmetic a part is taken of); the Shift a front
//! end shows is [`build_shift_plan`]. The measurement behind
//! the rule: over the first 200 library designs and five materials the whole change was the
//! least often valid of five sizes and cost the most brilliance against the unchanged design
//! (a median of 29 points for a critical angle that falls by 8 degrees or more).
//!
//! # What moves and what does not
//!
//! - A crown or pavilion tier at a slope a retarget may change (not horizontal and under 89.5
//!   degrees) moves by the Shift's part of the critical-angle change (pavilion) or by
//!   [`CrownShift`]'s policy (crown): by default every crown angle
//!   follows the pavilion's vertical stretch ([`pavilion_stretch_at`]), so the stone keeps its
//!   silhouette and its table size. A shifted angle never crosses the horizontal,
//!   never gets flatter than 1 degree and never gets steeper than 89.5 degrees unless it
//!   already was; a row held at one of those limits says so.
//! - A flat tier (the table at `+0.0`, the culet at `-0.0`, any other horizontal plane) is
//!   listed so the cutter sees it stays put, but it is never moved: the angle of a flat
//!   plane has no critical-angle meaning, and shifting it would flip the table onto the
//!   pavilion side.
//! - A tier at 89.5 degrees or steeper is listed the same way and never moved: a retarget
//!   treats a near-vertical facet like the girdle, the same rule the optimizer uses to
//!   decide whether an angle may vary. Its row reads "Not changed" and a note says so.
//! - Girdle tiers are not listed at all: they are structural, not optical.
//! - A tier whose angle follows a relation (`P2 = P1 - 2`) is listed too, but it is never
//!   shifted on its own: it moves with the tiers it reads. Its row carries the relation
//!   text in [`PlanRow::follows`], shows the angle the relation gives once the other rows
//!   have moved, reads its own margin and risk beside the relation text, and stays out of
//!   the proposal (the editor session works the relation out again when the retarget is
//!   applied, in the same undo step).
//!
//! # Risk
//!
//! A pavilion row reads the table-up critical-angle margin. A crown row reads the
//! crown-window estimate against the representative pavilion angle of the CANDIDATE
//! design (the one with every row's new angle in it), the same policy the tier table
//! uses. Flat rows carry no risk, and neither does a crown row of a design that has no
//! pavilion to measure it against.
//!
//! # Layout
//!
//! `shift` holds the shift arithmetic, the Shift's part and the pavilion floor; `rows`
//! holds [`PlanRow`], [`RetargetPlan`] and their helpers; `notes` holds the note texts and
//! the guard notes; `target` holds the plan's target material.

mod notes;
mod rows;
mod shift;
mod target;

pub(super) use rows::legacy_rows;
pub use rows::{PlanRow, RetargetPlan, margin_and_risk, pavilion_partner_after};
pub use shift::{
    PAVILION_MARGIN_CAP_DEG, ShiftPart, ShiftedAngle, pavilion_floor_deg, pavilion_stretch,
    pavilion_stretch_at, shift_angle, shift_angle_at, shift_part, shift_part_of,
};
pub use target::PlanTarget;

pub(super) use target::schedule_index;

use super::{CrownShift, RetargetError, RetargetMode, notes_for_valid_indices};
use crate::material_lookup::{
    MaterialProblem, StoneMaterial, design_stone_material, explicit_name,
};
use notes::{
    FLAT_TIERS_NOTE, STEEP_TIERS_NOTE, guard_note, part_note, push_crown_estimate_note,
    relation_notes,
};
use pleochroma::{
    geometry::meet_solver::{Block, classify_blocks},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, critical_angle_deg, is_horizontal_angle, optimize::angle_is_variable,
};
use rows::complete_rows;
use shift::{pavilion_stretch_at_with_blocks, shift_part_with_blocks};

/// The name a person reads for every tier of `design`, in schedule order.
///
/// The tier table's Name column rule: the tier's own stored name, or
/// its standard code (`P1`, `C2`, `T`) when its trimmed name is empty or an old-style label
/// (`1`, `A`). The codes are computed once for the whole list.
#[must_use]
pub fn tier_display_names(design: &Design) -> Vec<String> {
    crate::tier_label::shown_tier_names(design)
}

/// The name a person reads for tier `index` of `design` ([`tier_display_names`]), or
/// `tier 7` when there is no such tier.
#[must_use]
pub fn tier_display_name(design: &Design, index: usize) -> String {
    crate::tier_label::shown_tier_name(design, index)
}

/// Keep an unnamed schedule's index for shift geometry, even if it is near a
/// catalog entry. An explicit choice must itself be usable.
pub(super) fn source_index(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<f64, MaterialProblem> {
    if explicit_name(&design.material).is_some()
        || design.material.refractive_index_override.is_some()
    {
        return design_stone_material(design, custom).map(|material| material.n_d());
    }
    schedule_index(design.meta.refractive_index)
}

/// [`build_plan`] with an explicit source index for geometry.
///
/// # Errors
///
/// Refuses a source index that is unusable at tracer precision.
pub fn build_plan_from(
    design: &Design,
    n_from: f64,
    target: &StoneMaterial,
    crown: CrownShift,
) -> Result<RetargetPlan, MaterialProblem> {
    schedule_index(n_from)?;
    Ok(plan_for_target(
        design,
        n_from,
        target.clone().into(),
        crown,
        1.0,
    ))
}

/// [`build_shift_plan`] with an explicit source index for geometry.
///
/// # Errors
///
/// Refuses a source index that is unusable at tracer precision.
pub fn build_shift_plan_from(
    design: &Design,
    n_from: f64,
    target: &StoneMaterial,
    crown: CrownShift,
) -> Result<RetargetPlan, MaterialProblem> {
    shift_for_target(design, n_from, target.clone().into(), crown)
}

pub(crate) fn shift_for_target(
    design: &Design,
    n_from: f64,
    target: PlanTarget,
    crown: CrownShift,
) -> Result<RetargetPlan, MaterialProblem> {
    schedule_index(n_from)?;
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let shifted = shift_part_with_blocks(design, &blocks, n_from, target.n_d(), crown);
    let part = shifted.part;
    let mut plan = plan_for_target_with_blocks(design, &blocks, n_from, target, crown, part);
    plan.holds_floor = true;
    let turn = critical_angle_deg(plan.n_to) - critical_angle_deg(n_from);
    let windowing: Vec<String> = shifted
        .windowing
        .iter()
        .map(|&index| tier_display_name(design, index))
        .collect();
    // Right after the line that names the two indices, before the notes on single rows.
    let at = plan.notes.len().min(1);
    let miss = if plan.relation_error.is_none() {
        plan.floor_issue(design, None)
    } else {
        None
    };
    plan.floor_error = shifted.floor_error.or_else(|| {
        plan.relation_error
            .as_ref()
            .map(|_| "The Shift could not verify the pavilion floors.".to_owned())
    });
    if let Some(message) = miss {
        if let Some(error) = &mut plan.floor_error {
            error.push(' ');
            error.push_str(&message);
        } else {
            plan.floor_error = Some(message);
        }
    }
    let note = part_note(turn, shifted.deciding, &windowing, &plan);
    plan.notes.insert(at, note);
    if let Some(error) = &plan.floor_error {
        plan.notes.insert(at, error.clone());
    }
    Ok(plan)
}

/// Builds the plan of the Shift for `design` against `target`: the plan a front end shows and
/// applies.
///
/// The pavilion moves only as far as safety asks ([`shift_part`]), which is no angle at all
/// when the critical angle gets smaller.
///
/// # Errors
///
/// Refuses a missing current material or an unusable source index. Only an
/// unspecified current selection uses the original schedule index.
pub fn build_shift_plan(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    custom_materials: &[GemMaterial],
) -> Result<RetargetPlan, MaterialProblem> {
    let n_from = source_index(design, custom_materials)?;
    build_shift_plan_from(design, n_from, target, crown)
}

/// The plan that moves every pavilion angle by `part` of the change of the critical angle
/// (`0.0` none, `1.0` all of it) and the crown by its policy for that part.
///
/// [`build_shift_plan_from`] chooses the part the design needs. [`build_plan_from`] uses the
/// whole change. The census uses `--shift-part` to measure a particular part.
///
/// # Errors
///
/// Returns [`RetargetError::Material`] for an unusable source index or
/// [`RetargetError::Optics`] for a nonfinite part.
pub fn build_plan_at(
    design: &Design,
    n_from: f64,
    target: &StoneMaterial,
    crown: CrownShift,
    part: f64,
) -> Result<RetargetPlan, RetargetError> {
    schedule_index(n_from)?;
    if !part.is_finite() {
        return Err(RetargetError::Optics(
            "Enter a finite fraction of the critical-angle change.".to_owned(),
        ));
    }
    Ok(plan_for_target(
        design,
        n_from,
        target.clone().into(),
        crown,
        part,
    ))
}

fn plan_for_target(
    design: &Design,
    n_from: f64,
    target: PlanTarget,
    crown: CrownShift,
    part: f64,
) -> RetargetPlan {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    plan_for_target_with_blocks(design, &blocks, n_from, target, crown, part)
}

/// [`plan_for_target`] for a caller that already classified `design`'s tiers with
/// [`classify_blocks`], so the plan reads the blocks and the representative pavilion angle
/// from them and classifies nothing a second time.
fn plan_for_target_with_blocks(
    design: &Design,
    blocks: &[Block],
    n_from: f64,
    target: PlanTarget,
    crown: CrownShift,
    part: f64,
) -> RetargetPlan {
    let n_to = target.n_d();
    let stretch = pavilion_stretch_at_with_blocks(design, blocks, n_from, n_to, part);
    let mut notes = notes_for_valid_indices(RetargetMode::Shift, n_from, n_to, crown, stretch);
    let names = tier_display_names(design);
    let mut rows = Vec::new();
    let mut any_flat = false;
    let mut any_steep = false;
    for (index, tier) in design.tiers.iter().enumerate() {
        let block = blocks[index];
        if block == Block::Girdle {
            continue;
        }
        let follows = design.relation_text(index);
        let flat = is_horizontal_angle(tier.angle_deg);
        let variable = angle_is_variable(tier.angle_deg);
        // A tier that follows a relation is never shifted on its own; neither is a tier at
        // 89.5 degrees or steeper (`shift_angle_at` holds both at their own angle).
        // A whole-angle or ratio preview can round an unchanged angle if it
        // goes through the critical-angle arithmetic at identical indices.
        let shifted = if follows.is_some() || n_from.to_bits() == n_to.to_bits() {
            ShiftedAngle::held(tier.angle_deg)
        } else {
            shift_angle_at(tier.angle_deg, block, (n_from, n_to), crown, stretch, part)
        };
        any_flat |= flat;
        any_steep |= !variable && !flat;
        if follows.is_none()
            && let Some(note) = guard_note(&names[index], tier.angle_deg, &shifted)
        {
            notes.push(note);
        }
        rows.push(PlanRow {
            tier_index: index,
            block,
            name: tier.name.clone(),
            old_angle: tier.angle_deg,
            new_angle: shifted.angle_deg,
            // Eligibility survives a zero Shift so Optimize can still vary this angle.
            moves: follows.is_none() && variable,
            guard: shifted.guard,
            margin_deg: None,
            risk: None,
            margin_is_estimate: false,
            follows,
        });
    }
    if any_flat {
        notes.push(FLAT_TIERS_NOTE.to_string());
    }
    if any_steep {
        notes.push(STEEP_TIERS_NOTE.to_string());
    }
    let relation_error = complete_rows(design, blocks, &mut rows, n_to);
    push_crown_estimate_note(&mut notes, &rows);
    notes.extend(relation_notes(&rows, &names, relation_error.as_deref()));
    RetargetPlan {
        rows,
        target,
        n_from,
        n_to,
        crown,
        stretch,
        part,
        holds_floor: false,
        floor_error: None,
        notes,
        relation_error,
    }
}

/// Builds the plan that moves the pavilion of `design` by the WHOLE change of the critical
/// angle against `target`.
///
/// Every pavilion facet keeps its margin exactly. It is the arithmetic the Shift takes a part
/// of; the Shift itself is [`build_shift_plan`].
///
/// # Errors
///
/// Refuses a missing current material or an unusable source index. Only an
/// unspecified current selection uses the original schedule index.
pub fn build_plan(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    custom_materials: &[GemMaterial],
) -> Result<RetargetPlan, MaterialProblem> {
    let n_from = source_index(design, custom_materials)?;
    build_plan_from(design, n_from, target, crown)
}
