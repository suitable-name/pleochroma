//! Tests of the tilt curves of the open design.

use super::{super::clear_analysis_results, *};
use crate::{
    gui::{
        batch::test_records::{design_file_text, store_design_file},
        editor::callbacks::test_window::TestWindow,
        window_thread,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, material::MaterialSelection,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::model::{preview::PreviewAxis, tilt_curves::TiltPerformanceCurves};
use std::cell::Cell;

/// A file library holding one design (a row revision needs a file-backed vault).
fn library() -> (tempfile::TempDir, Mutex<Database>, i64) {
    let directory = tempfile::tempdir().expect("a scratch folder");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("the library opens");
    let text = design_file_text(MaterialSelection::none(), None, None);
    let entry_id = store_design_file(&db, "two.psdd", text.into_bytes());
    (directory, Mutex::new(db), entry_id)
}

/// The revision of the row as an editor that loads it now holds it.
fn load(db: &Mutex<Database>, entry_id: i64) -> CatalogueSource {
    CatalogueSource::capture(&db.lock().expect("not poisoned"), entry_id)
        .expect("the row reads")
        .expect("the row exists")
}

/// The end of the run heads the dialog it owns, whatever kind its message has.
#[test]
fn the_tilt_batch_of_the_open_design_says_how_it_ended() {
    for (outcome, expected) in [
        (
            Ok(SingleOutcome::Stored { chosen: None }),
            LibraryBatchEnd::Finished,
        ),
        (Ok(SingleOutcome::Cancelled), LibraryBatchEnd::Cancelled),
        (Ok(SingleOutcome::RowChanged), LibraryBatchEnd::Failed),
        (
            Ok(SingleOutcome::Refused("x".into())),
            LibraryBatchEnd::Failed,
        ),
        (Err(Lost::Panicked), LibraryBatchEnd::Failed),
    ] {
        assert_eq!(single_end(&outcome), expected);
    }

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let batch = ui.global::<BatchModel>();
        open_single_design_dialog(&ui);
        assert_eq!(batch.get_tilt_heading(), "");
        let message = "Cancelled. Nothing was saved.";
        report(
            &ui,
            true,
            LibraryBatchEnd::Cancelled,
            message,
            MessageKind::Info,
        );
        assert_eq!(batch.get_tilt_heading(), "Tilt Curves: Cancelled");
        assert!(batch.get_tilt_done());
        assert_eq!(batch.get_tilt_summary(), message);
    });
}

#[test]
fn tilt_batch_settles_before_it_looks_at_the_row() {
    on_ui_thread(|| {
        let window = TestWindow::on(Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        ));
        let (_directory, db, _) = library();
        let db = Arc::new(db);
        setup_batch_tilt_for_open_design_callback(&window.ui, &window.state, &db);
        window.answer_settle(2);

        window
            .ui
            .global::<EditorModel>()
            .invoke_compute_tilt_curves_for_open_design();

        assert!(!window.ui.global::<BatchModel>().get_tilt_visible());
        assert_eq!(window.message().0, "");
        assert_eq!(
            long_jobs::running(),
            [] as [pleochroma_editor::long_jobs::LongJob; 0]
        );
    });
}

const NOT_IN_LIBRARY: &str = "Tilt Batch keeps the curves in the library, and this design is \
                              not in it yet. Save the design first. Tilt Chart shows its \
                              curves without saving.";

/// Every answer of the question which library row holds the open design.
#[test]
fn a_design_the_library_does_not_hold_is_refused_with_the_reason() {
    let (_directory, db, entry_id) = library();
    let source = load(&db, entry_id);
    assert_eq!(row_of_the_design(None, false, None), Err(NOT_IN_LIBRARY));
    assert_eq!(row_of_the_design(None, true, None), Err(NOT_IN_LIBRARY));
    assert_eq!(
        row_of_the_design(Some(entry_id), true, None),
        Err(
            "Tilt Batch keeps the curves with the saved design, and this one has unsaved \
             changes. Save it first. Tilt Chart shows its curves without saving."
        )
    );
    assert_eq!(
        row_of_the_design(Some(entry_id), false, None),
        Err(
            "The library does not hold this design as it is open. Save it first. Tilt Chart \
             shows its curves without saving."
        )
    );
    for dirty in [false, true] {
        assert_eq!(
            row_of_the_design(Some(entry_id), dirty, Some(source.clone())),
            Ok(source.clone())
        );
    }
}

/// A window with the handler set up and a fresh design that has no library row.
fn refusing_window(db: &Arc<Mutex<Database>>) -> TestWindow {
    let window = TestWindow::on(Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    ));
    setup_batch_tilt_for_open_design_callback(&window.ui, &window.state, db);
    window
}

