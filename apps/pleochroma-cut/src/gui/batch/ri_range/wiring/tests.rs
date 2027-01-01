use super::*;
use crate::{
    gui::{
        batch::{
            design_tally::Counts,
            remote_dispatch::{Dispatch, RemoteStep, run_dispatcher},
            remote_peer::Shortfall,
            scripted_clock::ScriptedClock,
        },
        long_jobs::{self, JobSpec},
    },
    settings::SettingsFile,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::{db::sqlite::CustomMaterialParams, model::entry::FacetingDiagramEntry};
use std::path::Path;

/// An RI report of `computed` designs out of `design_total`.
fn ri_report(computed: u32, design_total: u32) -> DesignReport {
    DesignReport {
        what: "RI ranges",
        counts: Counts {
            computed,
            ..Counts::default()
        },
        design_total,
        ..DesignReport::default()
    }
}

/// The not-reached part and the lost lanes of the RI line.
#[test]
fn the_ri_summary_names_what_was_not_reached() {
    assert_eq!(
        DesignReport {
            cancelled: true,
            ..ri_report(120, 2100)
        }
        .line(),
        "Computed RI ranges for 120 designs, 1980 not reached (cancelled)."
    );
    assert_eq!(ri_report(1, 1).line(), "Computed RI ranges for 1 design.");
    assert_eq!(
        DesignReport {
            details: lost_lanes_sentence(1, 2, false),
            ..ri_report(1, 3)
        }
        .line(),
        "Computed RI ranges for 1 design, 2 not reached. Part of the batch stopped because of an \
         internal error. Run it again for the rest."
    );
}

/// The line of a batch whose dispatcher got `short` for every design.
fn line_after(peer: &RemotePeer, short: &Shortfall) -> String {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let queue = WorkQueue::new([1, 2, 3]);
    let tally = Tally::default();
    let cancel = AtomicBool::new(false);
    let clock = ScriptedClock::new();
    let now = || clock.now();
    let wait = |total: std::time::Duration, stop: &dyn Fn() -> bool| clock.wait(total, stop);
    let shared = Dispatch {
        queue: &queue,
        peer,
        tally: &tally,
        cancel: &cancel,
        clock: LaneClock {
            now: &now,
            wait: &wait,
        },
        failures: &ctx.failures,
    };
    run_dispatcher(
        &shared,
        &|_| RemoteStep::Short {
            title: "A".to_owned(),
            short: short.clone(),
        },
        &|_| {},
        &|| {},
    );
    report_of(&ctx, &tally, peer, 3, 0, false).line()
}

#[test]
fn a_remote_that_never_answers_ends_with_its_reason() {
    let peer = RemotePeer::new(false);
    assert_eq!(peer.end_sentence(), "");
    assert_eq!(
        line_after(&peer, &Shortfall::Unreachable("could not connect.".into())),
        "Computed RI ranges for 0 designs, 3 not reached. The remote coordinator was given up: \
         could not connect."
    );

    let beside = RemotePeer::new(true);
    let line = line_after(&beside, &Shortfall::Unfit("another build".into()));
    assert!(!line.contains("given up"), "{line}");
    assert_eq!(beside.end_sentence(), "");
    assert!(beside.ended().is_some());
}

/// The line of each kind of answer of the batch thread.
#[test]
fn every_end_of_a_batch_thread_has_its_line() {
    let report = ri_report(1, 1);
    for (answer, expected) in [
        (Ok(Ok(report.clone())), report.line()),
        (
            Ok(Err("No RI ranges were computed: the list is broken.".to_owned())),
            "No RI ranges were computed: the list is broken.".to_owned(),
        ),
        (
            Err(Lost::NotStarted("no more".into())),
            "No RI ranges were computed: the worker thread could not be created (no more)."
                .to_owned(),
        ),
        (
            Err(Lost::Panicked),
            "The RI range batch ended early: the work stopped because of an internal error."
                .to_owned(),
        ),
        (
            Err(Lost::Closed),
            "The RI range batch ended early: the work was stopped before it ended.".to_owned(),
        ),
    ] {
        assert_eq!(result_line(&answer), expected);
    }
}

/// A remote library opens no confirm step; a batch that runs already still shows its progress.
#[test]
fn no_batch_starts_from_a_remote_library() {
    on_ui_thread(|| {
        let source = Mutex::new(LibrarySource::Remote(WorkerSettings::default()));
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("in-memory database opens"),
        ));
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<RiBatchModel>();

        open_dialog(&ui, &db, &source);
        assert!(!model.get_visible());
        assert_eq!(
            ui.get_toast_message(),
            "Switch to the local library to compute RI ranges."
        );

        let _running = long_jobs::enter(&ui, JobSpec::plain(LongJob::RiRangeBatch));
        open_dialog(&ui, &db, &source);
        assert!(model.get_visible());
        assert!(!model.get_confirming());
    });
}

