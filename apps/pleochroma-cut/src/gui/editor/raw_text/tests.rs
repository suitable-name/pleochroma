//! Tests of the desktop's side of "Edit as Text": the check an Apply makes against the open
//! design, how the dialog follows the design, its callbacks in the app's window and the rows
//! handed to it. The sentences, the merge and the diff are tested in
//! `pleochroma_editor::raw_text`.

use super::{
    Applied, CHECK_TIMER, CheckInput, Deps, LIVE_DEPS, apply_text,
    comparing::{compare_input, finish_compare, read_saved, rows_model},
    design_moved, live_deps, outcome_for, reset_model, setup_raw_text_dialog, write_text,
};
use crate::{
    MainWindow, RawTextModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            callbacks::{selected_row_after, test_window::TestWindow},
            state::EditorState,
        },
        solid_preview::preview_state::{NullSink, SolidPreviewState},
        window_local,
    },
};
use pleochroma_cut_core::{Design, History};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::{
    EditorSession,
    loading::design_from_asc_text,
    raw_text::{
        TextBase, diff_lines,
        view::{
            CHECK_DELAY_MS, KIND_PROBLEM, KIND_READY, OTHER_DESIGN_TEXT, Outcome, SavedInput, SavedKind,
            WRITE_BUSY_TEXT, compare_view, panel_view, same_lines, saved_compare_input,
        },
    },
};
use slint::{ComponentHandle, Model};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// Five tiers on a 96-tooth gear, all pinned to their file masts; line 7 of the text it
/// generates is the first crown tier.
const FIXTURE: &str = "GemCad 5.0\n\
    g 96 0.0\n\
    y 4 y\n\
    I 1.54\n\
    H Test stone\n\
    a 0 0.32 n Table\n\
    a 34.5 0.59 0 24 48 72 n C1\n\
    a 41 0.67 12 36 60 84 n C2 G Cut to TCP\n\
    a -41 0.67 0 24 48 72 n P1\n\
    a -0 -0.88 n Culet\n\
    F Hand cut only\n";

fn fixture_design() -> Design {
    design_from_asc_text("test.asc", FIXTURE, None)
        .expect("the fixture parses")
        .design
}

/// An open editor on the fixture and the texts the dialog would hold for `edit` of the
/// generated text.
fn dialog_with(edit: impl FnOnce(&str) -> String) -> (EditorState, CheckInput) {
    let session = EditorSession::with_history(fixture_design(), History::new());
    let state = EditorState::fresh_from_session(session);
    let solved = state.design.solve().expect("every tier is pinned");
    let base = TextBase::generate(&state.design, &solved, &[]).expect("the design writes");
    let input = CheckInput {
        edited: edit(base.text()),
        base: Rc::new(base),
        design: state.current_design_id(),
        custom: Arc::new(Vec::new()),
    };
    (state, input)
}

