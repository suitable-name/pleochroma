//! Wires `super::super::retarget` (the "Retarget for material" proposal
//! builder/applier) and `ui/components/retarget_dialog.slint` into the editor --
//! `setup_*` functions, one per `RetargetDialog`/`EditorView` callback, mirroring
//! `solve_actions`'s Optimize callbacks in shape.
//!
//! # Where the target material comes from
//!
//! [`material::resolve_target_selection`] resolves the proposal's TARGET from
//! `RetargetModel`'s OWN `target_material_index`/`target_ri_override_text`
//! properties, NOT from `state.design.material` or the design settings panel's
//! combo: this dialog owns its target end to end, seeded from the design's current
//! material on `open()` (see [`proposal::setup_retarget_open_callback`]) and changed
//! only by this dialog's own picker. `retarget::apply` still only ever produces
//! `Edit::RetargetAngles` -- see [`apply::setup_retarget_apply_callback`] for how a
//! target material change actually reaches `design.material`.
//!
//! # Optimize is a search the cutter starts, and it runs off the UI thread
//!
//! Shift mode is pure angle arithmetic and stays synchronous. Optimize searches every crown
//! and pavilion angle in a range the cutter picks (`pleochroma_editor::retarget::search`),
//! which takes seconds to minutes, so it runs on a worker thread of [`optimize_run`] only
//! after the Search button is pressed. A picked candidate is copied into [`RETARGET_ASYNC`]'s
//! `pending` proposal and into [`check_run`]'s slot, so Apply and the comparison treat it
//! like a Shift result. [`RETARGET_ASYNC`] is state of the window on Slint's event loop
//! thread (`window_local!`). The worker's completion handler is `Send` and cannot capture the
//! editor state, so it hands the report back through `upgrade_in_event_loop`.
//!
//! # Shift mode's validity check runs off the UI thread too
//!
//! Judging a Shift plan (does the stone still close, keep its girdle and table) needs two
//! solves and optical traces. [`check_run`] runs that on a worker thread behind a serial
//! guard and keeps the verdict, re-anchored masts and optical table in its own
//! window state. Apply is disabled while the verdict is `Checking...` or `Not valid`.
//! [`apply::setup_retarget_apply_callback`] applies the same gate to the Return key.
//! Compare stays available for an invalid change.
//!
//! # Slint-free view-model split, for testability
//!
//! [`proposal_view::plan_view`]/[`proposal_view::candidate_row_views`]/
//! [`material::resolve_target_selection`]/[`apply::apply_pending_retarget`] take and
//! return only plain Rust types, so this group's `tests` module can exercise the
//! actual decision logic directly. The `push_*` functions of [`proposal_view`], its
//! `string_model` and `shown_target_options` are the ones that touch Slint types; they only
//! copy.
//!
//! # Module layout
//!
//! Split by concern: [`material`] (target material resolution/display),
//! [`proposal_view`] (the Slint-free proposal view model and its `push_*`
//! renderers), [`proposal`] (the open/proposal-changed callbacks and Shift mode's
//! own synchronous rebuild), [`check_run`] (Shift mode's off-thread validity check and
//! optical comparison), [`optimize_run`] (the Optimize search, its progress, its candidates
//! and the pick of one), [`crown_percent`] (the text of the crown's percent field), [`apply`] (committing the held proposal, which `held_proposal`
//! names for each stage, and closing the dialog), and
//! [`snapshot`] (the "Set as Baseline" and "Compare to Baseline" feature that also lives in
//! this dialog, and the held Retarget original; its `compare_request` follows one press of
//! Compare to Baseline). [`RETARGET_ASYNC`] is shared by several
//! siblings, so it stays here. [`compare_hooks`] is the narrow read-only surface the visual
//! before/after compare window (`gui::editor::compare`) reaches this dialog's pending
//! proposal and snapshot through -- it never commits anything itself; its "Keep
//! after" invokes `RetargetModel.apply()`, i.e. [`apply::setup_retarget_apply_callback`].

mod advanced_in_use;
mod apply;
mod apply_refusal;
mod check_run;
mod checked_target;
mod compare_hooks;
mod crown_percent;
mod material;
mod optimize_run;
mod proposal;
mod proposal_view;
mod run_tokens;
mod shift_seed;
mod snapshot;

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod tests;

pub(in crate::gui::editor) use apply::{
    setup_retarget_apply_callback, setup_retarget_close_callback,
};
pub(in crate::gui::editor) use compare_hooks::{RetargetCompareInputs, retarget_compare_inputs};
pub(in crate::gui::editor) use proposal::{
    setup_retarget_open_callback, setup_retarget_proposal_changed_callback,
};
pub(in crate::gui::editor) use snapshot::{
    CompareQuestion, baseline_clone, baseline_marker, fill_baseline_masts, hold_reference_snapshot,
    install_baseline, original_for_compare, setup_snapshot_callbacks, snapshot_for_compare,
};
#[cfg(test)]
pub(in crate::gui::editor) use snapshot::{hold_original_before_retarget, release_snapshot};

