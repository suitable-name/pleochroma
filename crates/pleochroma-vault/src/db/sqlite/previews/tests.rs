//! Tests of the preview image store and of the staleness scan over it.

use super::*;
use crate::model::{entry::FacetingDiagramEntry, material_match::RiPresetCandidate};

/// An in-memory database with one design; nothing is written to disk, so there is no file to
/// remove.
fn temp_db_with_one_entry() -> (Database, i64) {
    let db = Database::new(Some(":memory:")).unwrap();
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Preview Test".to_string(),
                url: "local://preview-test.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    (db, entry_id)
}

/// The fingerprint every test render is stored with.
const FINGERPRINT: &str = "test-fingerprint";

/// Saves a render made from the design's CURRENT revision, as a render that raced
/// with no other writer would.
fn save_current(
    db: &Database,
    entry_id: i64,
    front: Option<&[u8]>,
    top: Option<&[u8]>,
    generated_at: i64,
) {
    let revision = db.entry_updated_at(entry_id).unwrap();
    assert!(
        db.save_preview_images(entry_id, front, top, generated_at, FINGERPRINT, revision)
            .unwrap(),
        "a write at the current revision must be stored"
    );
}

/// Advances `entry_id`'s revision stamp, as a re-import or metadata edit does.
fn bump_revision(db: &Database, entry_id: i64) {
    db.conn
        .execute(
            "UPDATE diagram_entries SET updated_at = COALESCE(updated_at, 0) + 1 WHERE id = ?1",
            params![entry_id],
        )
        .unwrap();
}

#[test]
fn the_mark_keeps_the_pictures_and_the_stamp() {
    let (db, first) = temp_db_with_one_entry();
    let save = |title: &str| {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("local://{title}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap()
    };
    save_current(&db, first, Some(&[1]), Some(&[2]), 7);
    db.set_preview_material(
        first,
        "Sapphire",
        None,
        crate::model::preview::PreviewMaterialSource::DesignFile,
    )
    .unwrap();
    let stamp = db.entry_updated_at(first).unwrap();
    let images = db.get_preview_images(first).unwrap();

    assert!(db.mark_preview_fingerprint(first, "mark", stamp).unwrap());
    assert_eq!(db.get_preview_images(first).unwrap(), images);
    assert_eq!(db.entry_updated_at(first).unwrap(), stamp);
    assert_eq!(
        db.entries_with_preview_fingerprint("mark").unwrap(),
        vec![first]
    );

    let other_stamp = Some(stamp.unwrap_or(0) + 1);
    assert!(
        !db.mark_preview_fingerprint(first, "other", other_stamp)
            .unwrap()
    );
    assert_eq!(
        db.entries_with_preview_fingerprint("mark").unwrap(),
        vec![first]
    );

    let second = save("second");
    let second_stamp = db.entry_updated_at(second).unwrap();
    assert!(
        db.mark_preview_fingerprint(second, "mark", second_stamp)
            .unwrap()
    );
    assert_eq!(db.get_preview_images(second).unwrap().front, None);
    assert_eq!(
        db.entries_with_preview_fingerprint("mark").unwrap(),
        vec![first, second]
    );

    let gone = save("gone");
    let gone_stamp = db.entry_updated_at(gone).unwrap();
    db.delete_diagram_entry(gone).unwrap();
    assert!(
        !db.mark_preview_fingerprint(gone, "mark", gone_stamp)
            .unwrap()
    );
    assert_eq!(
        db.entries_with_preview_fingerprint("nobody").unwrap(),
        Vec::<i64>::new()
    );
}

#[test]
fn get_preview_images_on_a_design_with_no_row_returns_all_none() {
    let (db, entry_id) = temp_db_with_one_entry();
    assert_eq!(
        db.get_preview_images(entry_id).unwrap(),
        crate::model::preview::PreviewImages::default()
    );
    drop(db);
}

#[test]
fn get_front_preview_returns_only_the_front_bytes() {
    let (db, entry_id) = temp_db_with_one_entry();
    assert_eq!(db.get_front_preview(entry_id).unwrap(), None, "no row yet");
    assert_eq!(db.get_front_preview(entry_id + 99).unwrap(), None);

    save_current(&db, entry_id, Some(&[1, 2, 3]), Some(&[4, 5]), 7);
    assert_eq!(db.get_front_preview(entry_id).unwrap(), Some(vec![1, 2, 3]));

    // A row whose front render failed has no front bytes, whatever the top holds.
    save_current(&db, entry_id, None, Some(&[4, 5]), 8);
    assert_eq!(db.get_front_preview(entry_id).unwrap(), None);

    drop(db);
}

#[test]
fn ensure_preview_material_with_a_single_match_persists_it_without_the_rng() {
    let (db, entry_id) = temp_db_with_one_entry();
    let candidates = [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }];
    let mut rng = || -> f64 { panic!("must not be called for a single match") };
    let picked = db
        .ensure_preview_material(entry_id, 1.544, &candidates, 0.01, &mut rng)
        .unwrap();
    assert_eq!(picked.as_deref(), Some("Quartz"));
    assert_eq!(
        db.get_preview_images(entry_id).unwrap().material.as_deref(),
        Some("Quartz")
    );
    drop(db);
}

