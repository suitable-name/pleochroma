//! The frosting of a library design (`diagram_frosting`): the round trip, replacing and
//! clearing it, the revision stamp it moves (and the preview-material writes that move it too),
//! the cascade on delete, the migration
//! that adds the table to an old database, and that a design without frosting leaves every
//! row it had untouched.

use super::{
    super::*,
    fixtures::{seed_pre_migration_db, temp_db_path},
};
use crate::model::frosting::StoredTierFrosting;

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

/// Saves one local entry with an (empty) detail row and returns its id.
fn save_entry(db: &Database, title: &str) -> i64 {
    db.save_design(
        &FacetingDiagramEntry {
            title: title.to_string(),
            url: format!("local://{}.asc", title.to_lowercase().replace(' ', "-")),
            design_id: String::new(),
        },
        &FacetingDiagramDetail::default(),
        "local-import",
    )
    .expect("save design")
}

fn sample() -> Vec<StoredTierFrosting> {
    vec![
        StoredTierFrosting::whole(0),
        StoredTierFrosting {
            tier: 2,
            facets: vec![1, 3],
        },
    ]
}

fn frosting_row_count(db: &Database) -> i64 {
    db.conn
        .query_row("SELECT COUNT(*) FROM diagram_frosting", [], |r| r.get(0))
        .unwrap()
}

/// A damaged row is skipped and never widened: a slot list with a token that is not a number
/// would read as the whole tier once the bad token was dropped, and a tier outside the `u32`
/// range would fail the read of the whole design.
#[test]
fn a_damaged_frosting_row_is_skipped_and_never_widened() {
    let db = in_memory_db();
    let id = save_entry(&db, "Damaged");
    db.set_diagram_frosting(id, &sample()).unwrap();
    db.conn
        .execute_batch(&format!(
            "INSERT INTO diagram_frosting (entry_id, tier, facet_slots)
             VALUES ({id}, 5, 'x'), ({id}, 6, '1,,2'), ({id}, -3, '1'), ({id}, 4294967296, '')"
        ))
        .expect("raw rows");
    assert_eq!(db.diagram_frosting(id).unwrap(), sample());
    assert_eq!(db.all_diagram_frosting().unwrap()[&id], sample());
    assert_eq!(
        db.get_diagram_full(id).unwrap().unwrap().frosting,
        sample(),
        "one damaged row does not block opening the design"
    );
}

/// A write that fails after the old rows were removed puts them back: the design keeps the
/// frosting it had.
#[test]
fn a_failing_write_keeps_the_frosting_the_design_had() {
    let db = in_memory_db();
    let id = save_entry(&db, "Failing");
    db.set_diagram_frosting(id, &sample()).unwrap();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_tier_nine BEFORE INSERT ON diagram_frosting
             WHEN NEW.tier = 9 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();

    let refused = [StoredTierFrosting::whole(1), StoredTierFrosting::whole(9)];
    assert!(db.set_diagram_frosting(id, &refused).is_err());
    assert_eq!(db.diagram_frosting(id).unwrap(), sample());
}

/// The delete, the inserts and the stamp are one transaction: when a later insert
/// fails after the delete and an earlier insert went through, the rows AND the entry's
/// `updated_at` are exactly what they were; a write that succeeds moves the stamp.
#[test]
fn a_failure_in_a_later_statement_leaves_the_rows_and_the_stamp_unchanged() {
    let db = in_memory_db();
    let id = save_entry(&db, "One transaction");
    db.set_diagram_frosting(id, &sample()).unwrap();
    let stamp = db.entry_updated_at(id).unwrap();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_tier_nine BEFORE INSERT ON diagram_frosting
             WHEN NEW.tier = 9 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();

    let refused = [StoredTierFrosting::whole(1), StoredTierFrosting::whole(9)];
    assert!(db.set_diagram_frosting(id, &refused).is_err());
    assert_eq!(
        db.diagram_frosting(id).unwrap(),
        sample(),
        "the rows are as they were"
    );
    assert_eq!(
        db.entry_updated_at(id).unwrap(),
        stamp,
        "the stamp did not move"
    );

    let accepted = [StoredTierFrosting::whole(1), StoredTierFrosting::whole(2)];
    db.set_diagram_frosting(id, &accepted).unwrap();
    assert_eq!(db.diagram_frosting(id).unwrap(), accepted.to_vec());
    assert!(
        db.entry_updated_at(id).unwrap() > stamp,
        "a successful write moves the stamp"
    );
}

