//! The generator's own checks of a planned lesson: its meets reproduce the original's
//! depths, and the lesson typed as the learner will type it solves to a closed stone at
//! those depths.

use super::{
    BuildGuideError, ExactReason, PlannedTier, REBUILD_ANGLE_TOL_DEG, REBUILD_MAST_REL_TOL,
    concave_step::taught_concave,
    fresh_spec_for, plan_lesson_tier,
    step_builders::{Piece, lesson_pieces},
};
use crate::{
    guide::{
        MeetKind,
        rebuilt::{MAST_FLOOR, mast_within, same_concave, same_indices, same_zero_side},
    },
    loading::{concave_tier_form_fields, parse_concave_tier_form},
    retarget::validity::{InvalidReason, analyze},
    tier_save::{concave_name_clash, concave_tier_add_edit},
};
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::{Design, Edit, FreshDesignSpec};

/// The margin the generator's own check of a planned lesson uses: tighter than
/// [`REBUILD_MAST_REL_TOL`], so typing rounding and the small drift of neighbouring tiers
/// cannot push a faithful rebuild out of the last step's tolerance.
const VERIFY_MAST_REL_TOL: f64 = 0.004;

/// How many times the generator solves a planned lesson to check it: fewer for a larger design,
/// whose solve takes longer.
const fn verify_rounds(tiers: usize) -> usize {
    if tiers <= 24 {
        6
    } else if tiers <= 40 {
        4
    } else {
        3
    }
}

/// Solves the planned lesson and changes what does not come out as the original, until it does.
///
/// Of the tiers that are off, those whose named facets all came out right take their next way
/// of stating their meets ([`PlannedTier::miss`]); the others may only be following a tier that
/// is off and are judged by the next solve ([`first_causes`]). The last solve but one states
/// the depth of every tier from the first that is off ([`pin_from_first_off`]), and when the
/// last solve still finds a tier off, every depth that rests on a meet is stated. The lesson
/// is then checked once more ([`check_typed_lesson`]).
pub(super) fn verify_meets(
    target: &Design,
    plan: &mut [PlannedTier],
) -> Result<(), BuildGuideError> {
    let spec = fresh_spec_for(target)?;
    let rounds = verify_rounds(plan.len());
    for round in 0..rounds {
        if plan.iter().all(|planned| planned.meets.is_exact()) {
            return Ok(());
        }
        let Ok(solved) = rebuild(&spec, target, plan)?.solve() else {
            break;
        };
        if solved.len() != plan.len() {
            break;
        }
        let off = deviations(&solved, plan);
        if off.is_empty() {
            return Ok(());
        }
        if round + 1 == rounds {
            break;
        }
        if round + 2 == rounds {
            pin_from_first_off(plan, &off);
            continue;
        }
        let causes = first_causes(plan, &off);
        if causes.is_empty() {
            break;
        }
        for (at, deviation) in causes {
            plan[at].miss(deviation);
        }
    }
    for planned in plan.iter_mut().filter(|planned| !planned.meets.is_exact()) {
        planned.pin(ExactReason::Everything);
    }
    Ok(())
}

/// Types the planned tiers into a scratch design exactly as the learner will: through the
/// tier form's Save path, on the preform the start step asks for, with the taught gear index
/// offset and cheater offsets set on the fresh design.
fn rebuild(
    spec: &FreshDesignSpec,
    target: &Design,
    plan: &[PlannedTier],
) -> Result<Design, BuildGuideError> {
    let mut design = Design::try_fresh_from_spec(spec.clone())
        .map_err(|error| BuildGuideError::DoesNotSolve(error.to_string()))?;
    let gear_index_offset = target.meta.gear_index_offset;
    if gear_index_offset != 0.0 {
        design
            .apply_edit(Edit::SetGearIndexOffset {
                teeth: gear_index_offset,
            })
            .map_err(|error| BuildGuideError::CannotTeach(error.to_string()))?;
    }
    // Both forms reserve names and codes from the rows already saved, including
    // pavilion grooves when the first crown tier is entered.
    for piece in lesson_pieces(target, plan) {
        match piece {
            Piece::Tiers(positions) => {
                for at in positions {
                    save_flat(&mut design, &plan[at], at)?;
                }
            }
            Piece::Cheater(index) => {
                design
                    .apply_edit(Edit::SetCheaterOffset {
                        index,
                        offset_deg: plan[index].cheater_offset_deg,
                    })
                    .map_err(|error| {
                        BuildGuideError::CannotTeach(format!("{}: {error}", plan[index].own_name))
                    })?;
            }
            Piece::Concave { index, .. } => save_concave(&mut design, target, index)?,
        }
    }
    Ok(design)
}