#[test]
fn ensure_preview_material_never_re_rolls_once_persisted() {
    let (db, entry_id) = temp_db_with_one_entry();
    let first_round = [
        RiPresetCandidate {
            name: "A".to_string(),
            refractive_index: 1.540,
        },
        RiPresetCandidate {
            name: "B".to_string(),
            refractive_index: 1.541,
        },
    ];
    let mut rng_low = || -> f64 { 0.0 };
    let first = db
        .ensure_preview_material(entry_id, 1.5405, &first_round, 0.01, &mut rng_low)
        .unwrap();
    assert_eq!(first.as_deref(), Some("A"));

    // Same design, a DIFFERENT candidate list and an RNG that would pick
    // differently if consulted -- the already-persisted value must win untouched,
    // and the RNG must never even be called.
    let second_round = [RiPresetCandidate {
        name: "Should Never Be Picked".to_string(),
        refractive_index: 1.5405,
    }];
    let mut rng_panics = || -> f64 { panic!("must not be called: material already on file") };
    let second = db
        .ensure_preview_material(entry_id, 1.5405, &second_round, 0.01, &mut rng_panics)
        .unwrap();
    assert_eq!(second.as_deref(), Some("A"));

    drop(db);
}

#[test]
fn ensure_preview_material_with_no_candidates_returns_none_and_persists_nothing() {
    let (db, entry_id) = temp_db_with_one_entry();
    let mut rng = || -> f64 { panic!("must not be called: nothing to pick from") };
    let picked = db
        .ensure_preview_material(entry_id, 1.54, &[], 0.01, &mut rng)
        .unwrap();
    assert_eq!(picked, None);
    assert_eq!(db.get_preview_images(entry_id).unwrap().material, None);
    drop(db);
}

#[test]
fn save_preview_images_round_trips_and_leaves_material_untouched() {
    let (db, entry_id) = temp_db_with_one_entry();
    let candidates = [RiPresetCandidate {
        name: "Sapphire".to_string(),
        refractive_index: 1.762,
    }];
    let mut rng = || -> f64 { panic!("single match, must not be called") };
    db.ensure_preview_material(entry_id, 1.762, &candidates, 0.01, &mut rng)
        .unwrap();

    let front = vec![1u8, 2, 3, 4];
    let top = vec![5u8, 6, 7, 8];
    save_current(&db, entry_id, Some(&front), Some(&top), 1_700_000_000);

    let loaded = db.get_preview_images(entry_id).unwrap();
    assert_eq!(loaded.front, Some(front));
    assert_eq!(loaded.top, Some(top));
    assert_eq!(loaded.generated_at, Some(1_700_000_000));
    // The material picked before this call must survive it untouched.
    assert_eq!(loaded.material.as_deref(), Some("Sapphire"));

    drop(db);
}

