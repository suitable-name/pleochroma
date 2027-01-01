use super::*;
use crate::{
    gui::{
        batch::{design_tally::Counts, regenerate_all::offered_ids},
        long_jobs::{self, JobSpec},
    },
    settings::SettingsFile,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::long_jobs::LongJob;
use slint::VecModel;
use std::cell::Cell;

mod standard;

/// A tilt report of `computed` designs out of `design_total`.
fn tilt_report(computed: u32, design_total: u32) -> DesignReport {
    DesignReport {
        what: "tilt curves",
        counts: Counts {
            computed,
            ..Counts::default()
        },
        design_total,
        ..DesignReport::default()
    }
}

/// A library in memory, held as the window holds it.
fn memory_library() -> Arc<Mutex<Database>> {
    Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("the library opens"),
    ))
}

/// The confirm step keeps every offered id, also above `i32::MAX`, and its count.
#[test]
fn a_tilt_offer_holds_the_exact_ids_it_was_opened_for() {
    on_ui_thread(|| {
        let big = i64::from(i32::MAX) + 1;
        let db = memory_library();
        let ui = MainWindow::new().expect("the window builds");
        assert!(offer_regeneration(
            &ui,
            &db,
            OfferScope::Designs(vec![big, 7])
        ));
        let model = ui.global::<BatchModel>();
        assert_eq!(
            offered_ids(&ui, ScopeKind::Tilt),
            (vec![big, 7], Vec::new())
        );
        assert_eq!(model.get_tilt_offer_count(), 2);
        assert!(model.get_tilt_confirming());
        assert!(model.get_tilt_visible());

        let ui = MainWindow::new().expect("the window builds");
        assert!(!offer_regeneration(
            &ui,
            &db,
            OfferScope::Designs(Vec::new())
        ));
        assert!(!ui.global::<BatchModel>().get_tilt_visible());
    });
}

/// A landed count fills the question; a library without designs closes it; an exact set is
/// known before the count; an empty set and a running batch open nothing.
#[test]
fn a_landed_count_fills_the_question_or_closes_an_empty_one() {
    on_ui_thread(|| {
        let db = memory_library();
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<BatchModel>();
        assert!(offer_regeneration(&ui, &db, OfferScope::Library));
        land_regeneration(
            &ui,
            &Counted {
                all: vec![5, 6, 7],
                missing: vec![6],
            },
        );
        assert_eq!(model.get_tilt_offer_count(), 3);
        assert_eq!(model.get_tilt_offer_missing_count(), 1);
        assert_eq!(model.get_tilt_offer_all_label(), "All Designs (3)");
        assert_eq!(
            model.get_tilt_offer_missing_label(),
            "Missing or Outdated Only (1 design)"
        );
        assert_eq!(
            offered_ids(&ui, ScopeKind::Tilt),
            (vec![5, 6, 7], vec![6])
        );

        assert!(offer_regeneration(&ui, &db, OfferScope::Library));
        land_regeneration(&ui, &Counted::default());
        assert!(!model.get_tilt_confirming());
        assert!(!model.get_tilt_visible());
        assert_eq!(ui.get_toast_message(), "The library has no designs yet.");

        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<BatchModel>();
        assert!(offer_regeneration(
            &ui,
            &db,
            OfferScope::Designs(vec![8, 9])
        ));
        assert_eq!(model.get_tilt_offer_count(), 2);
        assert_eq!(model.get_tilt_offer_all_label(), "All Designs (2)");
        assert_eq!(model.get_tilt_offer_missing_count(), -1);
        assert_eq!(offered_ids(&ui, ScopeKind::Tilt), (vec![8, 9], vec![]));

        let ui = MainWindow::new().expect("the window builds");
        assert!(!offer_regeneration(
            &ui,
            &db,
            OfferScope::Designs(vec![])
        ));
        assert!(!ui.global::<BatchModel>().get_tilt_visible());

        let _held = long_jobs::enter(&ui, JobSpec::plain(LongJob::TiltBatch));
        assert!(!offer_regeneration(&ui, &db, OfferScope::Library));
        assert!(!ui.global::<BatchModel>().get_tilt_visible());
        assert!(ui.get_toast_message().contains("running"));
    });
}

