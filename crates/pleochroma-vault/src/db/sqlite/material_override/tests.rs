//! Tests of the stored override hash of a design's own material.

use super::*;
use crate::{
    db::sqlite::tests::fixtures::temp_db_path,
    local::{
        LOCAL_SOURCE_ID, apply_imported_extras, import_native_design, material_override_hash_of,
        override_design_text,
    },
    model::entry::FacetingDiagramEntry,
};

const YELLOW: [f64; 3] = [0.2, 0.4, 2.8];

/// Imports `text` as `file_name` the whole way an import does (entry, detail with the design file
/// attached, row state), returning the row's id.
fn import(db: &Database, file_name: &str, text: &str) -> i64 {
    let imported = import_native_design(file_name, text.as_bytes()).expect("imports");
    db.save_design_with_extras(
        &imported.entry,
        &imported.detail,
        &imported.extras,
        crate::model::field_set::FieldSet::EMPTY,
        LOCAL_SOURCE_ID,
    )
    .expect("the import is stored")
}

/// An edited body-color override of a design file changes the stored hash
/// when the design is imported again, and a file without one stores `0`, not "unknown".
#[test]
fn a_reimport_with_an_edited_override_changes_the_stored_hash() {
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let id = import(&db, "stone.psdd", &override_design_text(None));
    assert_eq!(db.material_override_hash(id).unwrap(), Some(0));

    let yellow = override_design_text(Some(YELLOW));
    let id_again = import(&db, "stone.psdd", &yellow);
    assert_eq!(id_again, id, "the same design replaces its row");
    let stored = db.material_override_hash(id).unwrap().expect("stated");
    assert_ne!(stored, 0);
    let imported = import_native_design("stone.psdd", yellow.as_bytes()).unwrap();
    assert_eq!(stored, imported.extras.material_override);

    let green = override_design_text(Some([0.2, 2.8, 0.4]));
    import(&db, "stone.psdd", &green);
    assert_ne!(db.material_override_hash(id).unwrap(), Some(stored));
    assert_eq!(
        db.all_material_override_hashes().unwrap().get(&id).copied(),
        db.material_override_hash(id).unwrap()
    );
}

/// `apply_imported_extras` (the path that applies extras to a saved row) writes it too, and a
/// write never moves the entry's revision stamp.
#[test]
fn applying_extras_stores_the_hash_without_moving_the_revision_stamp() {
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let imported =
        import_native_design("a.psdd", override_design_text(Some(YELLOW)).as_bytes()).unwrap();
    let id = db
        .save_design(&imported.entry, &imported.detail, LOCAL_SOURCE_ID)
        .unwrap();
    assert_eq!(db.material_override_hash(id).unwrap(), None);
    let stamp = db.entry_updated_at(id).unwrap();
    apply_imported_extras(&db, id, &imported.extras).unwrap();
    assert_eq!(
        db.material_override_hash(id).unwrap(),
        Some(imported.extras.material_override)
    );
    assert_eq!(db.entry_updated_at(id).unwrap(), stamp);
}

/// An unknown hash (an old row) is settled from the stored design file and stored; a design
/// with no design file settles to `0`, so it is not unknown for ever.
#[test]
fn an_unknown_hash_is_settled_from_the_stored_design_file_once() {
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let text = override_design_text(Some(YELLOW));
    let imported = import_native_design("old.psdd", text.as_bytes()).unwrap();
    let id = db
        .save_design(&imported.entry, &imported.detail, LOCAL_SOURCE_ID)
        .unwrap();
    assert_eq!(db.material_override_hash(id).unwrap(), None);
    assert!(db.all_material_override_hashes().unwrap().is_empty());

    let settled = db.ensure_material_override_hash(id).unwrap();
    assert_eq!(settled, imported.extras.material_override);
    assert_ne!(settled, 0);
    assert_eq!(db.material_override_hash(id).unwrap(), Some(settled));

    let bare = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "bare".to_owned(),
                url: "local://bare.asc".to_owned(),
                design_id: String::new(),
            },
            LOCAL_SOURCE_ID,
        )
        .unwrap();
    assert_eq!(db.ensure_material_override_hash(bare).unwrap(), 0);
    assert_eq!(db.material_override_hash(bare).unwrap(), Some(0));
    assert_eq!(
        material_override_hash_of(&pleochroma_formats::native::design::parse(&text).unwrap()),
        settled
    );
}

/// A library written before the column existed opens, gets the column with every row unknown
/// (never a fabricated `0`), and a second open changes nothing.
#[test]
fn an_old_library_gets_the_column_with_every_row_unknown() {
    let path = temp_db_path("material_override_column");
    let path = path.to_str().unwrap();
    let db = Database::new(Some(path)).expect("create");
    let id = import(&db, "a.psdd", &override_design_text(Some(YELLOW)));
    assert!(db.material_override_hash(id).unwrap().is_some());
    db.conn
        .execute_batch("ALTER TABLE diagram_entries DROP COLUMN material_override_hash;")
        .expect("an old library without the column");
    drop(db);

    for open in 0..2 {
        let db = Database::new(Some(path)).expect("open and migrate");
        assert!(
            Database::column_exists(&db.conn, "diagram_entries", "material_override_hash").unwrap(),
            "after open {open}"
        );
        assert_eq!(db.material_override_hash(id).unwrap(), None, "open {open}");
    }
}
