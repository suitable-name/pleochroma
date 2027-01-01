//! One save from the press to its end: what is refused while it runs, what the replace question
//! counts for, and where each end is told.

use super::super::{
    save::{PreparedSave, SaveAsk, land_prepared, land_written, prepare_save, snapshot},
    tests_db::{TestVault, load_saved},
    tests_replace::{library_with_designs, save_fresh},
};
use super::planner_with_layouts;
use crate::{
    MainWindow, MessageModel, RoughPlanModel, RoughPlannerWindow,
    gui::rough_plan::host::{Host, close_planner_window},
};
use pleochroma_cut_core::rough_plan::orientation::StoneChoice;
use pleochroma_cut_ui_units::{Calls, keys, on_ui_thread, pump};
use pleochroma_editor::rough_planner::saved_texts::{NO_STARRED_LAYOUT, saved_message};
use slint::{ComponentHandle, Model};
use std::rc::Rc;

const SAVE_RUNNING: &str = "A plan is being saved. Wait for it to finish.";

/// The ask of a save of every layout on screen as `name`, taken now.
fn ask(host: &Rc<Host>, name: &str, count: usize, all_rows: usize) -> SaveAsk {
    let session = host.session.borrow();
    SaveAsk {
        name: name.into(),
        count,
        all_rows,
        revision: session.run.revision,
        asked: session.history.overrides.stones.clone(),
        #[cfg(feature = "ui-harness")]
        action: 0,
    }
}

/// Gives stone (0, 0) the Reason `reason`, which edits the results.
fn edit_stone(host: &Rc<Host>, reason: &str) {
    let mut session = host.session.borrow_mut();
    let choice = StoneChoice {
        reason: reason.into(),
        ..StoneChoice::default()
    };
    session
        .history
        .edit_overrides(|rules| rules.set_stone_choice(0, 0, choice));
    session.after_history();
}

fn prepare(host: &Rc<Host>, vault: &TestVault, name: &str) -> PreparedSave {
    let taken = snapshot(&host.session.borrow(), false).expect("snapshot");
    prepare_save(vault, name, &taken).expect("prepared")
}

/// Publishes another list: the one a save was taken from is gone.
fn replace_the_list(host: &Rc<Host>) {
    let mut session = host.session.borrow_mut();
    session.run.generation += 1;
    session.run.publish_revision(false, 1);
}

fn toast(main: &MainWindow) -> String {
    main.get_toast_message().to_string()
}

#[test]
fn the_end_of_a_write_is_always_told() {
    const X: &str = "The plan could not be saved: disk";
    const OTHER: &str = "The plan could not be saved: disk full";
    on_ui_thread(|| {
        let vault = library_with_designs();
        let (main, host) = planner_with_layouts(&vault, 1);
        host.window.show().expect("shown");
        let model = host.window.global::<RoughPlanModel>();
        let messages = host.window.global::<MessageModel>();
        let reset = || {
            model.set_saving(true);
            model.set_save_name_open(false);
            model.set_save_name("".into());
            model.set_error_text("".into());
        };

        // Nothing edited, then an edit after the press: the name row says why.
        for edited in [false, true] {
            reset();
            let asked = ask(&host, "Aqua", 1, 1);
            if edited {
                edit_stone(&host, "late");
            }
            land_written(&host, asked, Err(X.into()));
            assert!(!model.get_saving());
            assert_eq!(model.get_error_text().as_str(), X);
            assert!(model.get_save_name_open());
            assert_eq!(model.get_save_name().as_str(), "Aqua");
            assert_eq!(messages.get_rows().row_count(), 0);
        }

        // A plan runs, then the list is gone: a message says it and no name row opens.
        reset();
        model.set_running(true);
        land_written(&host, ask(&host, "Aqua", 1, 1), Err(X.into()));
        model.set_running(false);
        assert!(!model.get_saving());
        assert!(!model.get_save_name_open());
        assert_eq!(messages.get_text(), format!("\"Aqua\" was not saved: {X}").as_str());
        assert_eq!(messages.get_kind(), "error");

        reset();
        let asked = ask(&host, "Aqua", 1, 1);
        replace_the_list(&host);
        land_written(&host, asked, Err(OTHER.into()));
        assert!(!model.get_saving());
        assert!(!model.get_save_name_open());
        assert_eq!(
            messages.get_text(),
            format!("\"Aqua\" was not saved: {OTHER}").as_str()
        );
        assert_eq!(messages.get_kind(), "error");

        reset();
        let committed = prepare(&host, &vault, "Aqua").commit(&vault).expect("saved");
        land_written(&host, ask(&host, "Aqua", 1, 1), Ok(committed));
        assert!(!model.get_saving());
        assert_eq!(messages.get_text(), saved_message(1, "Aqua").as_str());
        assert_eq!(messages.get_kind(), "success");
        assert_eq!(model.get_status_text(), saved_message(1, "Aqua").as_str());
        assert!(!model.get_results_unsaved());

        ends_are_told_in_the_main_window(&main, &host, &vault);
        close_planner_window();
    });
}

