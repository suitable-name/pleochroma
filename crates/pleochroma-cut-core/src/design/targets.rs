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
//! - [`TierTarget::GirdleThicknessMm`]/[`TierTarget::TableWidthMm`] (and their shares of the
//!   width, see "Shares of the width") resolve by
//!   bracketing the target tier's own mast around its seed ([`bisect_tier_mast`]),
//!   expanding geometrically until the resulting solid's measured girdle
//!   thickness/table width straddles the target, then bisecting to a tolerance of
//!   `1e-4` of the girdle diameter. [`TargetResolveError::CannotBracket`] when the
//!   search exhausts its budget without finding two measurable points that straddle
//!   the target (e.g. a target wider than the preform itself allows), and
//!   [`TargetResolveError::GirdleOutOfReach`] for the case the next section explains.
//!
//! # A girdle thickness on a crown or pavilion tier
//!
//! The search moves only the tier that carries the target. A crown or pavilion facet can
//! only cut the girdle thinner: it never makes the girdle thicker than the other tiers leave
//! it. When another tier with a fixed scale value also reaches the girdle (the crown facets
//! between this tier's, say), the girdle there stays as that tier leaves it, so a thicker
//! girdle is out of reach. When every trial measured a thinner girdle than the target, the
//! error says so, names the thickest girdle measured and points at the girdle tier, which
//! moves the girdle in or out and so changes its thickness everywhere.
//!
//! A seed that leaves the tier clear of the stone (the editor's placeholder puts a crown tier
//! far above the crown) measures the same figure at its nudge: the search then moves the
//! tier in, the only way it can reach the girdle.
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
//! A target value is a length in millimeters, or a share of the stone's width: a finite
//! number above zero. Anything else is refused with [`TargetResolveError::InvalidTarget`]
//! before a trial is solved. [`TierTarget::CenterPoint`] holds no number.
//!
//! # Shares of the width
//!
//! [`TierTarget::GirdleThicknessRatio`] and [`TierTarget::TableWidthRatio`] state a figure as
//! a share of the stone's width (`0.02` is 2 %). The search measures a figure in design units
//! and converts it with `mm_per_unit(girdle_mm, width_axis)`, which is `girdle_mm / width_axis`
//! and so linear in `girdle_mm`: a share `r` is exactly the millimeter target `r * girdle_mm`
//! for ANY `girdle_mm`. A design that holds no millimeter target therefore needs no stone size:
//! the search takes [`Design::girdle_diameter_mm`] when it is a usable number, else `1.0`, and
//! aims at `r * girdle_mm`. [`TargetResolveError::MissingGirdleDiameter`] is raised only when
//! the design holds a millimeter target ([`TierTarget::is_millimeters`]). The search tolerance
//! (`1e-4` of `girdle_mm`) is then `1e-4` of the width, whichever stone size was used.
//!
//! # Center points
//!
//! [`TierTarget::CenterPoint`] says "the facets of this tier are cut until they meet in one
//! point on the stone's axis". It is valid only on a tier of the crown or the pavilion block
//! whose angle is strictly between 0 and 90 degrees in absolute value (the table, the culet
//! and a girdle tier have no such point): [`TargetResolveError::CenterPointNeedsSlope`]
//! otherwise. A center point takes no turn: it is resolved before the turns, from the block's
//! other tiers, so it is never in the list of targets that wait for each other.
//!
//! - **It gives way.** When a tier of the same block that does not carry a center point has a
//!   [`MeetConstraint::ScaleReference`] (that includes every tier with another target, which
//!   resolves to one), that tier is the block's anchor, and every center point tier of the
//!   block follows from its meets: it is resolved as [`MeetConstraint::MeetExisting`], like
//!   "Vertex".
//! - **Otherwise the block is placed.** Its first center point tier (in tier order) gets the
//!   mast that puts its planes through the circle of radius [`CENTER_POINT_RADIUS`] around the
//!   axis at height 0 (where the girdle line is when the girdle's scale is that radius); every
//!   further center point tier of the block gets the mast that puts its planes through the same
//!   point on the axis. A facet plane is `n . x = mast` with the unit normal
//!   `(sin a cos phi, +-cos a, sin a sin phi)` (`a` the tier's absolute angle, `+` on the
//!   crown, `-` on the pavilion) and `mast` the plane's distance from the origin, so a plane
//!   through `(1, 0, 0)` has `mast = sin a`, and a plane through the axis point `(0, h, 0)` has
//!   `mast = |h| cos a`: the further tiers get `mast_1 * cos a_k / cos a_1`.
//! - **Crown and pavilion both placed** with no girdle thickness stated on any tier (in
//!   millimeters or as a share) is refused with [`TargetResolveError::NeedsGirdleThickness`]:
//!   the two halves would have no distance of their own.
//!
//! Why the placement is not a dimension: moving a placed block along the axis moves its planes
//! with it, and with only a girdle and one placed block (the other block's depth tied by a
//! girdle thickness or a depth) every placement gives the same stone, shifted along the axis.
//! The program therefore never picks a number that shapes the stone.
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
    meet_solver::{
        Block, MeetConstraint, MeetTierInput, SolveControl, SolveError, SolvedTier, classify_blocks,
    },
    stone_metrics::{
        SolidMesh, SolidMetrics, SolidStatus, StoneProportions, build_solid_mesh_and_measure,
        measure_solid,
    },
};
use std::{cell::Cell, collections::BTreeMap};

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
    /// regardless of which tier carries it (a crown or pavilion tier can only thin the
    /// girdle, see the module docs).
    GirdleThicknessMm(f64),
    /// "This design's table should be `_` mm wide" -- bisects the target
    /// tier's own mast until the table facet's own measured width (derived
    /// from [`StoneProportions::table_percent`] and the solid's own
    /// `width_axis`, converted to mm) matches.
    TableWidthMm(f64),
    /// Girdle thickness as a share of the stone's width: `0.02` is 2 %. Resolved like
    /// [`Self::GirdleThicknessMm`] aimed at `share * girdle_mm`, and needing no stone size --
    /// see the module docs, "Shares of the width".
    GirdleThicknessRatio(f64),
    /// Table width as a share of the stone's width: `0.55` is 55 %. Resolved like
    /// [`Self::TableWidthMm`] aimed at `share * girdle_mm`, and needing no stone size.
    TableWidthRatio(f64),
    /// "Cut the facets of this tier until they meet in one point on the stone's axis": no
    /// number. Resolved from the block's other tiers, see the module docs, "Center points".
    CenterPoint,
}

