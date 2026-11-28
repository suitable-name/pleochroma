//! The Deep Solve, Optimize, batch-tilt and tier "Adopt" callbacks: one `setup_*` per callback.
//!
//! Every callback here changes `Design` only through `EditorState::apply`, so `History` stays the
//! single writer.
//!
//! - [`adopt`]: the tier list's "Adopt" action.
//! - [`deep_solve_run`] and [`deep_solve_pin`]: Deep Solve's run and outcome, and the per-tier
//!   "Pin to verified mast" action.
//! - [`optimize_run`] and [`optimize_outcome`]: Optimize's run, outcome, apply and preview.
//! - [`batch_tilt`]: "Compute Tilt Curves" for the open design.
//!
//! [`RunProvenance`] and the `thread_local!`s below are shared by every run-dispatching
//! submodule. Private items are visible to descendants, so no extra visibility is needed.

mod adopt;
mod batch_tilt;
mod deep_solve_pin;
mod deep_solve_run;
mod optimize_outcome;
mod optimize_run;

pub(in crate::gui::editor) use adopt::setup_adopt_meet_callback;
pub(in crate::gui::editor) use batch_tilt::setup_batch_tilt_for_open_design_callback;
pub(in crate::gui::editor) use deep_solve_pin::{
    setup_deep_solve_cancel_callback, setup_deep_solve_pin_callback,
};
pub(in crate::gui::editor) use deep_solve_run::setup_deep_solve_callback;
pub(in crate::gui::editor) use optimize_outcome::{
    setup_optimize_apply_callback, setup_optimize_cancel_callback, setup_optimize_preview_callback,
};
pub(in crate::gui::editor) use optimize_run::setup_optimize_callback;

use super::super::{auto_solve, deep_solve, state::EditorState};
use crate::{
    EditorModel, MainWindow, OptimizeResultRow,
    gui::render::render_hold::{self, HoldReason},
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
};

thread_local! {
    /// The per-tier mast disagreement of the last finished Deep Solve, read by the "Pin to
    /// verified mast" action ([`deep_solve_pin::setup_deep_solve_pin_callback`]). Thread-local,
    /// not an `EditorState` field, because Slint's event loop is single-threaded (as with
    /// `retarget_actions::RETARGET_ASYNC`). Cleared when a Deep Solve run starts and in
    /// [`clear_analysis_results`], so a pin never acts on a stale run's tier indices.
    static LAST_DEEP_SOLVE_DELTAS: RefCell<Vec<deep_solve::TierMastDelta>> =
        const { RefCell::new(Vec::new()) };

    /// The [`ActivityRegistry`] id of the running Deep Solve, if any. The run registers it, and
    /// the cancel finishes it at once, without waiting for the worker. Thread-local for the same
    /// reason as [`LAST_DEEP_SOLVE_DELTAS`].
    static DEEP_SOLVE_ACTIVITY_ID: RefCell<Option<u64>> = const { RefCell::new(None) };

    /// The Optimize run's counterpart of [`DEEP_SOLVE_ACTIVITY_ID`].
    static OPTIMIZE_ACTIVITY_ID: RefCell<Option<u64>> = const { RefCell::new(None) };
}

/// What a background Deep Solve/Optimize run knew about the design's identity when
/// it started, so its completion handler -- arriving minutes later, on a UI thread
/// that may be showing something else entirely -- can tell three situations apart.
///
/// The distinction matters because the two counters answer different questions.
/// [`Self::is_stale`] (the design was touched at all) means the result no longer
/// describes the current schedule exactly, so it must not be applied; but after an
/// ordinary edit it is still a verdict about THIS design a few edits ago, worth
/// showing with a caveat given the run cost minutes. [`Self::design_replaced`] is
/// strictly stronger: New / Load Selected / Open swapped in a different
/// stone, so the result describes nothing on screen and the panel is deliberately
/// blank -- there the handler has to stay quiet. Collapsing the two into one
/// `stale` flag forces a choice between throwing away a useful report and painting
/// a stale one over a fresh design's empty panel.
struct RunProvenance {
    generation: Arc<AtomicU64>,
    started_generation: u64,
    design_epoch: Arc<AtomicU64>,
    started_epoch: u64,
}

