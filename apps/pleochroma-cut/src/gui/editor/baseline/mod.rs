//! The Baseline: the copy of the design that every later change is read against, and the
//! comparison of the design now with it, shown by the figures card over the picture (the
//! command bar's Baseline menu sets it; state in `ui/models/baseline.slint`).
//!
//! The Baseline is the holder `retarget_actions::snapshot` keeps: a design and its solved
//! masts. Set as Baseline holds the design as it is at the press; its masts are the cached ones or
//! arrive with the next solve of that design. It is replaced by
//!
//! - Set as Baseline ([`set_baseline_to`]; the strip's button and the command bar's),
//! - a design opening (`EditorState::replace_wholesale`, which every New, Open and Load path
//!   goes through; this also clears the Baseline the design before it left behind),
//! - an Optimize apply and a Retarget apply: the Baseline becomes the applied design, so
//!   hand-tuning starts from the result. (The design before a Retarget Apply stays available as
//!   the compare picker's "Original".)
//!
//! # The figures
//!
//! They are the sweep's score (`pleochroma_editor::sweep::score_design`), under the Grading tray
//! at the canonical light pose, never the viewport's lighting, so the strip, the trials and the
//! Angle Sweep show the same numbers for the same design and material. The scene key is therefore
//! the material selection only: the Baseline stores the one it was scored under, and when the
//! design's material changes the Baseline design is re-scored under the new one (with its own
//! masts) before the next delta is shown.
//!
//! The strip never solves. [`on_solved`] is called wherever the editor publishes the masts of a
//! solve (the background solve's result, and the solid-preview frame that carries a synchronous
//! solve and every replan); [`state`]'s timer scores them 300 ms later on [`worker`]'s thread, so
//! a drag scores at its end, and not while an Optimize run or an Angle Sweep holds the cores.
//! A design that does not get solved (auto-solve off or over its budget) leaves the last figures
//! on the figures card, dimmed. "Measure Tilt" is one run with the tilt
//! averages for both designs, on demand and cancellable.

mod keys;
mod present;
mod state;
mod worker;

#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor) use present::show_harness_cells;
#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor) use state::at_rest;
pub(in crate::gui::editor) use state::{
    Origin, baseline_figures, design_figures, install, install_parts, set_catalogue, solved_masts,
    stop_for_close,
};

use crate::{
    BaselineModel, EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{editor::state::EditorState, messages::MessageKind, show_toast, tutorial_events::raise},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{baseline_view::set_text, guide::solving_events::SNAPSHOT_TAKEN};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Wires the strip's callbacks and starts the timer that scores the design against the Baseline.
///
/// Set as Baseline reuses the command bar's own handler (`EditorModel.snapshot_design()`, registered
/// by `callbacks::setup_snapshot_callbacks`), so the two can never act differently.
pub(super) fn setup_baseline(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    state::attach(ui, state, render_ctx);
    let model = ui.global::<BaselineModel>();
    let ui_weak = ui.as_weak();
    model.on_set_baseline(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<EditorModel>().invoke_snapshot_design();
        }
    });
    model.on_measure_tilt(state::toggle_tilt);
}

/// Feeds the masts of a solve of `design` at `generation` (the design generation the solve ran
/// against): the strip scores them. Never solves; a no-op until the window is wired.
pub(super) fn on_solved(design: &Arc<Design>, solved: &[SolvedTier], generation: u64) {
    state::feed_solved(design, solved, generation);
}

/// Holds `design`, solved to `solved` when known, as the Baseline, and reports it: what Set
/// Baseline does. Shared by the command bar's and the strip's button (through
/// `EditorModel.snapshot_design`) and by anything that sets a given design as the Baseline, so
/// every path reports the same way. `generation` is the design generation `design` was taken
/// at, when it is the open design: the next solve of that generation fills missing masts in.
pub(in crate::gui::editor) fn set_baseline_to(
    ui: &MainWindow,
    design: &Design,
    solved: Option<Vec<SolvedTier>>,
    generation: Option<u64>,
    label: &str,
) {
    install_parts(Origin::Set, design.clone(), solved, generation, label);
    // "Compare to Baseline" in the command bar is gated on this.
    ui.global::<EditorModel>().set_has_snapshot(true);
    show_toast(ui, &set_text(label), MessageKind::Success);
    raise(ui, SNAPSHOT_TAKEN);
    crate::gui::editor::compare::baseline_changed(ui);
}