impl TierTarget {
    /// Whether the target can be aimed at: [`Self::CenterPoint`] always, any other kind when
    /// its value is a finite number above zero.
    /// [`Design::resolved_meet_tier_inputs_with`] refuses any other value
    /// ([`TargetResolveError::InvalidTarget`]).
    #[must_use]
    pub const fn is_usable(&self) -> bool {
        match self {
            Self::CenterPoint => true,
            Self::DepthMm(value)
            | Self::GirdleThicknessMm(value)
            | Self::TableWidthMm(value)
            | Self::GirdleThicknessRatio(value)
            | Self::TableWidthRatio(value) => value.is_finite() && *value > 0.0,
        }
    }

    /// Whether the value is a length in millimeters (the three `*Mm` kinds): such a target
    /// needs [`Design::girdle_diameter_mm`], a share or a center point does not.
    #[must_use]
    pub const fn is_millimeters(&self) -> bool {
        matches!(
            self,
            Self::DepthMm(_) | Self::GirdleThicknessMm(_) | Self::TableWidthMm(_)
        )
    }
}

/// The radius of the circle around the axis, at height 0, that a placed center point block's
/// first plane passes through. One is the girdle's scale in the Girdle Facet Preset, so the
/// girdle line sits at that height.
const CENTER_POINT_RADIUS: f64 = 1.0;

