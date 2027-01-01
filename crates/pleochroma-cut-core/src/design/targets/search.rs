//! The search behind [`super::TierTarget`] resolution: the turns the targets of a design take
//! ([`settle_turns`]), the depth fixed point ([`depth_tier_mast`]) and the bracket search for
//! the other kinds ([`bisect_tier_mast`]). See the parent module's docs for how they fit.
//!
//! Every trial solve here carries the caller's cancellation (see [`solve_cancellable`]): a
//! cancel stops a trial in the middle of its solve, not only between two trials.

use super::{TargetResolveError, TierTarget};
use crate::{
    design::{AlignedMasts, Design, DesignSolveError},
    yield_metrics::mm_per_unit,
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::{
            Block, MeetConstraint, SolveControl, SolveError, SolvedTier, classify_blocks,
        },
        stone_metrics::{
            SolidMesh, SolidMetrics, SolidStatus, StoneProportions, build_solid_mesh_and_measure,
        },
    },
    render_setup::{anchor_width, anchor_width_of},
};
use std::cell::Cell;

/// Which measured figure [`bisect_tier_mast`]'s generic bracket search chases: a mast-unit
/// length of a solved-and-measured candidate, converted to mm by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Figure {
    /// The girdle's thinnest thickness at its girdle line, or the band without a line (see the
    /// module docs, "The girdle thickness a target aims at").
    GirdleThickness,
    /// The table facet's own width.
    TableWidth,
}

/// The solved stone of one trial: the plane arrangement of `design` solved as `solved`, the
/// closed solid it bounds and that solid's measures. Built once per trial and read by every
/// figure.
struct TrialStone<'a> {
    design: &'a Design,
    solved: &'a [SolvedTier],
    planes: &'a [(DVec3, f64)],
    mesh: &'a SolidMesh,
    metrics: &'a SolidMetrics,
    proportions: &'a StoneProportions,
}

/// `figure` of `stone`, in design units.
fn figure_mast(figure: Figure, stone: &TrialStone<'_>) -> Option<f64> {
    match figure {
        Figure::GirdleThickness => stone
            .design
            .girdle_level_in(stone.solved, stone.planes, stone.mesh, stone.metrics)
            .map_or(stone.proportions.girdle_thickness, |level| {
                Some(level.thickness.0.max(0.0))
            }),
        Figure::TableWidth => stone
            .proportions
            .table_percent
            .map(|pct| pct / 100.0 * stone.metrics.width_axis),
    }
}

/// `Err(Cancelled)` when `control` asks to stop.
fn check_cancelled(control: &SolveControl<'_>) -> Result<(), TargetResolveError> {
    if control.is_cancelled() {
        Err(TargetResolveError::Cancelled)
    } else {
        Ok(())
    }
}

/// `design` solved with the cancellation of `control` and nothing else: a trial reports no
/// progress, and a cancel stops it at the solver's own cancel points, in the middle of the
/// solve. A cancelled solve is [`SolveError::Cancelled`].
fn solve_cancellable(
    design: &Design,
    control: &SolveControl<'_>,
) -> Result<Vec<SolvedTier>, DesignSolveError> {
    let stop = || control.is_cancelled();
    design.solve_with(&SolveControl::with_stop(&stop))
}

