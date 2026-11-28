//! [`TierTarget`]: authoring-level constraint kinds ("cut to 3.20 mm", "girdle
//! 2% of width", "table 4.10 mm wide") that resolve to a real
//! [`MeetConstraint::ScaleReference`] before solving, instead of a cutter
//! authoring a dimensionless mast directly.
//!
//! # Why these are not [`MeetConstraint`] variants
//!
//! [`MeetConstraint`] is owned by `pleochroma`'s geometry crate (the meet solver),
//! which this crate does not modify. [`TierTarget`] instead lives in
//! [`super::Design::tier_targets`], a `BTreeMap<TierId, TierTarget>` -- the exact
//! same "`Design`-level map, not a [`super::ConstraintTier`] field" pattern
//! [`super::Design::cheater_offsets_deg`] already uses, and for the same reason
//! (widening `ConstraintTier` would be a breaking change to dozens of construction
//! sites outside this crate). Keyed by [`super::TierId`] rather than position, so a
//! target survives `AddTier`/`RemoveTier`/`MoveTier` the same way
//! [`super::Design::tier_ids`] itself does.
//!
//! # Resolution
//!
//! [`Design::resolved_meet_tier_inputs`] is the one place a [`TierTarget`] ever
//! turns into a mast: called from [`super::Design::solve_with`]/
//! [`super::Design::resolve_dirty_with`] in place of the raw
//! [`super::Design::meet_tier_inputs`] whenever [`super::Design::tier_targets`] is
//! non-empty (a no-op, `self.meet_tier_inputs()` unchanged, whenever it is empty --
//! every existing design has an empty map, so this changes nothing for them).
//!
//! - [`TierTarget::DepthMm`] resolves as a fixed point ([`depth_tier_mast`]): solve
//!   with the target tier pinned at the current mast guess to measure the design's
//!   own `width_axis`, convert `depth_mm` to a mast via
//!   `crate::yield_metrics::mm_per_unit`, and repeat with that mast as the next
//!   guess until it stops moving. One conversion is not enough: it measures
//!   `width_axis` with the target tier still at the previous guess.
//! - [`TierTarget::GirdleThicknessMm`]/[`TierTarget::TableWidthMm`] resolve by
//!   bracketing the target tier's own mast around its seed ([`bisect_tier_mast`]),
//!   expanding geometrically until the resulting solid's measured girdle
//!   thickness/table width straddles the target, then bisecting to a tolerance of
//!   `1e-4` of the girdle diameter. [`TargetResolveError::CannotBracket`] when the
//!   search exhausts its budget without finding two measurable points that straddle
//!   the target (e.g. a target wider than the preform itself allows).
//!
//! # Several targets on one design
//!
//! One target's answer moves the others. A girdle-thickness target moves the girdle
//! tier and with it the stone's width, which is the scale every millimetre figure is
//! converted through; a depth target moves a facet the girdle line is measured at.
//! So no target is resolved against a placeholder, and none is resolved only once:
//!
//! - Before its first turn a target tier sits at its seed ([`target_seed_mast`]): its
//!   authored scale mast, or `0.0` (depth) and `1.0` (bracketed) for a tier without
//!   one. The editor authors every target tier as `ScaleReference(0.0)`, so the seed
//!   rule is what a design made in the editor starts from. A girdle or table facet
//!   at mast `0.0` sits on the stone's axis and leaves no closed solid to measure.
//! - The targets take turns: depth targets first, then the bracketed ones, each in
//!   tier order, round after round. A turn resolves one target with every other
//!   target tier at the mast it holds at that moment. A turn that moves its tier
//!   makes every other target due again; a target that is not due is skipped.
//! - The rounds end when no target is due. Each target then held, within its own
//!   tolerance, at its last turn, and no other target tier has moved since: all of
//!   them hold together on the design handed to the solver.
//!
//! A turn after the first starts from the mast the last one found
//! ([`Start::Revisit`]): one solve when the target still holds, and a bracket sized
//! from the measured slope when it does not.
//!
//! Targets that are still due after [`MAX_ROUNDS`] rounds have no common answer and
//! report [`TargetResolveError::Unsettled`]. A depth target on the tier that sets the
//! stone's width is the simplest case: its mast and the width grow together.
//!
//! # The girdle thickness a target aims at
//!
//! [`TierTarget::GirdleThicknessMm`] measures the girdle at its LINE, the figure a cutter
//! measures: the thinnest thickness at the line corners
//! of [`Design::girdle_level`] (where girdle faces meet, and the ends of level edges), from
//! [`super::girdle_level::GirdleLevel::thickness`]: each corner's top height over its own
//! bottom height, never the lowest top corner over the highest bottom corner when those are
//! different corners. Not the band's full height
//! (`StoneProportions::girdle_thickness`), which on a faceted brilliant includes the V-scallops
//! the break facets cut between the girdle corners. A design without a girdle line (no
//! `|angle| = 90` tier, or no crown or pavilion facet meeting its girdle faces at a line corner)
//! falls back to the band.
//!
//! The search stays a bracket-and-bisect: the line thickness is continuous and piecewise linear
//! in the mast, as the band is (each line corner moves linearly between topology changes). A
//! corner that joins or leaves the line as the tier moves (a level edge appearing where a facet
//! at the face's azimuth starts to reach it) does so at the height the edge already had there,
//! so the thinnest figure does not jump; where a design does jump (the line disappears and the
//! band takes over), the bisection still ends, at the jump, after its fixed budget.
//!
//! A design saved with a girdle-thickness target re-solves to the line thickness when it is
//! opened.
//!
//! # Cost and cancelling
//!
//! Every trial is a full solve, a plane arrangement and a mesh. The girdle figure reads the
//! trial's own planes, mesh and metrics ([`Design::girdle_level_in`]), so a trial builds them
//! once. [`Design::resolved_meet_tier_inputs_with`] checks its [`SolveControl`] before every
//! trial and gives up with [`TargetResolveError::Cancelled`] as soon as it is cancelled.
//!
//! # Values a target may hold
//!
//! A target value is a length in millimeters: a finite number above zero. Anything else is
//! refused with [`TargetResolveError::InvalidTarget`] before a trial is solved.
//!
//! # Legacy entry points resolve targets too
//!
//! [`super::Design::solve`]/[`super::Design::resolve_dirty`] call through
//! [`super::Design::solve_with`]/[`super::Design::resolve_dirty_with`]
//! internally, so they benefit from target resolution exactly like those `_with`
//! entry points. Both wrappers' `Err` type is
//! [`super::DesignSolveError`] (not the narrower [`super::MissingAnchor`] their
//! signatures used before this module existed) precisely so a resolution failure
//! -- missing girdle diameter, or a target that cannot be bracketed -- has
//! somewhere real to go instead of panicking; see [`TargetResolveError`]'s own
//! [`std::fmt::Display`] impl for the status-strip sentence each variant renders
//! as.

