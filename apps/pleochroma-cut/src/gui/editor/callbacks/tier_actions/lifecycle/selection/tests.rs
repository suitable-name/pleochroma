use super::{
    ClickOutcome, EditorSituation, Look, REASON_ACTION_RUNNING, RenderPreviewHandles, Running,
    SOLVE_WAITS, clear_view_only, click_outcome, do_load_selected, install_open_selection,
    look_again, look_at_held_row, messages, own_row, running_of, set_view_only,
    setup_load_selected_callback, situation_of, stop_solve_retry, wait_for_solve,
};
use crate::{
    EditorModel, LibraryModel, MainWindow, ViewportModel,
    bridge::library::source::LibrarySource,
    gui::{
        editor::{
            callbacks::test_window::{TestWindow, round_brilliant},
            landing::Landing,
            state::EditorState,
        },
        long_jobs::{self, JobSpec},
    },
};
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Only a long run on the design holds a click back; a Solve makes it wait.
#[test]
fn a_click_on_a_row_waits_only_for_runs_on_the_design() {
    use LongJob::{
        LibraryImport, Optimize, PreviewBatch, RetargetSearch, RoughPlan, Solve, TiltCurves,
        TuneSweep,
    };
    let rows: [(&[LongJob], Running); 10] = [
        (&[], Running::Nothing),
        (&[Solve], Running::Solve),
        (&[Solve, Optimize], Running::Action),
        (&[TiltCurves], Running::Action),
        (&[RetargetSearch], Running::Action),
        (&[RoughPlan], Running::Nothing),
        (&[TuneSweep], Running::Nothing),
        (&[PreviewBatch], Running::Nothing),
        (&[LibraryImport], Running::Nothing),
        (&[RoughPlan, Solve], Running::Solve),
    ];
    for (jobs, expected) in rows {
        assert_eq!(running_of(jobs), expected, "{jobs:?}");
    }
}

/// A filled form holds a click back like unsaved changes do.
#[test]
fn the_close_question_and_a_library_click_see_a_filled_form() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        state.borrow_mut().mark_saved();
        let source = Arc::new(Mutex::new(LibrarySource::default()));
        assert!(!situation_of(&ui, &state, &source).dirty);

        let editor = ui.global::<EditorModel>();
        editor.set_preform_edit_pending(true);
        let situation = situation_of(&ui, &state, &source);
        assert!(situation.dirty);
        assert_eq!(click_outcome(situation), ClickOutcome::HoldBack(1));

        editor.set_preform_edit_pending(false);
        state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the edit applies");
        assert!(situation_of(&ui, &state, &source).dirty);
    });
}

#[test]
fn load_selected_tells_a_read_under_way_from_no_selection() {
    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let source = Arc::new(Mutex::new(LibrarySource::default()));
        setup_load_selected_callback(
            &window.ui,
            &window.state,
            &window.render_ctx,
            &window.preview_state,
            &window.solid_last_solved,
            &source,
        );
        let cases = [
            (-1, messages::NOTHING_SELECTED),
            (7, messages::STILL_READING),
        ];
        for (requested, sentence) in cases {
            window
                .ui
                .global::<LibraryModel>()
                .set_requested_entry_id(requested);
            window.ui.global::<EditorModel>().invoke_load_selected();
            assert_eq!(window.message(), (sentence.to_owned(), "error".to_owned()));
        }
        // The load itself, which a click and a resumed question reach, says the same.
        window
            .ui
            .global::<LibraryModel>()
            .set_requested_entry_id(-1);
        do_load_selected(
            &window.ui,
            &window.state,
            &RenderPreviewHandles {
                render_ctx: &window.render_ctx,
                preview_state: &window.preview_state,
                solid_last_solved: &window.solid_last_solved,
            },
            &source,
            Landing::ShowEditView,
        );
        assert_eq!(
            window.message(),
            (messages::NOTHING_SELECTED.to_owned(), "error".to_owned())
        );
        crate::gui::editor::release_window_state();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn each_command_asks_before_it_replaces_a_running_design() {
    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        window.state.borrow_mut().mark_saved();
        let source = Arc::new(Mutex::new(LibrarySource::default()));
        setup_load_selected_callback(
            &window.ui,
            &window.state,
            &window.render_ctx,
            &window.preview_state,
            &window.solid_last_solved,
            &source,
        );
        // A committed detail of row 7.
        let library = window.ui.global::<LibraryModel>();
        library.set_requested_entry_id(7);
        library.set_selected_entry_id(7);
        library.set_current_detail(crate::DiagramDetailData {
            id: 7,
            url: "local://synthetic.asc".into(),
            ..crate::DiagramDetailData::default()
        });
        library.set_detail_revision("5".into());
        let design = window.state.borrow().current_design_id();
        let job = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::Optimize));

        let editor = window.ui.global::<EditorModel>();
        editor.invoke_load_selected();
        assert!(matches!(
            window.state.borrow().pending_unsaved_action,
            Some(crate::gui::editor::state::PendingUnsavedAction::LoadSelected { .. })
        ));
        assert_eq!(window.state.borrow().current_design_id(), design);
        assert!(editor.get_write_confirm_open());
        assert!(!editor.get_unsaved_dialog_open());
        job.finish(&window.ui);
        crate::gui::editor::release_window_state();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_click_on_a_clean_editor_opens_the_design() {
    assert_eq!(
        click_outcome(EditorSituation::default()),
        ClickOutcome::Open
    );
}

