use super::*;
use crate::{
    RiBatchModel,
    gui::{
        background::Lost,
        batch::{
            LibraryBatchEnd,
            regenerate_all::{next_scope_generation, offered_ids},
        },
        long_jobs::{self, JobSpec},
    },
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::long_jobs::LongJob;

/// A row of a remote library starts no batch: the handler says why before it shows anything.
#[test]
fn no_batch_starts_from_a_remote_library() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let source = Arc::new(Mutex::new(LibrarySource::Remote(WorkerSettings::default())));
        let (settings_store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
            .expect("the settings load");
        let env = Rc::new(ConfirmEnv {
            db: Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("the library opens"),
            )),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            settings_store: Arc::new(settings_store),
            slots: BatchSlots {
                handle_slot: Rc::new(RefCell::new(None)),
                current_batch_id: Arc::new(AtomicU64::new(0)),
                thumbnail_cache: PreviewThumbnailCache::for_tests(),
            },
        });
        let ui = MainWindow::new().expect("the window builds");
        wire_entry_start(&ui, &source, Rc::clone(&env));

        ui.global::<LibraryModel>()
            .invoke_generate_previews_for_entry(1);

        let model = ui.global::<BatchModel>();
        assert!(!model.get_preview_visible());
        assert!(!model.get_preview_batch_running());
        assert_eq!(env.slots.current_batch_id.load(Ordering::SeqCst), 0);
        assert_eq!(
            ui.get_toast_message(),
            "Switch to the local library to generate previews."
        );
    });
}

/// The offer nobody asked for opens only when no batch dialog is open and no batch runs.
#[test]
fn the_startup_offer_never_replaces_an_open_question() {
    on_ui_thread(|| {
        let window = || MainWindow::new().expect("the window builds");

        let ui = window();
        open_offer(&ui, &[1, 2], false);
        ui.global::<BatchModel>().set_preview_offer_regenerate(true);
        startup_scan_landed(&ui, &[7]);
        assert_eq!(
            offered_ids(&ui, ScopeKind::Preview),
            (vec![1, 2], vec![])
        );
        assert_eq!(ui.global::<BatchModel>().get_preview_offer_count(), 2);
        assert!(ui.global::<BatchModel>().get_preview_offer_regenerate());
        assert!(!ui.get_toast_visible());

        let ui = window();
        open_offer(&ui, &[3], true);
        ui.global::<BatchModel>().set_preview_remember_choice(true);
        startup_scan_landed(&ui, &[7]);
        assert_eq!(offered_ids(&ui, ScopeKind::Preview).0, [3]);
        assert!(ui.global::<BatchModel>().get_preview_offer_from_import());
        assert!(ui.global::<BatchModel>().get_preview_remember_choice());
        assert!(!ui.get_toast_visible());

        let dropped = |ui: &MainWindow, ids: &[i64]| {
            startup_scan_landed(ui, ids);
            assert!(!ui.global::<BatchModel>().get_preview_visible());
            assert_eq!(offered_ids(ui, ScopeKind::Preview).0, [] as [i64; 0]);
            assert!(!ui.get_toast_visible());
        };

        let ui = window();
        ui.global::<BatchModel>().set_tilt_visible(true);
        dropped(&ui, &[7]);

        let ui = window();
        ui.global::<RiBatchModel>().set_visible(true);
        dropped(&ui, &[7]);

        // A hidden batch that waits with its result.
        let ui = window();
        ui.global::<BatchModel>().set_preview_done(true);
        dropped(&ui, &[7]);
        assert!(ui.global::<BatchModel>().get_preview_done());

        let ui = window();
        let held = long_jobs::enter(&ui, JobSpec::plain(LongJob::TiltBatch));
        dropped(&ui, &[7]);
        // The job is of the whole program: it ends before the control below.
        held.finish(&ui);

        let ui = window();
        startup_scan_landed(&ui, &[7]);
        let model = ui.global::<BatchModel>();
        assert!(model.get_preview_visible());
        assert!(model.get_preview_confirming());
        assert_eq!(offered_ids(&ui, ScopeKind::Preview).0, [7]);
        assert_eq!(model.get_preview_offer_count(), 1);
        assert!(!ui.get_toast_visible());

        dropped(&window(), &[]);
    });
}

