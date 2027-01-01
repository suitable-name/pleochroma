//! What the stored Optimize run and the pending outcome mean for the design as it is now:
//! whether the list is out of date and whether Apply works. [`push_result_state`] is the one
//! writer of those facts; every place that can change them calls it.

use super::state::with_panel;
use crate::{EditorModel, MainWindow, OptimizeModel, gui::editor::state::EditorState};
use pleochroma_editor::{HistoryDesignId, ResultBasis, basis_is_stale};
use slint::ComponentHandle;
use std::sync::PoisonError;

/// The two facts about an Optimize result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct ResultState {
    /// A run is stored and does not describe the design.
    stale: bool,
    /// An outcome is pending and describes the design.
    can_apply: bool,
}

/// The state of the stored `run` and the `pending` outcome for the design `now`.
#[must_use]
fn result_state(
    run: Option<&ResultBasis>,
    pending: Option<&ResultBasis>,
    now: &HistoryDesignId,
) -> ResultState {
    ResultState {
        stale: basis_is_stale(run, now),
        can_apply: pending.is_some_and(|basis| basis.describes(now)),
    }
}

/// The one writer of `optimize_stale`, `results_stale` and `optimize_can_apply`. Returns
/// whether the stored run is out of date.
pub(in crate::gui::editor) fn push_result_state(ui: &MainWindow, state: &EditorState) -> bool {
    let now = state.current_design_id();
    let pending = state
        .pending_optimize
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|(_, basis)| basis.clone());
    let facts = with_panel(|panel| {
        result_state(
            panel.run.as_ref().map(|run| &run.basis),
            pending.as_ref(),
            &now,
        )
    });
    let editor = ui.global::<EditorModel>();
    editor.set_optimize_stale(facts.stale);
    ui.global::<OptimizeModel>().set_results_stale(facts.stale);
    editor.set_optimize_can_apply(facts.can_apply);
    facts.stale
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            FinishedRun, Hinges, clear_results, refresh,
            results::select_candidate,
            show_run,
            tests::{fixture, stored},
        },
        *,
    };
    use crate::gui::editor::{auto_solve, callbacks::test_window::TestWindow};
    use pleochroma_cut_core::Edit;
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;
    use std::sync::Arc;

    fn girdle(mm: f64) -> Edit {
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(mm),
        }
    }

    const fn facts(stale: bool, can_apply: bool) -> ResultState {
        ResultState { stale, can_apply }
    }

    #[test]
    fn an_outdated_run_stays_marked_until_it_is_gone_or_the_edit_is_undone() {
        let (mut session, _, _) = fixture();
        let basis = ResultBasis::of(&session);
        let state = |run: bool, pending: bool, session: &EditorSession| {
            result_state(
                run.then_some(&basis),
                pending.then_some(&basis),
                &session.current_design_id(),
            )
        };

        assert_eq!(state(true, true, &session), facts(false, true));
        session.apply(girdle(8.0)).expect("the edit applies");
        assert_eq!(state(true, true, &session), facts(true, false));
        session.apply(girdle(9.0)).expect("the edit applies");
        assert_eq!(state(true, true, &session), facts(true, false));
        session.undo().expect("the second edit undoes");
        session.undo().expect("the first edit undoes");
        assert_eq!(state(true, true, &session), facts(false, true));
        assert_eq!(state(false, false, &session), facts(false, false));
        assert_eq!(state(true, false, &session), facts(false, false));

        session.apply(girdle(8.0)).expect("the edit applies");
        assert_eq!(state(true, true, &session), facts(true, false));
        session.undo().expect("the edit undoes");
        assert_eq!(state(true, true, &session), facts(false, true));
    }

    /// Applies a girdle width edit to the window's design.
    fn edit(window: &TestWindow, mm: f64) {
        window
            .state
            .borrow_mut()
            .apply(girdle(mm))
            .expect("the edit applies");
    }

    /// Strip, tab and button as the window shows them.
    fn shown(ui: &MainWindow) -> (bool, bool, bool) {
        let editor = ui.global::<EditorModel>();
        (
            editor.get_optimize_stale(),
            ui.global::<OptimizeModel>().get_results_stale(),
            editor.get_optimize_can_apply(),
        )
    }

    #[test]
    fn one_call_writes_all_three_facts() {
        on_ui_thread(|| {
            let (session, _, candidate) = fixture();
            let window = TestWindow::on(session.design.clone());
            auto_solve::stash_editor_state(&window.state);
            let ui = &window.ui;
            // A material nobody can resolve: the pattern measurement traces nothing.
            let mut unlisted = session.design.clone();
            unlisted.material.name = Some("Not in the Catalog".to_owned());
            let pending = Arc::clone(&window.state.borrow().pending_optimize);
            let finished = |basis: ResultBasis, stale: bool| FinishedRun {
                result: stored(&session, vec![candidate.clone()]).result,
                design: Arc::new(unlisted.clone()),
                basis,
                stale,
                elapsed_secs: 1.0,
                lanes: 1,
                pattern_term: false,
                custom_materials: Arc::default(),
            };
            let push = || push_result_state(ui, &window.state.borrow());
            // The panel takes over the design before the run, as the refresh of a window does.
            refresh(ui, &window.state.borrow(), Hinges::Unknown);

            let basis = ResultBasis::of(&window.state.borrow().session);
            show_run(ui, &pending, finished(basis, false));
            assert!(!push());
            assert_eq!(shown(ui), (false, false, true));

            edit(&window, 8.0);
            assert!(push());
            assert_eq!(shown(ui), (true, true, false));
            refresh(ui, &window.state.borrow(), Hinges::Unknown);
            assert_eq!(shown(ui), (true, true, false), "a panel refresh");
            select_candidate(ui, &window.state.borrow(), -1);
            assert_eq!(shown(ui), (true, true, false));

            window.state.borrow_mut().undo().expect("the edit undoes");
            push();
            assert_eq!(shown(ui), (false, false, false), "nothing is picked");
            select_candidate(ui, &window.state.borrow(), 0);
            assert_eq!(shown(ui), (false, false, true));
            // Every place that forgets the run drops the pending outcome with it.
            *pending.lock().unwrap_or_else(PoisonError::into_inner) = None;
            clear_results(ui);
            push();
            assert_eq!(shown(ui), (false, false, false));

            let older = ResultBasis::of(&window.state.borrow().session);
            edit(&window, 9.0);
            show_run(ui, &pending, finished(older, true));
            push();
            assert_eq!(shown(ui), (true, true, false));
            window.state.borrow_mut().undo().expect("the edit undoes");
            push();
            assert_eq!(shown(ui), (false, false, true), "the outcome was kept");

            let mut empty = finished(ResultBasis::of(&window.state.borrow().session), false);
            empty.result.candidates.clear();
            assert!(show_run(ui, &pending, empty).is_none(), "no candidate");
            push();
            assert_eq!(shown(ui), (false, false, false));
        });
    }
}