#[test]
fn unsaved_changes_hold_a_click_on_another_row_back_before_anything_else() {
    let situation = EditorSituation {
        dirty: true,
        running: Running::Action,
        file_ops_locked: true,
        selection_is_open_design: false,
    };
    assert_eq!(click_outcome(situation), ClickOutcome::HoldBack(1));
}

#[test]
fn the_row_the_design_came_from_is_open_already_with_unsaved_changes() {
    let situation = EditorSituation {
        dirty: true,
        selection_is_open_design: true,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
}

#[test]
fn the_row_the_design_came_from_is_open_already_whatever_else_holds() {
    let situation = EditorSituation {
        dirty: true,
        running: Running::Action,
        file_ops_locked: true,
        selection_is_open_design: true,
    };
    assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
}

#[test]
fn a_guide_lock_leaves_the_own_row_open_already() {
    let situation = EditorSituation {
        file_ops_locked: true,
        selection_is_open_design: true,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
}

#[test]
fn a_running_solve_does_not_make_the_own_row_wait() {
    let situation = EditorSituation {
        running: Running::Solve,
        selection_is_open_design: true,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
}

#[test]
fn a_design_is_its_own_row_only_by_its_source_entry() {
    assert!(own_row(Some(7), 7));
    assert!(!own_row(Some(7), 8), "another row of the library");
    assert!(
        !own_row(None, 7),
        "a design from a file, a remote row or New"
    );
    assert!(!own_row(None, -1), "no row selected");
}

#[test]
fn a_running_action_holds_a_click_back_as_reason_two() {
    let situation = EditorSituation {
        running: Running::Action,
        file_ops_locked: true,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::HoldBack(2));
}

#[test]
fn a_guide_lock_leaves_the_click_to_the_guide() {
    let situation = EditorSituation {
        file_ops_locked: true,
        running: Running::Solve,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::LeaveToGuide);
}

#[test]
fn a_plain_solve_makes_a_click_wait_instead_of_holding_it_back() {
    let situation = EditorSituation {
        running: Running::Solve,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::WaitForSolve);
}

#[test]
fn the_design_that_is_open_and_unchanged_is_not_loaded_again() {
    let situation = EditorSituation {
        selection_is_open_design: true,
        ..EditorSituation::default()
    };
    assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
}

#[test]
fn a_held_row_is_judged_again() {
    use ClickOutcome::{AlreadyOpen, HoldBack, LeaveToGuide, Open, WaitForSolve};
    let rows = [
        (1, false, Open, Look::Show(5)),
        (2, false, Open, Look::Show(5)),
        (2, false, LeaveToGuide, Look::Show(5)),
        (2, false, WaitForSolve, Look::Show(5)),
        (5, false, Open, Look::Keep),
        (2, false, HoldBack(1), Look::Show(1)),
        (5, false, HoldBack(2), Look::Show(2)),
        (1, false, HoldBack(1), Look::Keep),
        (1, false, AlreadyOpen, Look::Clear),
        (2, false, AlreadyOpen, Look::Clear),
        (5, false, AlreadyOpen, Look::Clear),
        (0, true, Open, Look::Open),
        (2, true, Open, Look::Open),
        (0, true, WaitForSolve, Look::Keep),
        (2, true, WaitForSolve, Look::Keep),
        (0, true, HoldBack(1), Look::Show(1)),
        // The same reason again still ends the wait.
        (2, true, HoldBack(2), Look::Show(2)),
        (0, true, AlreadyOpen, Look::Clear),
        (2, true, LeaveToGuide, Look::Clear),
        (3, false, Open, Look::Keep),
        (4, false, Open, Look::Keep),
        (0, false, Open, Look::Keep),
    ];
    for (reason, waits, outcome, expected) in rows {
        assert_eq!(
            look_again(reason, waits, outcome),
            expected,
            "{reason} {waits} {outcome:?}"
        );
    }
}

#[test]
fn a_waiting_click_says_so_after_five_seconds_and_only_then() {
    on_ui_thread(|| {
        /// What ends the wait and the reason left on the line.
        type End = (fn(&MainWindow), i32);
        let waits = || SOLVE_WAITS.with(|waits| *waits);
        let window = TestWindow::on(round_brilliant());
        let reason = || window.ui.global::<ViewportModel>().get_view_only_reason();
        wait_for_solve(&window.ui);
        pump(3000);
        // A second look that meets the Solve starts no second timer.
        wait_for_solve(&window.ui);
        pump(1900);
        assert_eq!(reason(), 0);
        pump(200);
        assert_eq!(reason(), REASON_ACTION_RUNNING);
        assert!(waits(), "the row still opens when the Solve ends");

        let ends: [End; 3] = [
            (|_| stop_solve_retry(), 0),
            (|ui| set_view_only(ui, 1, ""), 1),
            (clear_view_only, 0),
        ];
        for (end, expected) in ends {
            let window = TestWindow::on(round_brilliant());
            wait_for_solve(&window.ui);
            end(&window.ui);
            pump(6000);
            let shown = window.ui.global::<ViewportModel>().get_view_only_reason();
            assert_eq!(shown, expected);
            assert!(!waits());
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_line_is_judged_only_where_a_click_set_it() {
    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let ui = &window.ui;
        let source = Arc::new(Mutex::new(LibrarySource::default()));
        install_open_selection(
            ui,
            &window.state,
            &window.render_ctx,
            &window.preview_state,
            &window.solid_last_solved,
            &source,
        );
        window.state.borrow_mut().mark_saved();
        window.state.borrow_mut().source_entry_id = Some(3);
        ui.global::<LibraryModel>().set_selected_entry_id(7);
        let design = window.state.borrow().current_design_id();
        let viewport = ui.global::<ViewportModel>();
        let look = || {
            look_at_held_row(ui);
            viewport.get_view_only_reason()
        };

        set_view_only(ui, 2, "");
        let job = long_jobs::enter(ui, JobSpec::plain(LongJob::Optimize));
        assert_eq!(look(), 2);
        job.finish(ui);
        assert_eq!(look(), 5);
        window
            .state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the edit applies");
        assert_eq!(look(), 1);
        assert!(window.state.borrow_mut().undo().expect("the edit is undone").is_some());
        assert_eq!(look(), 5);
        let held = window.state.borrow_mut();
        assert_eq!(look(), 5);
        drop(held);
        ui.global::<LibraryModel>().set_selected_entry_id(3);
        assert_eq!(look(), 0);

        set_view_only(ui, 3, "x");
        assert_eq!(look(), 3);
        assert_eq!(viewport.get_view_only_text(), "x");
        set_view_only(ui, 4, "");
        assert_eq!(look(), 4);
        assert_eq!(window.state.borrow().current_design_id(), design);

        // With the library source gone nothing can be judged.
        ui.global::<LibraryModel>().set_selected_entry_id(7);
        set_view_only(ui, 2, "");
        drop(source);
        assert_eq!(look(), 2);
        crate::gui::editor::release_window_state();
        crate::gui::window_local::release_all();
    });
}