/// Solves `design` with tier `tier_index` pinned to `mast`, and returns
/// `figure` converted to millimeters via `girdle_mm`/the resulting
/// caliper width -- `Ok(None)` for anything that stops this from being measurable
/// (solve failure, non-closed solid, non-positive width).
///
/// # Errors
///
/// [`TargetResolveError::Cancelled`] when `control` is cancelled before the trial starts or
/// while its solve runs.
fn measured_value_mm(
    design: &Design,
    tier_index: usize,
    mast: f64,
    girdle_mm: f64,
    figure: Figure,
    control: &SolveControl<'_>,
) -> Result<Option<f64>, TargetResolveError> {
    check_cancelled(control)?;
    let mut trial = design.clone();
    trial.tiers[tier_index].constraint = MeetConstraint::ScaleReference(mast);
    let solved = match solve_cancellable(&trial, control) {
        Ok(solved) => solved,
        Err(DesignSolveError::Solve(SolveError::Cancelled)) => {
            return Err(TargetResolveError::Cancelled);
        }
        Err(_) => return Ok(None),
    };
    let Some(masts) = AlignedMasts::new(&trial, &solved) else {
        return Ok(None);
    };
    let planes = trial.planes_from_aligned(&masts);
    let (SolidStatus::Closed(mesh), Some(metrics)) = build_solid_mesh_and_measure(&planes) else {
        return Ok(None);
    };
    if metrics.width_axis <= 1e-9 {
        return Ok(None);
    }
    let proportions = StoneProportions::from_solid(&metrics, &mesh, &planes);
    let stone = TrialStone {
        design: &trial,
        solved: &solved,
        planes: &planes,
        mesh: &mesh,
        metrics: &metrics,
        proportions: &proportions,
    };
    let Some(value_mast) = figure_mast(figure, &stone) else {
        return Ok(None);
    };
    Ok(anchor_width_of(&metrics)
        .and_then(|width| mm_per_unit(girdle_mm, width))
        .map(|scale| value_mast * scale))
}

/// Rounds of turns before targets that are still due count as having no common answer
/// ([`TargetResolveError::Unsettled`]). Enough for targets whose error shrinks by a
/// quarter or more per round.
const MAX_ROUNDS: usize = 32;

/// Passes of the depth fixed point in one turn ([`depth_tier_mast`]). It bounds the work of a
/// turn, not the answer: a guess that still moves keeps its target due and the next turn goes
/// on from it.
const DEPTH_PASSES: usize = 8;

/// A revisit that has to move its tier stops at this fraction of the target's tolerance.
/// A target is due only while it is outside the full tolerance, so what one turn leaves
/// of its own error cannot by itself push another target out of its tolerance again.
const REVISIT_AIM: f64 = 1.0 / 16.0;

/// Where a bracket search for one target starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Start {
    /// The tier's seed, possibly far from the answer: the search expands by doubling and
    /// stops at the target's tolerance.
    Seed,
    /// The mast an earlier turn found, after another target moved its own tier: the answer
    /// is near. The first step is sized from the measured slope ([`revisit_reach`]) and the
    /// search stops at [`REVISIT_AIM`] of the tolerance.
    Revisit,
}

/// One authored target and where its resolution stands.
#[derive(Debug, Clone, Copy)]
pub(super) struct PendingTarget {
    pub(super) tier_index: usize,
    pub(super) target: TierTarget,
    /// The mast the tier holds now: its seed before the first turn.
    pub(super) mast: f64,
    pub(super) start: Start,
    /// Whether the target has to take a turn: at the start, and again after another
    /// target's turn moved its own tier.
    pub(super) due: bool,
}

/// The mast a target tier holds before its target's first turn: `constraint`'s own scale
/// mast when it has a usable one, else `0.0` under a depth target and `1.0` under a
/// bracketed one.
///
/// A bracketed tier needs a mast away from zero: a girdle or table facet at mast `0.0`
/// sits on the stone's axis and the stone does not measure as a closed solid. A depth
/// tier may start at `0.0`: its fixed point starts from the width the stone measures.
pub(super) const fn target_seed_mast(constraint: &MeetConstraint, target: TierTarget) -> f64 {
    let authored = match constraint {
        MeetConstraint::ScaleReference(mast) if mast.is_finite() => mast.abs(),
        _ => 0.0,
    };
    match target {
        TierTarget::DepthMm(_) | TierTarget::CenterPoint => authored,
        TierTarget::GirdleThicknessMm(_)
        | TierTarget::TableWidthMm(_)
        | TierTarget::GirdleThicknessRatio(_)
        | TierTarget::TableWidthRatio(_) => {
            if authored > 1e-9 {
                authored
            } else {
                1.0
            }
        }
    }
}

/// Whether a mast stayed where it was, to rounding: within `1e-9`, relative above a mast
/// of one. `false` for a mast that is not a number.
const fn mast_settled(before: f64, after: f64) -> bool {
    (after - before).abs() <= 1e-9 * after.abs().max(1.0)
}