/// [`refusing_window`] with the design bound to row `entry_id` as a load binds it.
fn bound_window(db: &Arc<Mutex<Database>>, entry_id: i64) -> TestWindow {
    let source = load(db, entry_id);
    let window = refusing_window(db);
    {
        let mut st = window.state.borrow_mut();
        st.source_entry_id = Some(entry_id);
        let revision = st.content_revision();
        st.document_epoch()
            .seed_catalogue_source(source, Some(revision));
        assert!(saved_catalogue_source(&st).is_some());
    }
    window
}

/// A running Tilt Batch the window waits for, as a press leaves it, and its cancel flag.
fn held_run(window: &TestWindow, in_dialog: bool) -> (TiltRun, Arc<AtomicBool>) {
    let ticket = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::TiltCurves));
    let cancel = Arc::new(AtomicBool::new(false));
    let run = TILT_RUN.with_mut(|slot| {
        slot.cancel = Some(Arc::clone(&cancel));
        slot.in_dialog = in_dialog;
        slot.run.hold(ticket)
    });
    let provenance = RunProvenance::capture(&window.state.borrow());
    (
        TiltRun {
            run,
            in_dialog,
            provenance,
        },
        cancel,
    )
}

fn plain_window() -> TestWindow {
    TestWindow::on(Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    ))
}

#[test]
fn a_refused_tilt_batch_opens_nothing() {
    on_ui_thread(|| {
        let (_directory, db, _) = library();
        let window = refusing_window(&Arc::new(db));
        assert!(window.state.borrow().source_entry_id.is_none());

        window
            .ui
            .global::<EditorModel>()
            .invoke_compute_tilt_curves_for_open_design();

        assert_eq!(
            window.message(),
            (NOT_IN_LIBRARY.to_owned(), "info".to_owned())
        );
        assert!(!window.ui.global::<BatchModel>().get_tilt_visible());
        assert_eq!(
            long_jobs::running(),
            [] as [pleochroma_editor::long_jobs::LongJob; 0]
        );
    });
}

/// The press reads handles and numbers only: a library another thread holds does not stop it.
#[test]
fn the_press_reads_only_handles() {
    on_ui_thread(|| {
        let (_directory, db, entry_id) = library();
        let db = Arc::new(db);
        let window = bound_window(&db, entry_id);
        let held = db.lock().expect("not poisoned");
        let fault = refuse_next_thread("editor-tilt-curves");

        window
            .ui
            .global::<EditorModel>()
            .invoke_compute_tilt_curves_for_open_design();

        assert!(window.ui.global::<BatchModel>().get_tilt_visible());
        assert!(fault.reached());
        drop(held);
    });
}

#[test]
fn a_running_job_refuses_the_tilt_batch_by_name() {
    on_ui_thread(|| {
        let (_directory, db, entry_id) = library();
        let window = bound_window(&Arc::new(db), entry_id);
        let press = || {
            window
                .ui
                .global::<EditorModel>()
                .invoke_compute_tilt_curves_for_open_design();
        };
        let visible = || window.ui.global::<BatchModel>().get_tilt_visible();

        let other = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::Optimize));
        press();
        assert_eq!(window.message().0, LongJob::Optimize.refusal());
        assert!(!visible());
        other.finish(&window.ui);

        let _running = held_run(&window, false);
        press();
        assert_eq!(window.message().0, LongJob::TiltCurves.refusal());
        assert!(!visible());
        assert_eq!(
            long_jobs::refusal(LongJob::Optimize),
            Some(LongJob::TiltCurves.refusal())
        );
    });
}

#[test]
fn the_landing_shows_the_sentence_and_touches_no_library() {
    on_ui_thread(|| {
        let window = plain_window();
        let batch = window.ui.global::<BatchModel>();
        let landed = |outcome| {
            open_single_design_dialog(&window.ui);
            let (run, _) = held_run(&window, true);
            assert!(land(&window.ui, run, outcome));
            batch.get_tilt_summary().to_string()
        };
        // Without the mark nothing is recorded and the last check could not fail.
        window_thread::mark();
        let _ = window_thread::take_blocking();

        assert_eq!(
            landed(Ok(SingleOutcome::Stored { chosen: None })),
            "Saved the tilt curves of this design."
        );
        assert!(batch.get_tilt_done());
        let refused = landed(Err(Lost::NotStarted("no threads".into())));
        assert!(
            refused.starts_with("The tilt curves of this design were not computed")
                && refused.contains("no threads"),
            "{refused}"
        );
        assert_eq!(
            landed(Err(Lost::Panicked)),
            "The tilt curves of this design were not computed: the work stopped because of an \
             internal error."
        );

        // A library batch took the dialog over: the sentence is a message.
        open_single_design_dialog(&window.ui);
        let (run, _) = held_run(&window, true);
        batch.set_tilt_single(false);
        assert!(land(&window.ui, run, Err(Lost::Panicked)));
        assert_eq!(batch.get_tilt_summary(), "");
        assert!(window.message().0.contains("were not computed"));

        // A run that is not the newest says nothing.
        open_single_design_dialog(&window.ui);
        let (older, _) = held_run(&window, true);
        let _newer = held_run(&window, true);
        assert!(!land(
            &window.ui,
            older,
            Ok(SingleOutcome::Stored { chosen: None })
        ));
        assert_eq!(batch.get_tilt_summary(), "");
        assert!(!batch.get_tilt_done());
        assert_eq!(window_thread::take_blocking(), [] as [&str; 0]);
    });
}

