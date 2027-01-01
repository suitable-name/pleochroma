//! `Database::store_import`: what belongs to one import lands in one transaction.

use super::{
    super::*,
    import_identity::{
        asc_text, count_entries, import_into, import_write, in_memory_db, read, store_picture,
    },
};
use crate::local::{self, ImportedExtras, SourceStamp};

/// Stores a picture, tilt curves, extents and a hull of `id`.
fn fill_caches(db: &Database, id: i64) {
    use crate::model::{
        solid_extents::{SolidExtents, SolidExtentsSource},
        solid_hull::SolidHull,
    };
    store_picture(db, id);
    let revision = db.entry_updated_at(id).unwrap();
    assert!(
        db.save_tilt_curves(
            id,
            &crate::db::sqlite::tilt_curves::flat_tilt_curves(55.0),
            5,
            "fp",
            crate::model::tilt_curves::TILT_FIGURE_MODEL,
            revision
        )
        .unwrap()
    );
    db.save_solid_extents_and_hull(
        id,
        Some(SolidExtents {
            width_caliper: 1.0,
            length_caliper: 2.0,
            width_axis: 1.0,
            length_axis: 2.0,
            height: 0.5,
            volume: 1.0,
        }),
        SolidExtentsSource::DesignFile,
        Some(&SolidHull {
            vertices: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        }),
        5,
    )
    .unwrap();
}

/// Refuses every deletion of a preview row.
fn refuse_drop(db: &Database) {
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_drop BEFORE DELETE ON diagram_previews
             BEGIN SELECT RAISE(ABORT, 'drop refused'); END;",
        )
        .unwrap();
}

/// A replaced design loses its four caches together with the write of the row, or neither
/// happens.
#[test]
fn a_store_deletes_the_caches_of_a_replaced_design_in_its_own_transaction() {
    let db = in_memory_db();
    let (_, id) = import_into(&db, "m.asc", &asc_text("Old", "1.72", "96"), |_| {});
    fill_caches(&db, id);
    refuse_drop(&db);
    let epoch = db.solid_extents_epoch();
    let new = local::import_asc("m.asc", &asc_text("New", "1.90", "96"), None).unwrap();
    let extras = ImportedExtras::default();
    let write = import_write(&new, &extras, ImportEffect::NewDesign);

    let error = db
        .store_import(None, &write)
        .expect_err("the refused deletion fails the import");
    assert!(format!("{error:#}").contains("drop refused"), "{error:#}");
    let kept = read(&db, id);
    assert_eq!(kept.title, "Old");
    assert_eq!(kept.refractive_index.as_deref(), Some("1.72"));
    assert_eq!(db.get_preview_images(id).unwrap().generated_at, Some(5));
    assert!(db.has_tilt_curves(id).unwrap());
    assert_eq!(db.solid_extents_for(&[id]).unwrap().len(), 1);
    assert_eq!(db.solid_hulls_for(&[id]).unwrap().len(), 1);

    db.conn.execute_batch("DROP TRIGGER refuse_drop;").unwrap();
    let stored = db.store_import(None, &write).unwrap().expect("no guard");
    assert_eq!(stored.id, id);
    assert_eq!(stored.provenance, None);
    assert_eq!(stored.row, db.family_row(id).unwrap());
    assert_eq!(read(&db, id).title, "New");
    assert_eq!(db.get_preview_images(id).unwrap().generated_at, None);
    assert!(!db.has_tilt_curves(id).unwrap());
    assert!(db.solid_extents_for(&[id]).unwrap().is_empty());
    assert!(db.solid_hulls_for(&[id]).unwrap().is_empty());
    assert!(db.solid_extents_epoch() > epoch);
}

/// Only a replaced design loses its caches.
#[test]
fn the_effect_decides_what_happens_to_the_caches() {
    let extras = ImportedExtras::default();
    for (name, effect, kept) in [
        ("m.asc", ImportEffect::SameDesign, true),
        ("m.asc", ImportEffect::NewDesign, false),
        ("other.asc", ImportEffect::New { stamp: None }, true),
    ] {
        let db = in_memory_db();
        let (_, id) = import_into(&db, "m.asc", &asc_text("Old", "1.72", "96"), |_| {});
        store_picture(&db, id);
        let epoch = db.solid_extents_epoch();
        let new = local::import_asc(name, &asc_text("New", "1.90", "96"), None).unwrap();
        let stored = db
            .store_import(None, &import_write(&new, &extras, effect))
            .unwrap()
            .expect("no guard");
        assert_eq!(stored.provenance, None, "{effect:?}");
        assert_eq!(stored.id == id, name == "m.asc", "{effect:?}");
        assert_eq!(
            db.get_preview_images(id).unwrap().generated_at,
            kept.then_some(5),
            "{effect:?}"
        );
        assert_eq!(db.solid_extents_epoch() == epoch, kept, "{effect:?}");
    }
}

/// The "made from" link is part of the import's transaction, for every verdict of the stamp.
#[test]
fn a_provenance_link_is_stored_with_the_row_or_the_row_is_not_stored() {
    let db = in_memory_db();
    let (_, source) = import_into(&db, "source.asc", &asc_text("source", "1.72", "96"), |_| {});
    let good = db.source_stamp_for_entry(source).unwrap();
    let extras = ImportedExtras::default();
    let store = |name: &str, stamp: &SourceStamp| {
        let new = local::import_asc(name, &asc_text("copy", "1.90", "96"), None).unwrap();
        db.store_import(
            None,
            &import_write(&new, &extras, ImportEffect::New { stamp: Some(stamp) }),
        )
    };
    let cases = [
        (good.clone(), ProvenanceOutcome::Linked, true, true),
        (
            SourceStamp {
                entry_id: source,
                catalogue_id: None,
                design_uuid: None,
            },
            ProvenanceOutcome::LinkedUnverified,
            true,
            false,
        ),
        (
            SourceStamp {
                catalogue_id: Some("another-catalogue".to_owned()),
                ..good.clone()
            },
            ProvenanceOutcome::Refused,
            false,
            false,
        ),
        (
            SourceStamp {
                entry_id: 9_999,
                ..good.clone()
            },
            ProvenanceOutcome::SourceGone,
            false,
            false,
        ),
    ];
    for (number, (stamp, outcome, linked, verified)) in cases.into_iter().enumerate() {
        let stored = store(&format!("copy {number}.asc"), &stamp)
            .unwrap()
            .expect("no guard");
        assert_eq!(stored.provenance, Some(outcome));
        assert_eq!(
            db.get_derived_from_title(stored.id).unwrap(),
            linked.then(|| (source, "source".to_owned())),
            "{outcome:?}"
        );
        assert_eq!(
            db.derived_from_is_verified(stored.id).unwrap(),
            verified,
            "{outcome:?}"
        );
    }

    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_link BEFORE UPDATE OF derived_from_entry_id ON diagram_entries
             BEGIN SELECT RAISE(ABORT, 'link refused'); END;",
        )
        .unwrap();
    let before = count_entries(&db);
    let error = store("copy 4.asc", &good).expect_err("the refused link fails the import");
    assert!(format!("{error:#}").contains("link refused"), "{error:#}");
    assert_eq!(count_entries(&db), before);
}