use super::{Design, DesignSolveError, TierId};
use crate::yield_metrics::mm_per_unit;
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::{MeetConstraint, MeetTierInput, SolveControl, SolveError, SolvedTier},
    stone_metrics::{
        SolidMesh, SolidMetrics, SolidStatus, StoneProportions, build_solid_mesh_and_measure,
        measure_solid,
    },
};
use std::collections::BTreeMap;

/// One authoring-level target a cutter states in real units, resolved to a
/// [`MeetConstraint::ScaleReference`] before solving -- see the module docs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TierTarget {
    /// "Cut this facet to depth `_` mm" -- the tier's own mast, converted via
    /// [`crate::yield_metrics::mm_per_unit`].
    DepthMm(f64),
    /// "This design's girdle should be `_` mm thick" -- bisects the target
    /// tier's own mast until the girdle's thinnest thickness at its girdle LINE
    /// ([`Design::girdle_level`], see the module docs; converted to mm) matches,
    /// or the band's [`StoneProportions::girdle_thickness`] for a design without
    /// a girdle line. Ordinarily authored on the tier
    /// `pleochroma::geometry::meet_solver::classify_blocks` would call the
    /// girdle (angle at or near 90 degrees), but this resolves the same way
    /// regardless of which tier carries it.
    GirdleThicknessMm(f64),
    /// "This design's table should be `_` mm wide" -- bisects the target
    /// tier's own mast until the table facet's own measured width (derived
    /// from [`StoneProportions::table_percent`] and the solid's own
    /// `width_axis`, converted to mm) matches.
    TableWidthMm(f64),
}

