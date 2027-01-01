//! The attempts a retarget check builds for a set of moving angles: the anchored candidate, its
//! refit of the flat tiers, the girdle allowance ladder, and the floor passes.

use super::{Attempt, GirdleAllowance, Proposal};
use crate::retarget::{
    anchors::{anchored_candidate_for, anchored_candidate_split, mast_differences},
    plan::RetargetPlan,
    refit::refit_flats,
    validity::{InvalidReason, MIN_GIRDLE_FRACTION, RetargetStrategy, StoneAnalysis},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveControl};
use pleochroma_cut_core::{
    Design,
    design::RelationError,
    optics_hints::{MAX_RETARGET_ANGLE_DEG, guard_retargeted_angle_deg},
};
use std::collections::BTreeMap;

/// The refitted attempt built on `base`, if any flat needed refitting. `live` is the live
/// design the retarget starts from. A flat the raw angle shift swallowed is still repaired
/// after a failed projection: geometry analysis seeds the repair, and the repaired proposal
/// must pass projection and the full validity gate.
pub(super) fn refit_attempt(
    live: &Design,
    original: &StoneAnalysis,
    base: &Attempt,
    moves: &[(usize, f64)],
    should_stop: &dyn Fn() -> bool,
) -> Option<Attempt> {
    let raw_analysis;
    let candidate = if let Ok(candidate) = &base.analysis {
        candidate
    } else {
        raw_analysis = super::super::validity::analyze_controlled(
            &base.design,
            false,
            &SolveControl::with_stop(should_stop),
        )
        .ok()?;
        &raw_analysis
    };
    let mut refits = refit_flats(&base.design, candidate, original, should_stop);
    if !refits.is_empty() {
        let depths = super::movable_depths(live, original, &base.requested);
        refits.retain(|refit| depths.contains(&refit.tier_index));
    }
    if refits.is_empty() || should_stop() {
        return None;
    }
    let mut design = base.design.clone();
    for refit in &refits {
        design.tiers[refit.tier_index].constraint = MeetConstraint::ScaleReference(refit.new_mast);
    }
    // A refit can return a split flat to its original depth. Report only
    // stored changes, including when projection refuses this seed.
    let anchors = mast_differences(live, &design);
    let mut attempt = Attempt::new(
        live,
        original,
        Proposal {
            design,
            anchors,
            strategy: RetargetStrategy::AnchoredRefit,
            // The refit is judged by the retarget's request, not by the projected state it
            // is built on.
            requested: base.requested.clone(),
        },
        moves,
        should_stop,
    )?;
    // A flat can move for another reason (a split girdle or a meet repair).
    // Only credit the refit if a refitted pin still differs from both its live
    // value and the plain attempt after the second projection.
    let refit_survived = attempt.anchors.iter().any(|change| {
        let index = change.tier_index;
        refits.iter().any(|fit| fit.tier_index == index)
            && super::scale_reference_mast(&base.design, index)
                .is_some_and(|mast| mast.to_bits() != change.new_mast.to_bits())
    });
    if !refit_survived {
        attempt.strategy = base.strategy;
    }
    Some(attempt)
}

