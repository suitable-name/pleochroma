//! Solver work a tutorial recipe can wait for without bypassing a command gate.

use super::{BUSY_WAIT_TICKS, CMD_SOLVE, MainWindow, commands, runtime};
use crate::{
    EditorModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::editor::{auto_solve, landing},
};
use slint::ComponentHandle;

#[derive(Clone, Copy)]
struct SolveWait {
    ticket: u64,
    ticks: u32,
}

impl SolveWait {
    fn waiting(&mut self, ticket: Option<u64>) -> bool {
        if ticket != Some(self.ticket) || self.ticks >= BUSY_WAIT_TICKS {
            return false;
        }
        self.ticks += 1;
        true
    }
}

crate::gui::window_local::window_local! {
    static IN_FLIGHT: Option<SolveWait>, holds: |_| false;
}

pub(super) fn execute(ui: &MainWindow) -> Result<(), String> {
    let before = auto_solve::running_ticket();
    commands::run_unlocked(ui, CMD_SOLVE)?;
    let own = auto_solve::running_ticket().filter(|ticket| Some(*ticket) != before);
    IN_FLIGHT.set(own.map(|ticket| SolveWait { ticket, ticks: 0 }));
    Ok(())
}

pub(super) fn pending() -> bool {
    let ticket = auto_solve::running_ticket();
    IN_FLIGHT.with_mut(|wait| {
        if wait.as_mut().is_some_and(|wait| wait.waiting(ticket)) {
            true
        } else {
            *wait = None;
            false
        }
    })
}

pub(super) fn clear() {
    IN_FLIGHT.set(None);
}

/// Set as Baseline may arrive just before a newly opened design's first solve claims the
/// viewport. Wait for that solve, with no switch of picture owner or bypass of the modal gate.
pub(super) fn awaiting_editor_picture(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    if !editor.get_solve_running() || !editor.get_has_design()
        || !ui.get_open_dialog().is_empty() || ui.get_question_open()
    {
        return false;
    }
    let Some(state) = runtime::state() else {
        return false;
    };
    let Ok(state) = state.try_borrow() else {
        return false;
    };
    let Some(context) = auto_solve::render_ctx() else {
        return false;
    };
    let generation = state.current_generation();
    let context = RenderContext::lock(&context);
    let shown = matches!(context.planes_owner, PlanesOwner::Editor { .. });
    !shown
        && landing::first_solve_claims_viewport(
            &state.after_landing,
            generation,
            auto_solve::solves_the_masts_of(generation),
            context.library_took_over_since(generation),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BatchModel,
        gui::{
            editor::{auto_solve::tests::window::wired, callbacks::test_window::round_brilliant},
            window_local::release_all,
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;

    #[test]
    fn a_baseline_recipe_waits_only_for_the_first_solve_that_can_claim_the_picture() {
        on_ui_thread(|| {
            let window = wired(round_brilliant());
            let ui = &window.ui;
            let editor = ui.global::<EditorModel>();
            editor.set_has_design(true);
            runtime::install_state(&window.state);
            let live = auto_solve::live_request(&window.state).expect("the opened design");
            let generation = live.started_generation;
            window.state.borrow_mut().after_landing.landed_at(generation);
            assert!(!awaiting_editor_picture(ui), "nothing has been dispatched");

            auto_solve::dispatch_background_solve(ui, &window.render_ctx, live);
            assert!(awaiting_editor_picture(ui), "the first solve has the right to claim");
            let batch = ui.global::<BatchModel>();
            batch.set_preview_visible(true);
            assert!(!awaiting_editor_picture(ui), "the command's modal gate still applies");
            batch.set_preview_visible(false);
            {
                let mut picture = RenderContext::lock(&window.render_ctx);
                picture.planes_owner = PlanesOwner::Catalogue { entry_id: 7 };
                picture.catalogue_over_generation = Some(generation);
            }
            assert!(!awaiting_editor_picture(ui), "a newer library choice owns the picture");

            auto_solve::retire_solve(ui);
            release_all();
        });
    }

    #[test]
    fn only_the_requested_solve_can_use_the_tutorials_solver_budget() {
        let start = || SolveWait { ticket: 4, ticks: 0 };
        assert!(!start().waiting(None), "a completed solve no longer waits");
        assert!(!start().waiting(Some(5)), "a superseding solve never gets the old wait");
        let mut wait = start();
        assert!((0..BUSY_WAIT_TICKS).all(|_| wait.waiting(Some(4))));
        assert!(!wait.waiting(Some(4)), "a hung solve cannot hold the tutorial forever");
    }
}