/// Every way [`Design::resolved_meet_tier_inputs`] can fail to turn
/// [`Design::tier_targets`] into real masts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetResolveError {
    /// A millimeter [`TierTarget`] is set but [`Design::girdle_diameter_mm`] is not -- there
    /// is no mm-per-unit scale to convert a millimetre target through. Surfaced
    /// as the status-strip problem text. A share of the width needs no stone size.
    MissingGirdleDiameter,
    /// [`TierTarget::GirdleThicknessMm`]/[`TierTarget::TableWidthMm`]'s bisection
    /// could not bracket the target within its search bound, or the design
    /// stopped measuring as a closed solid partway through the search --
    /// nothing this crate should loop forever chasing.
    CannotBracket { tier_index: usize },
    /// A girdle thickness on a crown or pavilion tier that is thicker than every trial of the
    /// tier measured: such a tier only makes the girdle thinner than the other tiers leave it
    /// (see the module docs). `wanted` is the target and `closest` the thickest girdle a
    /// trial measured, both written as the status strip shows them (`"3%"`, `"0.21 mm"`).
    GirdleOutOfReach {
        tier_index: usize,
        wanted: String,
        closest: String,
    },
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
    /// [`TierTarget::CenterPoint`] is set on a tier that has no such point: only a crown or
    /// pavilion tier with an angle strictly between 0 and 90 degrees in absolute value has
    /// one. `tier_index` is that tier.
    CenterPointNeedsSlope { tier_index: usize },
    /// The crown and the pavilion are both placed by center points (see the module docs) and
    /// no tier states a girdle thickness, so the two halves have no distance of their own.
    NeedsGirdleThickness,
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
                "a millimeter target needs a girdle width -- set Girdle Width (mm) on the \
                 Preform tab"
            ),
            Self::CannotBracket { tier_index } => write!(
                f,
                "tier {}'s target could not be bracketed -- widen or remove it",
                tier_index + 1
            ),
            Self::GirdleOutOfReach {
                tier_index,
                wanted,
                closest,
            } => write!(
                f,
                "tier {tier}'s girdle thickness of {wanted} is out of reach: moving tier {tier} \
                 gives {closest} at most. A crown or pavilion tier only makes the girdle \
                 thinner -- put the thickness on the girdle tier, or let the tiers that reach \
                 the girdle meet tier {tier}",
                tier = tier_index + 1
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
                "tier {}'s target must be a number above zero",
                tier_index + 1
            ),
            Self::CenterPointNeedsSlope { tier_index } => write!(
                f,
                "tier {} cannot be cut to a center point: that takes a crown or pavilion tier \
                 with an angle between 0 and 90 degrees",
                tier_index + 1
            ),
            Self::NeedsGirdleThickness => write!(
                f,
                "crown and pavilion are both cut to a center point -- give one tier a girdle \
                 thickness, so the two halves have a distance"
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
            design
                .solve_with(&SolveControl::default())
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
            return Err(unreached());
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
        return Err(unreached());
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
        let girdle_mm = self.target_scale_mm()?;

        // Depth targets take their turn first, then the bracketed ones, each in tier order
        // (the sort is stable). A center point takes no turn.
        let mut pending: Vec<PendingTarget> = (0..self.tiers.len())
            .filter_map(|tier_index| {
                let target = self.tier_target(tier_index)?;
                if matches!(target, TierTarget::CenterPoint) {
                    return None;
                }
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

        // The center points, before any turn: a placed block's masts are fixed, a block that
        // gives way follows its meets.
        let centers = self.center_point_plan()?;
        if centers.blocks_placed == 2 && !self.has_girdle_thickness_target() {
            return Err(TargetResolveError::NeedsGirdleThickness);
        }

        // Every target tier at its seed. `tier_targets` is cleared on the clone FIRST --
        // critical, not cosmetic: `Design::clone` carries `tier_targets` over verbatim, and
        // `Design::solve_with` calls back into this very method, so a clone that still had
        // entries would recurse into another resolution forever instead of taking the
        // empty-map fast path.
        let mut resolved = self.clone();
        resolved.tier_targets.clear();
        for (tier_index, constraint) in centers.constraints {
            resolved.tiers[tier_index].constraint = constraint;
        }
        for entry in &pending {
            resolved.tiers[entry.tier_index].constraint =
                MeetConstraint::ScaleReference(entry.mast);
        }

        settle_turns(&mut resolved, &mut pending, girdle_mm, control)?;
        Ok(resolved.meet_tier_inputs())
    }

    /// The stone size, in millimeters, that figures are converted through while the targets
    /// resolve: [`Self::girdle_diameter_mm`] when the design holds a millimeter target (a
    /// design without one is [`TargetResolveError::MissingGirdleDiameter`]), else the same
    /// number when it is usable, else `1.0`. A share of the width is the same stone whichever
    /// size is used, see the module docs.
    fn target_scale_mm(&self) -> Result<f64, TargetResolveError> {
        if self.tier_targets.values().any(TierTarget::is_millimeters) {
            self.girdle_diameter_mm
                .ok_or(TargetResolveError::MissingGirdleDiameter)
        } else {
            Ok(self
                .girdle_diameter_mm
                .filter(|mm| mm.is_finite() && *mm > 0.0)
                .unwrap_or(1.0))
        }
    }

    /// Whether any tier states a girdle thickness, in millimeters or as a share.
    fn has_girdle_thickness_target(&self) -> bool {
        (0..self.tiers.len()).any(|index| {
            matches!(
                self.tier_target(index),
                Some(TierTarget::GirdleThicknessMm(_) | TierTarget::GirdleThicknessRatio(_))
            )
        })
    }

    /// How the center point tiers of this design resolve: which give way, which place their
    /// block, and the masts of the placed ones. See the module docs, "Center points".
    ///
    /// Empty (`CenterPlan::default()`) for a design without a center point.
    ///
    /// # Errors
    ///
    /// [`TargetResolveError::CenterPointNeedsSlope`] for a center point on a tier that is not
    /// a crown or pavilion tier with an angle strictly between 0 and 90 degrees.
    fn center_point_plan(&self) -> Result<CenterPlan, TargetResolveError> {
        let is_center =
            |index: usize| matches!(self.tier_target(index), Some(TierTarget::CenterPoint));
        let mut plan = CenterPlan::default();
        if !(0..self.tiers.len()).any(is_center) {
            return Ok(plan);
        }
        let inputs = self.meet_tier_inputs();
        let blocks = classify_blocks(&inputs);
        for (tier_index, (input, block)) in inputs.iter().zip(&blocks).enumerate() {
            let angle = input.angle_deg.abs();
            let slope = *block != Block::Girdle && angle > 0.0 && angle < 90.0;
            if is_center(tier_index) && !slope {
                return Err(TargetResolveError::CenterPointNeedsSlope { tier_index });
            }
        }
        for block in [Block::Crown, Block::Pavilion] {
            let members: Vec<usize> = (0..inputs.len())
                .filter(|&index| blocks[index] == block)
                .collect();
            let centers: Vec<usize> = members.iter().copied().filter(|&i| is_center(i)).collect();
            let Some(&first) = centers.first() else {
                continue;
            };
            // Another tier of the block that is, or resolves to, an exact scale value.
            let anchored = members.iter().any(|&index| {
                !is_center(index)
                    && (self.tier_target(index).is_some()
                        || matches!(inputs[index].constraint, MeetConstraint::ScaleReference(_)))
            });
            if anchored {
                plan.constraints.extend(
                    centers
                        .iter()
                        .map(|&index| (index, MeetConstraint::MeetExisting)),
                );
                continue;
            }
            plan.blocks_placed += 1;
            let first_angle = inputs[first].angle_deg.abs().to_radians();
            let first_mast = CENTER_POINT_RADIUS * first_angle.sin();
            for &index in &centers {
                let mast = if index == first {
                    first_mast
                } else {
                    let angle = inputs[index].angle_deg.abs().to_radians();
                    first_mast * angle.cos() / first_angle.cos()
                };
                plan.constraints
                    .push((index, MeetConstraint::ScaleReference(mast)));
                plan.placed.push(index);
            }
        }
        Ok(plan)
    }

    /// The center point tiers whose block the program places, by tier index in tier order.
    ///
    /// A center point tier that gives way to another tier's depth is not among them. Empty
    /// for a design that holds no valid center point. The cutting sheet prints
    /// "Cut to centerpoint." for such a tier.
    #[must_use]
    pub(crate) fn placed_center_point_tiers(&self) -> Vec<usize> {
        let mut placed = self.center_point_plan().map_or_default(|plan| plan.placed);
        placed.sort_unstable();
        placed
    }
}

/// How the center point tiers of a design resolve ([`Design::center_point_plan`]).
#[derive(Debug, Default)]
struct CenterPlan {
    /// Per center point tier (tier index, in block order): the constraint it resolves to.
    constraints: Vec<(usize, MeetConstraint)>,
    /// The tiers among them that a placed block fixes, rather than follow from their meets.
    placed: Vec<usize>,
    /// How many of the crown and the pavilion are placed.
    blocks_placed: usize,
}

/// The turns of the targets in `pending` on `resolved`, until none is due: see the module
/// docs, "Several targets on one design". `resolved` holds every target tier at its
/// current mast, and is left holding the settled masts.
///
/// # Errors
///
/// [`TargetResolveError::Unsettled`] when targets are still due after [`MAX_ROUNDS`] rounds,
/// and whatever a turn reports.
fn settle_turns(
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
        let (mast, settled) = take_turn(resolved, turn, girdle_mm, control)?;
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

/// Every tier's [`TierTarget`], keyed by [`TierId`]; see the module docs.
/// `pub` rather than `pub(crate)`: this module is private, so the two are equivalent,
/// and clippy's `redundant_pub_crate` prefers `pub`.
pub type TierTargetMap = BTreeMap<TierId, TierTarget>;