/// The first expansion ratio of a [`Start::Revisit`] search: twice the step the measured
/// slope asks for, so that the answer sits in the middle of the first bracket when the
/// figure is locally linear, and the first bisection lands on it.
///
/// `nudge_rise` is the figure's change over `epsilon` of mast at `anchor`, `anchor_diff`
/// the figure's distance from the target there. Never below `1.002`, twice the nudge
/// itself, and never above `2.0`, the ratio of a [`Start::Seed`] search, which is also
/// the answer for a flat slope.
const fn revisit_reach(anchor: f64, epsilon: f64, anchor_diff: f64, nudge_rise: f64) -> f64 {
    let step = (anchor_diff / nudge_rise * epsilon).abs();
    let ratio = 1.0 + (step + step) / anchor;
    if ratio.is_finite() {
        ratio.clamp(1.002, 2.0)
    } else {
        2.0
    }
}

/// One turn of a [`TierTarget::DepthMm`] target: the fixed point
/// `mast = depth_mm / mm_per_unit(anchor_width)`, where `anchor_width` is the caliper width `design`
/// measures with tier `tier_index` at the current guess. Starts from `start_mast`, the
/// mast the tier holds in `design`.
///
/// Returns the last guess and whether it stopped moving within `passes` ([`DEPTH_PASSES`] in
/// a resolution). A guess that still moves is not an answer: the caller keeps the target due.
pub(in crate::design) fn depth_tier_mast(
    design: &Design,
    tier_index: usize,
    girdle_mm: f64,
    target_mm: f64,
    start_mast: f64,
    passes: usize,
    control: &SolveControl<'_>,
) -> Result<(f64, bool), TargetResolveError> {
    let cannot_measure = || TargetResolveError::CannotMeasure { tier_index };
    let mut trial = design.clone();
    let mut mast = start_mast;
    for _ in 0..passes {
        check_cancelled(control)?;
        let solved = solve_cancellable(&trial, control)?;
        let masts = AlignedMasts::new(&trial, &solved).ok_or_else(cannot_measure)?;
        let width = anchor_width(&trial.planes_from_aligned(&masts))
            .filter(|width| *width > 1e-9)
            .ok_or_else(cannot_measure)?;
        let scale = mm_per_unit(girdle_mm, width).ok_or_else(cannot_measure)?;
        let next_mast = target_mm / scale;
        let converged = mast_settled(mast, next_mast);
        mast = next_mast;
        if converged {
            return Ok((mast, true));
        }
        trial.tiers[tier_index].constraint = MeetConstraint::ScaleReference(mast);
    }
    Ok((mast, false))
}

/// One turn of `turn`'s target on `design`, where every other target tier holds its
/// current mast: the tier's new mast, and whether the target now holds. A bracket search
/// always ends at an answer or an error; a depth fixed point may still be moving.
///
/// A design that does not solve as it stands (a missing anchor elsewhere, the plane cap)
/// fails every trial of a bracket search, which can only say that it found no bracket. Its
/// failure is then reported as the solve's own error, as a depth turn reports it.
fn take_turn(
    design: &Design,
    turn: PendingTarget,
    girdle_mm: f64,
    control: &SolveControl<'_>,
) -> Result<(f64, bool), TargetResolveError> {
    let (figure, target_mm) = match turn.target {
        TierTarget::DepthMm(target_mm) => {
            return depth_tier_mast(
                design,
                turn.tier_index,
                girdle_mm,
                target_mm,
                turn.mast,
                DEPTH_PASSES,
                control,
            );
        }
        TierTarget::GirdleThicknessMm(target_mm) => (Figure::GirdleThickness, target_mm),
        TierTarget::TableWidthMm(target_mm) => (Figure::TableWidth, target_mm),
        // A share `r` of the width is the millimeter target `r * girdle_mm` for any `girdle_mm`
        // (see the module docs, "Shares of the width").
        TierTarget::GirdleThicknessRatio(ratio) => (Figure::GirdleThickness, ratio * girdle_mm),
        TierTarget::TableWidthRatio(ratio) => (Figure::TableWidth, ratio * girdle_mm),
        // A center point is resolved before the turns and is never pending; were one handed
        // in, it has nothing to search and holds where it is.
        TierTarget::CenterPoint => return Ok((turn.mast, true)),
    };
    let mast =
        bisect_tier_mast(design, turn, figure, target_mm, girdle_mm, control).map_err(|error| {
            if error == TargetResolveError::Cancelled {
                return error;
            }
            solve_cancellable(design, control)
                .err()
                .map_or(error, TargetResolveError::from)
        })?;
    Ok((mast, true))
}