#[test]
fn save_preview_images_allows_one_view_to_be_none_when_its_render_failed() {
    let (db, entry_id) = temp_db_with_one_entry();
    let front = vec![9u8, 9, 9];
    save_current(&db, entry_id, Some(&front), None, 1_700_000_001);

    let loaded = db.get_preview_images(entry_id).unwrap();
    assert_eq!(loaded.front, Some(front));
    assert_eq!(loaded.top, None);
    // "attempted" is still recorded even though one view failed -- this is exactly
    // the distinction PreviewImages::generated_at exists to preserve.
    assert_eq!(loaded.generated_at, Some(1_700_000_001));

    drop(db);
}

#[test]
fn entry_ids_missing_previews_excludes_generated_and_ignored_entries() {
    let (db, entry_id) = temp_db_with_one_entry();
    // A second entry with a generated preview -- must not appear.
    let generated_entry = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Has Preview".to_string(),
                url: "local://has-preview.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    save_current(&db, generated_entry, Some(&[1]), Some(&[2]), 1);
    // A third, ignored entry with no preview -- must not appear either.
    let ignored_entry = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Ignored".to_string(),
                url: "local://ignored.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    db.set_diagram_ignored(ignored_entry, true).unwrap();

    let missing = db
        .entry_ids_missing_previews(|_| FINGERPRINT.to_string())
        .unwrap();
    assert_eq!(missing, vec![entry_id]);

    drop(db);
}

/// A render made with other parameters (or before fingerprints existed) is listed
/// as missing; one made with the current parameters is not.
#[test]
fn entry_ids_missing_previews_lists_a_row_whose_fingerprint_differs() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, Some(&[1]), Some(&[2]), 1);

    let current = db
        .entry_ids_missing_previews(|_| FINGERPRINT.to_string())
        .unwrap();
    assert!(current.is_empty(), "same parameters: nothing to redo");

    let other_parameters = db
        .entry_ids_missing_previews(|_| "other-fingerprint".to_string())
        .unwrap();
    assert_eq!(other_parameters, vec![entry_id]);

    // A row from before fingerprints existed stores NULL, which never matches.
    db.conn
        .execute(
            "UPDATE diagram_previews SET params_fingerprint = NULL WHERE entry_id = ?1",
            params![entry_id],
        )
        .unwrap();
    let legacy = db
        .entry_ids_missing_previews(|_| FINGERPRINT.to_string())
        .unwrap();
    assert_eq!(legacy, vec![entry_id]);

    drop(db);
}

/// A row with only one of its two views is listed (the attempt stamp is set, but the
/// design still needs a render); re-saving both views clears it again.
#[test]
fn entry_ids_missing_previews_lists_a_row_with_either_view_missing() {
    let (db, entry_id) = temp_db_with_one_entry();

    save_current(&db, entry_id, Some(&[1]), None, 1);
    assert_eq!(
        db.entry_ids_missing_previews(|_| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id],
        "front only"
    );

    save_current(&db, entry_id, None, Some(&[2]), 2);
    assert_eq!(
        db.entry_ids_missing_previews(|_| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id],
        "top only"
    );

    save_current(&db, entry_id, Some(&[1]), Some(&[2]), 3);
    assert!(
        db.entry_ids_missing_previews(|_| FINGERPRINT.to_string())
            .unwrap()
            .is_empty(),
        "both views present: current again"
    );

    drop(db);
}

/// The caller's fingerprint function sees the row's persisted material, so a
/// fingerprint that names it can tell two designs with different materials apart.
#[test]
fn entry_ids_missing_previews_hands_the_persisted_material_to_the_fingerprint_function() {
    let (db, entry_id) = temp_db_with_one_entry();
    let candidates = [RiPresetCandidate {
        name: "Sapphire".to_string(),
        refractive_index: 1.762,
    }];
    let mut rng = || -> f64 { panic!("single match, must not be called") };
    db.ensure_preview_material(entry_id, 1.762, &candidates, 0.01, &mut rng)
        .unwrap();
    let revision = db.entry_updated_at(entry_id).unwrap();
    db.save_preview_images(
        entry_id,
        Some(&[1]),
        Some(&[2]),
        1,
        "material=Sapphire",
        revision,
    )
    .unwrap();

    assert_eq!(
        db.entry_ids_missing_previews(|state| {
            format!("material={}", state.name.as_deref().unwrap_or("none"))
        })
        .unwrap(),
        Vec::<i64>::new()
    );

    drop(db);
}