/// A remote library starts no batch: both handlers say why before they show or scan anything.
#[test]
fn no_batch_starts_from_a_remote_library() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let source = Arc::new(Mutex::new(LibrarySource::Remote(WorkerSettings::default())));
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("the library opens"),
        ));
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let (settings_store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
            .expect("the settings load");
        let settings_store = Arc::new(settings_store);
        let ui = MainWindow::new().expect("the window builds");
        setup_tilt_batch_callbacks(&ui, &db, &source, &render_ctx, &settings_store);

        let refused = "Switch to the local library to compute tilt curves.";
        let library = ui.global::<LibraryModel>();
        let model = ui.global::<BatchModel>();
        library.invoke_compute_tilt_curves_for_entry(1);
        assert_eq!(ui.get_toast_message(), refused);
        assert!(!model.get_tilt_visible());
        assert!(!model.get_tilt_batch_running());

        ui.set_toast_visible(false);
        library.invoke_compute_missing_tilt_curves();
        assert!(ui.get_toast_visible());
        assert_eq!(ui.get_toast_message(), refused);
        assert!(!model.get_tilt_visible());
        assert!(!model.get_tilt_batch_running());
    });
}

/// The error of a scan reaches only whoever asked for it.
#[test]
fn a_scan_error_reaches_only_whoever_asked() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<BatchModel>();
        let old = open_question(&ui, Some(1));
        let new = open_question(&ui, Some(2));
        let line = "The library could not be read.";

        show_scan_error(&ui, line, None);
        assert!(ui.get_toast_visible());
        assert_eq!(ui.get_toast_message(), line);
        assert!(model.get_tilt_confirming());
        assert!(!model.get_tilt_done());

        ui.set_toast_visible(false);
        show_scan_error(&ui, line, old);
        assert!(!ui.get_toast_visible());
        assert!(model.get_tilt_confirming());
        assert!(!model.get_tilt_done());

        show_scan_error(&ui, line, new);
        assert!(!model.get_tilt_confirming());
        assert!(model.get_tilt_done());
        assert_eq!(model.get_tilt_summary(), line);
    });
}

/// Each end writes the heading, the summary and `done` of the tilt dialog and nothing of the
/// preview dialog; only a hidden dialog says it in a message.
#[test]
fn a_failed_scan_heads_the_preview_and_the_tilt_dialog_with_its_end() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        crate::gui::messages::install(&ui);
        let model = ui.global::<BatchModel>();
        model.set_tilt_visible(true);
        for (end, heading) in [
            (LibraryBatchEnd::Failed, "Tilt Curves: Not Computed"),
            (LibraryBatchEnd::Cancelled, "Tilt Curves: Cancelled"),
            (LibraryBatchEnd::Finished, "Tilt Curves: Finished"),
        ] {
            end_dialog(&ui, end, "x", false);
            assert_eq!(model.get_tilt_heading(), heading);
            assert_eq!(model.get_tilt_summary(), "x");
            assert!(model.get_tilt_done());
            assert_eq!(model.get_preview_heading(), "");
            assert!(!model.get_preview_done());
            assert_eq!(ui.get_toast_message(), "");
        }
        model.set_tilt_visible(false);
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
        let current = |ui: &MainWindow| Some(next_scope_generation(ui, ScopeKind::Tilt));

        let ui = window();
        let model = ui.global::<BatchModel>();
        model.set_tilt_confirming(true);
        show_scan_error(&ui, "x", current(&ui));
        assert!(!model.get_tilt_confirming());
        assert!(model.get_tilt_visible());
        assert_eq!(model.get_tilt_heading(), "Tilt Curves: Not Computed");

        let ui = window();
        let model = ui.global::<BatchModel>();
        show_scan_error(&ui, "x", current(&ui));
        assert_eq!(model.get_tilt_heading(), "");
        assert!(!model.get_tilt_done());
        assert_eq!(ui.get_toast_message(), "x");
        assert_eq!(ui.get_toast_type(), "error");

        let ui = window();
        let model = ui.global::<BatchModel>();
        model.set_tilt_confirming(true);
        let _newer = current(&ui);
        show_scan_error(&ui, "x", Some(0));
        assert!(model.get_tilt_confirming());
        assert!(!model.get_tilt_done());
        assert_eq!(model.get_tilt_heading(), "");
        assert_eq!(ui.get_toast_message(), "");
    });
}

/// Each question has a ticket of its own, so the count of a replaced one is dropped.
#[test]
fn a_tilt_question_replaces_the_ticket_of_the_one_before() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let first = open_question(&ui, Some(1)).expect("the question opens");
        let second = open_question(&ui, None).expect("the next question opens");
        assert!(!scope_is_current(&ui, ScopeKind::Tilt, first));
        assert!(scope_is_current(&ui, ScopeKind::Tilt, second));
    });
}