/// A nudge that moves the figure by no more than this share of the stone size counts as
/// flat ([`bisect_tier_mast`]): the tier does not reach what is measured.
const FLAT_SHARE: f64 = 1e-10;

/// `value` or `kept`, whichever lies nearer `target`; `value` when nothing is kept yet.
fn nearer(kept: Option<f64>, value: f64, target: f64) -> f64 {
    kept.filter(|kept_value| (kept_value - target).abs() <= (value - target).abs())
        .unwrap_or(value)
}

/// `value` with at most two decimals and no trailing zeros: `3`, `1.4`, `0.21`.
fn short_number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The error of a target whose expansion found no sign flip ([`bisect_tier_mast`]).
///
/// A girdle thickness on a crown or pavilion tier above `closest`, the measured figure nearest
/// `target_mm` (both in millimeters through `girdle_mm`), is
/// [`TargetResolveError::GirdleOutOfReach`], its figures written as the target was typed: a
/// share of the width in percent, a length in millimeters. Anything else, and a search that
/// measured nothing, is [`TargetResolveError::CannotBracket`]: a figure on the near side of
/// the trials may still lie in a narrow stretch of masts the expansion stepped over.
fn out_of_reach(
    design: &Design,
    turn: PendingTarget,
    figure: Figure,
    closest: Option<f64>,
    target_mm: f64,
    girdle_mm: f64,
) -> TargetResolveError {
    let tier_index = turn.tier_index;
    let on_crown_or_pavilion = classify_blocks(&design.meet_tier_inputs())
        .get(tier_index)
        .is_some_and(|block| block != &Block::Girdle);
    let Some(closest) = closest.filter(|thickest| {
        figure == Figure::GirdleThickness && on_crown_or_pavilion && target_mm > *thickest
    }) else {
        return TargetResolveError::CannotBracket { tier_index };
    };
    let share = !turn.target.is_millimeters();
    let written = |mm: f64| {
        if share {
            format!("{}%", short_number(mm / girdle_mm * 100.0))
        } else {
            format!("{} mm", short_number(mm))
        }
    };
    TargetResolveError::GirdleOutOfReach {
        tier_index,
        wanted: written(target_mm),
        closest: written(closest),
    }
}

/// One trial of [`bisect_tier_mast`]: the figure in millimeters with the tier at a mast,
/// `None` when the trial does not measure.
type Measure<'a> = dyn Fn(f64) -> Result<Option<f64>, TargetResolveError> + 'a;

/// An anchor point known to measure, with its figure: `seed` itself, else walked toward zero
/// from it by halving (a table seeded above the crown's apex, say). `None` when sixteen
/// halvings still do not measure.
fn measured_anchor(
    measure: &Measure<'_>,
    seed: f64,
) -> Result<Option<(f64, f64)>, TargetResolveError> {
    let mut anchor = seed;
    let mut anchor_val = measure(anchor)?;
    let mut shrink_tries = 0;
    while anchor_val.is_none() && shrink_tries < 16 {
        anchor *= 0.5;
        anchor_val = measure(anchor)?;
        shrink_tries += 1;
    }
    Ok(anchor_val.map(|value| (anchor, value)))
}

/// Which way [`bisect_tier_mast`]'s expansion moves the mast, and the nudge that told it.
struct Nudge {
    /// Whether the expansion grows the mast.
    grow_mast: bool,
    /// The nudge's own step of mast.
    epsilon: f64,
    /// The figure at `anchor + epsilon`, `None` when it did not measure.
    nudged: Option<f64>,
}

