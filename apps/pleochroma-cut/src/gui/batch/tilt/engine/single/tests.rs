//! Tests of the sweep of one saved design.

use super::{
    super::{local_sweep, process_local_entry},
    *,
};
use crate::gui::batch::{
    UnusableGeometry,
    catalogue_material::Untraceable,
    failures::FailureKind,
    frosting_scan::test_faults::{Library, SideInput},
    test_records::{design_file_text, flat_curves, store_design_file, store_design_with_index},
    tilt::scan::scan_missing_tilt_curve_ids,
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::model::preview::PreviewMaterialSource;
use std::{cell::Cell, io::ErrorKind};

fn memory() -> Database {
    Database::new(Some(":memory:")).expect("in-memory database opens")
}

/// The row `id` as it is now, held.
fn row_of(db: &Database, id: i64) -> anyhow::Result<Option<HeldRow>> {
    Ok(Some(HeldRow {
        updated_at: db.entry_updated_at(id)?,
    }))
}

/// A design in `name` at a 9 mm girdle width.
fn named_design(db: &Database, name: &str) -> i64 {
    let selection = MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    store_design_file(db, "named.psdd", text.into_bytes())
}

fn guard(db: &Mutex<Database>) -> std::sync::MutexGuard<'_, Database> {
    db.lock().expect("the database lock is not poisoned")
}

fn compute(db: &Mutex<Database>, id: i64, cancel: &AtomicBool) -> SingleOutcome {
    compute_saved_design(
        db,
        id,
        &|db: &Database| row_of(db, id),
        cancel,
        &mut |_| {},
    )
}

fn listed(db: &Mutex<Database>) -> Vec<i64> {
    scan_missing_tilt_curve_ids(&guard(db)).expect("the library reads")
}

#[test]
fn the_curves_of_a_typed_index_are_swept_and_stored_in_the_librarys_material() {
    let library = || {
        let db = memory();
        let selection = MaterialSelection {
            refractive_index_override: Some(1.545),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, None, None);
        let id = store_design_file(&db, "typed.psdd", text.into_bytes());
        db.set_preview_material(id, "Quartz", None, PreviewMaterialSource::RefractiveIndex)
            .expect("the preview material stores");
        (Mutex::new(db), id)
    };

    let (editor, id) = library();
    assert_eq!(
        compute(&editor, id, &AtomicBool::new(false)),
        SingleOutcome::Stored {
            chosen: Some("Quartz".to_owned())
        }
    );

    let (batch, batch_id) = library();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&batch, &angle_table_entries);
    assert_eq!(
        process_local_entry(&ctx, &local_sweep(1), batch_id, &AtomicBool::new(false)),
        Outcome::Computed
    );

    let curves = guard(&editor).get_tilt_curves(id).expect("reads");
    assert!(curves.is_some());
    assert_eq!(curves, guard(&batch).get_tilt_curves(batch_id).expect("reads"));
    assert_eq!(listed(&editor), [] as [i64; 0]);
    assert_eq!(listed(&batch), [] as [i64; 0]);
}

#[test]
fn a_freshly_saved_design_stores_its_curves_under_its_own_material() {
    let db = memory();
    let id = named_design(&db, "Emerald");
    let db = Mutex::new(db);

    assert_eq!(
        compute(&db, id, &AtomicBool::new(false)),
        SingleOutcome::Stored { chosen: None }
    );
    let state = guard(&db)
        .get_preview_material_state(id)
        .expect("the state reads");
    assert_eq!(state.name.as_deref(), Some("Emerald"));
    assert_eq!(state.girdle_mm, Some(9.0));
    assert_eq!(state.source, PreviewMaterialSource::DesignFile);

    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    assert!(resolve_design(&ctx, id, &AtomicBool::new(false)).is_ok());
    assert_eq!(listed(&db), [] as [i64; 0]);
}

