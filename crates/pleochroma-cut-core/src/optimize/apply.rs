//! Turns an [`super::OptimizeOutcome`] or a ranked [`super::OptimizeCandidate`] into
//! undoable `History` edits, through [`apply_optimize_outcome`], [`apply_optimize_result`]
//! and [`apply_optimize_candidate`].
//!
//! The parent module's "`History` remains the sole mutator" section explains why
//! [`super::optimize_design`] itself never mutates a [`Design`].

use super::{
    options::{OptimizeCandidate, OptimizeResult},
    search::OptimizeOutcome,
};
use crate::{
    design::Design,
    edit::{EditError, History},
};

#[cfg(doc)]
use crate::edit::Edit;

/// Apply the exact accepted state in one undo step, including pinned depths and
/// relation followers.
///
/// Source identity, parameter freshness and the production geometry gate are checked
/// before History is touched. Returns changed tier count.
///
/// # Errors
/// Missing/stale provenance or an invalid geometric change returns `EditError`.
/// Use `materialize_outcome` when detailed preservation diagnostics are needed.
pub fn apply_optimize_outcome(
    history: &mut History,
    design: &mut Design,
    outcome: &OptimizeOutcome,
) -> Result<usize, EditError> {
    let (_, edit, count) = super::materialize_outcome(design, outcome)
        .map_err(|error| error.into_edit_error(design.tiers.len()))?;
    if count > 0 {
        history.apply_labeled(design, edit, &optimize_label(count))?;
    }
    Ok(count)
}

/// The words the history shows for an applied Optimize result that changed `count` tiers.
///
/// Examples: `Optimize 1 tier`, `Optimize 3 tiers`. Every apply path of this module labels its step
/// with it, so each front end lists, hints and logs the same name.
#[must_use]
pub fn optimize_label(count: usize) -> String {
    format!(
        "Optimize {count} {}",
        if count == 1 { "tier" } else { "tiers" }
    )
}

/// Applies an [`OptimizeResult`]'s best result to `design` through `history`.
///
/// It applies the `outcome.changes` angle changes and the `mast_changes` that go with them
/// as ONE [`Edit::Batch`] (one undo step, exact undo).
///
/// Same all-or-nothing contract and stale guard as [`apply_optimize_outcome`], extended
/// to masts: a mast change is stale unless its tier is still a `ScaleReference` tier
/// whose mast is bit-for-bit `from_mast`. A tier with both an angle and a mast change
/// becomes one `ModifyTier` edit. Returns the number of tiers changed.
///
/// A design with tier relations is left satisfying them: every tier that follows a
/// relation moves to the angle its relation gives once the changes are in, inside the
/// same batch, so one undo restores everything. Those tiers are counted in the returned
/// number.
///
/// # Errors
///
/// Returns [`crate::edit::EditError`] for the first change whose tier is gone or no longer
/// carries the angle or mast the change started from. When the relations cannot be worked
/// out after the changes, or the geometry gate refuses, the error is about the whole design
/// ([`EditError::whole_design`]). Either way `design` is not mutated.
pub fn apply_optimize_result(
    history: &mut History,
    design: &mut Design,
    result: &OptimizeResult,
) -> Result<usize, EditError> {
    super::materialize::preflight(design, &result.outcome.changes, &result.mast_changes)
        .map_err(|error| error.into_edit_error(design.tiers.len()))?;
    let Some(source) = &result.outcome.provenance else {
        return Err(EditError::whole_design(design.tiers.len()));
    };
    if source.masts
        != result
            .mast_changes
            .iter()
            .map(|m| (m.index, m.from_mast, m.to_mast))
            .collect::<Vec<_>>()
    {
        return Err(EditError::whole_design(design.tiers.len()));
    }
    if let Some(candidate) = result.candidates.first() {
        if candidate.provenance.as_ref() != Some(source)
            || candidate.changes != result.outcome.changes
            || candidate.mast_changes != result.mast_changes
        {
            return Err(EditError::whole_design(design.tiers.len()));
        }
        return apply_optimize_candidate(history, design, candidate);
    }
    apply_optimize_outcome(history, design, &result.outcome)
}

/// Applies one ranked [`OptimizeCandidate`] -- its angle changes and mast changes -- to
/// `design` through `history`, exactly like [`apply_optimize_result`] does for the best
/// one.
///
/// # Errors
///
/// As [`apply_optimize_result`].
pub fn apply_optimize_candidate(
    history: &mut History,
    design: &mut Design,
    candidate: &OptimizeCandidate,
) -> Result<usize, EditError> {
    let (_, edit, count) = super::materialize_candidate(design, candidate)
        .map_err(|error| error.into_edit_error(design.tiers.len()))?;
    if count > 0 {
        history.apply_labeled(design, edit, &optimize_label(count))?;
    }
    Ok(count)
}
