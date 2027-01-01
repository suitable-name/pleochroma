use super::{
    super::{
        catalogue::{CatalogueSource, DesignRow},
        confirm::changed_on_disk_question,
        recovery::ContentRevision,
        save_finish::apply_native_receipt,
        save_worker::{SaveDestination, SaveFailure},
    },
    AfterDialog, SaveHandles, SavePipeline, SavePrepInput, SavedState, after_dialog,
    known_save_target,
    preparation::{
        PendingPreparation, SaveContent, needs_renewal, prep_input, renew,
        schedule_native_preparation,
    },
    queue_tests::{capture, catalogue_design},
    writing::replaced_design_notice,
};
use crate::{
    MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{editor::state::EditorState, messages::MessageKind},
    publish::FileVersion,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta,
    native::{RiRangeChoice, design_from_str},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// Without a design every Save and export is refused, and the reason is on screen.
#[test]
fn without_a_design_every_save_and_export_is_refused_with_the_reason() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("window");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        assert!(!super::super::design_is_open(&ui, &state));
        assert_eq!(ui.get_toast_message(), "Open or create a design first.");
        assert!(ui.get_toast_visible());
        ui.set_toast_visible(false);
        state.borrow_mut().has_design = true;
        assert!(super::super::design_is_open(&ui, &state));
        assert!(!ui.get_toast_visible());
    });
}

/// Only reached when something is wrong: it ends a wait that would otherwise never end.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// A save that lands after its design was replaced still says what it did. Fails if a
/// written file or a failure goes unreported again.
#[test]
fn a_save_landing_after_its_design_was_replaced_is_reported() {
    let written = replaced_design_notice(Ok(Some(Path::new("stone.psdd"))));
    assert!(written.is_some_and(|(text, kind)| text.contains("stone.psdd") && kind == MessageKind::Info));
    let message = SaveFailure::Message("Nothing was saved.".into());
    let failed = replaced_design_notice(Err(&message));
    assert_eq!(failed, Some(("Nothing was saved.".to_owned(), MessageKind::Error)));
    assert_eq!(replaced_design_notice(Ok(None)), None);
}

/// The captured save looks at its file: one that another program wrote is not replaced.
#[test]
fn a_save_refuses_a_file_it_does_not_know() {
    let folder = tempfile::tempdir().expect("folder");
    let library = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(library.to_str()).expect("vault")));
    let mut editor = catalogue_design();
    let path = folder.path().join("ring.psdd");

    let first = capture(&mut editor, &path, &db).run();
    assert!(matches!(first, Ok(Some(_))), "the first save writes");
    std::fs::write(&path, "foreign").expect("another program");

    let second = capture(&mut editor, &path, &db).run();
    assert!(matches!(second, Err(SaveFailure::ChangedOnDisk { .. })));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "foreign");
}

/// The order of two saves is the order of their captures: the later one keeps the location.
#[test]
fn a_save_as_confirmed_after_a_quick_save_is_the_newer_one() {
    let folder = tempfile::tempdir().expect("folder");
    let library = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(library.to_str()).expect("vault")));
    let mut editor = catalogue_design();
    let quick = SavedState::capture(&mut editor, None);
    let dialog = SavedState::capture(&mut editor, None);
    assert!(quick.request.order() < dialog.request.order());

    let new = folder.path().join("new.psdd");
    let mut quick_job = capture(&mut editor, &folder.path().join("old.psdd"), &db);
    quick_job.request = quick.request;
    let mut dialog_job = capture(&mut editor, &new, &db);
    dialog_job.request = dialog.request;

    let mut later = dialog_job.run().expect("write").expect("receipt");
    let mut earlier = quick_job.run().expect("write").expect("receipt");
    assert!(apply_native_receipt(&mut editor, &mut later));
    assert_eq!(known_save_target(&editor), Some(new.clone()));
    assert!(!apply_native_receipt(&mut editor, &mut earlier));
    assert_eq!(known_save_target(&editor), Some(new));
}