/// Add the next flat tier, including within a group, and check its saved row.
fn save_flat(design: &mut Design, planned: &PlannedTier, at: usize) -> Result<(), BuildGuideError> {
    let recipe = &planned.recipe;
    let name = &planned.own_name;
    let (index, edit) = plan_lesson_tier(design, recipe.input())
        .map_err(|error| BuildGuideError::CannotTeach(format!("{name}: {error}")))?;
    design
        .apply_edit(edit)
        .map_err(|error| BuildGuideError::CannotTeach(format!("{name}: {error}")))?;
    let Some(parsed) = design.tiers.get(at).filter(|_| index == at) else {
        return Err(BuildGuideError::CannotTeach(format!(
            "{name}: the form did not append the tier"
        )));
    };
    let gear = f64::from(design.meta.gear_teeth_abs());
    if parsed.name != planned.recipe.name
        || MeetKind::of_tier(design, at) != Some(planned.meets.kind())
    {
        return Err(BuildGuideError::CannotTeach(format!(
            "{name}: the form changed its name or Meets choice"
        )));
    }
    let angle_same = (parsed.angle_deg - planned.angle_deg).abs() <= REBUILD_ANGLE_TOL_DEG
        && same_zero_side(parsed.angle_deg, planned.angle_deg);
    if !angle_same {
        return Err(BuildGuideError::CannotTeach(format!(
            "{name}: the form reads its angle as {}",
            parsed.angle_deg
        )));
    }
    let wanted: &[f64] = if planned.indices_text.blank {
        &[]
    } else {
        &planned.indices
    };
    let indices_same = same_indices(planned.angle_deg, &parsed.indices, wanted, gear);
    if !indices_same {
        let shown = if parsed.indices.is_empty() {
            "blank".to_owned()
        } else {
            parsed
                .indices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(BuildGuideError::CannotTeach(format!(
            "{name}: the form reads its indices as {shown}"
        )));
    }
    Ok(())
}

/// Save the printed fields on the learner's gear, then judge the resulting row
/// with the same comparison used by the step and the final rebuild goal.
fn save_concave(design: &mut Design, target: &Design, index: usize) -> Result<(), BuildGuideError> {
    let taught = taught_concave(&target.concave_tiers[index]);
    let name = &taught.name;
    if name.is_empty() {
        let codes = target.tier_codes().concave;
        let label = match codes.get(index).map(|label| label.code.as_str()) {
            Some(code) if !code.is_empty() => code.to_owned(),
            _ => format!("concave tier {}", index + 1),
        };
        return Err(BuildGuideError::CannotTeach(format!(
            "{label}: a concave tier needs a name to type into the Name field"
        )));
    }
    let fields = concave_tier_form_fields(&taught);
    let parsed = parse_concave_tier_form(&fields, design.meta.gear_teeth)
        .map_err(|error| BuildGuideError::CannotTeach(format!("{name}: {error}")))?;
    if let Some(clash) = concave_name_clash(design, None, &parsed.name) {
        return Err(BuildGuideError::CannotTeach(format!(
            "{name}: {}",
            clash.message
        )));
    }
    let at = design.concave_tiers.len();
    let edit = concave_tier_add_edit(design, parsed);
    design
        .apply_edit(edit)
        .map_err(|error| BuildGuideError::CannotTeach(format!("{name}: {error}")))?;
    let gear = f64::from(design.meta.gear_teeth_abs());
    if !design
        .concave_tiers
        .get(at)
        .is_some_and(|saved| same_concave(saved, &taught, gear, REBUILD_ANGLE_TOL_DEG))
    {
        return Err(BuildGuideError::CannotTeach(format!(
            "{name}: the form reads this as a different concave tier"
        )));
    }
    Ok(())
}

/// How far a tier of the planned lesson came out from the original's depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Deviation {
    /// The tier solved to another depth, this many percent away from the original's.
    Off(f64),
    /// The solver could not place the tier. Its solved mast is a placeholder, so no
    /// percentage is read from it.
    Unplaced,
}

/// Why a tier that came out `deviation` states its depth directly.
pub(super) const fn reason_for(deviation: Deviation) -> ExactReason {
    match deviation {
        Deviation::Off(percent) => ExactReason::Missed(percent),
        Deviation::Unplaced => ExactReason::Unplaced,
    }
}