/// The refuse path: a render whose design changed while it was being made must not
/// overwrite anything.
#[test]
fn save_preview_images_refuses_a_write_after_the_design_changed() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, Some(&[1, 1]), Some(&[2, 2]), 10);

    let read_before_render = db.entry_updated_at(entry_id).unwrap();
    bump_revision(&db, entry_id);
    let stored = db
        .save_preview_images(
            entry_id,
            Some(&[9]),
            Some(&[9]),
            20,
            FINGERPRINT,
            read_before_render,
        )
        .unwrap();
    assert!(!stored, "the stale render must be refused");

    let loaded = db.get_preview_images(entry_id).unwrap();
    assert_eq!(loaded.front, Some(vec![1, 1]), "the old images stay");
    assert_eq!(loaded.top, Some(vec![2, 2]));
    assert_eq!(loaded.generated_at, Some(10));

    // Reading the revision again and rendering afresh is accepted.
    save_current(&db, entry_id, Some(&[3]), Some(&[4]), 30);
    assert_eq!(
        db.get_preview_images(entry_id).unwrap().front,
        Some(vec![3])
    );

    drop(db);
}

/// A refused first write leaves no row behind, so the design still counts as
/// missing its previews.
#[test]
fn a_refused_first_write_creates_no_row() {
    let (db, entry_id) = temp_db_with_one_entry();
    let read_before_render = db.entry_updated_at(entry_id).unwrap();
    bump_revision(&db, entry_id);

    assert!(
        !db.save_preview_images(
            entry_id,
            Some(&[1]),
            None,
            5,
            FINGERPRINT,
            read_before_render
        )
        .unwrap()
    );
    assert_eq!(
        db.get_preview_images(entry_id).unwrap(),
        crate::model::preview::PreviewImages::default()
    );
    assert_eq!(
        db.entry_ids_missing_previews(|_| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id]
    );

    drop(db);
}

/// Only two stored pictures are a whole pair, and a table that cannot be read is an error.
#[test]
fn a_whole_pair_is_known_without_reading_it() {
    let (db, entry_id) = temp_db_with_one_entry();
    assert!(!db.has_both_preview_images(entry_id).unwrap());
    save_current(&db, entry_id, Some(&[1]), None, 1);
    assert!(!db.has_both_preview_images(entry_id).unwrap());
    save_current(&db, entry_id, None, Some(&[2]), 1);
    assert!(!db.has_both_preview_images(entry_id).unwrap());
    save_current(&db, entry_id, Some(&[1]), Some(&[2]), 1);
    assert!(db.has_both_preview_images(entry_id).unwrap());
    assert!(!db.has_both_preview_images(entry_id + 99).unwrap());

    db.conn.execute("DROP TABLE diagram_previews", []).unwrap();
    assert!(db.has_both_preview_images(entry_id).is_err());

    drop(db);
}

/// `None` is the legacy "never stamped" revision: it matches a `NULL`
/// `updated_at` and nothing else.
#[test]
fn a_null_revision_matches_only_an_expected_none() {
    let (db, entry_id) = temp_db_with_one_entry();
    db.conn
        .execute(
            "UPDATE diagram_entries SET updated_at = NULL WHERE id = ?1",
            params![entry_id],
        )
        .unwrap();
    assert_eq!(db.entry_updated_at(entry_id).unwrap(), None);

    assert!(
        !db.save_preview_images(entry_id, Some(&[1]), None, 1, FINGERPRINT, Some(7))
            .unwrap()
    );
    assert!(
        db.save_preview_images(entry_id, Some(&[1]), None, 1, FINGERPRINT, None)
            .unwrap()
    );

    drop(db);
}

