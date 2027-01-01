//! [`Design::solve`] and [`Design::resolve_dirty`] -- deriving every tier's
//! mast from its authored [`MeetConstraint`]. See the parent module's doc
//! comment ("Scale anchoring") for the missing-anchor failure mode both gate
//! on via [`missing_anchor_blocks`].

use std::sync::atomic::{AtomicBool, Ordering};

use super::{Design, DesignSolveError, MissingAnchor, ScheduleMeta, SolveMismatch};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetTierInput, SolveControl, SolveError, SolvedTier, classify_blocks,
    exceeds_plane_cap, solve_meet_points, solve_meet_points_with,
};

// How many times this thread has solved a design (`Design::solve`, `Design::solve_with` and
// the `resolve_dirty` pair, which run through them): the test-only witness that a
// certified candidate is not solved again (read through `Design::solve_call_count`).
#[cfg(any(test, feature = "test-fixtures"))]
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
    /// a target could not be resolved (missing girdle width, or a target the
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
        self.solve_with_cap_fallback(&SolveControl::default())
    }

    /// The ordinary solve, including the plane-limit fallback, with cancellation.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::solve`], or [`SolveError::Cancelled`] when stopped.
    pub fn solve_while(&self, cancel: &AtomicBool) -> Result<Vec<SolvedTier>, DesignSolveError> {
        if cancel.load(Ordering::Acquire) {
            return Err(DesignSolveError::Solve(SolveError::Cancelled));
        }
        let solved = self.solve_with_cap_fallback(&SolveControl::with_cancel(cancel));
        if cancel.load(Ordering::Acquire) {
            return Err(DesignSolveError::Solve(SolveError::Cancelled));
        }
        solved
    }

    fn solve_with_cap_fallback(
        &self,
        control: &SolveControl<'_>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        let gear_teeth = self.meta.gear_teeth_abs();
        let inputs = match self.anchored_inputs(control) {
            Ok(inputs) => inputs,
            // A trial of a target resolution hit the cap: same answer as a design without
            // targets above the cap.
            Err(DesignSolveError::Solve(SolveError::TooManyPlanes { .. })) => {
                return Ok(solve_meet_points(gear_teeth, &self.meet_tier_inputs()));
            }
            Err(e) => return Err(e),
        };
        match solve_meet_points_with(gear_teeth, &inputs, control) {
            Ok(solved) => Ok(solved),
            // Above the solver's plane cap, `solve_meet_points` (unlike
            // `solve_meet_points_with`) returns an all-`Failed` result instead of an
            // error. Reproduce that here rather than surface the `_with`-only error.
            Err(SolveError::TooManyPlanes { .. }) => Ok(solve_meet_points(gear_teeth, &inputs)),
            Err(e) => Err(DesignSolveError::Solve(e)),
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

    /// Whether the design holds more facet-plane instances than the solver takes, so that
    /// [`Self::solve_with`] would answer [`SolveError::TooManyPlanes`] (once its other checks
    /// pass). Decided from the tiers' indices alone, with no solve: the count the solver
    /// refuses by (`pleochroma::geometry::meet_solver::exceeds_plane_cap`), on the inputs
    /// [`Self::meet_tier_inputs`] hands it. A target resolution moves angles, never indices.
    #[must_use]
    pub fn exceeds_plane_cap(&self) -> bool {
        exceeds_plane_cap(&self.meet_tier_inputs())
    }

    /// The tiers as solver inputs with every target resolved
    /// ([`Self::resolved_meet_tier_inputs_with`], which checks `control` between its trial
    /// solves), after the missing-anchor check on the resolved constraints.
    fn anchored_inputs(
        &self,
        control: &SolveControl<'_>,
    ) -> Result<Vec<MeetTierInput>, DesignSolveError> {
        #[cfg(any(test, feature = "test-fixtures"))]
        SOLVE_CALLS.with(|calls| calls.set(calls.get() + 1));
        let inputs = match self.resolved_meet_tier_inputs_with(control) {
            Ok(inputs) => inputs,
            Err(error) => {
                let error = DesignSolveError::from(error);
                // The resolution's trial solves hit the plane cap before the anchor check
                // could run: a design without targets answers MissingAnchor first, so this
                // one does too.
                if matches!(
                    error,
                    DesignSolveError::Solve(SolveError::TooManyPlanes { .. })
                ) {
                    let missing = missing_anchor_blocks(&self.inputs_with_targets_anchored());
                    if !missing.is_empty() {
                        return Err(DesignSolveError::MissingAnchor(MissingAnchor {
                            blocks: missing,
                        }));
                    }
                }
                return Err(error);
            }
        };
        let missing = missing_anchor_blocks(&inputs);
        if missing.is_empty() {
            Ok(inputs)
        } else {
            Err(DesignSolveError::MissingAnchor(MissingAnchor {
                blocks: missing,
            }))
        }
    }

    /// The tiers as solver inputs with every tier that carries a target counted as anchored,
    /// as it is once its target has resolved to a [`MeetConstraint::ScaleReference`]: the
    /// view the missing-anchor check needs when the resolution itself cannot run.
    fn inputs_with_targets_anchored(&self) -> Vec<MeetTierInput> {
        let mut anchored = self.clone();
        for index in 0..anchored.tiers.len() {
            if self.tier_target(index).is_some() {
                anchored.tiers[index].constraint = MeetConstraint::ScaleReference(0.0);
            }
        }
        anchored.meet_tier_inputs()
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

    /// Whether `self` and `other` have the same masts: every input of [`Self::solve`] is
    /// equal.
    ///
    /// That is the tiers ([`Self::tiers`], an angle compared with its sign, so a culet is
    /// not a table) and everything [`Self::solve_inputs_match_outside_tiers`] compares.
    /// A caller that holds the masts of `other` can reuse them for `self` exactly when
    /// this is true; the planes, the tools and every other output are rebuilt from the
    /// masts and the design, so they need no such test.
    #[must_use]
    pub fn solves_like(&self, other: &Self) -> bool {
        self.tiers == other.tiers && self.solve_inputs_match_outside_tiers(other)
    }

    /// Whether every input of [`Self::solve`] that is not a tier is equal in `self` and
    /// `other`: the index gear (teeth, index offset, symmetry order, mirror), the
    /// preform and its offset, the girdle width, the tier targets, the cheater
    /// offsets, the corner picks and the concave tiers with their frame.
    ///
    /// The list is conservative: an input the solver may not read today (the preform,
    /// the cheater offsets, the concave tiers) is still compared, so a later change of
    /// the solve cannot silently serve stale masts. Floats compare by their bits, so a
    /// signed zero or any change of the index offset, however small, counts.
    ///
    /// Both designs are destructured without a catch-all, so a new [`Design`] field does
    /// not compile until it is classified here as a solve input or not.
    #[must_use]
    pub fn solve_inputs_match_outside_tiers(&self, other: &Self) -> bool {
        let Self {
            preform,
            meta,
            tiers: _,
            girdle_diameter_mm,
            preform_y_offset,
            cheater_offsets_deg,
            tier_notes: _,
            material: _,
            tier_ids: _,
            next_tier_id: _,
            tier_targets: _,
            concave_tiers,
            concave_frame,
            concave_tier_ids: _,
            // The angles a relation drives are stored on the tiers, which `solves_like`
            // compares.
            tier_relations: _,
            tier_frosting: _,
            tier_surfaces: _,
            tier_meet_picks: _,
            render_effects: _,
            crystal_axis_plan: _,
            ri_range_choice: _,
            file_extras: _,
        } = self;
        let ScheduleMeta {
            gemcad_version: _,
            gear_teeth,
            gear_index_offset,
            symmetry_order,
            mirror,
            refractive_index: _,
            headers: _,
            footnotes: _,
        } = meta;
        let bits = |value: Option<f64>| value.map(f64::to_bits);
        *preform == other.preform
            && *gear_teeth == other.meta.gear_teeth
            && gear_index_offset.to_bits() == other.meta.gear_index_offset.to_bits()
            && *symmetry_order == other.meta.symmetry_order
            && *mirror == other.meta.mirror
            && bits(*girdle_diameter_mm) == bits(other.girdle_diameter_mm)
            && preform_y_offset.to_bits() == other.preform_y_offset.to_bits()
            && *cheater_offsets_deg == other.cheater_offsets_deg
            && self.tier_targets_by_position() == other.tier_targets_by_position()
            && self.tier_meet_picks_eq(other)
            && *concave_tiers == other.concave_tiers
            && *concave_frame == other.concave_frame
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
