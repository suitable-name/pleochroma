//! [`SolveMismatch`] -- the fallible counterpart to the `previous`/`solved`
//! length-alignment `panic!`s [`super::Design::resolve_dirty`],
//! [`super::Design::to_asc_schedule_from_solved`],
//! and [`super::Design::planes_through_tier`] raise directly -- and
//! [`DesignSolveError`], the combined error [`super::Design::solve_with`] and
//! [`super::Design::resolve_dirty_with`] return.
//!
//! Each panicking method above wraps a fallible sibling and panics, with a message built from
//! the [`SolveMismatch`] counts, where the sibling returns that error.

use super::{MissingAnchor, TargetResolveError};
use pleochroma::geometry::meet_solver::SolveError;

/// A tier list (`previous`/`solved`) was not aligned with `design.tiers`.
///
/// The length mismatch that [`super::Design::resolve_dirty`],
/// [`super::Design::to_asc_schedule_from_solved`],
/// [`super::Design::planes_through_tier`] `panic!` on directly, and that
/// [`super::Design::try_cutting_sheet`] returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveMismatch {
    /// `design.tiers.len()` at the time of the call -- what the tier list
    /// needed to have.
    pub expected_tiers: usize,
    /// The length of the tier list the caller actually supplied.
    pub got_tiers: usize,
}

impl std::fmt::Display for SolveMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "tier list has {} entries, but this design currently has {} tier(s) -- only valid \
             for a list this exact design (or one that differs only via ModifyTier/\
             SetConstraint) actually produced",
            self.got_tiers, self.expected_tiers
        )
    }
}

impl std::error::Error for SolveMismatch {}

/// Every way [`super::Design::solve_with`]/[`super::Design::resolve_dirty_with`]
/// can fail to produce a mast list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignSolveError {
    /// A geometric optimization baseline or candidate could not preserve its original meets.
    Preservation(crate::meet_preservation::PreservationViolation),
    /// See [`MissingAnchor`].
    MissingAnchor(MissingAnchor),
    /// `previous` was not aligned with `self.tiers` -- see [`SolveMismatch`].
    /// Only [`super::Design::resolve_dirty_with`] can return this;
    /// [`super::Design::solve_with`] takes no such list.
    Mismatch(SolveMismatch),
    /// The solve itself was cancelled, or exceeded
    /// `pleochroma::geometry::meet_solver`'s plane cap -- see
    /// [`pleochroma::geometry::meet_solver::SolveError`].
    Solve(SolveError),
    /// A [`crate::design::TierTarget`] could not be resolved to a mast before
    /// solving -- see [`TargetResolveError`]. Only returned when
    /// [`super::Design::tier_targets`] is non-empty.
    Target(TargetResolveError),
    /// A pose worker thread of an optical sweep could not be started, so the optimizer scored
    /// nothing; see [`pleochroma::color::metrics::WorkerSpawnError`].
    WorkerSpawn(pleochroma::color::metrics::WorkerSpawnError),
}

impl std::fmt::Display for DesignSolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Preservation(e) => write!(f, "{e}"),
            Self::MissingAnchor(e) => write!(f, "{e}"),
            Self::Mismatch(e) => write!(f, "{e}"),
            Self::Solve(e) => write!(f, "{e}"),
            Self::Target(e) => write!(f, "{e}"),
            Self::WorkerSpawn(e) => write!(f, "{e}"),
        }
    }
}

impl DesignSolveError {
    /// Whether the solve stopped because its caller cancelled it, in whichever stage saw the
    /// cancel flag: the meet solve, the meet-preservation search or a target search.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Solve(SolveError::Cancelled)
                | Self::Preservation(crate::meet_preservation::PreservationViolation::Cancelled)
                | Self::Target(TargetResolveError::Cancelled)
        )
    }
}

impl std::error::Error for DesignSolveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Preservation(e) => Some(e),
            Self::MissingAnchor(e) => Some(e),
            Self::Mismatch(e) => Some(e),
            Self::Solve(e) => Some(e),
            Self::Target(e) => Some(e),
            Self::WorkerSpawn(e) => Some(e),
        }
    }
}

impl From<pleochroma::color::metrics::WorkerSpawnError> for DesignSolveError {
    fn from(e: pleochroma::color::metrics::WorkerSpawnError) -> Self {
        Self::WorkerSpawn(e)
    }
}

impl From<MissingAnchor> for DesignSolveError {
    fn from(e: MissingAnchor) -> Self {
        Self::MissingAnchor(e)
    }
}

impl From<SolveMismatch> for DesignSolveError {
    fn from(e: SolveMismatch) -> Self {
        Self::Mismatch(e)
    }
}

impl From<SolveError> for DesignSolveError {
    fn from(e: SolveError) -> Self {
        Self::Solve(e)
    }
}

/// A target resolution that failed because the design itself does not solve (a missing anchor,
/// the plane cap) or was cancelled is that solve's own error, not a target error: a caller
/// that matches [`DesignSolveError::MissingAnchor`] or
/// [`DesignSolveError::Solve`] sees it whether the design authors targets or not.
impl From<TargetResolveError> for DesignSolveError {
    fn from(e: TargetResolveError) -> Self {
        match e {
            TargetResolveError::Cancelled => Self::Solve(SolveError::Cancelled),
            TargetResolveError::Anchor(inner) => *inner,
            other => Self::Target(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meet_preservation::PreservationViolation;

    #[test]
    fn a_cancelled_solve_is_recognised_in_every_stage() {
        assert!(DesignSolveError::Solve(SolveError::Cancelled).is_cancelled());
        assert!(DesignSolveError::Preservation(PreservationViolation::Cancelled).is_cancelled());
        assert!(DesignSolveError::Target(TargetResolveError::Cancelled).is_cancelled());
    }

    #[test]
    fn a_real_solve_failure_is_not_a_cancel() {
        let error = DesignSolveError::Mismatch(SolveMismatch {
            expected_tiers: 1,
            got_tiers: 2,
        });
        assert!(!error.is_cancelled());
    }
}
