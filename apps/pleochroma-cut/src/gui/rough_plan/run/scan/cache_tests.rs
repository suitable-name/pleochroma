//! The scan against an in-memory catalogue: what is saved, what a cancel leaves behind, and what
//! happens to a measurement whose design changed or whose save failed.
//!
//! The geometry itself is stood in for by a fixed measurement per design.

use super::{
    BTreeMap, Database, Loaded, Measured, Mutex, Reporter, SolidExtentsSource, SolidHull,
    StoredSolidExtents, merge_measured, scan_with,
};
use pleochroma_vault::model::{entry::FacetingDiagramEntry, solid_extents::SolidExtents};
use slint::Weak;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn extents() -> SolidExtents {
    SolidExtents {
        width_caliper: 1.0,
        length_caliper: 1.5,
        width_axis: 1.0,
        length_axis: 1.5,
        height: 0.7,
        volume: 0.9,
    }
}

fn hull() -> SolidHull {
    SolidHull {
        vertices: vec![[0.0, 0.0, 0.0]; 4],
    }
}

fn row(source: SolidExtentsSource, usable: bool) -> StoredSolidExtents {
    StoredSolidExtents {
        extents: usable.then(extents),
        source,
    }
}

/// An in-memory catalogue of `count` entries (no geometry: the tests supply the
/// measurements themselves) and their ids.
fn memory_db(count: usize) -> (Mutex<Database>, Vec<i64>) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let ids = (0..count)
        .map(|n| {
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Scan {n}"),
                    url: format!("local://scan-{n}.asc"),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("entry saved")
        })
        .collect();
    (Mutex::new(db), ids)
}

/// A measurement with the stored row and the hull the scan tests hand around.
fn design_measure(
    extents: Option<SolidExtents>,
    source: SolidExtentsSource,
    hull: Option<SolidHull>,
) -> Measured {
    Measured {
        stored: StoredSolidExtents { extents, source },
        hull,
    }
}

/// A finished measurement read under the database's current epoch, as `measure_entry`
/// produces it.
fn ready(db: &Mutex<Database>, entry_id: i64) -> Loaded {
    let measured = design_measure(
        Some(extents()),
        SolidExtentsSource::DesignFile,
        Some(hull()),
    );
    let db = db.lock().expect("lock");
    Loaded::Ready {
        measured,
        epoch: super::MeasurementRevision {
            vault_epoch: db.solid_extents_epoch(),
            entry_revision: db.entry_updated_at(entry_id).expect("revision"),
        },
    }
}

/// A reporter that pushes nowhere, and its cancel flag.
fn quiet() -> (Reporter, Arc<AtomicBool>) {
    let cancel = Arc::new(AtomicBool::new(false));
    (Reporter::new(Weak::default(), Arc::clone(&cancel)), cancel)
}

/// How many of `ids` have an extents row.
fn saved_rows(db: &Mutex<Database>, ids: &[i64]) -> usize {
    db.lock()
        .expect("lock")
        .solid_extents_for(ids)
        .expect("rows read")
        .len()
}

/// Compiles only for a value the lanes can share by reference.
const fn shared_by_lanes<T: Sync>(_: &T) {}

/// Every lane reports through the one `Reporter`, so a cancel one lane sees is the stage line of
/// all.
#[test]
fn the_lanes_of_the_scan_share_one_progress_sink() {
    let (db, ids) = memory_db(6);
    let (reporter, cancel) = quiet();
    shared_by_lanes(&reporter);
    let outcome = scan_with(&db, &reporter, &ids, false, 3, &|db, id| {
        if id == ids[0] {
            cancel.store(true, Ordering::Relaxed);
        }
        ready(db, id)
    });
    assert!(outcome.cancelled);
    assert_eq!(
        reporter.shown_stage("Measuring designs 2 / 6"),
        "Cancelling..."
    );
    let saved = saved_rows(&db, &ids);
    assert!((1..=6).contains(&saved), "{saved} rows");
}