/// The window with the RI range batch wired to an empty local library in memory; the settings
/// are stored in `folder`.
fn wired_window(folder: &Path) -> MainWindow {
    let ui = MainWindow::new().expect("the window is built");
    let db = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("in-memory database opens"),
    ));
    let source = Arc::new(Mutex::new(LibrarySource::Local));
    let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
    let settings = Arc::new(SettingsPersister::spawn(
        folder.join("settings.toml"),
        SettingsFile::default(),
    ));
    setup(&ui, &db, &source, &render_ctx, &settings);
    ui
}

/// The first way into a batch: the question stays closed while a preview or tilt batch runs, a
/// running RI batch shows its progress, and a run on the design holds nothing up.
#[test]
fn the_ri_range_dialog_stays_closed_while_another_library_batch_runs() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let ui = wired_window(folder.path());
        let model = ui.global::<RiBatchModel>();
        let preview = "The preview batch is running. Wait for it to finish or cancel it first.";
        let tilt = "The tilt-curve batch is running. Wait for it to finish or cancel it first.";
        for (job, visible, confirming, message) in [
            (Some(LongJob::PreviewBatch), false, false, preview),
            (Some(LongJob::TiltBatch), false, false, tilt),
            (Some(LongJob::RiRangeBatch), true, false, ""),
            (Some(LongJob::Optimize), true, true, ""),
            (None, true, true, ""),
        ] {
            crate::gui::messages::dismiss_test_window(&ui);
            let ticket = job.map(|job| long_jobs::enter(&ui, JobSpec::plain(job)));
            model.invoke_open_batch();
            assert_eq!(model.get_visible(), visible, "{job:?}");
            assert_eq!(model.get_confirming(), confirming, "{job:?}");
            assert_eq!(ui.get_toast_message(), message, "{job:?}");
            if job.is_none() {
                assert_eq!(model.get_design_count(), -1);
            }
            if let Some(ticket) = ticket {
                ticket.finish(&ui);
            }
            model.set_visible(false);
            model.set_confirming(false);
        }
        crate::gui::window_local::release_all();
    });
}

/// The second way in: a batch that starts behind the open question makes Compute refuse, and
/// the question stays as it was.
#[test]
fn a_batch_that_starts_behind_the_question_refuses_compute() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let ui = wired_window(folder.path());
        let model = ui.global::<RiBatchModel>();
        model.invoke_open_batch();
        model.set_design_count(3);

        let _preview = long_jobs::enter(&ui, JobSpec::plain(LongJob::PreviewBatch));
        model.invoke_start();
        assert!(model.get_confirming());
        assert!(!model.get_running());
        assert_eq!(model.get_design_count(), 3);
        assert_eq!(model.get_summary(), "");
        assert_eq!(
            ui.get_toast_message(),
            "The preview batch is running. Wait for it to finish or cancel it first."
        );
        assert_eq!(long_jobs::running(), [LongJob::PreviewBatch]);
        crate::gui::window_local::release_all();
    });
}

/// A dead batch leaves a dialog with Close; an old batch does not touch the dialog of a new one.
#[test]
fn a_batch_thread_that_dies_finishes_its_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<RiBatchModel>();
        model.set_visible(true);
        model.set_done(false);

        land_batch(&ui, (3, &AtomicU64::new(4)), &Err(Lost::Panicked));
        assert!(!model.get_done());
        assert_eq!(model.get_summary(), "");

        land_batch(&ui, (3, &AtomicU64::new(3)), &Err(Lost::Panicked));
        assert!(model.get_done());
        assert_eq!(
            model.get_summary(),
            "The RI range batch ended early: the work stopped because of an internal error."
        );
    });
}