#[test]
fn what_a_finished_save_dialog_does_depends_on_the_document() {
    for (live, same_document, expected) in [
        (false, false, AfterDialog::WindowGone),
        (false, true, AfterDialog::WindowGone),
        (true, false, AfterDialog::OtherDesign),
        (true, true, AfterDialog::GoOn),
    ] {
        assert_eq!(
            after_dialog(live, same_document),
            expected,
            "{live} {same_document}"
        );
    }
}

/// A second preparation takes the present metadata and keeps the design of the request.
#[test]
fn a_second_preparation_keeps_the_design_and_takes_the_new_metadata() {
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let mut editor = EditorState::fresh();
    editor.file_extras.metadata.title = "Before".to_owned();
    editor.design.ri_range_choice = RiRangeChoice::Estimate;
    let state = Rc::new(RefCell::new(editor));
    let handles = SaveHandles {
        state: Rc::clone(&state),
        db,
        source: Arc::new(Mutex::new(LibrarySource::default())),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        pipeline: Rc::new(SavePipeline::default()),
    };
    let (design, saved) = {
        let mut st = state.borrow_mut();
        (st.design.clone(), SavedState::capture(&mut st, None))
    };
    let ctx = saved.into_context(
        &handles,
        SaveDestination::Own("d/ring.psdd".into()),
        Arc::default(),
        None,
    );
    let mut pending = PendingPreparation {
        ctx,
        content: SaveContent {
            design: Arc::new(design),
            solved: None,
        },
    };
    let asked = pending.ctx.revision;

    {
        let mut st = state.borrow_mut();
        st.apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("applies");
        st.design.ri_range_choice = RiRangeChoice::Off;
        st.file_extras.metadata.title = "After".to_owned();
        st.mark_metadata_edited();
    }
    renew(&mut pending, &state.borrow());
    let input = prep_input(&pending);

    assert_eq!(input.design.girdle_diameter_mm, None);
    assert_eq!(input.file_extras.metadata.title, "After");
    assert_eq!(
        input.file_extras.metadata.ri_range_choice(),
        RiRangeChoice::Estimate
    );
    assert_eq!(pending.ctx.revision.geometry, asked.geometry);
    assert_eq!(
        pending.ctx.revision.metadata,
        state.borrow().content_revision().metadata
    );
    assert_ne!(pending.ctx.revision.metadata, asked.metadata);
    // The save point is the one of the request, so the later edit stays unsaved.
    let ctx = pending.ctx;
    assert!(state.borrow_mut().record_saved_revision(
        &ctx.epoch,
        ctx.request.order(),
        ctx.revision,
        ctx.save_point,
    ));
    assert!(state.borrow().is_dirty());
}

#[test]
fn a_save_is_prepared_again_only_for_a_library_design_with_new_metadata() {
    let revision = |geometry, metadata| ContentRevision { geometry, metadata };
    let asked = revision(4, 2);
    for (has_row, now, expected) in [
        (true, revision(4, 3), true),
        (true, revision(5, 3), true),
        (true, revision(5, 2), false),
        (true, revision(4, 2), false),
        (false, revision(4, 3), false),
    ] {
        assert_eq!(
            needs_renewal(has_row, asked, now),
            expected,
            "{has_row} {now:?}"
        );
    }
}

#[test]
fn the_question_about_a_changed_file_names_the_file_and_its_backup() {
    assert_eq!(
        changed_on_disk_question(Path::new("d/ring.psdd")),
        (
            "File Changed on Disk",
            "'d/ring.psdd' was changed by another program since this design was opened or last \
             saved. Replace it? The file as it is now is kept as 'd/ring.psdd.bak'."
                .to_owned(),
            "Replace File",
        )
    );

    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("ring.psdd");
    std::fs::write(&path, "foreign").expect("write");
    let found = FileVersion::read(&path).expect("read").expect("a file");
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let job = capture(&mut catalogue_design(), &path, &db);
    let changed = SaveFailure::ChangedOnDisk {
        job: Box::new(job),
        found,
    };
    assert_eq!(
        replaced_design_notice(Err(&changed)),
        Some((
            format!(
                "'{}' was changed by another program, so the save did not replace it. Nothing was \
                 saved.",
                path.display()
            ),
            MessageKind::Error
        ))
    );
}