#[test]
fn a_design_without_frosting_reads_as_unfrosted() {
    let db = in_memory_db();
    let id = save_entry(&db, "Plain");
    assert_eq!(db.diagram_frosting(id).unwrap().len(), 0);
    assert_eq!(db.get_diagram_full(id).unwrap().unwrap().frosting.len(), 0);
    assert_eq!(
        db.get_diagram_full_meta(id)
            .unwrap()
            .unwrap()
            .frosting
            .len(),
        0
    );
    assert_eq!(frosting_row_count(&db), 0);
}

#[test]
fn the_frosting_round_trips_through_the_table_and_both_record_readers() {
    let db = in_memory_db();
    let id = save_entry(&db, "Frosted");
    db.set_diagram_frosting(id, &sample()).unwrap();

    assert_eq!(db.diagram_frosting(id).unwrap(), sample());
    assert_eq!(db.get_diagram_full(id).unwrap().unwrap().frosting, sample());
    assert_eq!(
        db.get_diagram_full_meta(id).unwrap().unwrap().frosting,
        sample()
    );
    assert_eq!(frosting_row_count(&db), 2, "one row per frosted tier");
}

#[test]
fn setting_the_frosting_replaces_it_and_an_empty_list_clears_it() {
    let db = in_memory_db();
    let a = save_entry(&db, "Alpha");
    let b = save_entry(&db, "Beta");
    db.set_diagram_frosting(a, &sample()).unwrap();
    db.set_diagram_frosting(b, &[StoredTierFrosting::whole(4)])
        .unwrap();

    db.set_diagram_frosting(a, &[StoredTierFrosting::whole(1)])
        .unwrap();
    assert_eq!(
        db.diagram_frosting(a).unwrap(),
        vec![StoredTierFrosting::whole(1)],
        "the earlier tiers are gone, not merged"
    );
    assert_eq!(
        db.diagram_frosting(b).unwrap(),
        vec![StoredTierFrosting::whole(4)],
        "another design's frosting is untouched"
    );

    db.set_diagram_frosting(a, &[]).unwrap();
    assert_eq!(db.diagram_frosting(a).unwrap().len(), 0);
    assert_eq!(frosting_row_count(&db), 1);
}

#[test]
fn the_list_is_normalised_on_the_way_in() {
    let db = in_memory_db();
    let id = save_entry(&db, "Unsorted");
    db.set_diagram_frosting(
        id,
        &[
            StoredTierFrosting {
                tier: 5,
                facets: vec![3, 1, 3],
            },
            StoredTierFrosting::whole(2),
        ],
    )
    .unwrap();
    assert_eq!(
        db.diagram_frosting(id).unwrap(),
        vec![
            StoredTierFrosting::whole(2),
            StoredTierFrosting {
                tier: 5,
                facets: vec![1, 3]
            },
        ]
    );
}

#[test]
fn frosting_an_unknown_entry_fails_through_the_foreign_key_and_writes_nothing() {
    let db = in_memory_db();
    let id = save_entry(&db, "Real");
    db.set_diagram_frosting(id, &sample()).unwrap();
    let err = db
        .set_diagram_frosting(id + 1000, &sample())
        .expect_err("no such design");
    assert!(format!("{err:#}").contains("frosting"), "{err:#}");
    assert_eq!(
        frosting_row_count(&db),
        2,
        "the real design's rows are unchanged"
    );
    // Clearing a design that does not exist is a harmless no-op.
    db.set_diagram_frosting(id + 1000, &[]).unwrap();
}

