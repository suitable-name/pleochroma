//! Two copies of one plan, one library file. Accept in one
//! must not replace what the other stored meanwhile.

use super::{AcceptError, ConflictKind, FitWrite, conflict_of, write_fit, write_fit_observed};
use crate::gui::{
    rough_colour::{
        store,
        test_store::{LibraryFile, save_colour, save_rows},
        wizard::{
            actions::fit_facts,
            fitwork::FitOutput,
            state::{LoadedColour, ShownFit, State},
            test_fixtures::fitted_state,
        },
    },
    vault_desk::Vault,
};
use pleochroma_cut_core::rough_plan::{
    colour_fit::solve::{FitSetupRecord, FitSurface},
    photometry::{PixelMask, ResampledImage, WorkingGrid},
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION},
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::zoning::{ColourRevision, PhotoStamp, RoughColourRow, SavedPlanStamp},
};
use std::{
    cell::Cell,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

fn image(value: f32) -> ResampledImage {
    let grid = WorkingGrid::fit([0, 0, 4, 3], 4).expect("a small grid");
    let n = grid.width * grid.height;
    ResampledImage {
        grid,
        values: vec![[value; 3]; n],
        variance: vec![[0.01; 3]; n],
        coverage: vec![1.0; n],
        mask: PixelMask::new(grid.width, grid.height).expect("a small mask"),
    }
}

fn colour(created: i64) -> RoughColour {
    RoughColour {
        zoned: State::new().geometry_or_empty(),
        fit_json: format!("{{\"made\":{created}}}"),
        version: ZONING_FORMAT_VERSION,
        created,
    }
}

/// What the plan of `revision` says after it was saved again.
fn with_another_plan_row(revision: &ColourRevision) -> ColourRevision {
    ColourRevision {
        plan: Some(SavedPlanStamp {
            updated_at: 9,
            payload_version: 1,
            payload: "{\"b\":1}".to_owned(),
        }),
        ..revision.clone()
    }
}

/// An Accept after a save of the plan compares the color and the photos, not the plan row; a
/// color that another window stored or removed is still found.
#[test]
fn an_accept_after_a_save_of_the_plan_compares_the_color_only() {
    let rename: Change<'_> = &|db, plan| {
        db.rename_saved_rough_plan(plan, "Plan B", Some("{\"b\":1}"), 9)
            .expect("a newer plan");
    };
    let recolor: Change<'_> = &|db, plan| {
        save_colour(db, plan, &colour(2), &[(0, &image(0.25))]);
    };
    let nothing: Change<'_> = &|_, _| {};
    let rows: [(bool, Change<'_>, bool, bool); 6] = [
        (true, rename, false, true),
        (false, rename, false, false),
        (true, recolor, false, false),
        (true, nothing, true, true),
        (false, nothing, true, false),
        (false, nothing, false, true),
    ];
    for (row, (plan_saved, change, remove, stored)) in rows.into_iter().enumerate() {
        let library = colored_library();
        let vault = vault_of_a_window(&library);
        let loaded = LoadedColour {
            revision: revision(&library),
            plan_saved,
        };
        change(&library.open(), library.plan);
        if remove {
            rusqlite::Connection::open(&library.path)
                .expect("a second handle")
                .execute_batch("DELETE FROM rough_colour; DELETE FROM rough_colour_photo")
                .expect("removed");
        }
        let before = revision(&library);
        let mut asked = fit(&library, 3, None);
        asked.loaded = Some(loaded);
        let answer = accept(&vault, asked);
        if stored {
            let written = answer.expect("stored");
            assert_eq!(
                written.colour.map(|c| c.created),
                Some(3),
                "row {row}"
            );
        } else {
            assert_conflict(answer, ConflictKind::Changed, &before);
            assert_eq!(revision(&library), before, "row {row}");
        }
    }
}