#[test]
fn opening_another_design_ends_the_tilt_run_without_a_word() {
    on_ui_thread(|| {
        let window = plain_window();
        let batch = window.ui.global::<BatchModel>();
        let closed = Rc::new(Cell::new(0_u32));
        batch.on_tilt_close({
            let closed = Rc::clone(&closed);
            move || closed.set(closed.get() + 1)
        });
        cancel_tilt_run();
        abandon_tilt_run(&window.ui);
        assert_eq!(closed.get(), 0, "no run, nothing to close");

        for (in_dialog, closes) in [(true, 1), (false, 0)] {
            closed.set(0);
            open_single_design_dialog(&window.ui);
            let (run, cancel) = held_run(&window, in_dialog);
            cancel_tilt_run();
            assert!(cancel.load(AtomicOrdering::Relaxed));
            assert!(TILT_RUN.with(|slot| slot.run.awaits(run.run)));

            let (run, cancel) = held_run(&window, in_dialog);
            clear_analysis_results(&window.ui);
            assert!(cancel.load(AtomicOrdering::Relaxed));
            assert!(TILT_RUN.with(|slot| slot.run.is_empty() && slot.cancel.is_none()));
            assert_eq!(closed.get(), closes);
            assert!(!land(&window.ui, run, Ok(SingleOutcome::Cancelled)));
            assert_eq!(window.message().0, "");
            assert_eq!(batch.get_tilt_summary(), "");
        }
    });
}

#[test]
fn an_edit_during_the_run_keeps_the_curves() {
    on_ui_thread(|| {
        let window = plain_window();
        open_single_design_dialog(&window.ui);
        let (run, _) = held_run(&window, true);
        window
            .state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.0),
            })
            .expect("the edit applies");

        assert!(land(
            &window.ui,
            run,
            Ok(SingleOutcome::Stored { chosen: None })
        ));
        assert_eq!(
            window.ui.global::<BatchModel>().get_tilt_summary(),
            "Saved the tilt curves of this design. The design was changed meanwhile: these are \
             the curves of the saved design."
        );
    });
}

#[test]
fn progress_is_shown_only_while_the_run_is_awaited() {
    let step = |axis, done, total| progress_of(SweepProgress { axis, done, total });
    let (fraction, stage) = step(1, 8, 181).expect("a shown step");
    assert!((fraction - 8.0 / 181.0).abs() < f32::EPSILON);
    assert_eq!(stage, "Axis 2 of 4 (45\u{b0}) \u{b7} 8 / 181 steps");
    assert_eq!(step(1, 9, 181), None);
    assert!(step(0, 0, 0).is_some_and(|(fraction, _)| fraction == 0.0));
    let (_, stage) = step(9, 8, 181).expect("a shown step");
    assert!(
        stage.starts_with("Axis 10 of 4 (0\u{b0}) \u{b7} "),
        "{stage}"
    );

    on_ui_thread(|| {
        let window = plain_window();
        let batch = window.ui.global::<BatchModel>();
        open_single_design_dialog(&window.ui);
        let (run, _) = held_run(&window, true);
        show_progress(&window.ui, run.run, true, 0.5, "half");
        assert_eq!(batch.get_tilt_single_stage(), "half");
        assert!((batch.get_tilt_single_fraction() - 0.5).abs() < f32::EPSILON);

        drop(TILT_RUN.take());
        show_progress(&window.ui, run.run, true, 0.75, "late");
        assert_eq!(batch.get_tilt_single_stage(), "half");
        assert!((batch.get_tilt_single_fraction() - 0.5).abs() < f32::EPSILON);
    });
}