#[test]
fn a_scan_saves_every_measurement_and_keeps_nothing_in_memory() {
    let (db, ids) = memory_db(5);
    let (reporter, _cancel) = quiet();
    let outcome = scan_with(&db, &reporter, &ids, false, 3, &|db, id| ready(db, id));
    assert!(!outcome.cancelled);
    assert!(outcome.measured.is_empty());
    assert_eq!(outcome.save_failures, 0);
    assert_eq!(saved_rows(&db, &ids), 5);
}

#[test]
fn a_refused_scan_lane_still_measures_every_design() {
    use crate::harness_support::refuse_next_thread;

    let run = || {
        let (db, ids) = memory_db(3);
        let (reporter, _cancel) = quiet();
        let outcome = scan_with(&db, &reporter, &ids, false, 3, &ready);
        assert!(outcome.measured.is_empty());
        assert!(outcome.incomplete.is_empty());
        assert!(outcome.dropped.is_empty());
        (
            outcome.cancelled,
            outcome.save_failures,
            outcome.load_failures,
            outcome.panics,
            outcome.concave_unresolved,
            saved_rows(&db, &ids),
        )
    };
    let expected = run();
    assert_eq!(expected, (false, 0, 0, 0, 0, 3));
    let fault = refuse_next_thread("rough-plan-scan");
    assert_eq!(run(), expected);
    assert!(fault.reached());
}

#[test]
fn a_cancel_after_the_first_design_leaves_exactly_one_saved_row() {
    let (db, ids) = memory_db(5);
    let (reporter, cancel) = quiet();
    // One lane takes the designs in order; the first measurement raises the cancel.
    let outcome = scan_with(&db, &reporter, &ids, false, 1, &|db, id| {
        cancel.store(true, Ordering::Relaxed);
        ready(db, id)
    });
    assert!(outcome.cancelled);
    assert_eq!(saved_rows(&db, &ids), 1);
}

#[test]
fn a_design_invalidated_between_measuring_and_saving_writes_nothing() {
    let (db, ids) = memory_db(2);
    let (reporter, _cancel) = quiet();
    let outcome = scan_with(&db, &reporter, &ids, false, 1, &|db, id| {
        let loaded = ready(db, id);
        // An import replaces the design while its measurement is still in hand.
        db.lock()
            .expect("lock")
            .delete_solid_extents(id)
            .expect("invalidated");
        loaded
    });
    assert_eq!(saved_rows(&db, &ids), 0);
    assert!(
        outcome.measured.is_empty(),
        "the figures are of the old geometry, so they are dropped, not planned with"
    );
    assert_eq!(outcome.save_failures, 0, "a skipped save is not a failure");
}

#[test]
fn a_changed_design_revision_rejects_an_in_flight_measurement_without_a_second_cache_delete() {
    let (db, ids) = memory_db(1);
    let (reporter, _cancel) = quiet();
    let outcome = scan_with(&db, &reporter, &ids, false, 1, &|db, id| {
        let loaded = ready(db, id);
        db.lock()
            .expect("lock")
            .rename_diagram_entry(id, "New title")
            .expect("revision changed");
        loaded
    });
    assert_eq!(saved_rows(&db, &ids), 0);
    assert_eq!(outcome.save_failures, 0);
}

#[test]
fn a_design_deleted_between_measuring_and_saving_writes_nothing() {
    let (db, ids) = memory_db(1);
    let (reporter, _cancel) = quiet();
    let outcome = scan_with(&db, &reporter, &ids, false, 1, &|db, id| {
        let loaded = ready(db, id);
        db.lock()
            .expect("lock")
            .delete_diagram_entry(id)
            .expect("entry deleted");
        loaded
    });
    assert_eq!(saved_rows(&db, &ids), 0);
    assert_eq!(
        outcome.save_failures, 0,
        "discarding stale geometry is not a failed save"
    );
    assert!(
        outcome.measured.is_empty(),
        "a deleted design's geometry is never retained"
    );
}

