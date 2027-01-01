//! Tests of the `diagram_solid_extents` storage.

use super::*;
use crate::{
    db::sqlite::tests::fixtures::temp_db_path,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
};

/// An in-memory database: nothing is written to disk, so there is no file to remove.
fn temp_db() -> Database {
    Database::new(Some(":memory:")).unwrap()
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

#[test]
fn save_and_read_round_trip_exact_values_and_sources() {
    let db = temp_db();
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
}

#[test]
fn missing_rows_and_an_empty_id_list_yield_an_empty_map() {
    let db = temp_db();
    let a = add_entry(&db, "a");
    assert!(db.solid_extents_for(&[]).unwrap().is_empty());
    assert!(db.solid_extents_for(&[a, a + 1000]).unwrap().is_empty());
}

/// The extents and the hull go in one transaction: when the hull delete fails, the
/// extents delete is undone.
#[test]
fn a_refused_hull_delete_keeps_the_extents() {
    let db = temp_db();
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
}

#[test]
fn save_upserts_a_single_row() {
    let db = temp_db();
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
}

#[test]
fn a_row_with_a_stale_extents_version_counts_as_missing() {
    let db = temp_db();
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
}

#[test]
fn rows_of_the_earlier_measuring_rules_are_re_measured_under_version_seven() {
    // Versions 2 to 6 stored measurements that version 7 treats as missing.
    // The scan measures them again under the current reconstruction rule.
    assert_eq!(SOLID_EXTENTS_VERSION, 7);
    let db = temp_db();
    let a = add_entry(&db, "a");
    for old in [2, 3, 4, 5, 6] {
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
}

/// A row with only some of the six measurements is damaged and reads as missing (so the
/// scan measures the design again); a row with none is "measured, unusable" and stays.
#[test]
fn a_partly_empty_extents_row_counts_as_missing() {
    let db = temp_db();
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
}

/// A row whose `source` text is not a known source is damaged and reads as missing (so the
/// scan measures the design again), not as a row with a default source and not as an error; the
/// rows around it are read as they are.
#[test]
fn an_unknown_extents_source_reads_as_missing() {
    let db = temp_db();
    let damaged = add_entry(&db, "damaged");
    let sound = add_entry(&db, "sound");
    for entry in [damaged, sound] {
        db.save_solid_extents(entry, Some(sample(1.0)), SolidExtentsSource::DesignFile, 1)
            .unwrap();
    }
    db.conn
        .execute(
            "UPDATE diagram_solid_extents SET source = 'bogus' WHERE entry_id = ?1",
            params![damaged],
        )
        .unwrap();

    let map = db
        .solid_extents_for(&[damaged, sound])
        .expect("an unknown source is not an error");
    assert!(
        !map.contains_key(&damaged),
        "a row with an unknown source is absent"
    );
    assert_eq!(map[&sound].source, SolidExtentsSource::DesignFile);
    assert_eq!(map.len(), 1);
}

/// One lookup carries every id (the ids go to SQLite as one `json_each` array, no chunk
/// loop), so ids beyond the old chunk of 500 are found at the start, the middle and the end.
#[test]
fn reads_span_more_than_one_id_chunk() {
    let db = temp_db();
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
}

#[test]
fn delete_removes_extents_and_hull_and_a_missing_row_is_not_an_error() {
    let db = temp_db();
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
}

/// The measurement-then-invalidation race: the epoch read with the geometry is stale by
/// the time the figures are saved, so the save writes nothing; one read after the
/// invalidation stores normally.
#[test]
fn a_save_after_an_invalidation_since_the_epoch_was_read_is_skipped() {
    let db = temp_db();
    let a = add_entry(&db, "a");
    let hull = sample_hull();
    let observed = db.solid_extents_epoch();
    let observed_stamp = db.entry_updated_at(a).unwrap();

    // An import or native save replaces the geometry while the measurement runs.
    db.delete_solid_extents(a).unwrap();
    assert_eq!(db.solid_extents_epoch(), observed + 1);

    let stored = db
        .save_solid_extents_and_hull_if_current(
            a,
            SolidExtentsRevision {
                vault_epoch: observed,
                updated_at: observed_stamp,
            },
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
    let observed_stamp = db.entry_updated_at(a).unwrap();
    assert!(
        db.save_solid_extents_and_hull_if_current(
            a,
            SolidExtentsRevision {
                vault_epoch: observed,
                updated_at: observed_stamp,
            },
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

/// A measurement is stored only while the design row it was made
/// from is unchanged, also when the change is made through another database handle (another
/// window or process), whose invalidation cannot move this handle's in-memory epoch. The
/// vault re-reads the row's revision stamp and the epoch inside the same immediate
/// transaction that writes the extents and the hull.
#[test]
fn a_save_refuses_a_replacement_or_deletion_made_through_another_handle() {
    let path = temp_db_path("solid_extents_second_handle");
    let path_str = path.to_str().unwrap();
    let measured_from = Database::new(Some(path_str)).expect("handle A");
    let other = Database::new(Some(path_str)).expect("handle B");
    let replaced = add_entry(&measured_from, "replaced");
    let deleted = add_entry(&measured_from, "deleted");
    let hull = sample_hull();

    // Handle A reads the epoch and the entry stamp together, as the scan does.
    let observed_epoch = measured_from.solid_extents_epoch();
    let replaced_stamp = measured_from.entry_updated_at(replaced).unwrap();

    // Handle B replaces the design's geometry (a re-import or a native save), advancing its
    // stamp; handle A's epoch does not move.
    other
        .save_diagram_detail(&FacetingDiagramDetail::default(), replaced)
        .unwrap();
    assert!(other.entry_updated_at(replaced).unwrap() > replaced_stamp);
    assert_eq!(measured_from.solid_extents_epoch(), observed_epoch);

    let stored = measured_from
        .save_solid_extents_and_hull_if_current(
            replaced,
            SolidExtentsRevision {
                vault_epoch: observed_epoch,
                updated_at: replaced_stamp,
            },
            Some(sample(1.0)),
            SolidExtentsSource::DesignFile,
            Some(&hull),
            1,
        )
        .unwrap();
    assert!(
        !stored,
        "the figures belong to the geometry handle B replaced"
    );
    assert!(
        measured_from
            .solid_extents_for(&[replaced])
            .unwrap()
            .is_empty(),
        "no extents of the replaced geometry are stored"
    );
    assert!(
        measured_from
            .solid_hulls_for(&[replaced])
            .unwrap()
            .is_empty(),
        "no hull of the replaced geometry is stored"
    );

    // With no intervening write the same save stores, stamped with the current revision.
    let current_epoch = measured_from.solid_extents_epoch();
    let current_stamp = measured_from.entry_updated_at(replaced).unwrap();
    assert!(
        measured_from
            .save_solid_extents_and_hull_if_current(
                replaced,
                SolidExtentsRevision {
                    vault_epoch: current_epoch,
                    updated_at: current_stamp,
                },
                Some(sample(2.0)),
                SolidExtentsSource::DesignFile,
                Some(&hull),
                2,
            )
            .unwrap()
    );
    assert_eq!(
        measured_from.solid_extents_for(&[replaced]).unwrap()[&replaced].extents,
        Some(sample(2.0))
    );
    assert_eq!(
        measured_from.solid_hulls_for(&[replaced]).unwrap()[&replaced],
        hull
    );

    // Handle B deletes the other design; handle A's measurement of it is stale too.
    let deleted_epoch = measured_from.solid_extents_epoch();
    let deleted_stamp = measured_from.entry_updated_at(deleted).unwrap();
    other.delete_diagram_entry(deleted).unwrap();
    let outcome = measured_from.save_solid_extents_and_hull_if_current(
        deleted,
        SolidExtentsRevision {
            vault_epoch: deleted_epoch,
            updated_at: deleted_stamp,
        },
        Some(sample(1.0)),
        SolidExtentsSource::DesignFile,
        Some(&hull),
        3,
    );
    assert!(
        matches!(outcome, Ok(false)),
        "a deleted design's measurement is refused as stale, not stored or reported as an error: {outcome:?}"
    );
    assert!(
        measured_from
            .solid_extents_for(&[deleted])
            .unwrap()
            .is_empty()
    );
    assert!(
        measured_from
            .solid_hulls_for(&[deleted])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn extents_and_hull_are_saved_together() {
    let db = temp_db();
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
}

#[test]
fn saving_without_a_hull_removes_the_old_hull_row_and_keeps_the_new_extents() {
    let db = temp_db();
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
}

#[test]
fn a_failing_hull_write_rolls_the_extents_write_back() {
    let db = temp_db();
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
}

#[test]
fn saving_extents_and_hull_for_a_nonexistent_entry_is_rejected_and_leaves_nothing() {
    let db = temp_db();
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
}

#[test]
fn saving_for_a_nonexistent_entry_is_rejected_by_the_foreign_key() {
    let db = temp_db();
    assert!(
        db.save_solid_extents(9_999, None, SolidExtentsSource::Unbounded, 1)
            .is_err()
    );
}

/// Keyed by `entry_id`: a `diagram_details` re-sync keeps the row, and deleting the
/// entry removes it.
#[test]
fn extents_row_survives_a_diagram_details_re_sync_but_not_entry_deletion() {
    let db = temp_db();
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
}
