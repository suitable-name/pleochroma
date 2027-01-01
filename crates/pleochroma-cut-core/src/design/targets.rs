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
//! every existing design has an empty map, so this changes nothing for them). The search
//! itself lives in the [`search`] submodule.
//!
//! - [`TierTarget::DepthMm`] resolves as a fixed point ([`search::depth_tier_mast`]): solve
//!   with the target tier pinned at the current mast guess to measure the design's
//!   own anchor width (`pleochroma::render_setup::anchor_width`), convert `depth_mm` to a
//!   mast via `crate::yield_metrics::mm_per_unit`, and repeat with that mast as the next
//!   guess until it stops moving. One conversion is not enough: it measures
//!   the anchor width with the target tier still at the previous guess.
//! - [`TierTarget::GirdleThicknessMm`]/[`TierTarget::TableWidthMm`] (and their shares of the
//!   width, see "Shares of the width") resolve by
//!   bracketing the target tier's own mast around its seed ([`search::bisect_tier_mast`]),
//!   expanding geometrically until the resulting solid's measured girdle
//!   thickness/table width straddles the target, then bisecting to a tolerance of
//!   `1e-4` of the girdle width. [`TargetResolveError::CannotBracket`] when the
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
//! - Before its first turn a target tier sits at its seed ([`search::target_seed_mast`]): its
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
//! ([`search::Start::Revisit`]): one solve when the target still holds, and a bracket sized
//! from the measured slope when it does not.
//!
//! Targets that are still due after [`search::MAX_ROUNDS`] rounds have no common answer and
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
//! trial and gives up with [`TargetResolveError::Cancelled`] as soon as it is cancelled; each
//! trial solve carries the same cancellation, so a cancel also stops a trial in the middle of
//! its solve. The trials report no progress.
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
//! and converts it with `mm_per_unit(girdle_mm, anchor_width)`, which is `girdle_mm / anchor_width`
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
//! -- missing girdle width, or a target that cannot be bracketed -- has
//! somewhere real to go instead of panicking; see [`TargetResolveError`]'s own
//! [`std::fmt::Display`] impl for the status-strip sentence each variant renders
//! as.

pub(super) mod search;

use super::{Design, DesignSolveError, TierId};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetTierInput, SolveControl, SolveError, classify_blocks,
};
use search::{PendingTarget, Start, settle_turns, target_seed_mast};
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
    /// or the band's
    /// [`StoneProportions::girdle_thickness`](pleochroma::geometry::stone_metrics::StoneProportions::girdle_thickness)
    /// for a design without
    /// a girdle line. Ordinarily authored on the tier
    /// `pleochroma::geometry::meet_solver::classify_blocks` would call the
    /// girdle (angle at or near 90 degrees), but this resolves the same way
    /// regardless of which tier carries it (a crown or pavilion tier can only thin the
    /// girdle, see the module docs).
    GirdleThicknessMm(f64),
    /// "This design's table should be `_` mm wide" -- bisects the target
    /// tier's own mast until the table facet's own measured width (derived
    /// from
    /// [`StoneProportions::table_percent`](pleochroma::geometry::stone_metrics::StoneProportions::table_percent)
    /// and the solid's own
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
    /// The caller's [`SolveControl`] was cancelled, between two trial solves or in the middle
    /// of one.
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

    /// [`Self::resolved_meet_tier_inputs`], checking `control` before every trial solve and
    /// passing its cancellation into each trial's own solve.
    ///
    /// A cancelled `control` ends the resolution, at the next trial or inside the trial that
    /// runs, with [`TargetResolveError::Cancelled`]; the trials themselves report no progress.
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

/// Every tier's [`TierTarget`], keyed by [`TierId`]; see the module docs.
/// `pub` rather than `pub(crate)`: this module is private, so the two are equivalent,
/// and clippy's `redundant_pub_crate` prefers `pub`.
pub type TierTargetMap = BTreeMap<TierId, TierTarget>;