#[test]
fn a_row_that_moved_on_takes_no_curves() {
    let library = || {
        let db = memory();
        let id = named_design(&db, "Sapphire");
        (Mutex::new(db), id)
    };
    let stored = |db: &Mutex<Database>, id| guard(db).get_tilt_curves(id).expect("reads");
    let idle = AtomicBool::new(false);

    // Gone before any work, and gone at the save.
    for (held_calls, steps_expected) in [(0_u32, false), (1, true)] {
        let (db, id) = library();
        let calls = Cell::new(0_u32);
        let steps = Cell::new(0_usize);
        let row_now = |db: &Database| {
            calls.set(calls.get() + 1);
            if calls.get() > held_calls {
                return Ok(None);
            }
            row_of(db, id)
        };
        let outcome = compute_saved_design(&db, id, &row_now, &idle, &mut |_| {
            steps.set(steps.get() + 1);
        });
        assert_eq!(outcome, SingleOutcome::RowChanged);
        assert_eq!(steps.get() > 0, steps_expected);
        assert_eq!(stored(&db, id), None);
    }

    // A rename during the sweep moves the stamp and not the design.
    let (db, id) = library();
    let renamed = Cell::new(false);
    let outcome = compute_saved_design(&db, id, &|db: &Database| row_of(db, id), &idle, &mut |_| {
        if !renamed.replace(true) {
            let db = guard(&db);
            let before = db.entry_updated_at(id).expect("the stamp reads");
            db.rename_diagram_entry(id, "Later").expect("renames");
            assert_ne!(db.entry_updated_at(id).expect("the stamp reads"), before);
        }
    });
    assert!(renamed.get());
    assert!(matches!(outcome, SingleOutcome::Stored { .. }), "{outcome:?}");
    assert!(stored(&db, id).is_some());

    // Cancelled before the call, and by the first step.
    let (db, id) = library();
    assert_eq!(
        compute(&db, id, &AtomicBool::new(true)),
        SingleOutcome::Cancelled
    );
    assert_eq!(stored(&db, id), None);

    let (db, id) = library();
    let cancel = AtomicBool::new(false);
    let outcome = compute_saved_design(&db, id, &|db: &Database| row_of(db, id), &cancel, &mut |_| {
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(outcome, SingleOutcome::Cancelled);
    assert_eq!(stored(&db, id), None);

    let (db, id) = library();
    let outcome = compute_saved_design(
        &db,
        id,
        &|_: &Database| Err(anyhow::anyhow!("locked")),
        &idle,
        &mut |_| {},
    );
    assert_eq!(outcome, SingleOutcome::Refused("locked".to_owned()));
}

#[test]
fn an_unresolved_design_says_why() {
    let db = Mutex::new(memory());
    let entries = Mutex::new(BTreeSet::new());
    let ask = |prepare: &dyn Fn(&BatchContext<'_>), outcome| {
        let ctx = BatchContext::for_tests(&db, &entries);
        prepare(&ctx);
        unresolved(&ctx, 7, outcome)
    };
    let why = |text: &str| SingleOutcome::Refused(text.to_owned());

    let unread = |ctx: &BatchContext<'_>| {
        ctx.failures.note(
            FailureKind::Unread,
            7,
            "Oval",
            "the frosting could not be read: locked.",
        );
    };
    assert_eq!(
        ask(&unread, Outcome::Failed),
        why("the frosting could not be read: locked")
    );
    for (material, text) in [
        (
            Untraceable::NoMaterial,
            "it has neither a material nor a refractive index; pick a material on the Stone tab \
             and save it",
        ),
        (
            Untraceable::NoMatch,
            "no built-in material has its refractive index; pick a material on the Stone tab and \
             save it",
        ),
        (
            Untraceable::NotInLibrary("Xyz".into()),
            "its material Xyz is not in the library",
        ),
        (
            Untraceable::IndexDoesNotFit("Ruby".into()),
            "its refractive index does not fit Ruby",
        ),
        (
            Untraceable::NeedsPathTraced,
            "its material has a Physics color, which only Path-Traced draws",
        ),
    ] {
        let skip = |ctx: &BatchContext<'_>| ctx.skipped.note(7, material.clone());
        assert_eq!(ask(&skip, Outcome::Skipped), why(text));
    }
    for (geometry, text) in [
        (UnusableGeometry::NoPlanes, "it has no facets"),
        (
            UnusableGeometry::Approximate("the masts do not agree.".into()),
            "its stone cannot be rebuilt exactly: the masts do not agree",
        ),
    ] {
        let skip = |ctx: &BatchContext<'_>| {
            ctx.skipped.note_geometry(7, "Oval", geometry.clone());
            assert_eq!(ctx.skipped.reason(8), None);
        };
        assert_eq!(ask(&skip, Outcome::Skipped), why(text));
    }
    assert_eq!(
        ask(&|_| {}, Outcome::Failed),
        why("its stone could not be built from the saved file")
    );
    assert_eq!(ask(&|_| {}, Outcome::Gone), SingleOutcome::RowChanged);
    assert_eq!(ask(&|_| {}, Outcome::Stale), SingleOutcome::RowChanged);
    assert_eq!(ask(&|_| {}, Outcome::Cancelled), SingleOutcome::Cancelled);
}

