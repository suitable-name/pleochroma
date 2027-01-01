//! The state of Copy to Materials and what it reads.

mod lifecycle;

use super::{
    Copies, CopyTools,
    dialog::{DIALOG, Dialog, publish_choices},
    made_or_why, partial, retained_note,
    run::{self, CopyRun, Outcome, RUN},
};
use crate::{
    JobCopyModel, JobCopyPreview, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        model_sync::watch::watch,
        render_jobs::edit::{
            material::JobMaterials,
            naming::NameTemplates,
            save::{EditDeps, QueuedJob, deps, install_deps},
            fixtures::still_of,
        },
        window_local,
    },
    harness_support::refuse_next_thread,
    settings::{SettingsFile, SettingsPersister},
};
use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// How long the end of a cancelled run is waited for before the test fails.
const END_BOUND: Duration = Duration::from_secs(60);

/// A preview with one row that only the test put there.
fn marker_preview() -> ModelRc<JobCopyPreview> {
    ModelRc::new(VecModel::from(vec![JobCopyPreview {
        label: "MARK".into(),
        file_name: "MARK".into(),
    }]))
}

fn three_names() -> Vec<String> {
    ["Quartz", "Ruby", "Sapphire"].map(String::from).to_vec()
}

#[test]
fn a_panic_of_one_copy_is_a_refusal() {
    let job = QueuedJob {
        id: 3,
        output: "out/a.png".into(),
    };
    assert_eq!(made_or_why(Ok(Ok(job.clone()))), Ok(job));
    assert_eq!(
        made_or_why::<QueuedJob>(Ok(Err("No room.".to_string()))),
        Err("No room.".to_string())
    );
    assert_eq!(
        made_or_why::<QueuedJob>(Err("boom".to_string())),
        Err("The copy could not be made because of an internal error.".to_string())
    );
}

#[test]
fn typing_in_the_search_asks_for_no_preview() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let job = still_of(RenderContext::default(), false);
        DIALOG.set(Some(Dialog::new(job, three_names(), vec!["Ruby".to_string()])));
        let model = ui.global::<JobCopyModel>();
        model.set_preview(marker_preview());
        super::setup(&ui);
        let rows = || {
            model
                .get_choices()
                .iter()
                .map(|row| (row.name.to_string(), row.ticked))
                .collect::<Vec<_>>()
        };

        model.invoke_query_changed("SA".into());
        assert_eq!(rows(), [("Sapphire".to_string(), false)]);
        model.invoke_query_changed(" ".into());
        assert_eq!(
            rows(),
            [
                ("Quartz".to_string(), false),
                ("Ruby".to_string(), true),
                ("Sapphire".to_string(), false)
            ]
        );
        assert_eq!(model.get_preview().row_count(), 1);
        assert_eq!(
            model.get_preview().row_data(0).map(|row| row.label),
            Some("MARK".into())
        );

        DIALOG.set(None);
        model.invoke_query_changed("SA".into());
        assert_eq!(rows().len(), 3, "without a dialog nothing changes");
        window_local::release_all();
    });
}

#[test]
fn a_click_while_copies_run_changes_no_tick() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let job = still_of(RenderContext::default(), false);
        let names = ["Ruby", "Sapphire", "Spinel"].map(String::from).to_vec();
        DIALOG.set(Some(Dialog::new(job, names, Vec::new())));
        let model = ui.global::<JobCopyModel>();
        super::setup(&ui);

        model.set_busy(true);
        model.invoke_toggle("Sapphire".into());
        assert_eq!(model.get_picked().row_count(), 0);
        model.set_busy(false);
        model.invoke_toggle("Sapphire".into());
        assert_eq!(model.get_picked().row_count(), 1);

        DIALOG.set(None);
        model.invoke_toggle("Spinel".into());
        assert_eq!(model.get_picked().row_count(), 1);
        window_local::release_all();
    });
}

#[test]
fn a_tick_removed_clears_the_preview_at_once() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let job = still_of(RenderContext::default(), false);
        let dialog = Dialog::new(job.clone(), three_names(), vec!["Ruby".to_string()]);
        let older = dialog.question.ask();
        DIALOG.set(Some(dialog));
        let model = ui.global::<JobCopyModel>();
        super::setup(&ui);

        model.set_preview(marker_preview());
        model.invoke_toggle("Ruby".into());
        assert_eq!(model.get_preview().row_count(), 0);
        assert!(!older.still_wanted());

        let unused = refuse_next_thread("job-copy-preview");
        model.invoke_toggle("Sapphire".into());
        assert_eq!(model.get_message(), "Copy to Materials is not set up.");
        assert!(!unused.reached(), "without tools no thread is started");
        assert!(unused.withdraw());

        let tools = CopyTools {
            materials: JobMaterials::of(&RenderContext::default()),
            names: NameTemplates {
                still: "{material}".to_string(),
                video: String::new(),
            },
        };
        let mut dialog = Dialog::new(job, three_names(), Vec::new());
        dialog.tools = Some(tools);
        DIALOG.set(Some(dialog));
        let fault = refuse_next_thread("job-copy-preview");
        model.invoke_toggle("Sapphire".into());
        assert!(fault.reached());
        let picked: Vec<String> = model
            .get_picked()
            .iter()
            .map(|name| name.to_string())
            .collect();
        assert_eq!(picked, ["Sapphire"]);
        window_local::release_all();
    });
}