#[test]
fn load_failures_and_panics_are_counted_apart_and_the_rest_is_saved() {
    let (db, ids) = memory_db(3);
    let (reporter, _cancel) = quiet();
    let (panics, unreadable) = (ids[0], ids[1]);
    let outcome = scan_with(&db, &reporter, &ids, false, 2, &|db, id| {
        assert!(id != panics, "measuring went wrong");
        if id == unreadable {
            Loaded::Failed
        } else {
            ready(db, id)
        }
    });
    assert_eq!(outcome.panics, 1);
    assert_eq!(outcome.load_failures, 1);
    assert_eq!(outcome.save_failures, 0);
    assert_eq!(saved_rows(&db, &ids), 1);
    assert!(!outcome.cancelled);
}

#[test]
fn unsaved_measurements_are_laid_over_the_database_read_back() {
    let mut stored = BTreeMap::from([
        (1, row(SolidExtentsSource::DesignFile, true)),
        (3, row(SolidExtentsSource::DesignFile, true)),
    ]);
    let mut hulls = BTreeMap::from([(1, hull()), (3, hull())]);
    let other_hull = SolidHull {
        vertices: vec![[1.0, 2.0, 3.0]; 4],
    };
    let measured = BTreeMap::from([
        // Re-measured without an outline: the old hull must go with the old figures.
        (1, design_measure(None, SolidExtentsSource::Unbounded, None)),
        // Measured for the first time, with an outline.
        (
            2,
            design_measure(
                Some(extents()),
                SolidExtentsSource::DesignFile,
                Some(other_hull.clone()),
            ),
        ),
    ]);
    merge_measured(&mut stored, &mut hulls, measured);

    assert_eq!(stored[&1], row(SolidExtentsSource::Unbounded, false));
    assert_eq!(stored[&2], row(SolidExtentsSource::DesignFile, true));
    assert_eq!(
        stored[&3],
        row(SolidExtentsSource::DesignFile, true),
        "an id that was not re-measured is untouched"
    );
    assert_eq!(hulls.keys().copied().collect::<Vec<_>>(), vec![2, 3]);
    assert_eq!(hulls[&2], other_hull);
}

#[test]
fn a_design_with_unresolvable_concave_tiers_is_counted_and_never_saved() {
    let (db, ids) = memory_db(3);
    let (reporter, _cancel) = quiet();
    let skipped = ids[1];
    let outcome = scan_with(&db, &reporter, &ids, false, 2, &|db, id| {
        if id == skipped {
            Loaded::ConcaveUnresolved
        } else {
            ready(db, id)
        }
    });
    assert_eq!(outcome.concave_unresolved, 1);
    assert_eq!(
        outcome.load_failures + outcome.panics + outcome.save_failures,
        0
    );
    assert_eq!(saved_rows(&db, &ids), 2, "the skipped design has no row");
    assert!(outcome.measured.is_empty());
}

/// The design library's lock: the cached measurements, which can be the whole
/// library's, are read through a connection of their own, so they arrive while another holder
/// keeps the shared lock. It fails (no answer while the lock is held) when the read takes it.
#[test]
fn cached_measurements_are_read_without_the_library_lock() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("library.sqlite");
    let path = path.to_str().expect("a UTF-8 path");
    let library = Database::new(Some(path)).expect("opens");
    let id = library
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Cached".to_owned(),
                url: "local://cached.asc".to_owned(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("entry saved");
    library
        .save_solid_extents_and_hull(
            id,
            Some(extents()),
            SolidExtentsSource::DesignFile,
            Some(&hull()),
            1,
        )
        .expect("stored");
    let db = Mutex::new(library);
    let expected = (
        BTreeMap::from([(id, row(SolidExtentsSource::DesignFile, true))]),
        BTreeMap::from([(id, hull())]),
    );

    let found = crate::gui::answer_while_locked(&db, || {
        super::load_extents_and_hulls_through(Some(path), &db, &[id])
    });
    assert_eq!(found, Some(Ok(expected.clone())));
    // Control: the same rows through the shared handle.
    assert_eq!(
        super::load_extents_and_hulls_through(None, &db, &[id]),
        Ok(expected)
    );
}