/// The direction of the expansion from `anchor`, whose figure `anchor_val` is `anchor_diff`
/// from the target: see "Direction is measured, never assumed" on [`bisect_tier_mast`].
///
/// A small (0.1%) nudge measures whether the figure grows as the mast grows, small enough
/// not to overshoot a narrow measurable window itself. A nudge that does not measure tries
/// the opposite tiny nudge before giving up and defaulting to growing the mast. A flat
/// nudge ([`FLAT_SHARE`] of `girdle_mm`) moves the tier in.
fn expansion_direction(
    measure: &Measure<'_>,
    anchor: f64,
    anchor_val: f64,
    anchor_diff: f64,
    girdle_mm: f64,
) -> Result<Nudge, TargetResolveError> {
    let epsilon = (anchor * 1e-3).max(1e-9);
    let nudged = measure(anchor + epsilon)?;
    let increases = match nudged {
        Some(v) => v > anchor_val,
        None => measure((anchor - epsilon).max(1e-9))?.is_none_or(|v| v < anchor_val),
    };
    // The figure has to grow (`anchor_diff < 0.0`) or shrink (`anchor_diff > 0.0`); with
    // whether it grows as the mast grows, that is the way to move the mast. A flat nudge
    // says the tier does not reach the figure: only moving it in can.
    let flat = nudged
        .is_some_and(|value| (value - anchor_val).abs() <= FLAT_SHARE * girdle_mm.abs().max(1e-6));
    Ok(Nudge {
        grow_mast: !flat && increases == (anchor_diff < 0.0),
        epsilon,
        nudged,
    })
}

/// Brackets tier `tier_index`'s own mast around `seed_mast`: the tier's seed on its first
/// turn ([`target_seed_mast`], never `0.0`: a girdle or table facet at mast `0.0` sits on the
/// stone's axis and does not measure as a closed solid, so no target could be bracketed
/// from there), and on a later turn the mast the last one found (`start`, see [`Start`]).
///
/// # Direction is measured, never assumed
///
/// A bigger mast does not always mean a bigger measured figure: on the standard round
/// brilliant, girdle thickness and table width both shrink as their own tier's mast
/// grows. The expansion direction therefore comes from a small nudge off `seed_mast`
/// (does the figure increase with mast?), combined with which side of `target_mm` the
/// seed's own figure sits on.
///
/// A nudge that leaves the figure where it was ([`FLAT_SHARE`]) means the tier does not
/// reach what is measured: a crown facet seeded above the crown, say. Moving it further out
/// changes nothing, so the search moves it in (a smaller mast), whichever side of the
/// target the figure sits on.
///
/// # Algorithm
///
/// A seed whose figure is already within `1e-4 * girdle_mm` of `target_mm` is returned
/// as it is. Otherwise the search expands from `seed_mast` in the measured direction
/// until the measured figure's sign relative to `target_mm` flips (a real
/// bracket, found by the SIGN of `measured - target_mm`, not by magnitude --
/// correct regardless of which way the relationship runs), then bisects
/// between the two bracket ends -- at
/// most 20 expansion steps plus 24 bisection steps. A trial mast that fails to measure
/// (solve failure, non-closed solid, or a solid without this figure) is walked back halfway
/// toward the last point that did measure. Only exhausting the search budget reports an
/// error: [`TargetResolveError::GirdleOutOfReach`] for a girdle thickness on a crown or
/// pavilion tier that every trial measured thinner ([`out_of_reach`]), else
/// [`TargetResolveError::CannotBracket`].
///
/// [`Start::Seed`] doubles the mast each expansion step and stops at the tolerance.
/// [`Start::Revisit`] sizes its first step from the nudge's slope ([`revisit_reach`]),
/// squares the ratio each further step up to the same doubling, and stops at
/// [`REVISIT_AIM`] of the tolerance.
fn bisect_tier_mast(
    design: &Design,
    turn: PendingTarget,
    figure: Figure,
    target_mm: f64,
    girdle_mm: f64,
    control: &SolveControl<'_>,
) -> Result<f64, TargetResolveError> {
    let PendingTarget {
        tier_index,
        mast: seed_mast,
        start,
        ..
    } = turn;
    let bracket_err = || TargetResolveError::CannotBracket { tier_index };
    // The measured figure nearest the target so far: what an out-of-reach target reports.
    let closest: Cell<Option<f64>> = Cell::new(None);
    let measure = |mast: f64| -> Result<Option<f64>, TargetResolveError> {
        let value = measured_value_mm(design, tier_index, mast, girdle_mm, figure, control)?;
        if let Some(value) = value {
            closest.set(Some(nearer(closest.get(), value, target_mm)));
        }
        Ok(value)
    };
    let unreached = || out_of_reach(design, turn, figure, closest.get(), target_mm, girdle_mm);
    let tolerance = 1e-4 * girdle_mm.abs().max(1e-6);
    // What a search that has to move the tier stops at.
    let aim = match start {
        Start::Seed => tolerance,
        Start::Revisit => tolerance * REVISIT_AIM,
    };

    let seed = if seed_mast.is_finite() && seed_mast.abs() > 1e-9 {
        seed_mast.abs()
    } else {
        1.0
    };

    let (anchor, anchor_val) = measured_anchor(&measure, seed)?.ok_or_else(bracket_err)?;
    let anchor_diff = anchor_val - target_mm;
    if anchor_diff.abs() <= tolerance {
        return Ok(anchor);
    }
    let Nudge {
        grow_mast,
        epsilon,
        nudged,
    } = expansion_direction(&measure, anchor, anchor_val, anchor_diff, girdle_mm)?;

    // Expand in that direction until the SIGN of `measured - target_mm` flips. `reach` is
    // the ratio of the next step: `2.0` throughout from a seed, and from the slope's own
    // step up to `2.0` on a revisit.
    let reach = match (start, nudged) {
        (Start::Revisit, Some(value)) => {
            revisit_reach(anchor, epsilon, anchor_diff, value - anchor_val)
        }
        (Start::Revisit, None) | (Start::Seed, _) => 2.0,
    };
    let (bound_mast, bound_diff) = match expand_to_bracket(
        &measure,
        anchor,
        anchor_diff,
        grow_mast,
        reach,
        aim,
        target_mm,
    )? {
        Expansion::Found(mast) => return Ok(mast),
        Expansion::Bracket { mast, diff } => (mast, diff),
        Expansion::Unreached => return Err(unreached()),
    };

    // `below`/`above` name which SIDE of `target_mm` each bracket end sits on
    // (not which mast is numerically bigger -- see "Direction is measured"
    // above for why the two can point either way).
    let (below, above) = if anchor_diff < 0.0 {
        (anchor, bound_mast)
    } else {
        (bound_mast, anchor)
    };
    debug_assert!(anchor_diff.signum() != bound_diff.signum() || bound_diff == 0.0);
    bisect_bracket(&measure, below, above, aim, target_mm, tier_index)
}

