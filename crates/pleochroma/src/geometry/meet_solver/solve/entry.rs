//! The two public entry points: [`solve_meet_points`] (plain) and
//! [`solve_meet_points_with`] (cancellable, progress-reporting).

use std::collections::BTreeMap;

use super::{
    super::{MeetTierInput, SolveControl, SolveError, SolvedTier, SolvedTierFacts},
    context::SolveContext,
};

/// Attempts to solve each tier's mast distance from vertex incidence.
///
/// To reconstruct a known design, provide a finite, positive
/// [`MeetConstraint::ScaleReference`](super::super::MeetConstraint::ScaleReference)
/// in every populated block (crown, pavilion and girdle). Meets alone leave
/// block placement and scale undetermined. This solver can still return a mast
/// based on a prior or an estimate when a reference is missing. Check the
/// anchors before solving when reconstruction requires these dimensions.
///
/// Inspect [`SolvedTier::mast_observation`] for estimates and failures. Use
/// [`solve_meet_points_with_facts`] to check whether the final geometry
/// satisfies all named references. See the module docs for the full algorithm.
///
/// `gear_teeth_abs` is the index wheel's tooth count (see
/// [`pleochroma_formats::asc::AscSchedule::gear_teeth_abs`]). `tiers` must be in the
/// schedule's own file order: phase 1's dependency-order pass
/// (see the module docs' "Solving strategy") walks tiers in this same
/// file order and its result depends on it -- permuting the tier list changes
/// which mast a `DependencyOrder`-strategy tier solves to, not just the
/// order of the returned [`SolvedTier`]s. This is why
/// `Design::apply_edit(Edit::MoveTier { .. })` (in `pleochroma-cut-core`,
/// outside this crate) re-solves after moving a tier rather than reusing the
/// previous solve's masts.
///
/// Deterministic: two calls with identical inputs produce identical outputs. No
/// hashed iteration and no convex-hull library anywhere in this path.
///
/// Latency: `O(P^4)` per refinement sweep in the plane count `P` (`O(P^3)` triples, each
/// checked against every plane); see the
/// module docs' "Cost envelope" section. Never
/// cancels and reports no progress -- see [`solve_meet_points_with`] for
/// that; this is a thin wrapper passing a no-op [`SolveControl`]. Above
/// [`super::super::MAX_PLANES`], and for a tier carrying a non-finite angle, index or mast, it returns an
/// all-[`SolveStrategy::Failed`](super::super::SolveStrategy::Failed) result (a finite
/// anchor keeps its given mast) instead of an error; each tier's `detail` names the reason.
#[must_use]
pub fn solve_meet_points(gear_teeth_abs: u32, tiers: &[MeetTierInput]) -> Vec<SolvedTier> {
    match solve_meet_points_with(gear_teeth_abs, tiers, &SolveControl::default()) {
        Ok(solved) => solved,
        Err(
            err @ (SolveError::TooManyPlanes { .. }
            | SolveError::NonFiniteInput { .. }
            | SolveError::InvalidGear { .. }),
        ) => super::context::refused_tiers(tiers, &err),
        Err(SolveError::Cancelled) => {
            unreachable!("SolveControl::default() never sets cancel")
        }
    }
}

/// Cancellable, progress-reporting sibling of [`solve_meet_points`].
///
/// Same algorithm and same determinism guarantee: an unused `control`, i.e.
/// [`SolveControl::default`], reproduces [`solve_meet_points`] exactly, bit
/// for bit. Checks `control` at every cancel point (see the module docs,
/// "Cancellation and progress") and reports a [`SolveProgress`](super::super::SolveProgress)
/// at every point that has one.
///
/// # Errors
///
/// [`SolveError::NonFiniteInput`] when any tier carries a non-finite (NaN or
/// infinite) `angle_deg`, index, or `ScaleReference` mast (checked before any
/// solving starts, so this returns immediately -- see that variant's doc
/// comment for why); [`SolveError::TooManyPlanes`] when the design has more
/// than [`super::super::MAX_PLANES`] facet-plane instances; [`SolveError::Cancelled`] the
/// first time `control`'s cancel flag is observed set.
pub fn solve_meet_points_with(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    control: &SolveControl<'_>,
) -> Result<Vec<SolvedTier>, SolveError> {
    solve_meet_points_with_facts(gear_teeth_abs, tiers, control).map(|(solved, _)| solved)
}

/// [`solve_meet_points_with`] plus, per tier, the facts behind the [`SolvedTier::detail`]
/// prose as data ([`SolvedTierFacts`]). The solved tiers are the same bit for bit.
///
/// # Errors
///
/// Exactly those of [`solve_meet_points_with`].
pub fn solve_meet_points_with_facts(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    control: &SolveControl<'_>,
) -> Result<(Vec<SolvedTier>, Vec<SolvedTierFacts>), SolveError> {
    let ctx = SolveContext::prepare(gear_teeth_abs, tiers, control)?;
    let result = ctx.run_pipeline(&BTreeMap::new(), &BTreeMap::new(), control)?;
    ctx.finish(&result, control)
}