impl TierTarget {
    /// Whether the target's value is a length that can be aimed at: a finite number above
    /// zero. [`Design::resolved_meet_tier_inputs_with`] refuses any other value
    /// ([`TargetResolveError::InvalidTarget`]).
    #[must_use]
    pub const fn is_usable(&self) -> bool {
        let (Self::DepthMm(value) | Self::GirdleThicknessMm(value) | Self::TableWidthMm(value)) =
            self;
        value.is_finite() && *value > 0.0
    }
}

/// Every way [`Design::resolved_meet_tier_inputs`] can fail to turn
/// [`Design::tier_targets`] into real masts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetResolveError {
    /// A [`TierTarget`] is set but [`Design::girdle_diameter_mm`] is not -- there
    /// is no mm-per-unit scale to convert a millimetre target through. Surfaced
    /// as the status-strip problem text.
    MissingGirdleDiameter,
    /// [`TierTarget::GirdleThicknessMm`]/[`TierTarget::TableWidthMm`]'s bisection
    /// could not bracket the target within its search bound, or the design
    /// stopped measuring as a closed solid partway through the search --
    /// nothing this crate should loop forever chasing.
    CannotBracket { tier_index: usize },
    /// A [`TierTarget::DepthMm`] turn solved, but the design did not
    /// measure as a real closed solid (or measured a non-positive width), so
    /// there is no `width_axis` to derive a scale from.
    CannotMeasure { tier_index: usize },
    /// The targets kept moving each other, or a depth target kept moving its own
    /// tier, until the round budget ran out: they have no common answer (see the
    /// module docs, "Several targets on one design"). `tier_index` is a tier whose
    /// target was still due.
    Unsettled { tier_index: usize },
    /// A target value is not a finite number above zero (a length in millimeters).
    /// `tier_index` is the tier that carries it.
    InvalidTarget { tier_index: usize },
    /// The caller's [`SolveControl`] was cancelled between two trial solves.
    Cancelled,
    /// The design does not solve with its target tiers where a turn found them (a
    /// missing anchor elsewhere in the design, or the solver's own plane cap).
    Anchor(Box<DesignSolveError>),
}

impl std::fmt::Display for TargetResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingGirdleDiameter => write!(
                f,
                "a millimeter target needs a girdle diameter -- set one in Design settings"
            ),
            Self::CannotBracket { tier_index } => write!(
                f,
                "tier {}'s target could not be bracketed -- widen or remove it",
                tier_index + 1
            ),
            Self::CannotMeasure { tier_index } => write!(
                f,
                "tier {}'s target could not be resolved: the design does not currently measure \
                 as a closed solid",
                tier_index + 1
            ),
            Self::Unsettled { tier_index } => write!(
                f,
                "tier {}'s target does not settle: it contradicts the design or another \
                 target -- change or remove one",
                tier_index + 1
            ),
            Self::InvalidTarget { tier_index } => write!(
                f,
                "tier {}'s target must be a number above zero, in millimeters",
                tier_index + 1
            ),
            Self::Cancelled => write!(f, "the solve was cancelled"),
            Self::Anchor(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for TargetResolveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Anchor(inner) => Some(inner.as_ref()),
            _ => None,
        }
    }
}