use super::super::retarget::{self, RetargetProposal};
use crate::{
    CompareModel, MainWindow,
    gui::{long_jobs::JobTicket, window_local::window_local},
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{EditorSession, HistoryDesignId, ResultBasis};
use slint::ComponentHandle;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

window_local! {
    /// The dialog's async Optimize run tracker. See the module doc comment.
    static RETARGET_ASYNC: RetargetAsyncRun, holds: |run| run.handle.is_some();
}

/// Numbers the searches of the process, so a report of a closed window matches no run.
static SEARCH_RUNS: AtomicU64 = AtomicU64::new(0);

/// The number of a new search run; never 0, which a fresh state holds.
fn next_run_id() -> u64 {
    SEARCH_RUNS.fetch_add(1, AtomicOrdering::Relaxed) + 1
}

/// Raises the numbers that tell a late answer from a new one, so a worker of a closed window
/// stops and its report is dropped. The holders empty themselves.
pub(in crate::gui::editor) fn release_window_state() {
    snapshot::release_window_state();
    check_run::CHECK_SERIAL.fetch_add(1, AtomicOrdering::SeqCst);
    optimize_run::PROBE_SERIAL.fetch_add(1, AtomicOrdering::SeqCst);
    next_run_id();
}

/// [`RETARGET_ASYNC`]'s payload.
#[derive(Default)]
struct RetargetAsyncRun {
    /// Cancels the in-flight worker and reads its progress -- `None` whenever nothing is
    /// running.
    handle: Option<optimize_run::SearchHandle>,
    /// Replaced by a new number every time a run starts, is cancelled, or is superseded by a
    /// newer one, so a worker that finishes after being superseded can tell (by comparing
    /// the `run_id` it was launched with) and discard its own result instead of
    /// overwriting a newer run's.
    run_id: u64,
    /// The Optimize option the cutter picked and the designs it describes.
    pending: Option<(RetargetProposal, ResultBasis)>,
    /// The running search in the window's list of long jobs, with its chip.
    /// [`Self::cancel_and_supersede`] hands it out to be ended.
    ticket: Option<JobTicket>,
    /// Owner of the busy flag and the queued crown rebuild's session.
    tokens: run_tokens::RunTokens,
}

impl RetargetAsyncRun {
    /// Cancels whatever is running (if anything), forgets the options a finished search
    /// offered and renumbers `run_id`, so any result still in flight is discarded on arrival --
    /// shared by every place that starts a new run, cancels one outright, changes an input
    /// the options were computed from, or closes the dialog.
    ///
    /// Returns the job of the superseded search, which the caller ends outside the borrow of
    /// [`RETARGET_ASYNC`] (see [`supersede_run`]).
    fn cancel_and_supersede(&mut self) -> Option<JobTicket> {
        if let Some(handle) = self.handle.take() {
            handle.cancel();
        }
        self.run_id = next_run_id();
        self.pending = None;
        self.tokens.drop_busy();
        optimize_run::forget_results();
        self.ticket.take()
    }
}

/// Supersedes whatever the dialog is running and ends its job at once, so that the next run of
/// the design is not refused because of it.
fn supersede_run(ui: &MainWindow) {
    let ticket = RETARGET_ASYNC.with_mut(RetargetAsyncRun::cancel_and_supersede);
    if let Some(ticket) = ticket {
        ticket.finish(ui);
    }
}

/// Carries the Optimize option the cutter picked and the finished search over an edit that
/// moved no geometry and no optics.
pub(in crate::gui::editor) fn carry_over(before: &HistoryDesignId, session: &EditorSession) {
    RETARGET_ASYNC.with_mut(|run| {
        if let Some((_, basis)) = run.pending.as_mut() {
            basis.carry_over(before, session);
        }
    });
    optimize_run::carry_over(before, session);
}

/// Points the dialog's embedded comparison pane (`MainWindow`'s own `CompareModel`
/// instance, handled in `gui::editor::compare`) at the proposal just built:
/// `solved` opens the embedded comparison on it; otherwise the pane is emptied, says why and
/// keeps its camera. The handlers read the editor state, so callers must not hold a borrow of
/// it across this call.
fn sync_embedded_comparison(ui: &MainWindow, solved: bool) {
    if solved {
        ui.global::<CompareModel>().invoke_open_retarget_embedded();
    } else {
        crate::gui::editor::compare::retarget_has_no_proposal();
    }
}

/// `design` with the held proposal's angle retarget and re-anchored masts applied, on a clone.
/// This is the candidate the comparison shows as its "after" side. `None` when the edit does
/// not apply (a stale tier index) or no finished check holds one.
///
/// The edit is the one the finished check validated, so the comparison shows what Apply
/// would keep. The target material is attached by the caller when it matters. Related tiers
/// are brought into line afterwards, as Apply does; a relation that cannot be satisfied is
/// left as the edit put it, and the verdict reports it.
#[must_use]
pub(in crate::gui::editor) fn build_retarget_candidate(design: &Design) -> Option<Design> {
    let mut candidate = design.clone();
    let edit = check_run::validated_candidate_edit(design).ok()?;
    candidate.apply_edit(edit).ok()?;
    retarget::anchors::fold_relations(&mut candidate).ok()?;
    Some(candidate)
}