#[test]
fn incomplete_reconstruction_is_retryable_and_cannot_reuse_old_extents() {
    use super::{SolidIncompleteReason, ids_needing_scan, load_extents_and_hulls};
    use std::collections::BTreeSet;

    let (db, ids) = memory_db(3);
    let [old, missing, complete] = ids[..] else {
        panic!("three entries")
    };
    {
        let db = db.lock().expect("lock");
        db.save_solid_extents_and_hull(
            old,
            Some(extents()),
            SolidExtentsSource::DesignFile,
            None,
            1,
        )
        .expect("an extents row without a hull");
    }
    let (reporter, _cancel) = quiet();
    let why = SolidIncompleteReason::ResourceLimit;
    let outcome = scan_with(&db, &reporter, &ids, false, 1, &|db, id| {
        if id == complete {
            ready(db, id)
        } else {
            Loaded::Incomplete(why)
        }
    });

    assert_eq!(outcome.incomplete, BTreeSet::from([old, missing]));
    assert!(outcome.measured.is_empty());
    let (mut stored, mut hulls) = load_extents_and_hulls(&db, &ids).expect("cache read");
    assert!(
        !stored.contains_key(&missing),
        "the refusal did not write a row"
    );
    assert_eq!(stored[&old], row(SolidExtentsSource::DesignFile, true));
    let (retry, _) = ids_needing_scan(&ids, &stored, &hulls);
    assert_eq!(retry, vec![old, missing]);
    outcome.remove_unusable(&mut stored, &mut hulls);
    assert_eq!(
        stored,
        BTreeMap::from([(complete, row(SolidExtentsSource::DesignFile, true))])
    );
    assert_eq!(hulls, BTreeMap::from([(complete, hull())]));
}

/// A row selected for a missing outline keeps its old extents unless the rescan confirms it; a
/// design found gone, changed meanwhile, unsolved, concave-unresolved or breaking the
/// measurement is removed before the cached rows are merged; one whose record cannot be read
/// keeps it.
#[test]
fn a_cached_row_the_rescan_invalidates_is_not_planned_with() {
    use super::load_extents_and_hulls;

    let (db, ids) = memory_db(7);
    let [gone, changed, concave, unsolved, broken, unreadable, kept] = ids[..] else {
        panic!("seven entries")
    };
    {
        let db = db.lock().expect("lock");
        for id in ids.iter().copied() {
            db.save_solid_extents_and_hull(
                id,
                Some(extents()),
                SolidExtentsSource::DesignFile,
                None,
                1,
            )
            .expect("an extents row without a hull");
        }
    }
    let (reporter, _cancel) = quiet();
    let outcome = scan_with(&db, &reporter, &ids, true, 1, &|db, id| {
        if id == gone {
            Loaded::Gone
        } else if id == concave {
            Loaded::ConcaveUnresolved
        } else if id == unsolved {
            Loaded::Unresolved
        } else if id == unreadable {
            Loaded::Failed
        } else if id == broken {
            panic!("measuring went wrong")
        } else if id == changed {
            let loaded = ready(db, id);
            db.lock()
                .expect("lock")
                .rename_diagram_entry(id, "Edited")
                .expect("changed");
            loaded
        } else {
            ready(db, id)
        }
    });
    let (mut stored, mut hulls) = load_extents_and_hulls(&db, &ids).expect("cache read");
    outcome.remove_unusable(&mut stored, &mut hulls);
    assert_eq!(
        stored.keys().copied().collect::<Vec<_>>(),
        vec![unreadable, kept],
        "only a record that could not be read and a measured design keep their dimensions"
    );
    assert_eq!(
        (
            outcome.unresolved,
            outcome.panics,
            outcome.load_failures,
            outcome.concave_unresolved
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(
        outcome.dropped,
        std::collections::BTreeSet::from([gone, changed, concave, unsolved, broken])
    );
}