/// The planner was closed while the save ran: the main window tells both ends.
fn ends_are_told_in_the_main_window(main: &MainWindow, host: &Rc<Host>, vault: &TestVault) {
    const X: &str = "The plan could not be saved: disk";
    let model = host.window.global::<RoughPlanModel>();
    let messages = host.window.global::<MessageModel>();
    host.window.hide().expect("hidden");
    let rows = messages.get_rows().row_count();

    model.set_saving(true);
    let committed = prepare(host, vault, "Second")
        .commit(vault)
        .expect("saved");
    land_written(host, ask(host, "Second", 1, 1), Ok(committed));
    assert!(!model.get_saving());
    assert_eq!(toast(main), saved_message(1, "Second"));

    model.set_saving(true);
    let asked = ask(host, "Aqua", 1, 1);
    replace_the_list(host);
    land_written(host, asked, Err(X.into()));
    assert!(!model.get_saving());
    assert_eq!(toast(main), format!("\"Aqua\" was not saved: {X}"));
    assert_eq!(messages.get_rows().row_count(), rows);
}

#[test]
fn a_prepared_save_goes_on_after_an_edit() {
    on_ui_thread(|| {
        let vault = library_with_designs();
        save_fresh(&vault, "Colored");
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        for (name, taken) in [("Vacant", false), ("Colored", true)] {
            let asked = ask(&host, name, 1, 1);
            let prepared = prepare(&host, &vault, name);
            edit_stone(&host, name);
            model.set_save_name_open(false);
            model.set_saving(true);
            land_prepared(&host, asked, Ok(prepared));
            assert_eq!(model.get_confirm_overwrite_open(), taken, "{name}");
            assert_eq!(model.get_save_name_open(), taken, "{name}");
            assert_eq!(model.get_saving(), !taken, "{name}");
            let waiting = host.session.borrow().saved.pending_save.is_some();
            assert_eq!(waiting, taken, "{name}");
        }
        assert_eq!(model.get_save_name().as_str(), "Colored");
        close_planner_window();
    });
}

#[test]
fn one_save_runs_at_a_time() {
    on_ui_thread(|| {
        let vault = library_with_designs();
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        let rows = [
            (true, false, "Wait for the plan to finish before saving.", false),
            (false, true, SAVE_RUNNING, false),
            (false, false, "", true),
        ];
        for (running, saving, error, open) in rows {
            model.set_running(running);
            model.set_saving(saving);
            model.set_error_text("".into());
            model.invoke_begin_save(false);
            assert_eq!(model.get_error_text().as_str(), error);
            assert_eq!(model.get_save_name_open(), open);
        }

        let name = model.get_save_name();
        model.set_saving(true);
        model.invoke_confirm_save();
        assert_eq!(model.get_error_text().as_str(), SAVE_RUNNING);
        assert!(model.get_save_name_open());
        assert_eq!(model.get_save_name(), name);

        model.set_saving(false);
        model.set_error_text("".into());
        model.set_confirm_overwrite_open(true);
        model.invoke_confirm_save();
        assert_eq!(model.get_error_text().as_str(), "");
        assert!(!model.get_saving());
        assert!(model.get_save_name_open());

        model.set_confirm_overwrite_open(false);
        model.set_save_name("  ".into());
        model.invoke_confirm_save();
        assert_eq!(
            model.get_error_text().as_str(),
            "Enter a name for the saved plan."
        );
        close_planner_window();
    });
}

/// Brings up the replace question about plan "Colored", with an edit between the preparation
/// and the question when `edit` is given.
fn ask_about_colored(host: &Rc<Host>, vault: &TestVault, edit: Option<&str>) {
    let asked = ask(host, "Colored", 1, 1);
    let prepared = prepare(host, vault, "Colored");
    if let Some(reason) = edit {
        edit_stone(host, reason);
    }
    land_prepared(host, asked, Ok(prepared));
    assert!(
        host.window
            .global::<RoughPlanModel>()
            .get_confirm_overwrite_open()
    );
}