#[test]
fn the_startup_preview_offer_does_not_interrupt_a_tutorial() {
    on_ui_thread(|| {
        for phase in ["generating", "launching", "open"] {
            let ui = MainWindow::new().expect("the window builds");
            let guide = ui.global::<GuideModel>();
            let build = ui.global::<BuildDesignModel>();
            guide.set_open(phase == "open");
            guide.set_launch_pending(phase == "launching");
            build.set_busy(phase == "generating");
            startup_scan_landed(&ui, &[7]);
            assert!(!ui.global::<BatchModel>().get_preview_visible(), "{phase}");
            assert!(offered_ids(&ui, ScopeKind::Preview).0.is_empty(), "{phase}");
            assert!(!ui.get_toast_visible());

            // An explicit offer still follows the normal dialog path.
            open_offer(&ui, &[8], false);
            assert!(ui.global::<BatchModel>().get_preview_confirming(), "{phase}");
            assert_eq!(offered_ids(&ui, ScopeKind::Preview).0, [8], "{phase}");
        }
    });
}

/// The error of a scan reaches only whoever asked for it.
#[test]
fn a_startup_scan_error_leaves_the_open_question_alone() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<BatchModel>();
        let old = open_offer(&ui, &[1], false);
        let new = open_offer(&ui, &[1, 2], false);
        let line = "The library could not be read.";

        show_scan_error(&ui, line, None);
        assert!(ui.get_toast_visible());
        assert_eq!(ui.get_toast_message(), line);
        assert!(model.get_preview_confirming());
        assert!(!model.get_preview_done());

        ui.set_toast_visible(false);
        show_scan_error(&ui, line, old);
        assert!(!ui.get_toast_visible());
        assert!(model.get_preview_confirming());
        assert!(!model.get_preview_done());

        show_scan_error(&ui, line, new);
        assert!(!model.get_preview_confirming());
        assert!(model.get_preview_done());
        assert_eq!(model.get_preview_summary(), line);
    });
}

/// Each end writes the heading, the summary and `done` of the preview dialog and nothing of the
/// tilt dialog; only a hidden dialog says it in a message.
#[test]
fn a_failed_scan_heads_the_preview_and_the_tilt_dialog_with_its_end() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        crate::gui::messages::install(&ui);
        let model = ui.global::<BatchModel>();
        model.set_preview_visible(true);
        for (end, heading) in [
            (LibraryBatchEnd::Failed, "Preview Images: Not Computed"),
            (LibraryBatchEnd::Cancelled, "Preview Images: Cancelled"),
            (LibraryBatchEnd::Finished, "Preview Images: Finished"),
        ] {
            end_dialog(&ui, end, "x", false);
            assert_eq!(model.get_preview_heading(), heading);
            assert_eq!(model.get_preview_summary(), "x");
            assert!(model.get_preview_done());
            assert_eq!(model.get_tilt_heading(), "");
            assert!(!model.get_tilt_done());
            assert_eq!(ui.get_toast_message(), "");
        }
        model.set_preview_visible(false);
        end_dialog(&ui, LibraryBatchEnd::Failed, "x", false);
        assert_eq!(ui.get_toast_message(), "x");
        assert_eq!(ui.get_toast_type(), "error");
    });
}

