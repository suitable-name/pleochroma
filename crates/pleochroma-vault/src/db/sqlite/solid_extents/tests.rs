//! Tests of the `diagram_solid_extents` storage.

use super::*;
use crate::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};

/// An in-memory database: nothing is written to disk, so the returned path is empty and
/// `cleanup` removes nothing.
fn temp_db() -> (Database, std::path::PathBuf) {
    (
        Database::new(Some(":memory:")).unwrap(),
        std::path::PathBuf::new(),
    )
}

#[test]
fn a_list_of_texts_is_written_as_a_json_array() {
    assert_eq!(texts_json([]), "[]");
    assert_eq!(texts_json(["running", "paused"]), r#"["running","paused"]"#);
    assert_eq!(
        texts_json(["a\"b", "c\\d", "e\nf", "Émeraude"]),
        r#"["a\"b","c\\d","e\u000af","Émeraude"]"#
    );
}

fn add_entry(db: &Database, label: &str) -> i64 {
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: format!("Extents Test {label}"),
            url: format!("local://extents-test-{label}.asc"),
            design_id: String::new(),
        },
        "local-import",
    )
    .unwrap()
}

fn sample(scale: f64) -> SolidExtents {
    SolidExtents {
        width_caliper: scale,
        length_caliper: 1.5 * scale,
        width_axis: 1.25 * scale,
        length_axis: 1.75 * scale,
        height: 0.75 * scale,
        volume: 0.5 * scale,
    }
}

fn cleanup(db: Database, path: &std::path::Path) {
    drop(db);
    std::fs::remove_file(path).ok();
}

#[test]
fn save_and_read_round_trip_exact_values_and_sources() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    let b = add_entry(&db, "b");
    let c = add_entry(&db, "c");
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 10)
        .unwrap();
    db.save_solid_extents(b, Some(sample(2.0)), SolidExtentsSource::AngleTable, 11)
        .unwrap();
    db.save_solid_extents(c, None, SolidExtentsSource::Unbounded, 12)
        .unwrap();

    let map = db.solid_extents_for(&[c, a, b]).unwrap();
    assert_eq!(
        map.keys().copied().collect::<Vec<_>>(),
        vec![a, b, c],
        "a BTreeMap iterates in ascending entry id order"
    );
    assert_eq!(
        map[&a],
        StoredSolidExtents {
            extents: Some(sample(1.0)),
            source: SolidExtentsSource::DesignFile
        }
    );
    assert_eq!(map[&b].source, SolidExtentsSource::AngleTable);
    assert_eq!(map[&b].extents, Some(sample(2.0)));
    assert_eq!(
        map[&c],
        StoredSolidExtents {
            extents: None,
            source: SolidExtentsSource::Unbounded
        },
        "an unusable design is present with no extents, not absent"
    );
    cleanup(db, &path);
}

#[test]
fn missing_rows_and_an_empty_id_list_yield_an_empty_map() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    assert!(db.solid_extents_for(&[]).unwrap().is_empty());
    assert!(db.solid_extents_for(&[a, a + 1000]).unwrap().is_empty());
    cleanup(db, &path);
}

/// The extents and the hull go in one transaction: when the hull delete fails, the extents
/// delete is undone.
#[test]
fn a_refused_hull_delete_keeps_the_extents() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 10)
        .unwrap();
    db.conn
            .execute(
                "INSERT INTO diagram_solid_hull (entry_id, hull_version, vertex_count, measured_at, vertices)
                 VALUES (?1, 1, 0, 10, X'')",
                params![a],
            )
            .unwrap();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_hull_delete BEFORE DELETE ON diagram_solid_hull
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();

    assert!(db.delete_solid_extents(a).is_err());
    assert!(db.solid_extents_for(&[a]).unwrap().contains_key(&a));
    cleanup(db, &path);
}