/// The failed count of the question ends it; a question that was closed or answered is left.
#[test]
fn a_failed_count_ends_the_question_only_while_it_is_open() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<RiBatchModel>();
        let line = "Could not read the library to list the designs: x";

        model.set_confirming(true);
        end_count(&ui, line);
        assert!(!model.get_confirming());
        assert!(model.get_done());
        assert_eq!(model.get_heading(), "RI Ranges: Not Computed");
        assert_eq!(model.get_summary(), line);

        model.set_done(false);
        model.set_heading("".into());
        end_count(&ui, "late");
        assert!(!model.get_done());
        assert_eq!(model.get_heading(), "");
        assert_eq!(model.get_summary(), line);

        let line = "Computed RI ranges for 1 design (cancelled).";
        end_dialog(&ui, LibraryBatchEnd::Cancelled, line);
        assert_eq!(model.get_heading(), "RI Ranges: Cancelled");
        assert_eq!(model.get_summary(), line);
        assert!(model.get_done());
    });
}

#[test]
fn the_queue_puts_designs_without_a_current_range_first_and_keeps_each_once() {
    assert_eq!(queue_order(vec![5, 2], [2, 9, 5, 7]), vec![5, 2, 9, 7]);
    assert_eq!(
        queue_order(Vec::new(), Vec::<i64>::new()),
        Vec::<i64>::new()
    );
}