impl RunProvenance {
    /// Snapshots both of `state`'s counters and keeps a clone of each `Arc`, which
    /// is what lets a `Send` completion closure observe later changes without
    /// capturing the non-`Send` `Rc<RefCell<EditorState>>` itself.
    fn capture(state: &EditorState) -> Self {
        Self {
            generation: Arc::clone(&state.generation),
            started_generation: state.generation.load(AtomicOrdering::Relaxed),
            design_epoch: Arc::clone(&state.design_epoch),
            started_epoch: state.design_epoch.load(AtomicOrdering::Relaxed),
        }
    }

    /// The design changed somehow -- edited, undone/redone, or replaced.
    fn is_stale(&self) -> bool {
        self.generation.load(AtomicOrdering::Relaxed) != self.started_generation
    }

    /// The design was REPLACED outright, not merely edited. Implies
    /// [`Self::is_stale`], since `EditorState::replace_wholesale` bumps both.
    fn design_replaced(&self) -> bool {
        self.design_epoch.load(AtomicOrdering::Relaxed) != self.started_epoch
    }
}

/// Clears every on-screen Deep Solve and Optimize result: both status lines and their problem
/// flags, the three result tables and `optimize_can_apply`. It also finishes any outstanding
/// Deep Solve or Optimize activity entry.
///
/// Called from two places, since a verdict must never outlive the design it describes:
///
/// - right after New / Load Selected / Open / Open plain `.asc` replace the live
///   [`EditorState`] wholesale (`tier_actions::do_new_design_create`,
///   `tier_actions::apply_loaded_design`, and `native_io::finish_state_replace`), and
/// - from the Deep Solve and Optimize completion handlers when
///   [`RunProvenance::design_replaced`] is true. Neither cancel stops the in-flight work
///   (Deep Solve's is abandonment only, see `deep_solve`'s module doc), so the abandoned run
///   still arrives with a report on the replaced design. Calling this there clears that report
///   and the live progress text, rather than repainting it over the fresh design's blank panel.
///
/// The activity entry is finished here because an orphaned worker may take minutes to report,
/// and the status strip would otherwise show the run as still going.
pub(in crate::gui::editor) fn clear_analysis_results(ui: &MainWindow) {
    if let Some(activity) = auto_solve::activity() {
        if let Some(id) = DEEP_SOLVE_ACTIVITY_ID.with(RefCell::take) {
            activity.finish(id);
        }
        if let Some(id) = OPTIMIZE_ACTIVITY_ID.with(RefCell::take) {
            activity.finish(id);
        }
    }
    // A Deep Solve or Optimize run abandoned by a replacement is cancelled by
    // `EditorState::replace_wholesale` before these calls, but that method has no `MainWindow`
    // to reset the busy flags. Without the resets below, the flags and their buttons stay
    // disabled until the abandoned run reports back, which can take minutes.
    ui.global::<EditorModel>().set_deep_solve_running(false);
    ui.global::<EditorModel>().set_optimize_running(false);
    // The abandoned run no longer holds the live render either.
    render_hold::end_installed(ui, HoldReason::DeepSolve);
    render_hold::end_installed(ui, HoldReason::Optimize);
    ui.global::<EditorModel>().set_deep_solve_status("".into());
    ui.global::<EditorModel>()
        .set_deep_solve_status_is_problem(false);
    ui.global::<EditorModel>()
        .set_deep_solve_tier_rows(ModelRc::new(VecModel::from(
            Vec::<crate::DeepSolveTierRow>::new(),
        )));
    ui.global::<EditorModel>().set_optimize_status("".into());
    ui.global::<EditorModel>()
        .set_optimize_status_is_problem(false);
    ui.global::<EditorModel>()
        .set_optimize_result_rows(ModelRc::new(
            VecModel::from(Vec::<OptimizeResultRow>::new()),
        ));
    ui.global::<EditorModel>()
        .set_optimize_change_rows(ModelRc::new(VecModel::from(
            Vec::<crate::OptimizeChangeRow>::new(),
        )));
    ui.global::<EditorModel>().set_optimize_can_apply(false);
    // The Optimize tab's candidate list and picked candidate described the old design too.
    crate::gui::editor::optimize_panel::clear_results(ui);
    // A replaced design has no result yet, so the stale badges are reset too, rather than
    // showing the old design's staleness for a frame.
    ui.global::<EditorModel>().set_deep_solve_stale(false);
    ui.global::<EditorModel>().set_optimize_stale(false);
    // A pin against a replaced design's run must find nothing, not reuse old tier indices.
    LAST_DEEP_SOLVE_DELTAS.with(|cell| cell.borrow_mut().clear());
}