/// How the expansion of [`bisect_tier_mast`] ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Expansion {
    /// A trial within the aim of the target: the answer.
    Found(f64),
    /// A trial on the other side of the target than the anchor, `diff` from it.
    Bracket { mast: f64, diff: f64 },
    /// No sign flip within the steps, or a trial that would not measure after its walk-backs.
    Unreached,
}

/// The expansion phase of [`bisect_tier_mast`]: up to 20 steps from `anchor` (figure
/// `anchor_diff` from the target) by the ratio `reach`, squared up to `2.0` each step. A trial
/// that does not measure is walked back halfway toward the last good point, at most six times.
fn expand_to_bracket(
    measure: &Measure<'_>,
    anchor: f64,
    anchor_diff: f64,
    grow_mast: bool,
    mut reach: f64,
    aim: f64,
    target_mm: f64,
) -> Result<Expansion, TargetResolveError> {
    let mut probe = anchor;
    let mut last_good = anchor;
    for _ in 0..20 {
        let mut next = if grow_mast {
            probe * reach
        } else {
            probe / reach
        };
        reach = (reach * reach).min(2.0);
        let mut value = measure(next)?;
        let mut retries = 0;
        while value.is_none() && retries < 6 {
            next = f64::midpoint(next, last_good);
            value = measure(next)?;
            retries += 1;
        }
        let Some(v) = value else {
            return Ok(Expansion::Unreached);
        };
        last_good = next;
        probe = next;
        let diff = v - target_mm;
        if diff.abs() <= aim {
            return Ok(Expansion::Found(next));
        }
        if diff.signum() != anchor_diff.signum() {
            return Ok(Expansion::Bracket { mast: next, diff });
        }
    }
    Ok(Expansion::Unreached)
}