#[test]
fn each_pair_of_loaded_and_stored_color_has_one_answer() {
    let holding = |created: i64| ColourRevision {
        colour: Some(RoughColourRow {
            plan_id: 7,
            zoned_json: "{}".into(),
            fit_json: "{}".into(),
            version: ZONING_FORMAT_VERSION,
            created,
        }),
        ..ColourRevision::default()
    };
    let (a, b) = (holding(1), holding(2));
    let a2 = with_another_plan_row(&a);
    let empty = ColourRevision::default();
    let photos_only = ColourRevision {
        photos: vec![PhotoStamp {
            view: 0,
            kind: "values".to_owned(),
            width: 4,
            height: 3,
            encoding: "f16".to_owned(),
            byte_len: 72,
            digest: 1,
        }],
        ..ColourRevision::default()
    };
    let unsaved = |revision: &ColourRevision| {
        Some(LoadedColour {
            revision: revision.clone(),
            plan_saved: false,
        })
    };
    let saved = |revision: &ColourRevision| {
        Some(LoadedColour {
            revision: revision.clone(),
            plan_saved: true,
        })
    };
    let changed = Some(ConflictKind::Changed);
    let rows = [
        (None, &empty, None),
        (None, &a, Some(ConflictKind::NotLoaded)),
        (unsaved(&a), &a, None),
        (unsaved(&a), &a2, changed),
        (saved(&a), &a2, None),
        (saved(&a), &b, changed),
        (saved(&a), &empty, None),
        (unsaved(&a), &empty, changed),
        (None, &photos_only, Some(ConflictKind::NotLoaded)),
        // "Replace It" over a plan that lost its color must not ask again.
        (unsaved(&empty), &empty, None),
    ];
    for (row, (loaded, current, expected)) in rows.into_iter().enumerate() {
        assert_eq!(
            conflict_of(loaded.as_ref(), current),
            expected,
            "row {row}"
        );
    }
}

/// A library file whose plan has a color and the photo of view 0.
fn colored_library() -> LibraryFile {
    let library = LibraryFile::new();
    save_colour(&library.open(), library.plan, &colour(1), &[(0, &image(0.25))]);
    library
}

fn revision(library: &LibraryFile) -> ColourRevision {
    library
        .open()
        .colour_revision(library.plan)
        .expect("a revision")
}

fn fit(library: &LibraryFile, created: i64, loaded: Option<ColourRevision>) -> FitWrite {
    FitWrite {
        plan_id: library.plan,
        colour: colour(created),
        photos: vec![(1, image(0.75))],
        keep_cached: false,
        loaded: loaded.map(|revision| LoadedColour {
            revision,
            plan_saved: false,
        }),
    }
}

fn accept(vault: &Vault, fit: FitWrite) -> Result<ColourRevision, AcceptError> {
    write_fit(vault, fit, &AtomicBool::new(false), |_| Ok(()))
}

/// The vault over the shared handle `db` of the library file.
fn vault_over(db: &Arc<Mutex<Database>>, library: &LibraryFile) -> Vault {
    Vault::for_test(Arc::clone(db), library.path.to_str().map(str::to_owned))
}

/// The vault of a window on the library file.
fn vault_of_a_window(library: &LibraryFile) -> Vault {
    vault_over(&Arc::new(library.window()), library)
}

/// The color rows and the photo rows as plain SQL reads them.
type StoredRows = (Vec<(i64, i64, String, String)>, Vec<(i64, String, Vec<u8>)>);

