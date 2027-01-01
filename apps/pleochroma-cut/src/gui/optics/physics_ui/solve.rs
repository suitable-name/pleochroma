//! The window side of a running solve: the progress line's ticker and the landing of the
//! solver's answer.

use std::{
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use pleochroma::optics::chromophore::ChromophoreCatalogue;
use slint::{ComponentHandle, SharedString};

use super::{Ctrl, SharedState, lock, push_view};
use crate::{MainWindow, PhysicscolorModel, gui::optics::physics_solver::SolveOutcome};

/// How often the progress line of a running solve is refreshed.
const PROGRESS_TICK: Duration = Duration::from_millis(250);

/// Starts the ticker that refreshes the progress line of the solve just submitted. It stops
/// itself once no solve runs; a finished solve's own push has emptied the line by then.
pub(super) fn start_progress_ticker(ctrl: &Ctrl) {
    let state = Arc::clone(&ctrl.state);
    let ui_weak = ctrl.ui.clone();
    // The timer owns this closure, so the closure holds the timer weakly.
    let timer = Rc::downgrade(&ctrl.progress.0);
    ctrl.progress
        .0
        .start(slint::TimerMode::Repeated, PROGRESS_TICK, move || {
            let (text, can_stop) = {
                let state = lock(&state);
                (state.progress_text(), state.can_stop())
            };
            if text.is_empty()
                && let Some(timer) = timer.upgrade()
            {
                timer.stop();
            }
            if let Some(ui) = ui_weak.upgrade() {
                let model = ui.global::<PhysicscolorModel>();
                model.set_solve_progress(text.into());
                model.set_can_stop(can_stop);
            }
        });
}

/// The material editor closed: the running search ends, its ticker stops and the shown
/// progress is cleared. A result already on its way is dropped, because cancelling raises the
/// generation. The window is upgraded last, so the search ends also when it is gone.
pub(super) fn dialog_closed(ctrl: &Ctrl) {
    lock(&ctrl.state).cancel_solves();
    ctrl.progress.0.stop();
    if let Some(ui) = ctrl.ui.upgrade() {
        let model = ui.global::<PhysicscolorModel>();
        model.set_solving(false);
        model.set_can_stop(false);
        model.set_solve_progress(SharedString::new());
    }
}

/// The solver completed on the worker: hand the outcome to the UI thread.
pub(super) fn on_solved(
    ui_weak: &slint::Weak<MainWindow>,
    state: &SharedState,
    outcome: SolveOutcome,
) {
    let state = Arc::clone(state);
    let ui_weak = ui_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui_weak.upgrade() {
            land_solved(&ui, &state, outcome);
        }
    });
}

/// Applies the outcome if it is still the current one and shows it.
pub(super) fn land_solved(ui: &MainWindow, state: &SharedState, outcome: SolveOutcome) {
    let cat = ChromophoreCatalogue::global();
    let (view, proposal) = {
        let mut s = lock(state);
        // Stale generations are dropped here as the second guard.
        if !s.finish_solve(outcome.generation, outcome.result, cat) {
            return;
        }
        (s.view(cat), s.take_prefill())
    };
    push_view(ui, &view, proposal.as_ref());
}