#[test]
fn save_upserts_a_single_row() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    db.save_solid_extents(a, None, SolidExtentsSource::Unbounded, 1)
        .unwrap();
    db.save_solid_extents(a, Some(sample(3.0)), SolidExtentsSource::DesignFile, 2)
        .unwrap();

    let count: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM diagram_solid_extents", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);
    let measured_at: i64 = db
        .conn
        .query_row(
            "SELECT measured_at FROM diagram_solid_extents WHERE entry_id = ?1",
            params![a],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(measured_at, 2);
    let stored = db.solid_extents_for(&[a]).unwrap()[&a];
    assert_eq!(stored.extents, Some(sample(3.0)));
    assert_eq!(stored.source, SolidExtentsSource::DesignFile);
    cleanup(db, &path);
}

#[test]
fn a_row_with_a_stale_extents_version_counts_as_missing() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    let b = add_entry(&db, "b");
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 1)
        .unwrap();
    db.save_solid_extents(b, Some(sample(2.0)), SolidExtentsSource::DesignFile, 1)
        .unwrap();
    db.conn
        .execute(
            "UPDATE diagram_solid_extents SET extents_version = ?1 WHERE entry_id = ?2",
            params![i64::from(SOLID_EXTENTS_VERSION) + 1, a],
        )
        .unwrap();

    let map = db.solid_extents_for(&[a, b]).unwrap();
    assert!(!map.contains_key(&a), "the stale-version row is absent");
    assert!(map.contains_key(&b));

    // Re-saving stamps the current version, so the row is current again.
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 3)
        .unwrap();
    assert!(db.solid_extents_for(&[a]).unwrap().contains_key(&a));
    cleanup(db, &path);
}

#[test]
fn rows_of_the_earlier_measuring_rules_are_re_measured_under_version_five() {
    // Versions 2 to 4 stored measurements that version 5 no longer reads; each must
    // read as missing and be measured again.
    assert_eq!(SOLID_EXTENTS_VERSION, 5);
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    for old in [2, 3, 4] {
        db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 1)
            .unwrap();
        assert!(db.solid_extents_for(&[a]).unwrap().contains_key(&a));
        db.conn
            .execute(
                "UPDATE diagram_solid_extents SET extents_version = ?1 WHERE entry_id = ?2",
                params![old, a],
            )
            .unwrap();
        assert!(!db.solid_extents_for(&[a]).unwrap().contains_key(&a));
    }
    cleanup(db, &path);
}

/// A row with only some of the six measurements is damaged and reads as missing (so the
/// scan measures the design again); a row with none is "measured, unusable" and stays.
#[test]
fn a_partly_empty_extents_row_counts_as_missing() {
    let (db, path) = temp_db();
    let partial = add_entry(&db, "partial");
    let unusable = add_entry(&db, "unusable");
    db.save_solid_extents(
        partial,
        Some(sample(1.0)),
        SolidExtentsSource::DesignFile,
        1,
    )
    .unwrap();
    db.save_solid_extents(unusable, None, SolidExtentsSource::DesignFile, 1)
        .unwrap();
    db.conn
        .execute(
            "UPDATE diagram_solid_extents SET height = NULL WHERE entry_id = ?1",
            params![partial],
        )
        .unwrap();

    let map = db.solid_extents_for(&[partial, unusable]).unwrap();
    assert!(!map.contains_key(&partial), "a partly empty row is absent");
    assert_eq!(
        map[&unusable].extents, None,
        "a measured, unusable row stays"
    );
    cleanup(db, &path);
}