#[test]
fn the_result_names_the_librarys_choice() {
    const EDITED: &str =
        " The design was changed meanwhile: these are the curves of the saved design.";
    let stored = "Saved the tilt curves of this design.";
    let chosen = "Saved the tilt curves of this design, rated in Quartz. The design names no \
                  material, so the library chose this one.";
    let outcomes = [
        (
            SingleOutcome::Stored { chosen: None },
            stored,
            MessageKind::Success,
            true,
        ),
        (
            SingleOutcome::Stored {
                chosen: Some("Quartz".into()),
            },
            chosen,
            MessageKind::Success,
            true,
        ),
        (
            SingleOutcome::Cancelled,
            "Cancelled. Nothing was saved.",
            MessageKind::Info,
            false,
        ),
        (
            SingleOutcome::RowChanged,
            "The tilt curves were not saved: the design was changed or removed in the library \
             after you opened or saved it. Open it from the library again, or save it anew.",
            MessageKind::Warning,
            false,
        ),
        (
            SingleOutcome::Refused("its stone could not be built from the saved file".into()),
            "The tilt curves were not saved: its stone could not be built from the saved file.",
            MessageKind::Error,
            false,
        ),
    ];
    for (outcome, text, kind, has_tail) in outcomes {
        assert_eq!(result_text(&outcome, false), (text.to_owned(), kind));
        let edited = if has_tail {
            format!("{text}{EDITED}")
        } else {
            text.to_owned()
        };
        assert_eq!(result_text(&outcome, true), (edited, kind));
    }
}

/// Sweeps for the editor that holds `source`, as the worker of the press does.
fn sweep_for(db: &Mutex<Database>, source: &CatalogueSource) -> SingleOutcome {
    tilt::compute_saved_design(
        db,
        source.row.id,
        &|db| {
            Ok(source.current_row(db)?.map(|row| HeldRow {
                updated_at: row.updated_at,
            }))
        },
        &AtomicBool::new(false),
        &mut |_| {},
    )
}

/// The curves stored for `entry_id`.
fn curves_of(db: &Database, entry_id: i64) -> Option<TiltPerformanceCurves> {
    db.get_tilt_curves(entry_id).expect("reads")
}

/// Two editors load one row, the second writes it (a side value, which leaves the stamp alone)
/// and both finish out of order. The reopened library holds the second editor's curves.
#[test]
fn late_tilt_curves_of_another_editor_are_not_stored() {
    let (directory, db, entry_id) = library();
    let first = load(&db, entry_id);
    db.lock()
        .expect("not poisoned")
        .set_preview_axis(
            entry_id,
            Some(PreviewAxis {
                tilt_deg: 30.0,
                azimuth_deg: 120.0,
                second_deg: None,
            }),
        )
        .expect("the axis saves");
    let second = load(&db, entry_id);

    let outcome = sweep_for(&db, &second);
    assert!(
        matches!(outcome, SingleOutcome::Stored { .. }),
        "{outcome:?}"
    );
    let stored = curves_of(&db.lock().expect("not poisoned"), entry_id);
    assert_eq!(sweep_for(&db, &first), SingleOutcome::RowChanged);

    drop(db);
    let path = directory.path().join("vault.sqlite");
    let reopened = Database::new(path.to_str()).expect("the library reopens");
    assert_eq!(curves_of(&reopened, entry_id), stored);
}

/// Curves are stored after this window's own writes to the row (a tag, the planner mark),
/// although the tag moves the stamp of the load; a write of another window then refuses them.
#[test]
fn curves_follow_own_writes_and_stop_at_a_foreign_one() {
    use crate::gui::library::own_writes;
    let (directory, db, entry_id) = library();
    let source = load(&db, entry_id);
    {
        let db = db.lock().expect("not poisoned");
        own_writes::keeping_design(&db, &[entry_id], || db.add_tag_to_entry(entry_id, "Mine"))
            .expect("tags");
        own_writes::keeping_design(&db, &[entry_id], || db.set_planner_excluded(entry_id, true))
            .expect("marks");
    }
    let outcome = sweep_for(&db, &source);
    assert!(
        matches!(outcome, SingleOutcome::Stored { .. }),
        "{outcome:?}"
    );

    let path = directory.path().join("vault.sqlite");
    let other = Database::new(path.to_str()).expect("another window opens it");
    other.add_tag_to_entry(entry_id, "Theirs").expect("tags");
    let stored = curves_of(&other, entry_id);
    assert_eq!(sweep_for(&db, &source), SingleOutcome::RowChanged);
    assert_eq!(curves_of(&other, entry_id), stored);
}

/// An own dialog that shows the end of the run before is taken over; a library batch's dialog
/// is left alone, also while it is hidden.
#[test]
fn a_superseding_run_takes_over_the_single_design_dialog() {
    assert!(takes_dialog(false, false, false), "a closed dialog is free");
    assert!(
        takes_dialog(true, true, false),
        "the end of the run before is taken over"
    );
    assert!(
        !takes_dialog(true, false, false),
        "a library batch owns the dialog"
    );
    for (visible, single) in [(false, false), (true, true), (true, false)] {
        assert!(
            !takes_dialog(visible, single, true),
            "a hidden library batch"
        );
    }
}