/// The scheduler Save uses returns while the vault is held, and prepares
/// once on another thread. Fails if `schedule_native_preparation` prepares on the calling thread:
/// it then waits out the holder, which reports the vault as released before the call returned.
#[test]
fn the_save_scheduler_returns_while_the_vault_is_held_and_prepares_once() {
    let folder = tempfile::tempdir().expect("library folder");
    let library = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(library.to_str()).expect("vault")));
    let mut editor = EditorState::fresh();
    editor.design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    editor.file_extras.metadata.title = "Prepared revision".to_owned();
    let id = capture(&mut editor, &folder.path().join("row.psdd"), &db)
        .run()
        .expect("first disk receipt")
        .expect("first writer")
        .catalogue
        .expect("first write-back")
        .expect("inserted")
        .0;
    let row = CatalogueSource::capture(&db.lock().expect("vault"), id)
        .expect("the row reads")
        .expect("the row is there");
    // The title comes from the row, not from the editor.
    editor.file_extras.metadata.title = "Own title".to_owned();
    let input = SavePrepInput {
        design: editor.design.clone(),
        solved: None,
        placeholder_note: None,
        db: Arc::clone(&db),
        row: DesignRow::Bound(row),
        file_extras: editor.file_extras_for_write(),
        original_asc_text: None,
        printed_proportions: None,
        history_entries: Vec::new(),
        custom_materials: Arc::default(),
    };

    let released = Arc::new(AtomicBool::new(false));
    let (locked, vault_held) = mpsc::channel();
    let (release, release_asked) = mpsc::channel::<()>();
    let holder = {
        let db = Arc::clone(&db);
        let released = Arc::clone(&released);
        std::thread::spawn(move || {
            let guard = db.lock().expect("hold the vault");
            locked.send(()).expect("report the hold");
            let _ = release_asked.recv_timeout(HOLD_LIMIT);
            released.store(true, Ordering::SeqCst);
            drop(guard);
        })
    };
    vault_held.recv().expect("the vault is held");

    let caller = std::thread::current().id();
    let (done, outcome) = mpsc::channel();
    schedule_native_preparation(input, move |result| {
        done.send((std::thread::current().id(), result))
            .expect("report the preparation");
    })
    .expect("the preparation thread starts");
    assert!(
        !released.load(Ordering::SeqCst),
        "the scheduler returned only after the vault was released"
    );
    assert!(
        matches!(outcome.try_recv(), Err(mpsc::TryRecvError::Empty)),
        "nothing is prepared while the vault is held"
    );

    // The holder may already be gone only if the wait above ran out, which failed the test.
    release.send(()).expect("release the vault");
    let (worker, result) = outcome.recv_timeout(HOLD_LIMIT).expect("one preparation");
    assert_ne!(worker, caller, "the vault is read off the calling thread");
    let prepared = result.expect("the save is prepared");
    let reopened = design_from_str(&prepared.design_text).expect("the prepared text reopens");
    assert_eq!(reopened.metadata.title, "Prepared revision");
    // The source row's stamp is read by the preparation itself, off the calling thread.
    let stamp = pleochroma_vault::local::parse_source_stamp(&reopened.design.meta.footnotes);
    assert_eq!(stamp.map(|stamp| stamp.entry_id), Some(id));
    assert!(
        matches!(
            outcome.recv_timeout(HOLD_LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ),
        "the save is prepared exactly once"
    );
    holder.join().expect("holder joined");
}