#[test]
fn a_whole_run_of_an_unresolved_design_names_the_reason() {
    let input = SideInput::Frosting;
    let library = Library::with_prior_results();
    library.make_unreadable(input);
    let before = library.stored();
    let outcome = compute(&library.db, library.entry_id, &AtomicBool::new(false));
    assert!(
        matches!(&outcome, SingleOutcome::Refused(why) if why.contains(input.named())),
        "{outcome:?}"
    );
    assert_eq!(library.stored(), before);

    let db = memory();
    let id = store_design_with_index(&db, "none", MaterialSelection::none(), None);
    let db = Mutex::new(db);
    assert_eq!(
        compute(&db, id, &AtomicBool::new(false)),
        SingleOutcome::Refused(
            "it has neither a material nor a refractive index; pick a material on the Stone tab \
             and save it"
                .to_owned()
        )
    );
    assert_eq!(guard(&db).get_tilt_curves(id).expect("reads"), None);
}

#[test]
fn a_sweep_without_curves_says_why() {
    let curves = flat_curves(2.0);
    assert_eq!(swept(Ok(Some(curves.clone())), false), Ok(curves.clone()));
    assert_eq!(swept(Ok(Some(curves.clone())), true), Ok(curves));
    assert_eq!(swept(Ok(None), true), Err(SingleOutcome::Cancelled));
    assert_eq!(
        swept(Ok(None), false),
        Err(SingleOutcome::Refused(
            "the stone has nothing to measure".to_owned()
        ))
    );
    let refusal = WorkerSpawnError {
        kind: ErrorKind::WouldBlock,
        message: "no threads".into(),
    };
    assert_eq!(
        swept(Err(refusal), false),
        Err(SingleOutcome::Refused(
            "could not start a pose worker thread: no threads".to_owned()
        ))
    );
}

#[test]
fn a_library_that_cannot_be_read_or_written_refuses_with_its_text() {
    let library = || {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let id = named_design(&db, "Sapphire");
        (directory, path, Mutex::new(db), id)
    };
    let drop_table = |path: &std::path::Path, table: &str| {
        rusqlite::Connection::open(path)
            .expect("a second connection opens")
            .execute_batch(&format!("PRAGMA foreign_keys = OFF; DROP TABLE {table};"))
            .expect("the table is dropped");
    };

    let (_directory, path, db, id) = library();
    drop_table(&path, "custom_gem_materials");
    let outcome = compute(&db, id, &AtomicBool::new(false));
    assert!(
        matches!(&outcome, SingleOutcome::Refused(why)
            if why.starts_with("the library's custom materials could not be read")
                && !why.ends_with('.')),
        "{outcome:?}"
    );

    let (_directory, path, db, id) = library();
    let cancel = AtomicBool::new(false);
    let calls = Cell::new(0_u32);
    let dropped = Cell::new(false);
    // The second call is the one of the save: the raised flag ends the retries at once.
    let row_now = |db: &Database| {
        calls.set(calls.get() + 1);
        if calls.get() > 1 {
            cancel.store(true, Ordering::Relaxed);
        }
        row_of(db, id)
    };
    let outcome = compute_saved_design(&db, id, &row_now, &cancel, &mut |_| {
        if !dropped.replace(true) {
            drop_table(&path, "diagram_tilt_curves");
        }
    });
    assert!(
        matches!(&outcome, SingleOutcome::Refused(why)
            if why.contains("diagram_tilt_curves") && !why.ends_with('.')),
        "{outcome:?}"
    );
}
