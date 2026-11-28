//! [`Design::solve`] and [`Design::resolve_dirty`] -- deriving every tier's
//! mast from its authored [`MeetConstraint`]. See the parent module's doc
//! comment ("Scale anchoring") for the missing-anchor failure mode both gate
//! on via [`missing_anchor_blocks`].

use super::{Design, DesignSolveError, MissingAnchor, SolveMismatch};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetTierInput, SolveControl, SolveError, SolvedTier, classify_blocks,
    solve_meet_points, solve_meet_points_with,
};

// How many times this thread has called `Design::solve_with`: the test-only witness that a
// certified candidate is not solved again (read through `Design::solve_call_count`).
#[cfg(test)]
thread_local! {
    pub(super) static SOLVE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Design {
    /// Solves every tier's mast from its authored [`MeetConstraint`] via
    /// `pleochroma::geometry::meet_solver::solve_meet_points` -- the plain,
    /// no-external-verification entry point; the corpus's
    /// `solve_meet_points_verified` repair search costs tens to hundreds of pipeline
    /// re-runs per design, appropriate for offline corpus validation, not an
    /// editor's edit loop.
    ///
    /// # Errors
    ///
    /// [`DesignSolveError::MissingAnchor`] naming every block that has tiers but
    /// no explicit [`MeetConstraint::ScaleReference`] among them, rather than
    /// letting the solver's own internal `DEFAULT_PLAUSIBLE_SCALE` fallback
    /// silently stand in for a real dimension -- see the module docs.
    /// [`DesignSolveError::Target`] when [`Self::tier_targets`] is non-empty and
    /// a target could not be resolved (missing girdle diameter, or a target the
    /// bisection search in `crate::design::targets` could not bracket); every
    /// existing design has an empty `tier_targets`, so this can only be reached
    /// by a caller that has started authoring [`crate::design::TierTarget`]s.
    /// See [`DesignSolveError`]'s own [`std::fmt::Display`] impl for the
    /// status-strip sentence each case renders as.
    ///
    /// # More planes than the solver takes
    ///
    /// The solver counts six blank planes against its cap of 400, so a design with more
    /// than 394 facet planes cannot be solved. [`Self::solve`] then returns `Ok` with a
    /// result whose every meet-derived tier has the strategy
    /// [`pleochroma::geometry::meet_solver::SolveStrategy::Failed`] and a placeholder mast;
    /// a caller that must not show such a stone checks each tier's `strategy`.
    /// [`Self::solve_with`] reports the same case as
    /// [`DesignSolveError::Solve`] holding [`SolveError::TooManyPlanes`] instead, with or
    /// without authored targets.
    pub fn solve(&self) -> Result<Vec<SolvedTier>, DesignSolveError> {
        let control = SolveControl::default();
        let gear_teeth = self.meta.gear_teeth_abs();
        let inputs = match self.anchored_inputs(&control) {
            Ok(inputs) => inputs,
            // A trial of a target resolution hit the cap: same answer as a design without
            // targets above the cap.
            Err(DesignSolveError::Solve(SolveError::TooManyPlanes { .. })) => {
                return Ok(solve_meet_points(gear_teeth, &self.meet_tier_inputs()));
            }
            Err(e) => return Err(e),
        };
        match solve_meet_points_with(gear_teeth, &inputs, &control) {
            Ok(solved) => Ok(solved),
            // Above the solver's plane cap, `solve_meet_points` (unlike
            // `solve_meet_points_with`) returns an all-`Failed` result instead of an
            // error. Reproduce that here rather than surface the `_with`-only error.
            Err(SolveError::TooManyPlanes { .. }) => Ok(solve_meet_points(gear_teeth, &inputs)),
            Err(SolveError::Cancelled) => {
                unreachable!("SolveControl::default() never sets cancel")
            }
            // A non-finite angle/index/mast anywhere in the design -- surfaced
            // as a real error here too, never silently solved through.
            Err(e @ SolveError::NonFiniteInput { .. }) => Err(DesignSolveError::Solve(e)),
        }
    }

    /// Cancellable, progress-reporting sibling of [`Self::solve`] -- same
    /// derivation and same determinism guarantee (an unused `control`
    /// reproduces the mast list [`Self::solve`] would produce), but checks
    /// `control` at every cancel point `pleochroma::geometry::meet_solver`
    /// exposes and reports its progress -- see
    /// `pleochroma::geometry::meet_solver::solve_meet_points_with`'s own doc
    /// comment for exactly where.
    ///
    /// # Errors
    ///
    /// [`DesignSolveError::MissingAnchor`] under the same condition as
    /// [`Self::solve`] (checked after the targets are resolved, before the final solve
    /// starts), also when the design authors targets;
    /// [`DesignSolveError::Solve`] when the underlying solve, or the resolution of
    /// [`Self::tier_targets`] between two of its trial solves, is cancelled or
    /// exceeds `pleochroma::geometry::meet_solver`'s plane cap -- unlike
    /// [`Self::solve`], this surfaces the plane-cap case as a real error
    /// instead of silently falling back to an all-`Failed` result.
    /// [`DesignSolveError::Target`] for a target that cannot be resolved.
    pub fn solve_with(
        &self,
        control: &SolveControl<'_>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        let inputs = self.anchored_inputs(control)?;
        Ok(solve_meet_points_with(
            self.meta.gear_teeth_abs(),
            &inputs,
            control,
        )?)
    }

    /// The tiers as solver inputs with every target resolved
    /// ([`Self::resolved_meet_tier_inputs_with`], which checks `control` between its trial
    /// solves), after the missing-anchor check on the resolved constraints.
    fn anchored_inputs(
        &self,
        control: &SolveControl<'_>,
    ) -> Result<Vec<MeetTierInput>, DesignSolveError> {
        #[cfg(test)]
        SOLVE_CALLS.with(|calls| calls.set(calls.get() + 1));
        let inputs = self.resolved_meet_tier_inputs_with(control)?;
        let missing = missing_anchor_blocks(&inputs);
        if missing.is_empty() {
            Ok(inputs)
        } else {
            Err(DesignSolveError::MissingAnchor(MissingAnchor {
                blocks: missing,
            }))
        }
    }

    /// Solves the design after an edit that touched the tiers in `dirty`, given the masts
    /// `previous` of the design before it.
    ///
    /// This is [`Self::solve`] after a check that `previous` is aligned with
    /// [`Self::tiers`]. It re-solves every tier and neither `previous` nor `dirty` changes
    /// the result: the solver has no entry point that solves a subgraph, and a mast kept
    /// from `previous` would only be right for a tier the edit could not move, which the
    /// solver cannot tell apart from one it could (see [`crate::resolve`]'s module docs).
    /// The cost is that of [`Self::solve`].
    ///
    /// # Panics
    ///
    /// Panics if `previous` is not aligned with [`Self::tiers`]: one entry per tier, in
    /// the same order, from a prior solve of a design identical to `self` except at the
    /// positions `dirty` names. That holds for the index-preserving edits
    /// ([`Edit::ModifyTier`](crate::edit::Edit::ModifyTier),
    /// [`Edit::SetConstraint`](crate::edit::Edit::SetConstraint)), not for
    /// [`Edit::AddTier`](crate::edit::Edit::AddTier) or
    /// [`Edit::RemoveTier`](crate::edit::Edit::RemoveTier).
    /// [`Self::resolve_dirty_with`] returns [`DesignSolveError::Mismatch`] instead.
    ///
    /// # Errors
    ///
    /// As [`Self::solve`].
    pub fn resolve_dirty(
        &self,
        previous: &[SolvedTier],
        _dirty: &std::collections::BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        if let Err(m) = self.check_aligned(previous) {
            panic!(
                "resolve_dirty: `previous` ({} masts) is not aligned with this design's current \
                 {} tier(s) -- only valid after an index-preserving edit (ModifyTier/\
                 SetConstraint); AddTier/RemoveTier must use Self::solve instead",
                m.got_tiers, m.expected_tiers
            );
        }
        self.solve()
    }

    /// Cancellable, progress-reporting sibling of [`Self::resolve_dirty`]: returns
    /// [`DesignSolveError::Mismatch`] instead of panicking when `previous` is not aligned
    /// with [`Self::tiers`], and is otherwise [`Self::solve_with`] -- `previous` and
    /// `dirty` change nothing about the result, see [`Self::resolve_dirty`].
    ///
    /// # Errors
    ///
    /// [`DesignSolveError::Mismatch`] when `previous.len() != self.tiers.len()`
    /// (checked first, before anything else); otherwise as [`Self::solve_with`].
    pub fn resolve_dirty_with(
        &self,
        previous: &[SolvedTier],
        _dirty: &std::collections::BTreeSet<usize>,
        control: &SolveControl<'_>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.check_aligned(previous)?;
        self.solve_with(control)
    }

    /// `Ok` when `previous` has one entry per tier.
    const fn check_aligned(&self, previous: &[SolvedTier]) -> Result<(), SolveMismatch> {
        if previous.len() == self.tiers.len() {
            Ok(())
        } else {
            Err(SolveMismatch {
                expected_tiers: self.tiers.len(),
                got_tiers: previous.len(),
            })
        }
    }

    /// This design's tiers as [`MeetTierInput`]s, for [`Self::solve`] and for a
    /// caller that wants to run a different `pleochroma::geometry::meet_solver`
    /// entry point directly, e.g. `pleochroma-cut`'s "Deep Solve" action
    /// (`solve_meet_points_verified`), which this crate deliberately does not wrap
    /// itself (see [`Self::solve`]). `pub` for exactly that reason -- read-only, so
    /// exposing it adds no way to mutate a [`Design`] outside [`crate::edit::History`].
    #[must_use]
    pub fn meet_tier_inputs(&self) -> Vec<MeetTierInput> {
        self.tiers
            .iter()
            .enumerate()
            .map(|(index, t)| MeetTierInput {
                angle_deg: t.angle_deg,
                indices: t
                    .indices
                    .iter()
                    .map(|&position| self.solver_index(index, position))
                    .collect(),
                constraint: t.constraint.clone(),
                names: t.names().into_iter().map(str::to_string).collect(),
                pick: self.solver_pick(index),
            })
            .collect()
    }
}

/// Every crown/pavilion/girdle block present among `inputs` that has no explicit
/// [`MeetConstraint::ScaleReference`] tier of its own -- the exact predicate
/// [`Design::solve`] and [`Design::resolve_dirty`] both gate on, factored out to one
/// place so the two can never check different things.
fn missing_anchor_blocks(inputs: &[MeetTierInput]) -> Vec<Block> {
    let blocks = classify_blocks(inputs);
    [Block::Crown, Block::Pavilion, Block::Girdle]
        .into_iter()
        .filter(|&block| {
            let present = blocks.contains(&block);
            let anchored = inputs.iter().zip(&blocks).any(|(t, &b)| {
                b == block && matches!(t.constraint, MeetConstraint::ScaleReference(_))
            });
            present && !anchored
        })
        .collect()
}