#[test]
fn reads_span_more_than_one_id_chunk() {
    let (db, path) = temp_db();
    let real: Vec<i64> = ["a", "b", "c"].iter().map(|l| add_entry(&db, l)).collect();
    for (i, &id) in real.iter().enumerate() {
        db.save_solid_extents(
            id,
            Some(sample(1.0 + i as f64)),
            SolidExtentsSource::DesignFile,
            1,
        )
        .unwrap();
    }
    // 1,300 ids in one statement; one real id lands at the start, the middle and the end.
    let mut ids: Vec<i64> = (1_000_000..1_001_300).collect();
    ids[0] = real[0];
    ids[700] = real[1];
    ids[1299] = real[2];

    let map = db.solid_extents_for(&ids).unwrap();
    assert_eq!(map.keys().copied().collect::<Vec<_>>(), real);
    assert_eq!(map[&real[2]].extents, Some(sample(3.0)));
    cleanup(db, &path);
}

#[test]
fn delete_removes_extents_and_hull_and_a_missing_row_is_not_an_error() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    db.delete_solid_extents(a).unwrap();
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 1)
        .unwrap();
    db.save_solid_hull(
        a,
        &crate::model::solid_hull::SolidHull {
            vertices: vec![[1.0, 2.0, 3.0]],
        },
        1,
    )
    .unwrap();
    assert!(!db.solid_extents_for(&[a]).unwrap().is_empty());
    assert!(!db.solid_hulls_for(&[a]).unwrap().is_empty());

    db.delete_solid_extents(a).unwrap();
    assert!(db.solid_extents_for(&[a]).unwrap().is_empty());
    assert!(db.solid_hulls_for(&[a]).unwrap().is_empty());
    cleanup(db, &path);
}

/// The measurement-then-invalidation race: the epoch read with the geometry is stale by
/// the time the figures are saved, so the save writes nothing; one read after the
/// invalidation stores normally.
#[test]
fn a_save_after_an_invalidation_since_the_epoch_was_read_is_skipped() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    let hull = sample_hull();
    let observed = db.solid_extents_epoch();

    // An import or native save replaces the geometry while the measurement runs.
    db.delete_solid_extents(a).unwrap();
    assert_eq!(db.solid_extents_epoch(), observed + 1);

    let stored = db
        .save_solid_extents_and_hull_if_current(
            a,
            observed,
            Some(sample(1.0)),
            SolidExtentsSource::DesignFile,
            Some(&hull),
            1,
        )
        .unwrap();
    assert!(!stored, "the figures belong to the replaced geometry");
    assert!(db.solid_extents_for(&[a]).unwrap().is_empty());
    assert!(db.solid_hulls_for(&[a]).unwrap().is_empty());

    // Read again after the invalidation: the same save is accepted.
    let observed = db.solid_extents_epoch();
    assert!(
        db.save_solid_extents_and_hull_if_current(
            a,
            observed,
            Some(sample(2.0)),
            SolidExtentsSource::DesignFile,
            Some(&hull),
            2,
        )
        .unwrap()
    );
    assert_eq!(
        db.solid_extents_for(&[a]).unwrap()[&a].extents,
        Some(sample(2.0))
    );
    assert_eq!(db.solid_hulls_for(&[a]).unwrap()[&a], hull);
    assert_eq!(
        db.solid_extents_epoch(),
        observed,
        "saving does not invalidate"
    );
    cleanup(db, &path);
}

fn sample_hull() -> SolidHull {
    SolidHull {
        vertices: vec![
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [-1.0, -1.0, -1.0],
        ],
    }
}

#[test]
fn extents_and_hull_are_saved_together() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    let hull = sample_hull();
    db.save_solid_extents_and_hull(
        a,
        Some(sample(1.0)),
        SolidExtentsSource::DesignFile,
        Some(&hull),
        7,
    )
    .unwrap();

    let stored = db.solid_extents_for(&[a]).unwrap()[&a];
    assert_eq!(stored.extents, Some(sample(1.0)));
    assert_eq!(stored.source, SolidExtentsSource::DesignFile);
    assert_eq!(db.solid_hulls_for(&[a]).unwrap()[&a], hull);
    cleanup(db, &path);
}

