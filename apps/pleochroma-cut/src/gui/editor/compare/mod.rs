//! The visual before/after comparison, in a separate OS window or an embedded pane.
//!
//! # What it is
//!
//! Two designs as rendered stones, before and after, turned by one shared camera: side by
//! side, under a divider or with the difference drawn on the after side. The solid view is
//! there at once; Path-Traced or Ray-Traced follows when the view rests.
//!
//! # Where it is shown
//!
//! The pop-out window (the Baseline, and pairs from Variants, Trials and Design Paths) only
//! looks and follows the open design. The pane in the main window serves Retarget's dialog and
//! the Optimize tab.
//! Each has a session of its own.
//!
//! # Keep
//!
//! Only an Optimize comparison has something to keep. "Apply This Candidate" runs the tab's
//! own Apply (`EditorModel.optimize_apply()`) after [`origins::guard_still_matches`], so undo
//! and bookkeeping are the Apply button's.
//!
//! # The figures
//!
//! `pleochroma_editor::compare_view::strip` says what is measured and under which light.
//! This folder only runs the two long measurements on threads.
//!
//! # Modules
//!
//! - [`entries`]: what a comparison is opened on and the one door it is opened through.
//! - [`follow`]: the window comparison follows the design and the Baseline.
//! - [`origins`]: each origin's sides and the Keep guard.
//! - [`session`]: the desktop's render inputs over the shared compare session.
//! - [`render`]: the solid and traced workers.
//! - [`overlay`]: the difference layer.
//! - [`metrics`]: the tilt and pattern runs.
//! - [`host`]: the two surfaces, their sessions and frame delivery, with child modules
//!   `requests`, `frames`, `solve`, `strip_model`, `tilt_run` and `pattern_run`.
//! - [`wiring`]: the session of a request and every Slint callback.
//!
//! The tests stand beside the code they cover.

mod entries;
mod follow;
mod host;
mod metrics;
mod origins;
mod overlay;
mod render;
mod session;
#[cfg(any(test, feature = "ui-harness"))]
mod settled;
#[cfg(test)]
mod tests;
mod wiring;

#[cfg(feature = "ui-harness")]
pub use host::{CompareSurface, SettledCompareView, harness_settled_view, harness_unsettled, harness_window};

use super::state::EditorState;
use crate::{MainWindow, bridge::render_thread::RenderContext};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

pub(in crate::gui::editor) use entries::retarget_has_no_proposal;
pub(in crate::gui::editor) use follow::{baseline_changed, follow_design};
#[cfg(test)]
pub(in crate::gui::editor) use origins::SideDesign;
pub(in crate::gui::editor) use origins::{SideMaterial, VariantSide};
pub(in crate::gui) use host::backdrop_changed as compare_backdrop_changed;
pub(in crate::gui) use wiring::close_compare_window;
pub(in crate::gui::editor) use wiring::{open_loaded_compare, open_variants_compare};

/// Wires the compare window's entry points (`MainWindow`'s own
/// `CompareModel.open_optimize`/`open_snapshot`) and the Retarget
/// dialog's embedded pane (`open_retarget_embedded`/`close_embedded`). The window
/// itself is created lazily on the first open.
pub(in crate::gui::editor) fn setup_compare_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let deps = wiring::CompareDeps {
        ui: ui.as_weak(),
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        watch: state.borrow().design_watch(),
    };
    wiring::setup_entry_callbacks(ui, &deps);
}