/// Compute Missing Tilt Curves opens its question at the press and counts inside it; a closed
/// question drops its count, and a running batch keeps it from opening.
#[test]
fn missing_tilt_curves_are_counted_inside_their_question() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let db = memory_library();
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let settings_store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let ui = MainWindow::new().expect("the window builds");
        setup_tilt_batch_callbacks(&ui, &db, &source, &render_ctx, &settings_store);
        let library = ui.global::<LibraryModel>();
        let model = ui.global::<BatchModel>();

        library.invoke_compute_missing_tilt_curves();
        assert!(model.get_tilt_visible());
        assert!(model.get_tilt_confirming());
        assert_eq!(model.get_tilt_offer_count(), -1);
        assert_eq!(offered_ids(&ui, ScopeKind::Tilt), (vec![], vec![]));
        assert!(!ui.get_toast_visible());

        land_missing(
            &ui,
            &Counted {
                all: vec![5, 6],
                missing: vec![5],
            },
        );
        assert_eq!(offered_ids(&ui, ScopeKind::Tilt).0, [5]);
        assert_eq!(model.get_tilt_offer_count(), 1);

        library.invoke_compute_missing_tilt_curves();
        land_missing(&ui, &Counted::default());
        assert!(!model.get_tilt_confirming());
        assert!(!model.get_tilt_visible());
        assert_eq!(
            ui.get_toast_message(),
            "Every design in the library has current tilt curves."
        );

        library.invoke_compute_missing_tilt_curves();
        let ticket = u64::from(model.get_tilt_scope_generation().cast_unsigned());
        assert!(scope_is_current(&ui, ScopeKind::Tilt, ticket));
        model.invoke_tilt_dismiss_offer();
        assert!(!scope_is_current(&ui, ScopeKind::Tilt, ticket));

        ui.set_toast_visible(false);
        let _held = long_jobs::enter(&ui, JobSpec::plain(LongJob::PreviewBatch));
        library.invoke_compute_missing_tilt_curves();
        assert!(!model.get_tilt_visible());
        assert!(ui.get_toast_visible());
        assert!(ui.get_toast_message().contains("preview batch is running"));
    });
}

/// The line of each kind of answer of the batch thread.
#[test]
fn every_end_of_a_batch_thread_has_its_line() {
    let report = tilt_report(1, 1);
    for (answer, expected) in [
        (Ok(Ok(report.clone())), report.line()),
        (
            Ok(Err("No tilt curves were computed: the list is broken.".to_owned())),
            "No tilt curves were computed: the list is broken.".to_owned(),
        ),
        (
            Err(Lost::NotStarted("no more".into())),
            "No tilt curves were computed: the worker thread could not be created (no more)."
                .to_owned(),
        ),
        (
            Err(Lost::Panicked),
            "The tilt-curve batch ended early: the work stopped because of an internal error."
                .to_owned(),
        ),
        (
            Err(Lost::Closed),
            "The tilt-curve batch ended early: the work was stopped before it ended.".to_owned(),
        ),
    ] {
        assert_eq!(result_line(&answer), expected);
    }
}

/// A dead batch leaves a dialog with Close, an old batch does not touch the dialog of a new one,
/// and the list is searched again only when curves were stored.
#[test]
fn a_batch_thread_that_dies_finishes_its_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<BatchModel>();
        model.set_tilt_visible(true);
        model.set_tilt_done(false);

        land_batch(&ui, (3, &AtomicU64::new(4)), &Err(Lost::Panicked));
        assert!(!model.get_tilt_done());
        assert_eq!(model.get_tilt_summary(), "");

        land_batch(&ui, (3, &AtomicU64::new(3)), &Err(Lost::Panicked));
        assert!(model.get_tilt_done());
        assert_eq!(
            model.get_tilt_summary(),
            "The tilt-curve batch ended early: the work stopped because of an internal error."
        );

        let library = ui.global::<LibraryModel>();
        library.set_performance_filters(slint::ModelRc::new(VecModel::from(vec![
            crate::PerformanceFilterRow::default(),
        ])));
        let searches = Rc::new(Cell::new(0));
        let counted = Rc::clone(&searches);
        library.on_filters_changed(move || counted.set(counted.get() + 1));
        for (computed, expected) in [(0, 0), (1, 1)] {
            let report = tilt_report(computed, 1);
            land_batch(&ui, (3, &AtomicU64::new(3)), &Ok(Ok(report)));
            assert_eq!(searches.get(), expected, "computed {computed}");
        }
    });
}

/// The not-reached part and the lost lanes of the tilt line.
#[test]
fn the_tilt_summary_names_what_was_not_reached() {
    assert_eq!(
        DesignReport {
            cancelled: true,
            ..tilt_report(120, 2100)
        }
        .line(),
        "Computed tilt curves for 120 designs, 1980 not reached (cancelled)."
    );
    assert_eq!(
        tilt_report(1, 1).line(),
        "Computed tilt curves for 1 design."
    );
    assert_eq!(
        DesignReport {
            details: lost_lanes_sentence(1, 2, false),
            ..tilt_report(1, 3)
        }
        .line(),
        "Computed tilt curves for 1 design, 2 not reached. Part of the batch stopped because of \
         an internal error. Run it again for the rest."
    );
}
