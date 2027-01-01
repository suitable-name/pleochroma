use super::{
    Chosen, Completion, OpenTerms, ReplaceGuard, completion_of, open_file_action,
    open_recent_native_path, setup_open_native_callback,
};
use crate::{
    EditorModel,
    gui::{
        editor::{
            callbacks::test_window::{TestWindow, round_brilliant},
            landing::Landing,
            loading::design_from_asc_text,
            native_io::{open_picker::PickedNative, setup_write_confirm_dialog_callbacks},
            state::{EditorState, PendingUnsavedAction},
        },
        long_jobs::{self, JobSpec},
    },
};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

const TEXT: &str = "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.62\na 90.000000 1.00000000 0 1 2 3 G Set stone size.\na 0.000000 0.60000000 G Set stone size.\na -0.000000 0.55000000 G Set stone size.\n";

fn asc(path: &str) -> PickedNative {
    let loaded = design_from_asc_text("foo.asc", TEXT, None).expect("the schedule parses");
    PickedNative::AscOnly {
        asc_path: PathBuf::from(path),
        loaded: Box::new(loaded),
    }
}

/// Request A starts, then request B; B's read finishes first and
/// replaces the document, then A's read finishes. The gate every completion passes
/// (`completion_of`, the first thing `dispatch_picked` runs) lets B through and refuses A, on a
/// clean and on a dirty editor. The two real completions are dispatched by the UI harness scenario
/// `superseded_open_has_no_effects`.
#[test]
fn a_superseded_completion_is_refused_by_the_gate_dispatch_picked_runs() {
    for dirty in [false, true] {
        let mut editor = EditorState::fresh();
        if dirty {
            editor.mark_metadata_edited();
        }
        let a = editor.issue_load_request();
        let b = editor.issue_load_request();

        // B finishes first.
        let Completion::Open(_) = completion_of(&editor, b, Ok(asc("B/foo.asc"))) else {
            panic!("the newest request goes on (dirty {dirty})");
        };
        let mut selected = EditorState::fresh();
        let b_path = PathBuf::from("B/foo.psdd");
        selected.set_native_location(Some(b_path.clone()), None);
        editor.replace_wholesale(selected);

        // A finishes last: refused, with a file and with a failed read.
        for late in [Ok(asc("A/foo.asc")), Err("A failed".to_owned())] {
            assert!(
                matches!(completion_of(&editor, a, late), Completion::Superseded),
                "a stale completion must not go on (dirty {dirty})"
            );
        }
        assert_eq!(editor.native_path(), Some(b_path.as_path()));
        // B's own completion has been used up by its replacement as well.
        assert!(matches!(
            completion_of(&editor, b, Ok(asc("B/foo.asc"))),
            Completion::Superseded
        ));
    }
}

/// The request of the file chosen last is the one that goes on, with a design or with its
/// reason.
#[test]
fn the_last_chosen_file_wins() {
    let mut editor = EditorState::fresh();
    let a = editor.issue_load_request();
    let b = editor.issue_load_request();
    assert!(matches!(
        completion_of(&editor, a, Ok(asc("A/foo.asc"))),
        Completion::Superseded
    ));
    assert!(matches!(
        completion_of(&editor, b, Ok(asc("B/foo.asc"))),
        Completion::Open(_)
    ));
    assert!(matches!(
        completion_of(&editor, b, Err("unreadable".to_owned())),
        Completion::Failed(message) if message == "unreadable"
    ));
    assert!(matches!(
        completion_of(&editor, a, Err("late".to_owned())),
        Completion::Superseded
    ));
}

#[test]
fn each_command_asks_before_it_replaces_a_running_design() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let library = folder.path().join("vault.sqlite");
        let db = Arc::new(Mutex::new(
            Database::new(library.to_str()).expect("the library opens"),
        ));
        let window = TestWindow::on(round_brilliant());
        window.state.borrow_mut().mark_saved();
        setup_write_confirm_dialog_callbacks(&window.ui);
        setup_open_native_callback(
            &window.ui,
            &window.state,
            &db,
            &window.render_ctx,
        );
        let editor = window.ui.global::<EditorModel>();
        let design = window.state.borrow().current_design_id();
        let job = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::Optimize));

        editor.invoke_open_native();
        assert!(matches!(
            window.state.borrow().pending_unsaved_action,
            Some(PendingUnsavedAction::OpenNative)
        ));
        assert_eq!(window.state.borrow().current_design_id(), design);
        assert!(editor.get_write_confirm_open());
        assert!(!editor.get_unsaved_dialog_open());
        editor.invoke_write_confirm_cancel();

        let recent = folder.path().join("a.psdd");
        open_recent_native_path(
            &window.ui,
            &window.state,
            &window.render_ctx,
            recent.clone(),
            Landing::ShowEditView,
        );
        assert!(matches!(
            &window.state.borrow().pending_unsaved_action,
            Some(PendingUnsavedAction::OpenFile { path, show_edit: true }) if *path == recent
        ));
        assert_eq!(window.state.borrow().current_design_id(), design);
        assert!(editor.get_write_confirm_open());
        job.finish(&window.ui);
        crate::gui::window_local::release_all();
    });
}

/// What waits behind a question that came up after a file was chosen opens that file.
#[test]
fn a_chosen_file_is_resumed_by_its_path() {
    let mut editor = EditorState::fresh();
    for (landing, shows_design) in [(Landing::ShowEditView, true), (Landing::StayOnPage, false)] {
        let guard = ReplaceGuard::capture(&editor);
        let request = editor.issue_load_request();
        let chosen = Chosen {
            path: PathBuf::from("d/a.psdd"),
            guard,
            landing,
        };
        let terms = OpenTerms::of(&chosen, request);
        let PendingUnsavedAction::OpenFile { path, show_edit } = terms.resume else {
            panic!("the chosen file is resumed, not the dialog");
        };
        assert_eq!(path, PathBuf::from("d/a.psdd"));
        assert_eq!(show_edit, shows_design);
        assert_eq!(terms.guard, guard);
        assert_eq!(terms.request, request);
        assert_eq!(terms.landing, landing);
        assert!(matches!(
            open_file_action(PathBuf::from("d/a.psdd"), landing),
            PendingUnsavedAction::OpenFile { show_edit, .. } if show_edit == shows_design
        ));
    }
}