fn held_save(
    db: &Arc<Mutex<Database>>,
    path: &Path,
) -> (Rc<RefCell<EditorState>>, PendingPreparation, CatalogueSource) {
    let mut editor = catalogue_design();
    editor.has_design = true;
    let id = capture(&mut editor, path, db)
        .run().expect("first write").expect("first receipt")
        .catalogue.expect("write-back").expect("library row").0;
    let bound = CatalogueSource::capture(&db.lock().expect("vault"), id)
        .expect("capture").expect("row");
    editor.source_entry_id = Some(id);
    editor.document_epoch().seed_catalogue_source(bound.clone(), Some(editor.content_revision()));
    let state = Rc::new(RefCell::new(editor));
    super::super::remember_editor_state(&state);
    let handles = SaveHandles {
        state: Rc::clone(&state),
        db: Arc::clone(db),
        source: Arc::new(Mutex::new(LibrarySource::default())),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        pipeline: Rc::new(SavePipeline::default()),
    };
    let (design, saved) = {
        let mut st = state.borrow_mut();
        (st.design.clone(), SavedState::capture(&mut st, None))
    };
    let ctx = saved.into_context(&handles, SaveDestination::Own(path.to_path_buf()), Arc::default(), None);
    let content = SaveContent { design: Arc::new(design), solved: None };
    (state, PendingPreparation { ctx, content }, bound)
}

fn queue_held_rename(ui: &MainWindow, bound: CatalogueSource, expect_rebind: bool) {
    let token = super::super::pending_catalogue_edit(bound.row.id, &bound.vault_for_test());
    let id = bound.row.id;
    crate::gui::vault_desk::write(
        ui,
        move |vault| vault.write(|db| {
            crate::gui::library::own_writes::keeping_design(db, &[id], || {
                db.rename_diagram_entry(id, "After the fence").expect("rename");
            });
            let changed = CatalogueSource::capture(db, id).expect("capture").expect("row");
            (db.own_writes(), changed)
        }),
        move |_, answer| {
            let (journal, changed) = answer.expect("rename reply");
            let rebound = super::super::rebind_catalogue_edit(
                &journal, &bound.row, &changed.row, &changed.vault_for_test(),
            );
            assert_eq!(rebound, expect_rebind);
            drop(token);
        },
    );
}

#[test]
fn the_save_handoff_waits_for_the_row_edit_and_rechecks_the_document() {
    on_ui_thread(|| {
        for replace_document in [false, true] {
            let folder = tempfile::tempdir().expect("folder");
            let path = folder.path().join("vault.sqlite");
            let db = Arc::new(Mutex::new(Database::new(path.to_str()).expect("vault")));
            let ui = MainWindow::new().expect("window");
            let (state, pending, bound) = held_save(&db, &folder.path().join("ring.psdd"));
            crate::gui::vault_desk::install(&db);
            let captured = crate::gui::background::Posted::default();
            let reached = Rc::new(std::cell::Cell::new(false));
            let finished = Rc::clone(&reached);
            captured.capture(|| {
                queue_held_rename(&ui, bound, !replace_document);
                super::preparation::after_catalogue_edits(&ui, pending, move |_, pending| {
                    let st = pending.ctx.state.borrow();
                    let revision = st.content_revision();
                    assert!(needs_renewal(true, pending.ctx.revision, revision));
                    let DesignRow::Bound(refreshed) = super::super::catalogue::design_row(&st) else {
                        panic!("the library row binding disappeared");
                    };
                    assert_eq!(refreshed.row.title, "After the fence");
                    finished.set(true);
                });
            });
            captured.wait_for(2);
            assert!(!reached.get(), "the rename reply has not landed");
            let replacement_revision = replace_document.then(|| {
                // A different open document replaces the bound one while both replies are queued.
                let mut replacement = catalogue_design();
                replacement.has_design = true;
                let mut st = state.borrow_mut();
                st.replace_wholesale(replacement);
                st.content_revision()
            });
            assert_eq!(captured.land(), 2);
            assert_eq!(reached.get(), !replace_document);
            if let Some(revision) = replacement_revision {
                let st = state.borrow();
                assert!(st.has_design);
                assert_eq!(st.source_entry_id, None);
                assert_eq!(st.content_revision(), revision);
            }
            crate::gui::window_local::release_all();
        }
    });
}