#[test]
fn an_answer_about_changed_layouts_is_not_taken() {
    on_ui_thread(|| {
        let vault = library_with_designs();
        let id = save_fresh(&vault, "Colored");
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        let before = load_saved(&vault, id).expect("stored");
        let answered = || {
            assert!(host.session.borrow().saved.pending_save.is_none());
            assert!(!model.get_confirm_overwrite_open());
        };

        ask_about_colored(&host, &vault, None);
        edit_stone(&host, "after the question");
        model.invoke_confirm_overwrite(true);
        assert_eq!(
            model.get_error_text().as_str(),
            "The layouts changed. Press Save again."
        );
        assert!(model.get_save_name_open());
        assert!(!model.get_saving());
        answered();

        model.set_error_text("".into());
        ask_about_colored(&host, &vault, None);
        model.invoke_confirm_overwrite(false);
        assert_eq!(model.get_error_text().as_str(), "");
        assert!(model.get_save_name_open());
        assert!(!model.get_saving());
        answered();
        assert_eq!(load_saved(&vault, id).expect("stored"), before);

        ask_about_colored(&host, &vault, Some("before the question"));
        model.invoke_confirm_overwrite(true);
        assert!(model.get_saving());
        assert!(!model.get_save_name_open());
        answered();

        model.set_saving(false);
        model.invoke_confirm_overwrite(true);
        assert!(!model.get_saving());
        answered();
        close_planner_window();
    });
}

#[test]
fn a_partial_save_over_the_shown_plan_takes_the_banner_away() {
    on_ui_thread(|| {
        for (name, over_source) in [("Aqua", true), ("Other", false)] {
            let vault = library_with_designs();
            let (_main, host) = planner_with_layouts(&vault, 3);
            host.window.show().expect("shown");
            let model = host.window.global::<RoughPlanModel>();
            let messages = host.window.global::<MessageModel>();
            let first = prepare(&host, &vault, "Aqua").commit(&vault).expect("saved");
            land_written(&host, ask(&host, "Aqua", 3, 3), Ok(first));
            assert!(!model.get_results_unsaved());
            model.set_loaded_banner("old".into());
            host.session.borrow_mut().run.keep = vec![true, false, true];

            let taken = snapshot(&host.session.borrow(), true).expect("snapshot");
            let committed = prepare_save(&vault, name, &taken)
                .expect("prepared")
                .commit(&vault)
                .expect("saved");
            land_written(&host, ask(&host, name, 2, 3), Ok(committed));

            let banner = if over_source { "" } else { "old" };
            assert_eq!(model.get_loaded_banner(), banner, "{name}");
            assert_eq!(model.get_results_unsaved(), over_source, "{name}");
            assert_eq!(messages.get_text(), saved_message(2, name).as_str());
            assert_eq!(messages.get_kind(), "success");
            close_planner_window();
        }
    });
}

#[test]
fn a_starred_save_without_a_star_is_refused_in_the_window() {
    on_ui_thread(|| {
        let vault = library_with_designs();
        let (_main, host) = planner_with_layouts(&vault, 2);
        let model = host.window.global::<RoughPlanModel>();
        model.set_save_selected_only(true);
        model.set_save_name("X".into());
        model.invoke_confirm_save();
        assert_eq!(model.get_error_text().as_str(), NO_STARRED_LAYOUT);
        assert!(!model.get_saving());
        assert!(!model.get_save_name_open());
        assert_eq!(model.get_save_name().as_str(), "X");
        close_planner_window();
    });
}

#[test]
fn rust_alone_marks_a_save_as_starred_only() {
    on_ui_thread(|| {
        let vault = library_with_designs();
        let (_main, host) = planner_with_layouts(&vault, 2);
        let model = host.window.global::<RoughPlanModel>();
        host.session.borrow_mut().run.keep = vec![true, false];
        model.invoke_begin_save(true);
        assert!(model.get_save_selected_only());
        model.invoke_begin_save(false);
        assert!(!model.get_save_selected_only());
        host.session.borrow_mut().run.keep = vec![false, false];
        model.invoke_begin_save(true);
        assert_eq!(model.get_error_text().as_str(), NO_STARRED_LAYOUT);
        assert!(!model.get_save_selected_only());

        // Ctrl+S on a window without handlers of its own writes no flag.
        let window = RoughPlannerWindow::new().expect("a window");
        let bare = window.global::<RoughPlanModel>();
        let calls: Calls<bool> = Calls::default();
        bare.on_begin_save(calls.sink());
        pump(0);
        bare.set_keep_count(1);
        keys(&window, "Ctrl+S");
        assert!(!bare.get_save_selected_only());
        bare.set_keep_count(0);
        keys(&window, "Ctrl+S");
        bare.set_running(true);
        keys(&window, "Ctrl+S");
        assert_eq!(calls.take(), [true, false]);
        assert_eq!(bare.get_results_tab(), 0);
        close_planner_window();
    });
}