/// Every exit of the copy dialog says what stays in the queue: nothing, all copies, or the
/// subset made before a stop or a refusal.
#[test]
fn every_exit_of_the_copy_dialog_describes_the_retained_copies() {
    assert_eq!(retained_note(0, 3), "No copy was made.");
    assert_eq!(retained_note(1, 1), "1 copy was added to the queue.");
    assert_eq!(retained_note(3, 3), "3 copies were added to the queue.");
    assert_eq!(
        retained_note(2, 3),
        "2 of 3 copies were made and stay in the queue; the others were not made."
    );
    assert_eq!(
        partial("The curves could not be measured.", 0, 3),
        "The curves could not be measured. No copy was made."
    );
    assert!(
        partial("Stopped.", 1, 3)
            .ends_with("1 of 3 copies were made and stay in the queue; the others were not made.")
    );
}

#[test]
fn a_tick_writes_one_row_of_the_same_list() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let names = ["Quartz", "Ruby", "Sapphire"].map(String::from).to_vec();
        let job = still_of(RenderContext::default(), false);
        DIALOG.set(Some(Dialog::new(job, names, Vec::new())));
        let model = ui.global::<JobCopyModel>();
        let rows = || {
            model
                .get_choices()
                .iter()
                .map(|row| (row.name.to_string(), row.ticked))
                .collect::<Vec<_>>()
        };
        let picked = || {
            model
                .get_picked()
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        publish_choices(&ui);
        let list = model.get_choices();
        let notes = watch(&list);

        assert!(DIALOG.with_mut(|dialog| dialog.as_mut().expect("the dialog").toggle("Ruby")));
        publish_choices(&ui);
        assert_eq!(model.get_choices(), list);
        assert_eq!(notes.changed.borrow().len(), 1);
        assert_eq!(notes.added.get(), 0);
        assert_eq!(notes.removed.get(), 0);
        assert_eq!(notes.resets.get(), 0);
        assert_eq!(rows().get(1), Some(&("Ruby".to_string(), true)));
        assert_eq!(picked(), ["Ruby"]);

        DIALOG.with_mut(|dialog| dialog.as_mut().expect("the dialog").query = "sa".to_string());
        publish_choices(&ui);
        assert_eq!(model.get_choices(), list);
        assert_eq!(rows(), [("Sapphire".to_string(), false)]);
        assert_eq!(picked(), ["Ruby"]);

        DIALOG.with_mut(|dialog| dialog.as_mut().expect("the dialog").query = String::new());
        publish_choices(&ui);
        assert_eq!(model.get_choices(), list);
        assert_eq!(rows().len(), 3);
        assert_eq!(rows().get(1), Some(&("Ruby".to_string(), true)));
    });
}

/// Puts a run into its holder whose work ends only when it is cancelled, and returns once the
/// work runs. The receiver hears of the end of the work.
fn store_waiting_run() -> mpsc::Receiver<()> {
    let (started, running) = mpsc::channel();
    let (ended, done) = mpsc::channel();
    let run = CopyRun::start(1, 1, "Copying", move |control, _| {
        started.send(()).expect("the test waits");
        while !control.cancelled() {
            std::thread::yield_now();
        }
        ended.send(()).expect("the test waits");
        Outcome {
            copies: Copies::default(),
            notice: None,
        }
    })
    .expect("the work starts");
    running.recv().expect("the work runs");
    RUN.set(Some(run));
    done
}

fn ruby_dialog() -> Dialog {
    let job = still_of(RenderContext::default(), false);
    Dialog::new(job, three_names(), vec!["Ruby".to_string()])
}

#[test]
fn a_released_window_leaves_no_copy_run_behind() {
    DIALOG.set(Some(ruby_dialog()));
    let ended = store_waiting_run();

    window_local::release_all();

    ended
        .recv_timeout(END_BOUND)
        .expect("dropping the run cancels its work");
    assert!(DIALOG.peek(Option::is_none));
    assert!(RUN.peek(Option::is_none));
    window_local::release_all();
    assert!(DIALOG.peek(Option::is_none) && RUN.peek(Option::is_none));
}

#[test]
fn cancel_without_a_run_closes_the_dialog() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<JobCopyModel>();
        let _ended = store_waiting_run();
        model.set_open(true);
        DIALOG.set(Some(ruby_dialog()));
        run::cancel(&ui);
        assert_eq!(model.get_busy_text(), "Stopping after this copy...");
        assert!(model.get_open());

        window_local::release_all();
        model.set_open(true);
        DIALOG.set(Some(ruby_dialog()));
        run::cancel(&ui);
        assert!(!model.get_open());
        assert!(DIALOG.peek(Option::is_none));
        window_local::release_all();
    });
}

#[test]
fn the_edit_handles_let_go_of_the_render_context() {
    let context = Arc::new(Mutex::new(RenderContext::default()));
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    install_deps(EditDeps {
        render_ctx: Arc::clone(&context),
        settings_store: Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        )),
    });
    assert_eq!(
        Arc::strong_count(&context),
        2,
        "only the edit handles hold it"
    );

    crate::gui::window_local::release_all();

    assert!(deps().is_none(), "no context after the teardown");
    assert_eq!(
        Arc::strong_count(&context),
        1,
        "the old context is released"
    );
}