#[test]
fn save_preview_images_for_a_deleted_entry_writes_nothing() {
    let (db, entry_id) = temp_db_with_one_entry();
    let revision = db.entry_updated_at(entry_id).unwrap();
    db.delete_diagram_entry(entry_id).unwrap();

    assert!(
        !db.save_preview_images(entry_id, Some(&[1]), None, 1, FINGERPRINT, revision)
            .unwrap()
    );
    assert!(db.entry_updated_at(entry_id).is_err());

    drop(db);
}

/// One call removes the images, the tilt curves, the extents and the hull of a design, and
/// nothing of another design.
#[test]
fn deleting_the_caches_of_one_design_leaves_the_others() {
    use crate::model::{
        solid_extents::{SolidExtents, SolidExtentsSource},
        solid_hull::SolidHull,
    };

    let (db, entry_id) = temp_db_with_one_entry();
    let other = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Other".to_string(),
                url: "local://other.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    let extents = SolidExtents {
        width_caliper: 1.0,
        length_caliper: 2.0,
        width_axis: 1.0,
        length_axis: 2.0,
        height: 0.5,
        volume: 1.0,
    };
    let hull = SolidHull {
        vertices: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };
    for id in [entry_id, other] {
        save_current(&db, id, Some(&[1]), Some(&[2]), 5);
        let revision = db.entry_updated_at(id).unwrap();
        assert!(
            db.save_tilt_curves(
                id,
                &crate::db::sqlite::tilt_curves::flat_tilt_curves(55.0),
                5,
                FINGERPRINT,
                crate::model::tilt_curves::TILT_FIGURE_MODEL,
                revision
            )
            .unwrap()
        );
        db.save_solid_extents_and_hull(
            id,
            Some(extents),
            SolidExtentsSource::DesignFile,
            Some(&hull),
            5,
        )
        .unwrap();
    }
    Database::delete_design_caches(&db.conn, entry_id).unwrap();

    assert_eq!(db.get_preview_images(entry_id).unwrap().generated_at, None);
    assert!(!db.has_tilt_curves(entry_id).unwrap());
    assert!(db.solid_extents_for(&[entry_id]).unwrap().is_empty());
    assert!(db.solid_hulls_for(&[entry_id]).unwrap().is_empty());
    assert_eq!(db.get_preview_images(other).unwrap().generated_at, Some(5));
    assert!(db.has_tilt_curves(other).unwrap());
    assert_eq!(db.solid_extents_for(&[other]).unwrap().len(), 1);
    assert_eq!(db.solid_hulls_for(&[other]).unwrap().len(), 1);
    drop(db);
}

/// Deleting the owning `diagram_entries` row cascades to `diagram_previews`, while a
/// `diagram_details` re-sync leaves it alone (see
/// `Database::migrate_diagram_previews_table`'s doc comment for why it is keyed by
/// `entry_id`).
#[test]
fn preview_row_survives_a_diagram_details_re_sync_but_not_entry_deletion() {
    let (db, entry_id) = temp_db_with_one_entry();
    // A first import: writes diagram_details for the first time.
    db.save_diagram_detail(
        &crate::model::detail::FacetingDiagramDetail::default(),
        entry_id,
    )
    .unwrap();
    save_current(&db, entry_id, Some(&[1, 2, 3]), Some(&[4, 5, 6]), 42);

    // A re-sync deletes and reinserts the diagram_details row under a new id. The
    // preview row is keyed by entry_id, so it must survive that.
    db.save_diagram_detail(
        &crate::model::detail::FacetingDiagramDetail::default(),
        entry_id,
    )
    .unwrap();
    let after_resync = db.get_preview_images(entry_id).unwrap();
    assert_eq!(after_resync.front, Some(vec![1, 2, 3]));

    db.delete_diagram_entry(entry_id).unwrap();
    let after_delete = db.get_preview_images(entry_id).unwrap();
    assert_eq!(
        after_delete,
        crate::model::preview::PreviewImages::default()
    );

    drop(db);
}