/// The frosting is written in the transaction that moves the revision stamp: a reader
/// never sees the new stamp with the old frosting, and a failing frosting write rolls the whole
/// design back, stamp included.
#[test]
fn a_design_saved_with_frosting_stores_the_stamp_and_the_frosting_together() {
    let db = in_memory_db();
    let entry = |title: &str| FacetingDiagramEntry {
        title: title.to_string(),
        url: "local://together.asc".to_string(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail::default();
    let id = db
        .save_design_with_frosting(&entry("First"), &detail, &sample(), "local-import", None)
        .unwrap();
    let stamp = db.entry_updated_at(id).unwrap();
    assert!(stamp.is_some(), "the save moved the stamp");
    assert_eq!(db.diagram_frosting(id).unwrap(), sample());

    // A re-save replaces the frosting with the stamp: the new state is seen as one.
    let again = db
        .save_design_with_frosting(
            &entry("Second"),
            &detail,
            &[StoredTierFrosting::whole(1)],
            "local-import",
            None,
        )
        .unwrap();
    assert_eq!(again, id);
    assert!(db.entry_updated_at(id).unwrap() > stamp);
    assert_eq!(
        db.diagram_frosting(id).unwrap(),
        vec![StoredTierFrosting::whole(1)]
    );

    // A refused frosting write leaves the earlier state whole: title, stamp and frosting.
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_tier_nine BEFORE INSERT ON diagram_frosting
             WHEN NEW.tier = 9 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let stamp = db.entry_updated_at(id).unwrap();
    assert!(
        db.save_design_with_frosting(
            &entry("Third"),
            &detail,
            &[StoredTierFrosting::whole(9)],
            "local-import",
            None,
        )
        .is_err()
    );
    assert_eq!(db.entry_updated_at(id).unwrap(), stamp);
    assert_eq!(db.get_diagram_full(id).unwrap().unwrap().title, "Second");
    assert_eq!(
        db.diagram_frosting(id).unwrap(),
        vec![StoredTierFrosting::whole(1)]
    );
}

/// A save over a url that existed drops that design's cached pictures in its own transaction; a
/// save under a new url drops nothing.
#[test]
fn a_design_saved_again_with_frosting_drops_its_caches_in_the_same_transaction() {
    let db = in_memory_db();
    let entry = |title: &str, url: &str| FacetingDiagramEntry {
        title: title.to_string(),
        url: url.to_string(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail::default();
    let save = |title: &str, url: &str| {
        db.save_design_with_frosting(&entry(title, url), &detail, &sample(), "local-import", None)
    };
    let id = save("First", "local://first.asc").unwrap();
    let revision = db.entry_updated_at(id).unwrap();
    assert!(
        db.save_preview_images(id, Some(&[1]), None, 5, "fp", revision)
            .unwrap()
    );
    let epoch = db.solid_extents_epoch();
    save("Other", "local://other.asc").unwrap();
    assert_eq!(db.get_preview_images(id).unwrap().generated_at, Some(5));
    assert_eq!(db.solid_extents_epoch(), epoch);

    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_drop BEFORE DELETE ON diagram_previews
             BEGIN SELECT RAISE(ABORT, 'drop refused'); END;",
        )
        .unwrap();
    assert!(save("Second", "local://first.asc").is_err());
    assert_eq!(db.get_diagram_full(id).unwrap().unwrap().title, "First");
    assert_eq!(db.get_preview_images(id).unwrap().generated_at, Some(5));

    db.conn.execute_batch("DROP TRIGGER refuse_drop;").unwrap();
    let epoch = db.solid_extents_epoch();
    assert_eq!(save("Second", "local://first.asc").unwrap(), id);
    assert_eq!(db.get_diagram_full(id).unwrap().unwrap().title, "Second");
    assert_eq!(db.get_preview_images(id).unwrap().generated_at, None);
    assert_eq!(db.solid_extents_epoch(), epoch + 1);
}

/// The frosting is part of what a design record carries, so a write that changes it
/// moves the stamp (a token taken before it must not validate after it); a write of what is
/// already stored changes nothing and leaves the stamp alone.
#[test]
fn a_frosting_write_moves_the_stamp_and_a_no_op_does_not() {
    let db = in_memory_db();
    let id = save_entry(&db, "Stamped");
    let s0 = db.entry_updated_at(id).unwrap();

    db.set_diagram_frosting(id, &sample()).unwrap();
    let s1 = db.entry_updated_at(id).unwrap();
    assert!(s1 > s0, "a new frosting moves the stamp");

    db.set_diagram_frosting(id, &sample()).unwrap();
    assert_eq!(db.entry_updated_at(id).unwrap(), s1, "the same frosting");

    db.set_diagram_frosting(id, &[]).unwrap();
    let s2 = db.entry_updated_at(id).unwrap();
    assert!(s2 > s1, "clearing the frosting moves the stamp");

    db.set_diagram_frosting(id, &[]).unwrap();
    assert_eq!(db.entry_updated_at(id).unwrap(), s2, "clearing nothing");
}

/// A frosting write that fails (unknown entry, foreign key) moves no stamp and leaves nothing.
#[test]
fn a_refused_frosting_write_moves_no_stamp() {
    let db = in_memory_db();
    let id = save_entry(&db, "Stays");
    let before = db.entry_updated_at(id).unwrap();
    assert!(db.set_diagram_frosting(id + 100, &sample()).is_err());
    assert_eq!(db.entry_updated_at(id).unwrap(), before);
}

/// The row, the finish, the inclusion choice and the mirror record are one write: a refused
/// record takes the whole design with it, and a save without a record leaves them as they are.
#[test]
fn a_design_and_its_mirror_record_are_stored_together_or_not_at_all() {
    use crate::model::{
        mirror::{MirrorState, MirroredRow},
        surface_finish::{StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface},
    };
    const URL: &str = "https://example.test/1";
    let db = in_memory_db();
    let entry = FacetingDiagramEntry {
        title: "Mirrored".to_string(),
        url: URL.to_string(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail::default();
    let state = MirrorState {
        url: URL.to_string(),
        source_id: "remote-library:w".to_string(),
        summary_version: [1; 32],
        design_version: [2; 32],
        deleted_locally: false,
    };
    let finish = StoredSurfaceFinish {
        tiers: vec![StoredTierSurface {
            tier: 0,
            grade: StoredSurfaceGrade {
                surface: Some("Commercial".to_string()),
                ..StoredSurfaceGrade::default()
            },
            facets: Vec::new(),
        }],
        edge: None,
    };
    let mirror = MirroredRow {
        surface_finish: &finish,
        inclusion_effects: Some("v1|silk"),
        state: &state,
    };
    let save = |frosting: &[StoredTierFrosting], mirror: Option<&MirroredRow<'_>>| {
        db.save_design_with_frosting(&entry, &detail, frosting, "remote-library:w", mirror)
    };

    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_record BEFORE INSERT ON library_mirror_state
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(save(&sample(), Some(&mirror)).is_err());
    assert_eq!(db.diagram_entry_id_for_url(URL).unwrap(), None);
    assert_eq!(frosting_row_count(&db), 0);
    assert_eq!(db.get_mirror_state(URL).unwrap(), None);

    db.conn
        .execute_batch("DROP TRIGGER refuse_record;")
        .unwrap();
    let id = save(&sample(), Some(&mirror)).unwrap();
    let stored = |db: &Database| {
        (
            db.get_mirror_state(URL).unwrap(),
            db.diagram_surface_finish(id).unwrap(),
            db.diagram_inclusion_effects(id).unwrap(),
        )
    };
    let together = (
        Some(state.clone()),
        finish.clone(),
        Some("v1|silk".to_string()),
    );
    assert_eq!(stored(&db), together);
    assert_eq!(db.diagram_frosting(id).unwrap(), sample());

    assert_eq!(save(&[], None).unwrap(), id);
    assert_eq!(db.diagram_frosting(id).unwrap().len(), 0);
    assert_eq!(stored(&db), together);
}

fn rock_candidates() -> Vec<crate::model::material_match::RiPresetCandidate> {
    vec![crate::model::material_match::RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.54,
    }]
}

/// `ensure_preview_material_by` moves the stamp when it stores a pick, and not on the early
/// return of a later call.
#[test]
fn ensuring_the_preview_material_moves_the_stamp_once() {
    let db = in_memory_db();
    let id = save_entry(&db, "Picked");
    let s0 = db.entry_updated_at(id).unwrap();

    let first = db
        .ensure_preview_material_by(id, 1.54, &rock_candidates(), 0.05, &mut |_| 0)
        .unwrap();
    assert_eq!(first.as_deref(), Some("Quartz"));
    let s1 = db.entry_updated_at(id).unwrap();
    assert!(s1 > s0, "storing the pick moves the stamp");

    let again = db
        .ensure_preview_material_by(id, 1.54, &rock_candidates(), 0.05, &mut |_| 0)
        .unwrap();
    assert_eq!(again.as_deref(), Some("Quartz"));
    assert_eq!(db.entry_updated_at(id).unwrap(), s1, "a reuse is a read");

    // No candidate, nothing stored, nothing moved.
    let other = save_entry(&db, "Nothing");
    let o0 = db.entry_updated_at(other).unwrap();
    assert_eq!(
        db.ensure_preview_material_by(other, 1.54, &[], 0.05, &mut |_| 0)
            .unwrap(),
        None
    );
    assert_eq!(db.entry_updated_at(other).unwrap(), o0);
}

/// `set_preview_material` moves the stamp when the name, size or source changes, not when it
/// restates what is stored.
#[test]
fn setting_the_preview_material_moves_the_stamp_only_on_a_change() {
    use crate::model::preview::PreviewMaterialSource;
    let db = in_memory_db();
    let id = save_entry(&db, "Material");
    let s0 = db.entry_updated_at(id).unwrap();

    db.set_preview_material(id, "Ruby", Some(6.0), PreviewMaterialSource::DesignFile)
        .unwrap();
    let s1 = db.entry_updated_at(id).unwrap();
    assert!(s1 > s0, "a first material moves the stamp");

    db.set_preview_material(id, "Ruby", Some(6.0), PreviewMaterialSource::DesignFile)
        .unwrap();
    assert_eq!(db.entry_updated_at(id).unwrap(), s1, "the same state");

    db.set_preview_material(id, "Sapphire", Some(6.0), PreviewMaterialSource::DesignFile)
        .unwrap();
    let s2 = db.entry_updated_at(id).unwrap();
    assert!(s2 > s1, "another name moves the stamp");

    db.set_preview_material(id, "Sapphire", Some(7.5), PreviewMaterialSource::DesignFile)
        .unwrap();
    assert!(db.entry_updated_at(id).unwrap() > s2, "another size");
}

#[test]
fn a_resave_of_the_design_keeps_the_frosting_and_a_delete_removes_it() {
    let db = in_memory_db();
    let id = save_entry(&db, "Kept");
    db.set_diagram_frosting(id, &sample()).unwrap();

    // `save_design` replaces the detail rows under the same entry (a re-import by url).
    let again = save_entry(&db, "Kept");
    assert_eq!(again, id, "the same url reuses the row");
    assert_eq!(db.diagram_frosting(id).unwrap(), sample());

    db.delete_diagram_entry(id).unwrap();
    assert_eq!(
        frosting_row_count(&db),
        0,
        "the cascade leaves no orphan row"
    );
}

#[test]
fn storing_no_frosting_changes_none_of_the_design_rows() {
    let db = in_memory_db();
    let id = save_entry(&db, "Untouched");
    let snapshot = |db: &Database| {
        let full = db.get_diagram_full(id).unwrap().unwrap();
        (
            full.title,
            full.url,
            full.angle_settings.len(),
            full.attached_files.len(),
            db.entry_updated_at(id).unwrap(),
        )
    };
    let before = snapshot(&db);
    db.set_diagram_frosting(id, &[]).unwrap();
    assert_eq!(snapshot(&db), before);
    assert_eq!(
        frosting_row_count(&db),
        0,
        "an unfrosted design has no row at all"
    );
}

/// The one-query read of the staleness scan equals the per-design reads: it lists exactly the
/// frosted designs, each with its normalised rows, and nothing for an unfrosted one.
#[test]
fn all_diagram_frosting_equals_the_per_design_reads() {
    let db = in_memory_db();
    let a = save_entry(&db, "Alpha");
    let b = save_entry(&db, "Beta");
    let plain = save_entry(&db, "Plain");
    assert!(db.all_diagram_frosting().unwrap().is_empty());

    db.set_diagram_frosting(a, &sample()).unwrap();
    db.set_diagram_frosting(
        b,
        &[
            StoredTierFrosting {
                tier: 5,
                facets: vec![3, 1, 3],
            },
            StoredTierFrosting::whole(2),
        ],
    )
    .unwrap();

    let all = db.all_diagram_frosting().unwrap();
    assert_eq!(all.len(), 2, "the unfrosted design is absent");
    assert!(!all.contains_key(&plain));
    for id in [a, b] {
        assert_eq!(all[&id], db.diagram_frosting(id).unwrap(), "entry {id}");
    }
    assert_eq!(db.diagram_frosting(plain).unwrap().len(), 0);
}

#[test]
fn all_diagram_frosting_is_empty_without_the_table() {
    let path = temp_db_path("all_frosting_no_table");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create");
    save_entry(&db, "Served");
    db.conn
        .execute_batch("DROP TABLE diagram_frosting;")
        .expect("drop the table");
    let ro = Database::open_read_only(path.to_str().unwrap()).expect("open read-only");
    assert!(ro.all_diagram_frosting().unwrap().is_empty());

    drop(ro);
    drop(db);
}

#[test]
fn migrating_an_old_database_adds_the_table_and_every_design_reads_as_unfrosted() {
    let path = temp_db_path("migrate_frosting");
    seed_pre_migration_db(&path, &[("A", "url-a", None, None, None, None, None)]);

    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    for column in ["entry_id", "tier", "facet_slots"] {
        assert!(
            Database::column_exists(&db.conn, "diagram_frosting", column).unwrap(),
            "migration must create diagram_frosting.{column}"
        );
    }
    assert!(
        db.diagram_frosting(1).unwrap().is_empty(),
        "a design that predates the table is unfrosted"
    );
    assert_eq!(db.get_diagram_full(1).unwrap().unwrap().frosting.len(), 0);

    // The created table is live.
    db.set_diagram_frosting(1, &sample()).unwrap();
    assert_eq!(db.diagram_frosting(1).unwrap(), sample());
    drop(db);

    // A second open keeps it too.
    let db = Database::new(Some(path.to_str().unwrap())).expect("second open");
    assert_eq!(db.diagram_frosting(1).unwrap(), sample());
    drop(db);
}

#[test]
fn a_current_database_that_lacks_only_the_table_gets_it_back_on_open() {
    let path = temp_db_path("frosting_table_dropped");
    {
        let db = Database::new(Some(path.to_str().unwrap())).expect("create");
        save_entry(&db, "Old");
        db.conn
            .execute_batch("DROP TABLE diagram_frosting;")
            .expect("drop the table");
    }
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    assert_eq!(db.diagram_frosting(1).unwrap().len(), 0);
    db.set_diagram_frosting(1, &sample()).unwrap();
    assert_eq!(db.diagram_frosting(1).unwrap(), sample());
    drop(db);
}

/// A library of an older schema passes `open_read_only` (no migration runs) but is
/// refused by `check_serving_schema` with a sentence naming what cannot be read, while a current
/// library, and one only lacking the tolerated frosting table, passes.
#[test]
fn a_library_of_an_older_schema_is_refused_before_serving() {
    let old = temp_db_path("serving_schema_old");
    seed_pre_migration_db(&old, &[("A", "url-a", None, None, None, None, None)]);
    let ro = Database::open_read_only(old.to_str().unwrap()).expect("open read-only");
    let error = ro
        .check_serving_schema()
        .expect_err("the old schema is refused");
    assert!(format!("{error}").contains("too old to serve"), "{error}");
    drop(ro);

    let current = temp_db_path("serving_schema_current");
    let db = Database::new(Some(current.to_str().unwrap())).expect("create");
    db.check_serving_schema().expect("a current library serves");
    db.conn
        .execute_batch("DROP TABLE diagram_frosting;")
        .expect("drop the tolerated table");
    db.check_serving_schema()
        .expect("a missing frosting table still serves, as unfrosted");
}

#[test]
fn a_read_only_connection_to_a_database_without_the_table_reads_as_unfrosted() {
    let path = temp_db_path("frosting_read_only_old");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create");
    let id = save_entry(&db, "Served");
    db.conn
        .execute_batch("DROP TABLE diagram_frosting;")
        .expect("drop the table");

    // `open_read_only` runs no migration, like a worker serving a file this build never opened.
    let ro = Database::open_read_only(path.to_str().unwrap()).expect("open read-only");
    assert_eq!(ro.diagram_frosting(id).unwrap().len(), 0);
    let full = ro.get_diagram_full(id).unwrap().expect("a record");
    assert_eq!(full.frosting.len(), 0);
    assert_eq!(
        ro.get_diagram_full_meta(id)
            .unwrap()
            .unwrap()
            .frosting
            .len(),
        0
    );

    drop(ro);
    drop(db);
}