impl From<DesignSolveError> for TargetResolveError {
    fn from(e: DesignSolveError) -> Self {
        match e {
            DesignSolveError::Solve(SolveError::Cancelled) => Self::Cancelled,
            other => Self::Anchor(Box::new(other)),
        }
    }
}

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

/// Solves `design` with tier `tier_index` pinned to `mast`, and returns
/// `figure` converted to millimeters via `girdle_mm`/the resulting
/// `width_axis` -- `Ok(None)` for anything that stops this from being measurable
/// (solve failure, non-closed solid, non-positive width).
///
/// # Errors
///
/// [`TargetResolveError::Cancelled`] when `control` is cancelled before the trial starts.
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
    let Ok(solved) = trial.solve_with(&SolveControl::default()) else {
        return Ok(None);
    };
    let planes = trial.planes_from_solved(&solved);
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
    Ok(mm_per_unit(girdle_mm, metrics.width_axis).map(|scale| value_mast * scale))
}

/// Rounds of turns before targets that are still due count as having no common answer
/// ([`TargetResolveError::Unsettled`]). Enough for targets whose error shrinks by a
/// quarter or more per round.
const MAX_ROUNDS: usize = 32;

/// Passes of the depth fixed point in one turn ([`depth_tier_mast`]).
const DEPTH_PASSES: usize = 8;

/// A revisit that has to move its tier stops at this fraction of the target's tolerance.
/// A target is due only while it is outside the full tolerance, so what one turn leaves
/// of its own error cannot by itself push another target out of its tolerance again.
const REVISIT_AIM: f64 = 1.0 / 16.0;

/// Where a bracket search for one target starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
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
struct PendingTarget {
    tier_index: usize,
    target: TierTarget,
    /// The mast the tier holds now: its seed before the first turn.
    mast: f64,
    start: Start,
    /// Whether the target has to take a turn: at the start, and again after another
    /// target's turn moved its own tier.
    due: bool,
}