/// The tiers of `plan` (by position) whose solved depth is off the original's, and how: a
/// tier the solver failed on is [`Deviation::Unplaced`], any other tier whose mast lies
/// outside [`VERIFY_MAST_REL_TOL`] of the original's is [`Deviation::Off`] with how many
/// percent.
pub(super) fn deviations(solved: &[SolvedTier], plan: &[PlannedTier]) -> Vec<(usize, Deviation)> {
    solved
        .iter()
        .zip(plan)
        .enumerate()
        .filter_map(|(at, (solved, planned))| {
            if matches!(solved.strategy, SolveStrategy::Failed) {
                Some((at, Deviation::Unplaced))
            } else if mast_within(solved.mast, planned.mast, VERIFY_MAST_REL_TOL) {
                None
            } else {
                let relative =
                    (solved.mast - planned.mast).abs() / planned.mast.abs().max(MAST_FLOOR);
                Some((at, Deviation::Off(relative * 100.0)))
            }
        })
        .collect()
}

/// Of the tiers that came out off the original (`off`: position in the plan and how it
/// deviated), the ones to change first: those that rest on a meet and name no facet that is
/// itself off.
///
/// A tier that names a facet which is off may only be following it. When every tier that is
/// off follows another, all of those that rest on a meet are returned.
fn first_causes(plan: &[PlannedTier], off: &[(usize, Deviation)]) -> Vec<(usize, Deviation)> {
    let follows_one_that_is_off = |planned: &PlannedTier| match &planned.meets {
        super::meets::Meets::Named(names) => names.iter().any(|name| {
            off.iter()
                .any(|&(at, _)| plan[at].recipe.name.eq_ignore_ascii_case(name))
        }),
        super::meets::Meets::Unspecified | super::meets::Meets::Exact(_) => false,
    };
    let on_meets: Vec<(usize, Deviation)> = off
        .iter()
        .copied()
        .filter(|&(at, _)| !plan[at].meets.is_exact())
        .collect();
    let causes: Vec<(usize, Deviation)> = on_meets
        .iter()
        .copied()
        .filter(|&(at, _)| !follows_one_that_is_off(&plan[at]))
        .collect();
    if causes.is_empty() { on_meets } else { causes }
}

/// States the depth of every tier that rests on a meet, from the first tier that is off
/// (`off`: position in the plan and how it deviated) to the end of the lesson: the last try
/// before every depth is stated.
fn pin_from_first_off(plan: &mut [PlannedTier], off: &[(usize, Deviation)]) {
    let Some(first) = off.iter().map(|&(at, _)| at).min() else {
        return;
    };
    for (at, planned) in plan.iter_mut().enumerate().skip(first) {
        if planned.meets.is_exact() {
            continue;
        }
        let reason = off
            .iter()
            .find(|&&(tier, _)| tier == at)
            .map_or(ExactReason::AfterMissed, |&(_, deviation)| {
                reason_for(deviation)
            });
        planned.pin(reason);
    }
}

/// The editor's sentence for why the typed lesson does not solve to a closed stone.
fn solve_reason(reason: &InvalidReason) -> String {
    match reason {
        InvalidReason::DoesNotSolve(why) => why.clone(),
        InvalidReason::NotClosed => "the facets do not enclose a closed stone".to_owned(),
        other => other.message(),
    }
}

/// Checks the lesson as the learner will type it: every flat recipe through the real tier
/// form parser, every concave tier through the real concave form parser with the texts the
/// step prints, then one solve that must close the stone at the original's depths.
///
/// A recipe the form refuses, or reads as another tier (another angle, side or index set), is
/// [`BuildGuideError::CannotTeach`] with the tier's name, and so is a concave tier the design
/// leaves unnamed (the step needs a Name); a typed design that does not solve,
/// exceeds the solver's plane limit, does not close, or solves to other depths than the
/// original's is [`BuildGuideError::DoesNotSolve`].
pub(super) fn check_typed_lesson(
    target: &Design,
    plan: &[PlannedTier],
) -> Result<(), BuildGuideError> {
    let spec = fresh_spec_for(target)?;
    let typed = rebuild(&spec, target, plan)?;
    let analysis = analyze(&typed, false)
        .map_err(|reason| BuildGuideError::DoesNotSolve(solve_reason(&reason)))?;
    let depths_match =
        analysis.solved.len() == plan.len()
            && analysis.solved.iter().zip(plan).all(|(solved, planned)| {
                mast_within(solved.mast, planned.mast, REBUILD_MAST_REL_TOL)
            });
    if !depths_match {
        return Err(BuildGuideError::DoesNotSolve(
            "the stated depths do not rebuild the original's stone".to_owned(),
        ));
    }
    Ok(())
}