#[test]
fn saving_without_a_hull_removes_the_old_hull_row_and_keeps_the_new_extents() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    let other = add_entry(&db, "other");
    for id in [a, other] {
        db.save_solid_extents_and_hull(
            id,
            Some(sample(1.0)),
            SolidExtentsSource::DesignFile,
            Some(&sample_hull()),
            1,
        )
        .unwrap();
    }

    db.save_solid_extents_and_hull(a, None, SolidExtentsSource::Unbounded, None, 2)
        .unwrap();

    assert!(
        !db.solid_hulls_for(&[a]).unwrap().contains_key(&a),
        "the stale hull is gone"
    );
    assert!(
        db.solid_hulls_for(&[other]).unwrap().contains_key(&other),
        "another design's hull stays"
    );
    assert_eq!(
        db.solid_extents_for(&[a]).unwrap()[&a],
        StoredSolidExtents {
            extents: None,
            source: SolidExtentsSource::Unbounded
        }
    );
    // Saving without a hull when none exists is not an error.
    let fresh = add_entry(&db, "fresh");
    db.save_solid_extents_and_hull(
        fresh,
        Some(sample(2.0)),
        SolidExtentsSource::AngleTable,
        None,
        3,
    )
    .unwrap();
    assert_eq!(
        db.solid_extents_for(&[fresh]).unwrap()[&fresh].extents,
        Some(sample(2.0))
    );
    cleanup(db, &path);
}

#[test]
fn a_failing_hull_write_rolls_the_extents_write_back() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 1)
        .unwrap();
    // Break the second statement of the transaction.
    db.conn
        .execute("DROP TABLE diagram_solid_hull", [])
        .unwrap();

    assert!(
        db.save_solid_extents_and_hull(
            a,
            Some(sample(9.0)),
            SolidExtentsSource::DesignFile,
            Some(&sample_hull()),
            2,
        )
        .is_err()
    );
    let stored = db.solid_extents_for(&[a]).unwrap()[&a];
    assert_eq!(
        stored.extents,
        Some(sample(1.0)),
        "the extents write did not survive the failed hull write"
    );
    cleanup(db, &path);
}

#[test]
fn saving_extents_and_hull_for_a_nonexistent_entry_is_rejected_and_leaves_nothing() {
    let (db, path) = temp_db();
    assert!(
        db.save_solid_extents_and_hull(
            9_999,
            Some(sample(1.0)),
            SolidExtentsSource::DesignFile,
            Some(&sample_hull()),
            1,
        )
        .is_err()
    );
    assert!(db.solid_extents_for(&[9_999]).unwrap().is_empty());
    assert!(db.solid_hulls_for(&[9_999]).unwrap().is_empty());
    cleanup(db, &path);
}

#[test]
fn saving_for_a_nonexistent_entry_is_rejected_by_the_foreign_key() {
    let (db, path) = temp_db();
    assert!(
        db.save_solid_extents(9_999, None, SolidExtentsSource::Unbounded, 1)
            .is_err()
    );
    cleanup(db, &path);
}

/// Keyed by `entry_id`: a `diagram_details` re-sync keeps the row, and deleting the
/// entry removes it.
#[test]
fn extents_row_survives_a_diagram_details_re_sync_but_not_entry_deletion() {
    let (db, path) = temp_db();
    let a = add_entry(&db, "a");
    db.save_diagram_detail(&FacetingDiagramDetail::default(), a)
        .unwrap();
    db.save_solid_extents(a, Some(sample(1.0)), SolidExtentsSource::DesignFile, 1)
        .unwrap();

    // A genuine re-sync deletes and reinserts diagram_details for this entry_id.
    db.save_diagram_detail(&FacetingDiagramDetail::default(), a)
        .unwrap();
    assert!(db.solid_extents_for(&[a]).unwrap().contains_key(&a));

    db.delete_diagram_entry(a).unwrap();
    assert!(db.solid_extents_for(&[a]).unwrap().is_empty());
    cleanup(db, &path);
}