/// The mast a target tier holds before its target's first turn: `constraint`'s own scale
/// mast when it has a usable one, else `0.0` under a depth target and `1.0` under a
/// bracketed one.
///
/// A bracketed tier needs a mast away from zero: a girdle or table facet at mast `0.0`
/// sits on the stone's axis and the stone does not measure as a closed solid. A depth
/// tier may start at `0.0`: its fixed point starts from the width the stone measures.
const fn target_seed_mast(constraint: &MeetConstraint, target: TierTarget) -> f64 {
    let authored = match constraint {
        MeetConstraint::ScaleReference(mast) if mast.is_finite() => mast.abs(),
        _ => 0.0,
    };
    match target {
        TierTarget::DepthMm(_) => authored,
        TierTarget::GirdleThicknessMm(_) | TierTarget::TableWidthMm(_) => {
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
/// `mast = depth_mm / mm_per_unit(width_axis)`, where `width_axis` is the width `design`
/// measures with tier `tier_index` at the current guess. Starts from `start_mast`, the
/// mast the tier holds in `design`.
///
/// Returns the last guess and whether it stopped moving within [`DEPTH_PASSES`]. A guess
/// that still moves is not an answer: the caller keeps the target due.
fn depth_tier_mast(
    design: &Design,
    tier_index: usize,
    girdle_mm: f64,
    target_mm: f64,
    start_mast: f64,
    control: &SolveControl<'_>,
) -> Result<(f64, bool), TargetResolveError> {
    let cannot_measure = || TargetResolveError::CannotMeasure { tier_index };
    let mut trial = design.clone();
    let mut mast = start_mast;
    for _ in 0..DEPTH_PASSES {
        check_cancelled(control)?;
        let solved = trial.solve_with(&SolveControl::default())?;
        let width_axis = measure_solid(&trial.planes_from_solved(&solved))
            .map(|metrics| metrics.width_axis)
            .filter(|width| *width > 1e-9)
            .ok_or_else(cannot_measure)?;
        let scale = mm_per_unit(girdle_mm, width_axis).ok_or_else(cannot_measure)?;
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
                control,
            );
        }
        TierTarget::GirdleThicknessMm(target_mm) => (Figure::GirdleThickness, target_mm),
        TierTarget::TableWidthMm(target_mm) => (Figure::TableWidth, target_mm),
    };
    let mast =
        bisect_tier_mast(design, turn, figure, target_mm, girdle_mm, control).map_err(|error| {
            if error == TargetResolveError::Cancelled {
                return error;
            }
            design
                .solve_with(&SolveControl::default())
                .err()
                .map_or(error, TargetResolveError::from)
        })?;
    Ok((mast, true))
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
/// toward the last point that did measure. Only exhausting the search budget reports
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
    let measure =
        |mast: f64| measured_value_mm(design, tier_index, mast, girdle_mm, figure, control);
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

    // An anchor point known to measure, walked toward zero from `seed` (halving) when
    // `seed` itself does not -- e.g. a table seeded above the crown's apex.
    let mut anchor = seed;
    let mut anchor_val = measure(anchor)?;
    let mut shrink_tries = 0;
    while anchor_val.is_none() && shrink_tries < 16 {
        anchor *= 0.5;
        anchor_val = measure(anchor)?;
        shrink_tries += 1;
    }
    let anchor_val = anchor_val.ok_or_else(bracket_err)?;
    let anchor_diff = anchor_val - target_mm;
    if anchor_diff.abs() <= tolerance {
        return Ok(anchor);
    }

    // Which mast direction moves the measured figure toward `target_mm` --
    // measured with a small (0.1%) nudge rather than assumed, and small enough
    // not to overshoot a narrow measurable window itself (see "Direction is
    // measured" above). `increases`: `true` if the figure grows as mast grows
    // near `anchor`. `None` (the nudge itself did not measure) tries the
    // opposite tiny nudge before giving up and defaulting to growing the mast.
    let epsilon = (anchor * 1e-3).max(1e-9);
    let nudged = measure(anchor + epsilon)?;
    let increases = match nudged {
        Some(v) => v > anchor_val,
        None => measure((anchor - epsilon).max(1e-9))?.is_none_or(|v| v < anchor_val),
    };
    // We need the figure to grow (`anchor_diff < 0.0`) or shrink
    // (`anchor_diff > 0.0`) to reach `target_mm`; combined with whether it
    // grows or shrinks as mast grows, that tells us which way to move mast.
    let grow_mast = increases == (anchor_diff < 0.0);

    // Expand in that direction until the SIGN of `measured - target_mm` flips. `reach` is
    // the ratio of the next step: `2.0` throughout from a seed, and from the slope's own
    // step up to `2.0` on a revisit.
    let mut reach = match (start, nudged) {
        (Start::Revisit, Some(value)) => {
            revisit_reach(anchor, epsilon, anchor_diff, value - anchor_val)
        }
        (Start::Revisit, None) | (Start::Seed, _) => 2.0,
    };
    let mut probe = anchor;
    let mut last_good = anchor;
    let mut bound: Option<(f64, f64)> = None;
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
            return Err(bracket_err());
        };
        last_good = next;
        probe = next;
        let diff = v - target_mm;
        if diff.abs() <= aim {
            return Ok(next);
        }
        if diff.signum() != anchor_diff.signum() {
            bound = Some((next, diff));
            break;
        }
    }
    let Some((bound_mast, bound_diff)) = bound else {
        return Err(bracket_err());
    };

    // `below`/`above` name which SIDE of `target_mm` each bracket end sits on
    // (not which mast is numerically bigger -- see "Direction is measured"
    // above for why the two can point either way).
    let (mut below, mut above) = if anchor_diff < 0.0 {
        (anchor, bound_mast)
    } else {
        (bound_mast, anchor)
    };
    debug_assert!(anchor_diff.signum() != bound_diff.signum() || bound_diff == 0.0);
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