/// The app's window on the fixture, its dialog wired and open on `edit` of the generated
/// text.
fn wired_dialog(edit: impl FnOnce(&str) -> String) -> (TestWindow, Rc<Deps>) {
    let w = TestWindow::on(fixture_design());
    setup_raw_text_dialog(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    let deps = live_deps().expect("the dialog is wired");
    let (base, identity) = {
        let state = w.state.borrow();
        let solved = state.design.solve().expect("every tier is pinned");
        let base = TextBase::generate(&state.design, &solved, &[]).expect("the design writes");
        (Rc::new(base), state.current_design_id())
    };
    let edited = edit(base.text());
    let differs = !same_lines(base.text(), &edited);
    {
        let mut dialog = deps.dialog.borrow_mut();
        dialog.open = true;
        dialog.design = Some(identity);
        dialog.base = Some(base);
        dialog.edited_text.clone_from(&edited);
    }
    let model = w.ui.global::<RawTextModel>();
    model.set_is_open(true);
    model.set_text(edited.as_str().into());
    model.set_text_differs(differs);
    (w, deps)
}

/// The names of `holders` that belong to the dialog's two holders.
fn dialog_holders(holders: &[&'static str]) -> Vec<&'static str> {
    holders
        .iter()
        .copied()
        .filter(|name| {
            name.ends_with("raw_text LIVE_DEPS") || name.ends_with("raw_text CHECK_TIMER")
        })
        .collect()
}

#[test]
fn the_dialogs_state_goes_with_its_window() {
    on_ui_thread(|| {
        window_local::release_all();
        let ui = MainWindow::new().expect("the window builds");
        let session = EditorSession::with_history(fixture_design(), History::new());
        let state = Rc::new(RefCell::new(EditorState::fresh_from_session(session)));
        setup_raw_text_dialog(
            &ui,
            &state,
            &Arc::new(std::sync::Mutex::new(RenderContext::default())),
            &SolidPreviewState::new(Arc::new(NullSink)),
            &Arc::default(),
        );
        let deps = live_deps().expect("the dialog is wired");
        let (base, identity) = {
            let state = state.borrow();
            let solved = state.design.solve().expect("every tier is pinned");
            let base =
                TextBase::generate(&state.design, &solved, &[]).expect("the design writes");
            (Rc::new(base), state.current_design_id())
        };
        {
            let mut dialog = deps.dialog.borrow_mut();
            dialog.open = true;
            dialog.design = Some(identity);
            dialog.base = Some(base);
        }
        drop(deps);
        let model = ui.global::<RawTextModel>();
        model.invoke_text_edited("a 35 ".into());
        assert!(CHECK_TIMER.with(slint::Timer::running));
        let weak = Rc::downgrade(&state);

        let held = dialog_holders(&window_local::held());
        assert_eq!(held.len(), 1, "{held:?}");
        assert!(held[0].ends_with("raw_text LIVE_DEPS"), "{held:?}");
        let registered = dialog_holders(&window_local::registered());
        assert_eq!(registered.len(), 2, "{registered:?}");

        let status = model.get_status();
        window_local::release_all();
        assert_eq!(dialog_holders(&window_local::held()), [] as [&str; 0]);
        assert_eq!(dialog_holders(&window_local::registered()), [] as [&str; 0]);
        assert!(LIVE_DEPS.peek(Option::is_none));
        assert!(live_deps().is_none());
        assert_eq!(dialog_holders(&window_local::registered()), [] as [&str; 0]);
        pump(CHECK_DELAY_MS + 50);
        assert_eq!(model.get_status(), status, "the check did not run");

        // The handle of a global keeps its callbacks, and with them the state, alive.
        drop(model);
        drop(ui);
        drop(state);
        assert!(weak.upgrade().is_none());
    });
}

/// The desktop's check of the open design takes the shared verdicts: CRLF
/// is no change, a bad number is a red sentence with its line and no Apply, a valid change can
/// be applied, and a design that moved on asks for Revert.
#[test]
fn the_check_of_the_open_design_gives_the_shared_verdicts() {
    let (state, input) = dialog_with(|text| text.replace('\n', "\r\n"));
    assert_eq!(outcome_for(&state, &input), Outcome::Unchanged);

    let (state, input) = dialog_with(|text| text.replace("a 34.5 ", "a x "));
    let view = panel_view(&outcome_for(&state, &input));
    assert_eq!(view.kind, KIND_PROBLEM);
    assert!(view.status.starts_with("Line 7: "), "{}", view.status);
    assert!(!view.can_apply);

    let (mut state, input) = dialog_with(|text| text.replace("a 34.5 ", "a 35 "));
    let view = panel_view(&outcome_for(&state, &input));
    assert_eq!(view.kind, KIND_READY);
    assert!(view.can_apply);

    state
        .set_tier_angle(1, 36.0, Duration::ZERO)
        .expect("the angle is set");
    let view = panel_view(&outcome_for(&state, &input));
    assert_eq!(view.kind, KIND_PROBLEM);
    assert!(view.status.contains("Revert"), "{}", view.status);
    assert!(!view.can_apply);
}

#[test]
fn the_selected_row_follows_its_tier_through_an_applied_text() {
    let (mut state, input) = dialog_with(|text| text.replace("a 34.5 ", "a 35 "));
    let Applied::Done(moved) = apply_text(&mut state, &input) else {
        panic!("the angle edit applies");
    };
    assert_eq!(selected_row_after(3, &moved), 3);
    assert_eq!(state.design.tiers[1].angle_deg, 35.0);

    let without_c1 = |text: &str| -> String {
        text.lines()
            .filter(|line| !line.contains("n C1"))
            .flat_map(|line| [line, "\n"])
            .collect()
    };
    let (mut state, input) = dialog_with(without_c1);
    let Applied::Done(moved) = apply_text(&mut state, &input) else {
        panic!("the removal applies");
    };
    assert_eq!(selected_row_after(3, &moved), 2);
    assert_eq!(selected_row_after(1, &moved), -1);
    assert_eq!(selected_row_after(-1, &moved), -1);

    let (mut state, input) = dialog_with(str::to_owned);
    let before = state.design.clone();
    assert!(matches!(apply_text(&mut state, &input), Applied::Nothing));
    assert_eq!(state.design, before);

    let (mut state, input) = dialog_with(|text| text.replace("a 34.5 ", "a x "));
    let before = state.design.clone();
    let Applied::Problem(outcome) = apply_text(&mut state, &input) else {
        panic!("a bad number is a problem");
    };
    let status = panel_view(&outcome).status;
    assert!(status.starts_with("Line 7: "), "{status}");
    assert_eq!(state.design, before);

    let (mut state, input) = dialog_with(|text| text.replace("a 34.5 ", "a 35 "));
    state
        .set_tier_angle(1, 36.0, Duration::ZERO)
        .expect("the angle is set");
    let before = state.design.clone();
    let Applied::Problem(outcome) = apply_text(&mut state, &input) else {
        panic!("a design that moved on is a problem");
    };
    let status = panel_view(&outcome).status;
    assert!(status.contains("Revert"), "{status}");
    assert_eq!(state.design, before);
}

/// Puts another design in the window, as opening a file does.
fn replace_the_document(state: &std::cell::RefCell<EditorState>) {
    state
        .borrow_mut()
        .replace_wholesale(EditorState::fresh_from_session(EditorSession::fresh()));
}

#[test]
fn an_edited_text_is_checked_at_once_and_an_unedited_one_is_written_again() {
    on_ui_thread(|| {
        let edit = |text: &str| text.replace("a 34.5 ", "a 35 ");

        let (w, deps) = wired_dialog(edit);
        let model = w.ui.global::<RawTextModel>();
        model.set_can_apply(true);
        model.set_compare_open(true);
        model.set_compare_busy(true);
        let typed = deps.dialog.borrow().edited_text.clone();
        replace_the_document(&w.state);
        let now = w.state.borrow().current_design_id();
        design_moved(&w.ui, &now);
        assert_eq!(deps.dialog.borrow().edited_text, typed);
        assert_eq!(model.get_status_kind(), 2);
        assert!(model.get_status().contains("Revert"));
        assert!(!model.get_can_apply());
        assert!(!model.get_compare_open());
        assert!(!model.get_compare_busy());
        assert_eq!(w.message().0, OTHER_DESIGN_TEXT);

        let (w, deps) = wired_dialog(str::to_owned);
        let model = w.ui.global::<RawTextModel>();
        model.set_confirm_revert(true);
        let token = deps.dialog.borrow().token;
        w.state
            .borrow_mut()
            .set_tier_angle(1, 36.0, Duration::ZERO)
            .expect("the angle is set");
        let now = w.state.borrow().current_design_id();
        design_moved(&w.ui, &now);
        assert_eq!(deps.dialog.borrow().token, token.wrapping_add(1));
        assert!(model.get_busy());
        assert!(!model.get_text_differs());
        assert!(!model.get_compare_busy());
        assert!(!model.get_confirm_revert());

        let (w, _deps) = wired_dialog(edit);
        let now = w.state.borrow().current_design_id();
        let held = w.state.borrow_mut();
        design_moved(&w.ui, &now);
        assert!(CHECK_TIMER.with(slint::Timer::running));
        drop(held);
    });
}

#[test]
fn a_comparison_with_another_design_ends_with_a_sentence() {
    on_ui_thread(|| {
        let edit = |text: &str| text.replace("a 34.5 ", "a 35 ");
        let (w, deps) = wired_dialog(edit);
        let model = w.ui.global::<RawTextModel>();
        replace_the_document(&w.state);
        model.set_compare_open(true);
        model.set_compare_busy(true);
        deps.dialog.borrow_mut().compare_token = 3;
        let label = "the saved file a.psdd";

        finish_compare(&w.ui, &deps, 2, label, Ok("x\n".into()));
        assert!(model.get_compare_busy());
        assert_eq!(w.message().0, "");

        finish_compare(&w.ui, &deps, 3, label, Ok("x\n".into()));
        assert!(!model.get_compare_open());
        assert!(!model.get_compare_busy());
        assert_eq!(w.message().0, OTHER_DESIGN_TEXT);

        crate::gui::messages::dismiss_test_window(&w.ui);
        model.invoke_compare(0);
        assert!(!model.get_compare_open());
        assert_eq!(w.message().0, OTHER_DESIGN_TEXT);

        let (w, deps) = wired_dialog(edit);
        let model = w.ui.global::<RawTextModel>();
        model.set_compare_open(true);
        model.set_compare_busy(true);
        deps.dialog.borrow_mut().compare_token = 3;
        compare_input(&w.ui, &deps, 1, label, Err("x".into()));
        assert!(model.get_compare_open());
        assert!(model.get_compare_busy());
        assert_eq!(w.message().0, "");
    });
}

#[test]
fn an_apply_keeps_the_list_of_custom_materials() {
    on_ui_thread(|| {
        let (_w, deps) = wired_dialog(str::to_owned);
        let custom = Arc::new(vec![
            pleochroma::optics::materials::GemMaterial::sapphire(),
        ]);
        deps.dialog.borrow_mut().custom = Arc::clone(&custom);
        let first = deps.check_input().expect("the dialog is open");
        let second = deps.check_input().expect("the dialog is open");
        assert!(Arc::ptr_eq(&first.custom, &custom));
        assert!(Arc::ptr_eq(&second.custom, &custom));
        assert!(Arc::ptr_eq(&deps.dialog.borrow().custom, &custom));
    });
}

#[test]
fn an_asc_design_is_compared_with_its_own_text() {
    let (_, input) = dialog_with(str::to_owned);
    let original = input.base.text().to_owned();
    for text in [original.clone(), original.replace('\n', "\r\n")] {
        let SavedInput::Text(shown) =
            saved_compare_input(SavedKind::Asc, &text).expect("the text reads")
        else {
            panic!("an .asc file gives text");
        };
        assert!(diff_lines(&shown, &input.edited).is_identical());
    }

    let (_, edited) = dialog_with(|text| text.replace("a 34.5 ", "a 35 "));
    let SavedInput::Text(shown) =
        saved_compare_input(SavedKind::Asc, &original).expect("the text reads")
    else {
        panic!("an .asc file gives text");
    };
    let view = compare_view("the original .asc file", &diff_lines(&shown, &edited.edited));
    let kinds = |wanted: i32| view.rows.iter().filter(|row| row.kind == wanted).count();
    assert_eq!((kinds(2), kinds(1)), (1, 1));
}

#[test]
fn the_saved_side_ends_in_a_text_a_design_or_a_reason() {
    on_ui_thread(|| {
        let (w, deps) = wired_dialog(str::to_owned);
        let model = w.ui.global::<RawTextModel>();
        let label = "the saved file a.psdd";
        let start = || {
            model.set_compare_open(true);
            model.set_compare_busy(true);
            deps.dialog.borrow_mut().compare_token = 1;
        };

        start();
        compare_input(
            &w.ui,
            &deps,
            1,
            label,
            Ok(SavedInput::Text("one\n".into())),
        );
        assert!(!model.get_compare_busy());
        assert!(model.get_diff_rows().row_count() > 0);

        start();
        let reason = "The file cannot be read. denied";
        compare_input(&w.ui, &deps, 1, label, Err(reason.into()));
        assert!(!model.get_compare_busy());
        assert_eq!(
            model.get_compare_title(),
            "Cannot compare with the saved file a.psdd"
        );
        assert_eq!(model.get_compare_summary(), reason);

        start();
        model.set_diff_rows(slint::ModelRc::default());
        compare_input(
            &w.ui,
            &deps,
            1,
            label,
            Ok(SavedInput::Design {
                design: Box::new(fixture_design()),
                embedded: None,
            }),
        );
        assert!(model.get_compare_busy(), "the solve has not landed");
        assert_eq!(model.get_diff_rows().row_count(), 0);
        finish_compare(&w.ui, &deps, 1, label, Ok("one\n".into()));
        assert!(!model.get_compare_busy());
        assert!(model.get_diff_rows().row_count() > 0);

        let folder = tempfile::tempdir().expect("a temporary folder");
        let missing = read_saved(&folder.path().join("missing.psdd")).expect_err("no file");
        assert!(missing.starts_with("The file cannot be read. "), "{missing}");
        let junk = folder.path().join("junk.psdd");
        std::fs::write(&junk, "this is not a design file").expect("the file is written");
        let refused = read_saved(&junk).expect_err("not a design");
        assert!(
            refused.starts_with("The file cannot be opened as a design. "),
            "{refused}"
        );

        let text = model.get_text();
        let held = w.state.borrow_mut();
        write_text(&w.ui, &deps);
        assert_eq!(model.get_load_error(), WRITE_BUSY_TEXT);
        assert_eq!(model.get_text(), text);
        drop(held);
    });
}

#[test]
fn leaving_a_comparison_makes_its_answer_old() {
    on_ui_thread(|| {
        let (w, deps) = wired_dialog(str::to_owned);
        let model = w.ui.global::<RawTextModel>();
        deps.dialog.borrow_mut().compare_token = 4;
        model.set_compare_open(true);
        model.set_compare_busy(true);
        let label = "the saved file a.psdd";

        model.invoke_leave_compare();
        assert!(!model.get_compare_open());
        assert!(!model.get_compare_busy());
        assert_eq!(deps.dialog.borrow().compare_token, 5);

        finish_compare(&w.ui, &deps, 4, label, Ok("one\n".into()));
        assert_eq!(model.get_diff_rows().row_count(), 0);
        assert!(!model.get_compare_open());

        model.set_compare_open(true);
        model.set_compare_busy(true);
        finish_compare(&w.ui, &deps, 5, label, Ok("one\n".into()));
        assert!(model.get_diff_rows().row_count() > 0);
        assert!(!model.get_compare_busy());
    });
}

/// The question of what to compare with is state of the model, so writing the text and closing
/// the dialog have to clear it.
#[test]
fn a_closed_or_rewritten_dialog_asks_nothing() {
    on_ui_thread(|| {
        let (w, deps) = wired_dialog(str::to_owned);
        let model = w.ui.global::<RawTextModel>();

        model.set_choosing_source(true);
        write_text(&w.ui, &deps);
        assert!(!model.get_choosing_source());

        model.set_choosing_source(true);
        reset_model(&w.ui);
        assert!(!model.get_choosing_source());
    });
}

/// What a refused Revert or Apply must leave as it was.
fn untouched(w: &TestWindow, deps: &Deps) -> (String, u64, Vec<u64>) {
    let dialog = deps.dialog.borrow();
    let angles = w
        .state
        .borrow()
        .design
        .tiers
        .iter()
        .map(|tier| tier.angle_deg.to_bits())
        .collect();
    (dialog.edited_text.clone(), dialog.token, angles)
}

#[test]
fn the_dialog_does_not_open_over_an_edit_that_cannot_be_applied() {
    on_ui_thread(|| {
        let (w, deps) = wired_dialog(|text| text.replace("a 34.5 ", "a 35 "));
        let model = w.ui.global::<RawTextModel>();
        let before = untouched(&w, &deps);
        w.answer_settle(1);
        model.invoke_revert();
        assert_eq!(untouched(&w, &deps), before);
        assert_eq!(w.message().0, BUSY_EDIT_TEXT);
        crate::gui::messages::dismiss_test_window(&w.ui);
        model.invoke_apply();
        assert_eq!(untouched(&w, &deps), before);
        assert_eq!(w.message().0, BUSY_EDIT_TEXT);

        model.invoke_close();
        crate::gui::messages::dismiss_test_window(&w.ui);
        model.invoke_open();
        assert!(!model.get_is_open());
        assert_eq!(w.message().0, BUSY_EDIT_TEXT);

        w.answer_settle(0);
        model.invoke_open();
        assert!(model.get_is_open());

        w.answer_settle(1);
        crate::gui::messages::dismiss_test_window(&w.ui);
        model.invoke_open();
        assert!(model.get_is_open());
        assert_eq!(w.message().0, "");

        model.invoke_close();
        w.state.borrow_mut().has_design = false;
        w.answer_settle(0);
        model.invoke_open();
        assert!(!model.get_is_open());
        assert_eq!(w.message().0, "Open or create a design first.");
    });
}

/// The rows the dialog gets for `old` against `new`: kind, both line numbers and the text.
fn shown(old: &str, new: &str) -> (String, Vec<(i32, String, String, String)>) {
    let view = compare_view("the saved file", &diff_lines(old, new));
    let rows = rows_model(&view.rows)
        .iter()
        .map(|row| {
            (
                row.kind,
                row.old_line.to_string(),
                row.new_line.to_string(),
                row.text.to_string(),
            )
        })
        .collect();
    (view.summary, rows)
}

/// Unequal runs of added and removed lines and a long unchanged block reach
/// the dialog's list with their line numbers, three lines of context and the direction of the
/// labels; identical texts keep every line.
#[test]
fn the_dialog_rows_keep_numbers_context_and_direction() {
    let lines: Vec<String> = (1..=12).map(|n| format!("line {n}")).collect();
    let old = lines.join("\n") + "\n";
    let new = old.replace("line 2\n", "two\nextra\n");
    let (summary, rows) = shown(&old, &new);
    let row = |kind: i32, old: &str, new: &str, text: &str| {
        (kind, old.to_owned(), new.to_owned(), text.to_owned())
    };
    assert_eq!(
        rows,
        vec![
            row(0, "1", "1", "line 1"),
            row(2, "2", "", "line 2"),
            row(1, "", "2", "two"),
            row(1, "", "3", "extra"),
            row(0, "3", "4", "line 3"),
            row(0, "4", "5", "line 4"),
            row(0, "5", "6", "line 5"),
            row(3, "", "", "7 unchanged lines"),
        ]
    );
    assert_eq!(
        summary,
        "2 lines added, 1 line removed, 11 lines unchanged. Added lines are only in the text \
         box, removed lines only in the saved file."
    );

    let (summary, rows) = shown(&old, &old);
    assert_eq!(rows.len(), 12, "nothing is folded");
    assert_eq!(summary, "The two texts are identical.");
}