/// The best candidate for `moves` (`(tier_index, new_angle)` of every tier that moves on its
/// own): every moving pinned tier turns about its girdle corners, the tiers that follow a
/// relation follow it, and the table and culet heights of the flats not cut to a meet point
/// are refitted when that gives a valid stone; a flat cut to a meet point is put back on it.
///
/// Moves that change no angle give the design itself, untouched ([`Attempt::unchanged`]).
///
/// With a `girdle` allowance, a plain result with at least one girdle reason a thicker band
/// can cure climbs the ladder, also when it has other reasons; a result without one never
/// does. The reason may sit among the reasons of the plain attempt or of the refit that
/// replaced it. The band is thickened in steps (see [`GirdleAllowance`]) and the first step
/// that gives a valid stone wins. Without a girdle failure the result is exactly the
/// allowance-free one.
///
/// `Ok(None)` when `should_stop` turned `true` before it finished.
///
/// # Errors
///
/// The relation engine's error when the relations cannot be satisfied after the move.
pub(in crate::retarget) fn best_attempt(
    live: &Design,
    moves: &[(usize, f64)],
    original: &StoneAnalysis,
    girdle: Option<GirdleAllowance>,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<Attempt>, RelationError> {
    // Moves that give every tier the angle it has ask for the design itself (the Shift into a
    // material with a smaller critical angle): nothing is re-anchored, projected or refitted,
    // so not one bit of the design changes.
    if moves.iter().all(|&(index, angle)| {
        live.tiers
            .get(index)
            .is_some_and(|tier| tier.angle_deg.to_bits() == angle.to_bits())
    }) {
        let updates = crate::session::checked_relations(live)?;
        let mut unchanged = Attempt::unchanged(live, original);
        // No projection runs the usual delivered-relation gate on this path. A
        // stale follower also has to disqualify the attempt passed to a search.
        if updates
            .iter()
            .any(|&(index, angle)| live.tiers[index].angle_deg.to_bits() != angle.to_bits())
            && let Err(error) = crate::session::check_delivered_relations(live)
        {
            unchanged.reasons.push(InvalidReason::RelationFails(
                crate::edit_error_text::materialize_error_text(live, &error),
            ));
        }
        return Ok(Some(unchanged));
    }
    let Some(plain) = attempt_at(live, moves, original, None, should_stop)? else {
        return Ok(None);
    };
    let Some(allowance) = girdle else {
        return Ok(Some(plain.attempt));
    };
    if plain.attempt.reasons.is_empty()
        || !ladder_applies(&plain.attempt.reasons, &plain.also_refused_for, allowance)
    {
        return Ok(Some(plain.attempt));
    }
    let Some((low, high)) = original.girdle_band else {
        return Ok(Some(plain.attempt));
    };
    let band = high - low;
    if !band.is_finite() || band <= 0.0 {
        return Ok(Some(plain.attempt));
    }
    for fraction in allowance.rungs() {
        if should_stop() {
            return Ok(None);
        }
        let Some(mut rung) = attempt_at(live, moves, original, Some(fraction * band), should_stop)?
        else {
            return Ok(None);
        };
        if rung.attempt.reasons.is_empty() {
            rung.attempt.girdle_step = Some(fraction);
            return Ok(Some(rung.attempt));
        }
    }
    Ok(Some(plain.attempt))
}

/// How many times [`shift_attempt`] asks again for a stone that holds the pavilion floor.
///
/// Each pass closes about half of what the check turned back, so eight passes leave a few
/// thousandths of a degree at most on the library's designs. A pass costs only where a facet
/// is still short.
pub(super) const FLOOR_PASSES: usize = 8;

/// How far over its floor [`shift_attempt`] asks a facet that ended under it, in degrees, on top
/// of the shortfall: a millionth of a degree, so the next stone does not land a hair short.
const FLOOR_ASK_SLACK_DEG: f64 = 1e-6;

/// The checked stone's shortfalls in degrees, including any already present in the
/// plan. Only source-windowing, flat and steep pavilion tiers have no Shift floor.
pub(in crate::retarget) fn floor_shortfalls(
    plan: &RetargetPlan,
    checked: &Design,
) -> Vec<(usize, f64)> {
    plan.shortfalls(Some(checked)).collect()
}

/// Raises `slot` by `shortfall` plus [`FLOOR_ASK_SLACK_DEG`], never past
/// [`MAX_RETARGET_ANGLE_DEG`], keeping the sign of its angle.
fn raise_angle(slot: &mut f64, shortfall: f64) {
    let magnitude = (slot.abs() + shortfall + FLOOR_ASK_SLACK_DEG).min(MAX_RETARGET_ANGLE_DEG);
    *slot = if slot.is_sign_negative() {
        -magnitude
    } else {
        magnitude
    };
}

/// Follow a chain to the independently moving tiers. A shared driver needs just
/// one adjustment even if several of its followers are short.
fn driver_slots(
    live: &Design,
    moves: &[(usize, f64)],
    index: usize,
    shortfall: f64,
    slots: &mut BTreeMap<usize, f64>,
) {
    let mut pending = vec![index];
    let mut seen = vec![index];
    while let Some(current) = pending.pop() {
        for driver in live.relation_drivers(current) {
            if let Some(slot) = moves.iter().position(|(moving, _)| *moving == driver) {
                let step = slots.entry(slot).or_default();
                *step = step.max(shortfall);
            } else if !seen.contains(&driver) {
                seen.push(driver);
                pending.push(driver);
            }
        }
    }
}

/// Estimate the effect of a request change at the *delivered* driver angles. Rank
/// only evaluable trials by the worst deficit and then the sum across all floors.
/// The estimate chooses the next request. Only the next projected stone counts.
fn trial_deficit(
    plan: &RetargetPlan,
    checked: &Design,
    previous: &[(usize, f64)],
    moves: &[(usize, f64)],
) -> (f64, f64) {
    let mut trial = checked.clone();
    for (&(index, before), &(_, after)) in previous.iter().zip(moves) {
        if before != after {
            let Some(tier) = trial.tiers.get_mut(index) else {
                return (f64::INFINITY, f64::INFINITY);
            };
            let old = tier.angle_deg;
            tier.angle_deg = guard_retargeted_angle_deg(old, old + (after - before)).0;
        }
    }
    let Ok(updates) = crate::session::checked_relations(&trial) else {
        return (f64::INFINITY, f64::INFINITY);
    };
    for (index, angle) in updates {
        trial.tiers[index].angle_deg = angle;
    }
    plan.shortfalls(Some(&trial))
        .fold((0.0, 0.0), |(worst, total), (_, short)| {
            (worst.max(short), total + short)
        })
}

/// A follower can flatten when its driver steepens. Try both directions, and
/// compensating for the projection's measured deviation from the planned driver
/// angle. The latter can also handle steep slopes or a very narrow safe interval.
fn adjust_drivers(
    plan: &RetargetPlan,
    checked: &Design,
    previous: &[(usize, f64)],
    moves: &mut [(usize, f64)],
    slots: &BTreeMap<usize, f64>,
) {
    if slots.is_empty() {
        return;
    }
    let rank = |trial: &[(usize, f64)]| trial_deficit(plan, checked, previous, trial);
    let mut best = rank(moves);
    let mut together = moves.to_vec();
    for (&slot, &shortfall) in slots {
        let (index, requested) = previous[slot];
        let Some(row) = plan.rows.iter().find(|row| row.tier_index == index) else {
            continue;
        };
        if row.block == Block::Crown && row.new_angle == row.old_angle {
            continue;
        }
        let guard = |value| guard_retargeted_angle_deg(row.old_angle, value).0;
        let step = shortfall + FLOOR_ASK_SLACK_DEG;
        let Some(driver) = checked.tiers.get(index) else {
            continue;
        };
        let correction = row.new_angle - driver.angle_deg;
        together[slot].1 = guard(requested + correction);
        let mut chosen = moves[slot].1;
        for delta in [step, -step, correction] {
            moves[slot].1 = guard(requested + delta);
            let deficit = rank(moves);
            if deficit < best {
                best = deficit;
                chosen = moves[slot].1;
            }
        }
        moves[slot].1 = chosen;
    }
    if rank(&together) < best {
        moves.copy_from_slice(&together);
    }
}

/// The check's stone for `plan`: [`best_attempt`] for its moving angles, and for a plan that holds
/// the pavilion floor, asked again while the checked stone leaves a facet under it.
///
/// Putting the stone back on its meets can turn a pavilion facet back a little from the angle the
/// plan gives it, so a facet planned on its floor would end under it and read Marginal. While it
/// does, the facet is asked for that much more (and [`FLOOR_ASK_SLACK_DEG`]), at most
/// [`FLOOR_PASSES`] times; a facet that follows a relation asks through the moving tiers its
/// relation reads. A pass is repeated only while the ask changes and a short facet answers it:
/// the asking stops as soon as the next ask would be the same, bit for bit (clamped at
/// [`MAX_RETARGET_ANGLE_DEG`]), or when every short facet's checked angle is bit-equal to the
/// previous stone's. A retry that the gate refuses, or whose relations cannot be satisfied,
/// ends the asking. Of the valid stones the one whose facets are least under the floor stands
/// (the first of equals). A first stone that is not valid is returned as it is: asking for more
/// cannot repair it. An unresolved plan or a residual shortfall after those passes
/// keeps the attempted stone for inspection and blocks Apply and use as a valid Shift.
///
/// # Errors
///
/// As [`best_attempt`], for the first attempt.
pub(in crate::retarget) fn shift_attempt(
    live: &Design,
    plan: &RetargetPlan,
    original: &StoneAnalysis,
    girdle: Option<GirdleAllowance>,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<Attempt>, RelationError> {
    let moves = plan.moving_angles();
    let Some(mut current) = best_attempt(live, &moves, original, girdle, should_stop)? else {
        return Ok(None);
    };
    if let Some(error) = &plan.floor_error {
        current.reasons.push(InvalidReason::Optics(error.clone()));
    } else if current.reasons.is_empty() {
        let mut retry =
            |moves: &[(usize, f64)]| best_attempt(live, moves, original, girdle, should_stop);
        let Some(best) = ask_for_floor(live, plan, current, moves, &mut retry) else {
            return Ok(None);
        };
        current = best;
    }
    if let Some(error) = plan.checked_floor_issue(live, &current.design) {
        current.reasons.push(InvalidReason::Optics(error));
    }
    Ok(Some(current))
}

/// Asks for a stone with another set of moves: `Ok(None)` when a stop interrupted the attempt.
type Retry<'a> = &'a mut dyn FnMut(&[(usize, f64)]) -> Result<Option<Attempt>, RelationError>;

/// `true` when `a` and `b` ask every tier for the same angle, bit for bit.
fn same_ask(a: &[(usize, f64)], b: &[(usize, f64)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(&(index_a, angle_a), &(index_b, angle_b))| {
                index_a == index_b && angle_a.to_bits() == angle_b.to_bits()
            })
}

/// The floor passes of [`shift_attempt`]: asks `retry` for another stone while `current` leaves
/// a pavilion facet under its floor, and keeps the valid stone whose worst shortfall is least.
///
/// A pass is asked only while the next ask differs, bit for bit, from the ask just tried; a
/// pass whose valid stone gives every short facet the angle it had ends the asking after the
/// better stone is kept. Ties keep the earlier stone.
///
/// `None` comes back when a stop interrupted the attempt.
pub(super) fn ask_for_floor(
    live: &Design,
    plan: &RetargetPlan,
    first: Attempt,
    mut moves: Vec<(usize, f64)>,
    retry: Retry<'_>,
) -> Option<Attempt> {
    let mut current = first;
    // The re-ask does not always get closer (one library row ended further under its floor after
    // eight passes than after four), so the valid stone with the smallest largest shortfall is
    // kept, not the last one asked for.
    let mut kept: Option<(f64, Attempt)> = None;
    for _ in 0..FLOOR_PASSES {
        let short = floor_shortfalls(plan, &current.design);
        if short.is_empty() {
            return Some(current);
        }
        let worst = short
            .iter()
            .map(|&(_, shortfall)| shortfall)
            .fold(0.0, f64::max);
        if !worst.is_finite() {
            break;
        }
        let previous_moves = moves.clone();
        let mut slots = BTreeMap::new();
        for &(index, shortfall) in &short {
            let direct = moves.iter().position(|(moving, _)| *moving == index);
            if let Some(slot) = direct {
                raise_angle(&mut moves[slot].1, shortfall);
            } else {
                driver_slots(live, &moves, index, shortfall, &mut slots);
            }
        }
        adjust_drivers(plan, &current.design, &previous_moves, &mut moves, &slots);
        if same_ask(&moves, &previous_moves) {
            break;
        }
        let next = match retry(&moves) {
            Ok(None) => return None,
            Ok(Some(next)) if next.reasons.is_empty() => next,
            Ok(Some(_)) | Err(_) => break,
        };
        let answered = short.iter().any(|&(index, _)| {
            let previous = current
                .design
                .tiers
                .get(index)
                .map(|tier| tier.angle_deg.to_bits());
            let asked = next
                .design
                .tiers
                .get(index)
                .map(|tier| tier.angle_deg.to_bits());
            previous != asked
        });
        let previous = std::mem::replace(&mut current, next);
        if kept.as_ref().is_none_or(|(least, _)| worst < *least) {
            kept = Some((worst, previous));
        }
        if !answered {
            break;
        }
    }
    let final_shortfall = floor_shortfalls(plan, &current.design)
        .iter()
        .map(|&(_, shortfall)| shortfall)
        .fold(0.0, f64::max);
    Some(match kept {
        Some((closest, stone)) if closest <= final_shortfall => stone,
        _ => current,
    })
}

/// `true` for the reasons a thicker girdle can cure with `allowance`.
///
/// The corner and gone cases always qualify. The overall `GirdleTooThin` qualifies only when
/// the largest thickening can lift it back over `MIN_GIRDLE_FRACTION` of what it was: the
/// translation adds at most `max_fraction` of the original band, so a band that lost more than
/// that can never pass and the ladder's solve, mesh and refit attempts would be wasted.
pub(super) fn thickening_can_cure(reason: &InvalidReason, allowance: GirdleAllowance) -> bool {
    match reason {
        InvalidReason::GirdleTooThin {
            was_percent,
            now_percent,
        } => {
            allowance
                .max_fraction
                .max(0.0)
                .mul_add(*was_percent, *now_percent)
                >= MIN_GIRDLE_FRACTION * was_percent
        }
        InvalidReason::GirdleThinAtCorners { .. } | InvalidReason::GirdleGone => true,
        _ => false,
    }
}

/// One rung of [`best_attempt`]: the attempt kept for a set of moves, with the gate's reasons
/// against the attempt it replaced (empty when none was replaced).
pub(super) struct Rung {
    /// The attempt kept for this rung.
    pub(super) attempt: Attempt,
    /// The reasons the gate gave against the attempt that was dropped for `attempt`.
    pub(super) also_refused_for: Vec<InvalidReason>,
}

/// The attempt kept when `plain` and `refit` were both built for the same moves.
///
/// A valid attempt wins: the refit when it is valid, else the plain one. When both are refused,
/// the one that has an analysis is kept (it describes a stone); when both or neither have one,
/// the refit is kept. `also_refused_for` holds the reasons of the attempt dropped.
pub(super) fn choose(plain: Attempt, refit: Attempt) -> Rung {
    if refit.reasons.is_empty() {
        return Rung {
            attempt: refit,
            also_refused_for: plain.reasons,
        };
    }
    if plain.reasons.is_empty() {
        return Rung {
            also_refused_for: refit.reasons,
            attempt: plain,
        };
    }
    if plain.analysis.is_ok() && refit.analysis.is_err() {
        Rung {
            also_refused_for: refit.reasons,
            attempt: plain,
        }
    } else {
        Rung {
            also_refused_for: plain.reasons,
            attempt: refit,
        }
    }
}

/// `true` when a thicker girdle can cure with `allowance` a reason in `reasons` or in `also`
/// (the reasons of the refused attempt the rung dropped).
pub(super) fn ladder_applies(
    reasons: &[InvalidReason],
    also: &[InvalidReason],
    allowance: GirdleAllowance,
) -> bool {
    reasons
        .iter()
        .chain(also)
        .any(|reason| thickening_can_cure(reason, allowance))
}

/// One rung of [`best_attempt`]: the anchored, refitted candidate, with the girdle band
/// thickened by `thicken` (design units) when given.
pub(super) fn attempt_at(
    live: &Design,
    moves: &[(usize, f64)],
    original: &StoneAnalysis,
    thicken: Option<f64>,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<Rung>, RelationError> {
    let (hinge_design, hinge_anchors) = match thicken {
        None => anchored_candidate_for(live, moves, original)?,
        Some(delta) => {
            let split = original.split_at_girdle(delta);
            anchored_candidate_split(live, moves, &split, 0.5 * delta)?
        }
    };
    let base_strategy = if hinge_anchors.is_empty() {
        RetargetStrategy::AnglesOnly
    } else {
        RetargetStrategy::Anchored
    };
    // A refit can be absent or cancelled. Remember any stop even if the caller's
    // flag drops before we decide whether to fall back to the plain attempt.
    let latch = super::stop::LatchedStop::new(should_stop);
    let should_stop: &dyn Fn() -> bool = &|| latch.stopped();
    let Some(plain) = Attempt::new(
        live,
        original,
        Proposal {
            design: hinge_design.clone(),
            anchors: hinge_anchors,
            strategy: base_strategy,
            requested: hinge_design,
        },
        moves,
        should_stop,
    ) else {
        return Ok(None);
    };
    if should_stop() {
        return Ok(None);
    }
    let rung = if original.flats.is_empty() {
        Rung {
            attempt: plain,
            also_refused_for: Vec::new(),
        }
    } else {
        // The refit is the intended result; [`choose`] decides between it and the plain one.
        match refit_attempt(live, original, &plain, moves, should_stop) {
            Some(refitted) => choose(plain, refitted),
            None => Rung {
                attempt: plain,
                also_refused_for: Vec::new(),
            },
        }
    };
    if should_stop() {
        return Ok(None);
    }
    Ok(Some(rung))
}