/// A design whose only stored range is of an older version is counted as without a range, so
/// the batch takes it first; with a range of the current version it is not. Fails on a scan
/// that ignores the version.
#[test]
fn a_range_of_an_older_version_counts_as_missing() {
    let library = Database::new(Some(":memory:")).expect("in-memory database opens");
    let entry_id = library
        .save_diagram_entry(
            &pleochroma_vault::model::entry::FacetingDiagramEntry {
                title: "Old range".to_owned(),
                url: "local://old.asc".to_owned(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    let db = Mutex::new(library);
    let version = i64::from(THRESHOLD_VERSION);
    for (version, missing) in [(version - 1, 1), (version, 0)] {
        db.lock()
            .expect("the lock is never poisoned in a test")
            .put_ri_range(&pleochroma_vault::model::ri_range::StoredRiRange {
                entry_id,
                planes_hash: 7,
                threshold_version: version,
                n_low: Some(1.63),
                n_high: None,
                n0_e4: Some(15_440),
            })
            .expect("the range saves");
        assert_eq!(
            collect_designs(None, &db),
            Ok((vec![entry_id], missing)),
            "version {version}"
        );
    }
}

/// Saves a design of the user's own named `title` and returns its id.
fn entry(library: &Database, title: &str) -> i64 {
    library
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_owned(),
                url: format!("local://{title}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves")
}

/// Stores a range of `threshold_version` for `entry_id`.
fn store_range(library: &Database, entry_id: i64, threshold_version: i64) {
    library
        .put_ri_range(&pleochroma_vault::model::ri_range::StoredRiRange {
            entry_id,
            planes_hash: 7,
            threshold_version,
            n_low: Some(1.63),
            n_high: None,
            n0_e4: Some(15_440),
        })
        .expect("the range saves");
}

/// Marks `entry_id` with `fingerprint` as the key of its preview row.
fn mark_geometry(library: &Database, entry_id: i64, fingerprint: &str) {
    let stamp = library
        .entry_updated_at(entry_id)
        .expect("the stamp reads");
    assert!(
        library
            .mark_preview_fingerprint(entry_id, fingerprint, stamp)
            .expect("the mark is written")
    );
}

/// A skipped design is not counted as without a range and waits at the end of the queue.
#[test]
fn a_design_that_is_skipped_is_not_counted_as_missing() {
    let library = Database::new(Some(":memory:")).expect("in-memory database opens");
    let no_material = entry(&library, "No material");
    library
        .set_unresolved_preview_material(
            no_material,
            None,
            &preview_render::untraceable_text(None, None, None),
        )
        .expect("the mark is written");
    let broken = entry(&library, "Broken");
    mark_geometry(
        &library,
        broken,
        &preview_render::unusable_geometry_text(),
    );
    let old = entry(&library, "Old range");
    store_range(&library, old, i64::from(THRESHOLD_VERSION) - 1);
    let current = entry(&library, "Current");
    store_range(&library, current, i64::from(THRESHOLD_VERSION));

    let db = Mutex::new(library);
    assert_eq!(
        collect_designs(None, &db),
        Ok((vec![old, current, no_material, broken], 1))
    );
}

/// A mark holds only while its text is the one of today.
#[test]
fn a_mark_whose_reason_has_changed_counts_again() {
    let other_build = Database::new(Some(":memory:")).expect("in-memory database opens");
    let id = entry(&other_build, "Untraceable elsewhere");
    other_build
        .set_unresolved_preview_material(id, None, "untraceable;tracer=another-build")
        .expect("the mark is written");
    assert_eq!(
        collect_designs(None, &Mutex::new(other_build)),
        Ok((vec![id], 1))
    );

    let other_geometry = Database::new(Some(":memory:")).expect("in-memory database opens");
    let id = entry(&other_geometry, "Unusable elsewhere");
    mark_geometry(
        &other_geometry,
        id,
        "unusable-geometry;tracer=another-build",
    );
    assert_eq!(
        collect_designs(None, &Mutex::new(other_geometry)),
        Ok((vec![id], 1))
    );

    let library = Database::new(Some(":memory:")).expect("in-memory database opens");
    let id = entry(&library, "Material added");
    library
        .set_unresolved_preview_material(
            id,
            Some("Garnet X"),
            &preview_render::untraceable_text(Some("Garnet X"), None, None),
        )
        .expect("the mark is written");
    let db = Mutex::new(library);
    assert_eq!(collect_designs(None, &db), Ok((vec![id], 0)));
    db.lock()
        .expect("the lock is never poisoned in a test")
        .save_custom_material(&CustomMaterialParams {
            name: "Garnet X",
            refractive_index: 1.768,
            dispersion: 0.018,
            birefringence: -0.008,
            absorption_rgb: [0.1, 1.2, 0.9],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
        .expect("the material saves");
    assert_eq!(collect_designs(None, &db), Ok((vec![id], 1)));
}

/// Marks or materials that cannot be read give an error, never a wrong number.
#[test]
fn unreadable_marks_are_an_error_of_the_count() {
    for broken in [
        "DROP TABLE diagram_previews;",
        "DROP TABLE custom_gem_materials; CREATE TABLE custom_gem_materials (name TEXT);",
    ] {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("vault.sqlite");
        let db = Mutex::new(
            Database::new(Some(path.to_str().expect("a UTF-8 path")))
                .expect("the database opens"),
        );
        rusqlite::Connection::open(&path)
            .expect("a second connection opens")
            .execute_batch(broken)
            .expect("the table is broken");
        let message = collect_designs(None, &db).expect_err("the skipped designs cannot be read");
        assert!(
            message.starts_with(
                "Could not read the library to list the designs that are skipped: "
            ),
            "{broken}: {message}"
        );
    }
}

/// An empty vault lists no design.
#[test]
fn collect_designs_reads_the_vault_lists() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let (ids, missing) = collect_designs(None, &db).expect("an empty vault lists");
    assert_eq!(ids, [] as [i64; 0]);
    assert_eq!(missing, 0);
}

/// A design scan that fails is an error with its reason, not
/// "0 designs" and a successful empty batch.
#[test]
fn a_failed_design_scan_is_an_error_not_an_empty_library() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("vault.sqlite");
    let db = Mutex::new(
        Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("the database opens"),
    );
    rusqlite::Connection::open(&path)
        .expect("a second connection opens")
        .execute("DROP TABLE ri_ranges", [])
        .expect("the table drops");
    let message = collect_designs(None, &db).expect_err("the scan cannot read the ranges");
    assert!(
        message.starts_with("Could not read the library"),
        "{message}"
    );
}

/// The design library's lock: the library-wide design scan reads through its own
/// connection, so it finishes while another holder keeps the shared lock. It fails (the
/// scan does not answer while the lock is held) when the scan takes that lock.
#[test]
fn the_design_scan_does_not_wait_for_the_library_lock() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("vault.sqlite");
    let path = path.to_str().expect("a UTF-8 path").to_owned();
    let library = Database::new(Some(&path)).expect("the database opens");
    let id = library
        .save_diagram_entry(
            &pleochroma_vault::model::entry::FacetingDiagramEntry {
                title: "Held".to_owned(),
                url: "local://held.asc".to_owned(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    let db = Mutex::new(library);

    let found = crate::gui::answer_while_locked(&db, || collect_designs(Some(&path), &db));
    assert_eq!(found, Some(Ok((vec![id], 1))));
    // Control: the same lists through the shared handle.
    assert_eq!(collect_designs(None, &db), Ok((vec![id], 1)));
}