fn stored_rows(library: &LibraryFile) -> StoredRows {
    let sql = rusqlite::Connection::open(&library.path).expect("a second handle");
    let colours = sql
        .prepare("SELECT version, created, zoned_json, fit_json FROM rough_colour")
        .expect("the color query")
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .expect("the color rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("readable colors");
    let photos = sql
        .prepare("SELECT view, kind, data_blob FROM rough_colour_photo ORDER BY view, kind")
        .expect("the photo query")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("the photo rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("readable photos");
    (colours, photos)
}

/// The sentence of a refusal that is no conflict.
fn stopped(refused: Result<ColourRevision, AcceptError>) -> String {
    let Err(AcceptError::Stopped(message)) = refused else {
        panic!("a refusal, not {refused:?}");
    };
    message
}

/// The refusal is a conflict of `kind` that carries what the library holds.
fn assert_conflict(
    refused: Result<ColourRevision, AcceptError>,
    kind: ConflictKind,
    held: &ColourRevision,
) {
    let Err(AcceptError::Conflict(conflict)) = refused else {
        panic!("a conflict, not {refused:?}");
    };
    assert_eq!(conflict.kind, kind);
    assert_eq!(*conflict.current, *held);
}

/// What another window changes in the stored data.
type Change<'a> = &'a dyn Fn(&Database, i64);

/// After B changed only the fit, only a photo's bytes or only the plan, A's
/// Accept is refused and B's rows stay as B left them. It failed while only the plan and mesh
/// ids were compared.
#[test]
fn an_accept_over_newer_data_is_refused_and_changes_nothing() {
    let newer_fit = |db: &Database, plan: i64| {
        save_colour(db, plan, &colour(2), &[(0, &image(0.25))]);
    };
    let newer_photo = |db: &Database, plan: i64| {
        save_colour(db, plan, &colour(1), &[(0, &image(0.5))]);
    };
    let newer_plan = |db: &Database, plan: i64| {
        db.rename_saved_rough_plan(plan, "Plan B", Some("{\"b\":1}"), 9)
            .expect("a newer plan");
    };
    let changes: [Change<'_>; 3] = [&newer_fit, &newer_photo, &newer_plan];
    for change in changes {
        let library = colored_library();
        let (a, b) = (vault_of_a_window(&library), library.open());
        let loaded = revision(&library);
        change(&b, library.plan);
        let newer = revision(&library);
        assert_ne!(newer, loaded, "B changed something");

        let refused = accept(&a, fit(&library, 3, Some(loaded)));
        assert_conflict(refused, ConflictKind::Changed, &newer);
        assert_eq!(revision(&library), newer);
    }
}

/// A window that loaded no color must not replace one that another copy
/// stored; with nothing stored it writes.
#[test]
fn an_accept_without_a_loaded_color_replaces_nothing() {
    let library = colored_library();
    let db = vault_of_a_window(&library);
    let before = revision(&library);
    let refused = accept(&db, fit(&library, 3, None));
    assert_conflict(refused, ConflictKind::NotLoaded, &before);
    assert_eq!(revision(&library), before);

    // The library loses the color (a damaged or hand-edited file): nothing is left to replace.
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch("DELETE FROM rough_colour; DELETE FROM rough_colour_photo")
        .expect("removed");
    let written = accept(&db, fit(&library, 3, None)).expect("nothing to lose");
    assert_eq!(written, revision(&library));
    assert_eq!(written.colour.map(|row| row.created), Some(3));
}

/// Control: an Accept over the loaded data replaces the color and its photos together, and the
/// returned revision is good for the next Accept.
#[test]
fn an_accept_over_the_loaded_data_commits_color_and_photos() {
    let library = colored_library();
    let db = vault_of_a_window(&library);
    let written = accept(&db, fit(&library, 3, Some(revision(&library)))).expect("stored");
    assert_eq!(written, revision(&library));
    assert_eq!(written.colour.as_ref().map(|row| row.created), Some(3));
    assert!(written.photos.iter().all(|photo| photo.view == 1));
    assert_ne!(written.photos.len(), 0);
    assert!(accept(&db, fit(&library, 4, Some(written))).is_ok());
}

/// The vault's own transaction compares. A stale revision handed straight to
/// the writer writes nothing, and a refusal between the color and the photo rows rolls both
/// back.
#[test]
fn the_comparison_and_both_writes_are_one_transaction() {
    let library = colored_library();
    let vault = vault_of_a_window(&library);
    let db = library.open();
    let loaded = revision(&library);
    save_colour(&db, library.plan, &colour(2), &[(0, &image(0.25))]);
    let newer = revision(&library);
    let stale = store::save_rough_colour_if_unchanged(
        &db,
        library.plan,
        &colour(3),
        &[(1, &image(0.75))],
        &loaded,
    )
    .expect("the vault answers");
    assert_eq!(stale, None);
    assert_eq!(revision(&library), newer);

    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch(
            "CREATE TRIGGER refuse_photo BEFORE INSERT ON rough_colour_photo
             BEGIN SELECT RAISE(ABORT, 'no photo'); END",
        )
        .expect("the trigger");
    let failed = accept(&vault, fit(&library, 3, Some(newer.clone())));
    assert!(matches!(
        failed,
        Err(AcceptError::Stopped(message)) if message.contains("no photo")
    ));
    assert_eq!(revision(&library), newer);
}

/// "Replace It" stores over exactly the data the question was about, unreadable data included;
/// a change in between is asked about again.
#[test]
fn an_accept_after_the_question_replaces_exactly_the_color_it_asked_about() {
    let ask = |db: &Vault, library: &LibraryFile| {
        let Err(AcceptError::Conflict(conflict)) = accept(db, fit(library, 3, None)) else {
            panic!("a conflict");
        };
        *conflict.current
    };
    for unreadable in [false, true] {
        let library = colored_library();
        if unreadable {
            let row = RoughColourRow {
                plan_id: library.plan,
                zoned_json: "{}".into(),
                fit_json: "{}".into(),
                version: ZONING_FORMAT_VERSION + 1,
                created: 2,
            };
            save_rows(&library.open(), &row, &[]);
        }
        let db = vault_of_a_window(&library);
        let current = ask(&db, &library);
        let written = accept(&db, fit(&library, 3, Some(current))).expect("stored");
        assert_eq!(written.colour.map(|row| row.created), Some(3));
    }

    let library = colored_library();
    let db = vault_of_a_window(&library);
    let current = ask(&db, &library);
    save_colour(
        &library.open(),
        library.plan,
        &colour(9),
        &[(0, &image(0.25))],
    );
    let newer = revision(&library);
    let refused = accept(&db, fit(&library, 3, Some(current)));
    assert_conflict(refused, ConflictKind::Changed, &newer);
    assert_eq!(newer.colour.map(|row| row.created), Some(9));
}

/// The design library's lock: the library is free while the photos are encoded, and
/// a color stored in that time is refused, never overwritten. It fails when the Accept holds
/// the lock from the read to the write (the lock cannot be taken in between).
#[test]
fn an_accept_frees_the_library_while_it_encodes_and_refuses_a_change_made_then() {
    // Undisturbed, with a probe: the same result as `write_fit`, and the lock is free.
    let library = colored_library();
    let db = Arc::new(library.window());
    let vault = vault_over(&db, &library);
    let mut free = false;
    let written = write_fit_observed(
        &vault,
        fit(&library, 3, Some(revision(&library))),
        &AtomicBool::new(false),
        |_| Ok(()),
        || free = db.try_lock().is_ok(),
    )
    .expect("stored");
    assert!(
        free,
        "another caller gets the library between the read and the write"
    );
    assert_eq!(written, revision(&library));
    assert_eq!(written.colour.map(|row| row.created), Some(3));

    // Another caller stores a color meanwhile: nothing of this Accept is written.
    let library = colored_library();
    let db = Arc::new(library.window());
    let vault = vault_over(&db, &library);
    let loaded = revision(&library);
    let mut newer = None;
    let refused = write_fit_observed(
        &vault,
        fit(&library, 3, Some(loaded)),
        &AtomicBool::new(false),
        |_| Ok(()),
        || {
            let other = db.try_lock().expect("the library is free");
            save_colour(&other, library.plan, &colour(2), &[(0, &image(0.25))]);
            newer = Some(other.colour_revision(library.plan).expect("a revision"));
            drop(other);
        },
    );
    let newer = newer.expect("the other caller stored");
    assert_conflict(refused, ConflictKind::Changed, &newer);
    assert_eq!(revision(&library), newer);

    // The read does not wait for a caller that holds the library.
    let library = colored_library();
    let db = Arc::new(library.window());
    let vault = vault_over(&db, &library);
    let loaded = revision(&library);
    let held = db.lock().expect("the library");
    let written = write_fit_observed(
        &vault,
        fit(&library, 3, Some(loaded)),
        &AtomicBool::new(false),
        |_| Ok(()),
        move || drop(held),
    )
    .expect("stored");
    assert_eq!(written, revision(&library));
}

/// The plan check runs once, on the text that was read, while the library is free. A plan that
/// is gone is refused by the check, never asked about as a conflict.
#[test]
fn the_plan_is_checked_once_and_with_the_library_free() {
    let library = colored_library();
    let db = Arc::new(library.window());
    let vault = vault_over(&db, &library);
    let calls = Cell::new(0);
    let free = Cell::new(false);
    let asked = fit(&library, 3, Some(revision(&library)));
    let written = write_fit(&vault, asked, &AtomicBool::new(false), |payload| {
        calls.set(calls.get() + 1);
        free.set(db.try_lock().is_ok());
        assert_eq!(payload, Some("{}"));
        Ok(())
    })
    .expect("stored");
    assert_eq!(written.colour.map(|row| row.created), Some(3));
    assert_eq!(calls.get(), 1);
    assert!(free.get(), "the library is free during the check");

    for loaded in [None, Some(revision(&library))] {
        let mut asked = fit(&library, 3, loaded);
        asked.plan_id = 404;
        let mut seen = Vec::new();
        let refused = write_fit(&vault, asked, &AtomicBool::new(false), |payload| {
            seen.push(payload.map(str::to_owned));
            Err("gone".to_owned())
        });
        assert_eq!(seen, [None]);
        assert_eq!(refused, Err(AcceptError::Stopped("gone".to_owned())));
    }
}

/// A refused plan stores nothing, and a plan that changes after it passed the check is refused
/// by the write.
#[test]
fn a_plan_of_another_rough_stores_nothing() {
    let library = colored_library();
    let vault = vault_of_a_window(&library);
    let before = revision(&library);
    let asked = fit(&library, 3, Some(before.clone()));
    let refused = write_fit(&vault, asked, &AtomicBool::new(false), |_| {
        Err("other rough".to_owned())
    });
    assert_eq!(stopped(refused), "other rough");
    assert_eq!(revision(&library), before);

    let asked = fit(&library, 3, Some(before));
    let refused = write_fit(&vault, asked, &AtomicBool::new(false), |_| {
        library
            .open()
            .rename_saved_rough_plan(library.plan, "Plan B", Some("{\"b\":1}"), 9)
            .expect("a newer plan");
        Ok(())
    });
    let newer = revision(&library);
    assert_conflict(refused, ConflictKind::Changed, &newer);
    assert_eq!(newer.colour.map(|row| row.created), Some(1));
}

/// A lock that a crashed worker left poisoned is taken over, so an Accept still stores.
#[test]
fn an_accept_works_after_a_worker_crashed_with_the_library() {
    let library = colored_library();
    let shared = Arc::new(library.window());
    let crashed = std::thread::spawn({
        let shared = Arc::clone(&shared);
        move || {
            let _held = shared.lock().expect("the library");
            panic!("a worker crashes with the library");
        }
    })
    .join();
    assert!(crashed.is_err());
    assert!(shared.is_poisoned());

    let vault = vault_over(&shared, &library);
    let asked = fit(&library, 3, Some(revision(&library)));
    let written = accept(&vault, asked).expect("stored");
    assert_eq!(written, revision(&library));
    assert_eq!(written.colour.map(|row| row.created), Some(3));
}

/// Every error of the vault is the refusal's sentence, and a refused Accept stores nothing.
#[test]
fn a_library_that_cannot_be_read_is_named() {
    // A color row this build cannot read.
    let library = colored_library();
    let vault = vault_of_a_window(&library);
    let loaded = revision(&library);
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch("UPDATE rough_colour SET version = -1")
        .expect("unreadable");
    let before = stored_rows(&library);
    let message = stopped(accept(&vault, fit(&library, 3, Some(loaded))));
    assert!(
        !message.is_empty() && !message.contains("busy"),
        "{message}"
    );
    assert_eq!(stored_rows(&library), before);

    // The plan is refused.
    let library = colored_library();
    let vault = vault_of_a_window(&library);
    let before = stored_rows(&library);
    let asked = fit(&library, 3, Some(revision(&library)));
    let refused = write_fit(&vault, asked, &AtomicBool::new(false), |_| {
        Err("The plan is gone.".to_owned())
    });
    assert_eq!(stopped(refused), "The plan is gone.");
    assert_eq!(stored_rows(&library), before);

    // Cancelled before the call.
    let asked = fit(&library, 3, Some(revision(&library)));
    let refused = write_fit(&vault, asked, &AtomicBool::new(true), |_| Ok(()));
    assert_eq!(stopped(refused), "Cancelled.");
    assert_eq!(stored_rows(&library), before);

    // The write itself fails.
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch(
            "CREATE TRIGGER refuse_photo BEFORE INSERT ON rough_colour_photo
             BEGIN SELECT RAISE(ABORT, 'no photo'); END",
        )
        .expect("the trigger");
    let asked = fit(&library, 3, Some(revision(&library)));
    let message = stopped(accept(&vault, asked));
    assert!(message.contains("no photo"), "{message}");
    assert_eq!(stored_rows(&library), before);

    // No second connection can be opened: the read takes the shared handle.
    let library = colored_library();
    let gone = library.path.with_file_name("gone").join("library.sqlite");
    let vault = Vault::for_test(
        Arc::new(library.window()),
        gone.to_str().map(str::to_owned),
    );
    let asked = fit(&library, 3, Some(revision(&library)));
    let written = accept(&vault, asked).expect("stored");
    assert_eq!(written, revision(&library));
}

/// How a fit was made is stored with it, so the report reads the same after a restore.
#[test]
fn an_accepted_fit_reports_the_same_after_a_restore() {
    let library = LibraryFile::new();
    let vault = vault_of_a_window(&library);
    let fitted = fitted_state();
    let mut output = FitOutput::clone(fitted.fit_output().expect("a fit"));
    output.fit.setup = Some(FitSetupRecord {
        rough_name: "Tourmaline 1".to_owned(),
        rig_name: "Eight views".to_owned(),
        view_names: vec!["A".to_owned(), "B".to_owned()],
        mask_notes: vec!["A: nothing masked".to_owned()],
        surface: FitSurface::Frosted { alpha: 0.25 },
        panel_setback_mm: 30.0,
        panel_size_mm: 80.0,
        edge_band_px: 4,
        coverage_notes: Vec::new(),
    });
    let colour = RoughColour::new(output.zoned.clone(), &output.fit, 3).expect("a color");
    let shown = |output: FitOutput| ShownFit {
        output: Arc::new(output),
        accepted: true,
    };
    let before = fit_facts(&shown(output), &State::new());

    let asked = FitWrite {
        plan_id: library.plan,
        colour,
        photos: vec![(0, image(0.5))],
        keep_cached: false,
        loaded: None,
    };
    accept(&vault, asked).expect("stored");
    let row = revision(&library).colour.expect("a stored color");
    let stored = store::rough_colour_of(row, library.plan).expect("a readable color");
    let read = stored.fit().expect("a readable fit");
    let restored = shown(FitOutput::from_stored(stored.zoned, read));
    assert_eq!(fit_facts(&restored, &State::new()), before);
}

/// A restored fit accepted unchanged keeps the cached views the window does not hold, byte for
/// byte.
#[test]
fn an_accept_that_keeps_the_cache_stores_the_other_views_as_they_are() {
    let library = colored_library();
    let db = vault_of_a_window(&library);
    let before = revision(&library);
    let mut asked = fit(&library, 3, Some(before.clone()));
    asked.keep_cached = true;
    let written = write_fit(&db, asked, &AtomicBool::new(false), |_| Ok(())).expect("stored");
    let kept: Vec<_> = written
        .photos
        .iter()
        .filter(|photo| photo.view == 0)
        .cloned()
        .collect();
    assert_eq!(kept, before.photos);
    assert!(written.photos.iter().any(|photo| photo.view == 1));

    // A damaged photo in the last of three kept views stops the Accept, which stores nothing.
    let image = image(0.25);
    save_colour(
        &library.open(),
        library.plan,
        &colour(1),
        &[(0, &image), (2, &image), (5, &image)],
    );
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch(
            "UPDATE rough_colour_photo
             SET data_blob = substr(data_blob, 1, length(data_blob) - 2)
             WHERE view = 5 AND kind = 'mask'",
        )
        .expect("damaged");
    let damaged = revision(&library);
    let mut asked = fit(&library, 4, Some(damaged.clone()));
    asked.keep_cached = true;
    let refused = write_fit(&db, asked, &AtomicBool::new(false), |_| Ok(()));
    assert!(
        matches!(&refused, Err(AcceptError::Stopped(message)) if message.contains("view 5")),
        "{refused:?}"
    );
    assert_eq!(revision(&library), damaged);
}