/// A scan error ends the dialog only while its question waits for that scan.
#[test]
fn a_scan_error_reaches_the_dialog_only_while_it_asks() {
    on_ui_thread(|| {
        let window = || {
            let ui = MainWindow::new().expect("the window builds");
            crate::gui::messages::install(&ui);
            ui
        };
        let current = |ui: &MainWindow| Some(next_scope_generation(ui, ScopeKind::Preview));

        let ui = window();
        let model = ui.global::<BatchModel>();
        model.set_preview_confirming(true);
        show_scan_error(&ui, "x", current(&ui));
        assert!(!model.get_preview_confirming());
        assert!(model.get_preview_visible());
        assert_eq!(model.get_preview_heading(), "Preview Images: Not Computed");

        let ui = window();
        let model = ui.global::<BatchModel>();
        show_scan_error(&ui, "x", current(&ui));
        assert_eq!(model.get_preview_heading(), "");
        assert!(!model.get_preview_done());
        assert_eq!(ui.get_toast_message(), "x");
        assert_eq!(ui.get_toast_type(), "error");

        let ui = window();
        let model = ui.global::<BatchModel>();
        model.set_preview_confirming(true);
        let _newer = current(&ui);
        show_scan_error(&ui, "x", Some(0));
        assert!(model.get_preview_confirming());
        assert!(!model.get_preview_done());
        assert_eq!(model.get_preview_heading(), "");
        assert_eq!(ui.get_toast_message(), "");
    });
}

/// The line of each kind of answer of the batch thread.
#[test]
fn every_end_of_a_batch_thread_has_its_line() {
    let outcome = PreviewBatchOutcome {
        generated: 1,
        ..Default::default()
    };
    for (answer, expected) in [
        (Ok(Ok(outcome.clone())), summary_line(&outcome, false)),
        (
            Ok(Err("No previews were generated: the list is broken.".to_owned())),
            "No previews were generated: the list is broken.".to_owned(),
        ),
        (
            Err(Lost::NotStarted("no more".into())),
            "No previews were generated: the worker thread could not be created (no more)."
                .to_owned(),
        ),
        (
            Err(Lost::Panicked),
            "The preview batch ended early: the work stopped because of an internal error."
                .to_owned(),
        ),
        (
            Err(Lost::Closed),
            "The preview batch ended early: the work was stopped before it ended.".to_owned(),
        ),
    ] {
        assert_eq!(result_line(&answer, false), expected);
    }
}

/// A batch that ends while its dialog is hidden says its summary: a warning when a design
/// failed, else a success message. An open dialog says nothing beside it.
#[test]
fn the_end_of_a_hidden_batch_is_said_in_a_message() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        crate::gui::messages::install(&ui);
        let model = ui.global::<BatchModel>();
        for (failed, kind) in [(1, "warning"), (0, "success")] {
            let outcome = PreviewBatchOutcome {
                generated: 2,
                failed,
                ..Default::default()
            };
            model.set_preview_visible(false);
            crate::gui::messages::dismiss_test_window(&ui);
            land_batch(&ui, (1, &AtomicU64::new(1)), &Ok(Ok(outcome.clone())), false);
            assert_eq!(ui.get_toast_message(), summary_line(&outcome, false).as_str());
            assert_eq!(ui.get_toast_type(), kind);

            model.set_preview_visible(true);
            crate::gui::messages::dismiss_test_window(&ui);
            land_batch(&ui, (1, &AtomicU64::new(1)), &Ok(Ok(outcome)), false);
            assert_eq!(ui.get_toast_message(), "");
        }
    });
}

/// A dead batch leaves a dialog with Close; an old batch does not touch the dialog of a new one.
#[test]
fn a_batch_thread_that_dies_finishes_its_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<BatchModel>();
        model.set_preview_visible(true);
        model.set_preview_done(false);

        land_batch(&ui, (3, &AtomicU64::new(4)), &Err(Lost::Panicked), false);
        assert!(!model.get_preview_done());
        assert_eq!(model.get_preview_summary(), "");

        land_batch(&ui, (3, &AtomicU64::new(3)), &Err(Lost::Panicked), false);
        assert!(model.get_preview_done());
        assert_eq!(
            model.get_preview_summary(),
            "The preview batch ended early: the work stopped because of an internal error."
        );
    });
}
