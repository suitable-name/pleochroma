//! The solid-preview replan handshake.
//!
//! It converts an already-solved mast list into viewport planes and stashes the design snapshot
//! a matching preview frame will consume. A partial ("one edit behind") frame is not replanned
//! a second time: the pipeline keeps the stone and the status until the next solvable edit.

use super::runtime::RUNTIME;
use pleochroma::geometry::{ToolPrimitive, meet_solver::SolvedTier};
use pleochroma_cut_core::{Design, design::ToolPlacements};
use std::sync::Arc;

// The solved-masts-to-viewport-planes conversion lives in
// `pleochroma_editor::solve_policy`, shared with the web app.
pub(in crate::gui::editor) use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;

/// The concave tools, and each one's `(concave tier, placement)`, that go with
/// [`design_to_gpu_planes_from_solved`]'s planes.
///
/// `solved` is `None` when the design does not solve. A planar design returns empty
/// vectors. If the tiers do not resolve, the tools are empty too, since a flat stone is
/// accurate and a partial set of tools is not. The manufacturability warnings explain why.
#[must_use]
pub(in crate::gui::editor) fn design_to_gpu_tools_from_solved(
    design: &Design,
    solved: Option<&[SolvedTier]>,
) -> (Vec<ToolPrimitive>, ToolPlacements) {
    if design.concave_tiers.is_empty() {
        return (Vec::new(), Vec::new());
    }
    solved
        .and_then(|solved| design.concave_tools_from_solved(solved).ok())
        .unwrap_or_default()
}

/// Records `design` with the `generation` it was snapshotted at. Called by
/// `view::submit_preview_replan` on every replan. See [`take_matching_design`] for the reader.
pub(in crate::gui::editor) fn stash_current_design(generation: u64, design: Arc<Design>) {
    RUNTIME.with_mut(|rt| {
        rt.of_design.current_design = Some((generation, design));
    });
}

/// Returns the design that [`stash_current_design`] recorded for the stone of `generation`,
/// when a solid-preview frame naming it lands. Returns `None` when an edit has moved the
/// design past it; the caller then changes nothing.
///
/// The match is consumed (`Option::take`). Later reprojected frames repeat the same
/// generation, and a rebuild on each would be redundant. A match also drops the pending
/// auto-solve debounce, since it would only recompute the masts this frame already has.
/// Background dispatches are left alone; their own generation checks still apply.
pub(in crate::gui::editor) fn take_matching_design(generation: u64) -> Option<Arc<Design>> {
    RUNTIME.with_mut(|rt| {
        let same_stone = rt.of_design.same_stone;
        let is_match = rt
            .of_design
            .current_design
            .as_ref()
            .is_some_and(|(stashed_generation, _)| {
                same_stone.now(*stashed_generation) == same_stone.now(generation)
            });
        if !is_match {
            return None;
        }
        // An edit whose refresh asks for no replan of its own (one solved in the background)
        // leaves the older stash standing: its frame describes a design the editor has left.
        let left_behind = rt
            .editor_state
            .as_ref()
            .and_then(|state| Some(state.try_borrow().ok()?.current_generation()))
            .is_some_and(|live| live > same_stone.now(generation));
        if left_behind {
            return None;
        }
        let (_, design) = rt.of_design.current_design.take()?;
        rt.of_design.debounce = None;
        // Kept for [`design_of_generation`]: the frame that took the stash files its masts
        // after this call, and the cache entry names the design they were solved for.
        rt.of_design.taken_design = Some((generation, Arc::clone(&design)));
        Some(design)
    })
}

/// The design the solve of `generation` ran against, while the editor still knows it: the
/// stash [`stash_current_design`] holds for that generation, or the one
/// [`take_matching_design`] has just taken. `None` once the editor has moved on. A cache entry
/// filed with this design lets a replan of an edit that does not touch the solve skip the
/// solve (`view::viewport`'s `replan_basis_for_cache`).
pub(in crate::gui::editor) fn design_of_generation(generation: u64) -> Option<Arc<Design>> {
    RUNTIME.with(|rt| {
        let same_stone = rt.of_design.same_stone;
        let wanted = same_stone.now(generation);
        let stashed = rt
            .of_design
            .current_design
            .as_ref()
            .filter(|(stashed_generation, _)| same_stone.now(*stashed_generation) == wanted)
            .map(|(_, design)| Arc::clone(design));
        stashed.or_else(|| {
            rt.of_design
                .taken_design
                .as_ref()
                .filter(|(taken_generation, _)| same_stone.now(*taken_generation) == wanted)
                .map(|(_, design)| Arc::clone(design))
        })
    })
}
