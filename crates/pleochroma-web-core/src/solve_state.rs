//! The last solve of the loaded design ([`SolveState`]) and the rule that keeps a finished solve
//! current after a step that only changed a finish.
//!
//! Plain data over [`DesignState`], no window and no DOM, so the rule is tested natively. The
//! page's `app::state::WebApp` holds one and forwards to it; the one thing the page adds is the
//! Deep Solve verdict's re-stamp, which it passes in as a function.

use crate::{design_state::DesignState, solve::TierWarning};
use pleochroma::geometry::{GpuFacetPlane, meet_solver::SolvedTier};
use std::time::Duration;

/// The last solve, stamped with the design generation it was computed against.
#[derive(Default)]
pub enum SolveState {
    /// Nothing solved since the design was loaded or last edited.
    #[default]
    NotSolved,
    /// A solve that succeeded (it may still describe a solid that does not close;
    /// `status`/`problem` say so).
    Solved {
        /// `EditorSession::current_generation` at solve time.
        generation: u64,
        /// One entry per tier, in tier order.
        tiers: Vec<SolvedTier>,
        /// `status_text_and_is_problem_from_solved`'s banner text.
        status: String,
        /// Whether `status` describes a problem.
        problem: bool,
        /// Wall time of the solve.
        took: Duration,
        /// The viewport planes built from `tiers` (what the renderer traces).
        planes: Vec<GpuFacetPlane>,
        /// The tier-tagged manufacturability warnings of this solve
        /// (`SolveOutcome::warnings`); the tier table tints their rows and lists them.
        warnings: Vec<TierWarning>,
    },
    /// A solve that failed (a missing scale anchor, an unresolvable target).
    Failed {
        /// `EditorSession::current_generation` at solve time.
        generation: u64,
        /// The solver's own message.
        message: String,
    },
}

/// Which history step just ran, for [`SolveState::keep_after_step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    /// A new edit through the session (`EditorSession::apply`).
    Applied,
    /// A redo: the edit it ran is the newest one on the undo stack.
    Redone,
    /// An undo: the edit it took back is the newest one on the redo stack.
    Undone,
}

impl SolveState {
    /// The cached solve's tiers when it matches `generation`, the design's current one.
    #[must_use]
    pub fn current_solved(&self, generation: Option<u64>) -> Option<&[SolvedTier]> {
        match (self, generation) {
            (
                Self::Solved {
                    generation, tiers, ..
                },
                Some(current),
            ) if *generation == current => Some(tiers),
            _ => None,
        }
    }

    /// Keeps a finished solve current after the step `design` just took, when that step only
    /// changed a finish (`Edit::keeps_masts`: render effects, material, frosting, surface, note,
    /// RI range, crystal-axis plan). Such an edit moves no mast and no plane, so the solve is
    /// re-stamped to the new generation instead of the design reading "Not solved since the last
    /// edit". Returns whether it was kept.
    ///
    /// Only a `Solved` record exactly one generation behind (this step is the only edit since the
    /// solve) with the design's tier count is re-stamped; a stale or failed design, a solve from
    /// older edits and every edit that moves masts stay as they were. A shown Deep Solve verdict
    /// is re-stamped too, whatever the solve's state: it checks geometry only, which this step did
    /// not change (unless the step changed the printed proportions it compares with).
    /// `keep_deep_solve(before, now)` does that for the page, with the generation the step left
    /// and the one it reached. Everything else keyed by the generation (the views, the table
    /// rows, the figures and verdict, the live scene, the Optimize result) still sees a new
    /// generation and re-runs, as haze and material change what they score.
    ///
    /// Call it once, right after the step, before the views and the auto-solve look at the state.
    /// [`StepKind`] says which history entry holds the edit the step ran.
    pub fn keep_after_step(
        &mut self,
        design: Option<&DesignState>,
        step: StepKind,
        keep_deep_solve: impl FnOnce(u64, u64),
    ) -> bool {
        let Some(design) = design else {
            return false;
        };
        let history = design.session.history();
        let edit = match step {
            // A fresh edit clears the redo stack; anything else with redo steps left is not
            // known to be the newest edit (it may be an undo), so it is not trusted.
            StepKind::Applied if history.can_redo() => None,
            StepKind::Applied | StepKind::Redone => history.peek_undo(),
            StepKind::Undone => history.peek_redo(),
        };
        if !edit.is_some_and(pleochroma_cut_core::Edit::keeps_masts) {
            return false;
        }
        Self::keep_deep_solve_current(design, keep_deep_solve);
        self.restamp(design)
    }

    /// Keeps a finished solve current after a History-tab jump that walked `finish_only` steps
    /// only (`JumpOutcome::finish_only`: every step crossed, either direction, was a finish
    /// edit). A jump bumps the generation once however many steps it walked, so the same
    /// "exactly one generation behind" rule as for a single edit applies. Returns whether the
    /// solve was kept; call it once, right after the jump, and only when the jump succeeded and
    /// moved. `keep_deep_solve` is as for [`Self::keep_after_step`].
    pub fn keep_after_jump(
        &mut self,
        design: Option<&DesignState>,
        finish_only: bool,
        keep_deep_solve: impl FnOnce(u64, u64),
    ) -> bool {
        let Some(design) = design else {
            return false;
        };
        if finish_only {
            Self::keep_deep_solve_current(design, keep_deep_solve);
        }
        finish_only && self.restamp(design)
    }

    /// Tells the page to re-stamp a shown Deep Solve verdict one generation forward, unless the
    /// step changed the printed proportions the verdict compares with.
    fn keep_deep_solve_current(design: &DesignState, keep_deep_solve: impl FnOnce(u64, u64)) {
        if design.session.printed_proportions_just_changed() {
            return;
        }
        let now = design.session.current_generation();
        keep_deep_solve(now.saturating_sub(1), now);
    }

    /// Re-stamps a `Solved` record exactly one generation behind the session, with the design's
    /// tier count, to the current generation.
    fn restamp(&mut self, design: &DesignState) -> bool {
        let session = &design.session;
        let current = session.current_generation();
        match self {
            Self::Solved {
                generation, tiers, ..
            } if generation.checked_add(1) == Some(current)
                && tiers.len() == session.design.tiers.len() =>
            {
                *generation = current;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