impl Design {
    /// The [`TierTarget`] authored for the tier CURRENTLY at `index`, if any --
    /// looked up via [`Self::tier_ids`], the same positional-to-stable-id
    /// translation [`Self::cheater_offset_deg`]/[`Self::tier_note`] use for their
    /// own maps.
    #[must_use]
    pub fn tier_target(&self, index: usize) -> Option<TierTarget> {
        self.tier_ids
            .get(index)
            .and_then(|id| self.tier_targets.get(id))
            .copied()
    }

    /// [`Self::meet_tier_inputs`], but with every tier that carries a
    /// [`TierTarget`] resolved to a real [`MeetConstraint::ScaleReference`] first
    /// -- see the module docs for how one target resolves, for how several are
    /// settled together ("Several targets on one design"), and for why this is a
    /// no-op, `self.meet_tier_inputs()` returned unchanged, whenever
    /// [`Self::tier_targets`] is empty.
    ///
    /// Not cancellable: [`Self::resolved_meet_tier_inputs_with`] with a default
    /// [`SolveControl`].
    ///
    /// # Errors
    ///
    /// [`TargetResolveError`] -- see that type's own variants.
    pub fn resolved_meet_tier_inputs(&self) -> Result<Vec<MeetTierInput>, TargetResolveError> {
        self.resolved_meet_tier_inputs_with(&SolveControl::default())
    }

    /// [`Self::resolved_meet_tier_inputs`], checking `control` before every trial solve.
    ///
    /// A cancelled `control` ends the resolution at the next trial with
    /// [`TargetResolveError::Cancelled`]; the trials themselves report no progress.
    ///
    /// # Errors
    ///
    /// [`TargetResolveError`] -- see that type's own variants.
    pub fn resolved_meet_tier_inputs_with(
        &self,
        control: &SolveControl<'_>,
    ) -> Result<Vec<MeetTierInput>, TargetResolveError> {
        if self.tier_targets.is_empty() {
            return Ok(self.meet_tier_inputs());
        }
        let girdle_mm = self
            .girdle_diameter_mm
            .ok_or(TargetResolveError::MissingGirdleDiameter)?;

        // Depth targets take their turn first, then the bracketed ones, each in tier order
        // (the sort is stable).
        let mut pending: Vec<PendingTarget> = (0..self.tiers.len())
            .filter_map(|tier_index| {
                let target = self.tier_target(tier_index)?;
                Some(PendingTarget {
                    tier_index,
                    target,
                    mast: target_seed_mast(&self.tiers[tier_index].constraint, target),
                    start: Start::Seed,
                    due: true,
                })
            })
            .collect();
        if let Some(entry) = pending.iter().find(|entry| !entry.target.is_usable()) {
            return Err(TargetResolveError::InvalidTarget {
                tier_index: entry.tier_index,
            });
        }
        pending.sort_by_key(|entry| !matches!(entry.target, TierTarget::DepthMm(_)));

        // Every target tier at its seed. `tier_targets` is cleared on the clone FIRST --
        // critical, not cosmetic: `Design::clone` carries `tier_targets` over verbatim, and
        // `Design::solve_with` calls back into this very method, so a clone that still had
        // entries would recurse into another resolution forever instead of taking the
        // empty-map fast path.
        let mut resolved = self.clone();
        resolved.tier_targets.clear();
        for entry in &pending {
            resolved.tiers[entry.tier_index].constraint =
                MeetConstraint::ScaleReference(entry.mast);
        }

        // The turns: see the module docs, "Several targets on one design".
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
            let (mast, settled) = take_turn(&resolved, turn, girdle_mm, control)?;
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

        Ok(resolved.meet_tier_inputs())
    }
}

/// Every tier's [`TierTarget`], keyed by [`TierId`]; see the module docs.
/// `pub` rather than `pub(crate)`: this module is private, so the two are equivalent,
/// and clippy's `redundant_pub_crate` prefers `pub`.
pub type TierTargetMap = BTreeMap<TierId, TierTarget>;