/// The bisection phase of [`bisect_tier_mast`]: up to 24 midpoints of the bracket `below` and
/// `above` (the ends on the low and the high side of the target), stopping within `aim`.
fn bisect_bracket(
    measure: &Measure<'_>,
    mut below: f64,
    mut above: f64,
    aim: f64,
    target_mm: f64,
    tier_index: usize,
) -> Result<f64, TargetResolveError> {
    let bracket_err = || TargetResolveError::CannotBracket { tier_index };
    for _ in 0..24 {
        let mid = f64::midpoint(below, above);
        let mid_val = measure(mid)?.ok_or_else(bracket_err)?;
        let diff = mid_val - target_mm;
        if diff.abs() <= aim {
            return Ok(mid);
        }
        if diff < 0.0 {
            below = mid;
        } else {
            above = mid;
        }
    }
    Ok(f64::midpoint(below, above))
}

/// Moves every OTHER depth target that still sits at its unseeded mast `0.0` to a mast beyond
/// the stone, where its facet cuts nothing, and makes it due. `true` when one moved.
///
/// A depth tier may start
/// at `0.0` because its fixed point starts from the width the stone measures, but two depth
/// tiers on OPPOSITE blocks (a mirrored pair) both at `0.0` are two planes through the axis
/// with opposite normals: the stone is flat and its first turn is `CannotMeasure` whatever the
/// depth. With the twin out of the way the first turn measures the girdle's own width, and the
/// twin takes its turn against the settled first one.
fn reseed_unseeded_depth_twins(
    resolved: &mut Design,
    pending: &mut [PendingTarget],
    slot: usize,
) -> bool {
    let outside = 2.0
        * resolved
            .preform
            .planes_offset(resolved.preform_y_offset)
            .iter()
            .map(|(_, offset)| offset.abs())
            .sum::<f64>();
    let mut moved = false;
    for (at, entry) in pending.iter_mut().enumerate() {
        if at != slot && matches!(entry.target, TierTarget::DepthMm(_)) && entry.mast.abs() <= 1e-9
        {
            entry.mast = outside;
            entry.due = true;
            resolved.tiers[entry.tier_index].constraint = MeetConstraint::ScaleReference(outside);
            moved = true;
        }
    }
    moved
}

/// The turns of the targets in `pending` on `resolved`, until none is due: see the module
/// docs, "Several targets on one design". `resolved` holds every target tier at its
/// current mast, and is left holding the settled masts.
///
/// # Errors
///
/// [`TargetResolveError::Unsettled`] when targets are still due after [`MAX_ROUNDS`] rounds,
/// and whatever a turn reports.
pub(super) fn settle_turns(
    resolved: &mut Design,
    pending: &mut [PendingTarget],
    girdle_mm: f64,
    control: &SolveControl<'_>,
) -> Result<(), TargetResolveError> {
    let budget = MAX_ROUNDS * pending.len();
    let mut turns = 0;
    let mut slot = 0;
    while pending.iter().any(|entry| entry.due) {
        let turn = pending[slot];
        if !turn.due {
            slot = (slot + 1) % pending.len();
            continue;
        }
        if turns == budget {
            return Err(TargetResolveError::Unsettled {
                tier_index: turn.tier_index,
            });
        }
        turns += 1;

        check_cancelled(control)?;
        let (mast, settled) = match take_turn(resolved, turn, girdle_mm, control) {
            Err(TargetResolveError::CannotMeasure { .. })
                if reseed_unseeded_depth_twins(resolved, pending, slot) =>
            {
                continue;
            }
            other => other?,
        };
        resolved.tiers[turn.tier_index].constraint = MeetConstraint::ScaleReference(mast);
        let moved = !mast_settled(turn.mast, mast);
        for (other, entry) in pending.iter_mut().enumerate() {
            if other == slot {
                entry.mast = mast;
                entry.start = Start::Revisit;
                entry.due = !settled;
            } else if moved {
                entry.due = true;
            }
        }
        slot = (slot + 1) % pending.len();
    }
    Ok(())
}

#[cfg(test)]
mod tests;
