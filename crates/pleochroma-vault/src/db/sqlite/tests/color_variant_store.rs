//! The color variant table: creation, round trips, label rename, deletes and the read-only
//! behaviour.

use super::{super::*, fixtures::temp_db_path};
use crate::model::zoning::MaterialColorVariantRow;

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn variant(key: &str, material: &str, label: &str, tag: &str) -> MaterialColorVariantRow {
    MaterialColorVariantRow {
        key: key.to_string(),
        material_name: material.to_string(),
        label: label.to_string(),
        version: 1,
        variant_json: format!("{{\"tag\":\"{tag}\"}}"),
        created_utc: String::new(),
        updated_utc: String::new(),
    }
}

/// An upsert keeps `created_utc` and moves `updated_utc`; both are set to a
/// date far in the past by SQL first, so an upsert that overwrote the creation time or left the
/// update time alone fails even within one second. The texts come from the one database-clock
/// expression, `YYYY-MM-DDTHH:MM:SSZ`.
#[test]
fn a_variant_can_be_created_read_updated_and_deleted() {
    const LONG_AGO: &str = "2000-01-01T00:00:00Z";
    let db = in_memory_db();
    assert_eq!(db.load_color_variant("user.a").unwrap(), None);
    assert_eq!(
        db.load_color_variants_of_material("Sapphire").unwrap(),
        [] as [MaterialColorVariantRow; 0]
    );

    db.save_color_variant(&variant("user.a", "Sapphire", "Teal", "one"))
        .unwrap();
    let stored = db.load_color_variant("user.a").unwrap().unwrap();
    assert_eq!(stored.key, "user.a");
    assert_eq!(stored.material_name, "Sapphire");
    assert_eq!(stored.label, "Teal");
    assert_eq!(stored.version, 1);
    assert_eq!(stored.variant_json, "{\"tag\":\"one\"}");
    assert_eq!(stored.created_utc.len(), "2026-10-27T12:00:00Z".len());
    assert!(stored.created_utc.ends_with('Z'));
    assert_eq!(stored.created_utc, stored.updated_utc);

    // Updating keeps one row, keeps the creation time, moves the update time and replaces the
    // content. Both times are set far in the past first, so a save that overwrote the creation
    // time or left the update time alone cannot pass within the same second.
    db.conn
        .execute(
            "UPDATE material_color_variants SET created_utc = ?1, updated_utc = ?1
             WHERE key = 'user.a'",
            params![LONG_AGO],
        )
        .unwrap();
    db.save_color_variant(&variant("user.a", "sapphire", "Deep Teal", "two"))
        .unwrap();
    let all = db.load_color_variants_of_material("SAPPHIRE").unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].label, "Deep Teal");
    assert_eq!(all[0].variant_json, "{\"tag\":\"two\"}");
    assert_eq!(all[0].created_utc, LONG_AGO, "the creation time is kept");
    assert_ne!(all[0].updated_utc, LONG_AGO, "the update time moves");

    assert_eq!(db.delete_color_variant("user.a").unwrap(), 1);
    assert_eq!(db.delete_color_variant("user.a").unwrap(), 0);
    assert_eq!(db.load_color_variant("user.a").unwrap(), None);
}

/// A stored format version outside the `u32` range is an error naming the variant, not a
/// silently shortened list.
#[test]
fn a_version_out_of_range_is_an_error() {
    let db = in_memory_db();
    db.save_color_variant(&variant("user.a", "Sapphire", "Teal", "one"))
        .unwrap();
    db.conn
        .execute("UPDATE material_color_variants SET version = -1", [])
        .unwrap();
    assert!(db.load_color_variant("user.a").is_err());
    assert!(db.load_color_variants_of_material("Sapphire").is_err());
}

#[test]
fn the_listing_is_per_material_and_sorted_by_label() {
    let db = in_memory_db();
    db.save_color_variant(&variant("user.1", "Sapphire", "violet", "a"))
        .unwrap();
    db.save_color_variant(&variant("user.2", "Sapphire", "Azure", "b"))
        .unwrap();
    db.save_color_variant(&variant("user.3", "Ruby", "Pigeon", "c"))
        .unwrap();
    let labels: Vec<String> = db
        .load_color_variants_of_material("sapphire")
        .unwrap()
        .into_iter()
        .map(|row| row.label)
        .collect();
    assert_eq!(labels, ["Azure", "violet"]);
    assert_eq!(db.load_color_variants_of_material("Ruby").unwrap().len(), 1);
}

#[test]
fn the_label_can_be_renamed_by_key() {
    let db = in_memory_db();
    db.save_color_variant(&variant("user.a", "Sapphire", "Teal", "one"))
        .unwrap();
    assert_eq!(
        db.rename_color_variant_label("user.a", "Lagoon").unwrap(),
        1
    );
    assert_eq!(db.rename_color_variant_label("user.zz", "Nope").unwrap(), 0);
    let stored = db.load_color_variant("user.a").unwrap().unwrap();
    assert_eq!(stored.label, "Lagoon");
    assert_eq!(stored.variant_json, "{\"tag\":\"one\"}");
}

#[test]
fn deleting_a_material_removes_its_variants_only() {
    let db = in_memory_db();
    db.save_color_variant(&variant("user.1", "Gone", "A", "a"))
        .unwrap();
    db.save_color_variant(&variant("user.2", "gone", "B", "b"))
        .unwrap();
    db.save_color_variant(&variant("user.3", "Kept", "C", "c"))
        .unwrap();
    assert_eq!(db.delete_color_variants_of_material("GONE").unwrap(), 2);
    assert_eq!(db.delete_color_variants_of_material("GONE").unwrap(), 0);
    assert!(db.load_color_variant("user.3").unwrap().is_some());
}

#[test]
fn a_newer_version_is_stored_and_read_back_unchanged() {
    let db = in_memory_db();
    let mut row = variant("user.a", "Sapphire", "Teal", "one");
    row.version = 7;
    db.save_color_variant(&row).unwrap();
    assert_eq!(db.load_color_variant("user.a").unwrap().unwrap().version, 7);
}

/// The row functions run on whatever connection or transaction they are given.
#[test]
fn the_row_functions_work_on_a_foreign_connection_and_in_a_transaction() {
    let path = temp_db_path("color_variant_rows");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create");
    db.save_color_variant(&variant("user.a", "Sapphire", "Teal", "one"))
        .unwrap();
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let label = |db: &Database| db.load_color_variant("user.a").unwrap().unwrap().label;

    let tx = conn.transaction().unwrap();
    assert_eq!(
        ColorVariantRows::new(&tx)
            .rename("user.a", "Lagoon")
            .unwrap(),
        1
    );
    tx.rollback().unwrap();
    assert_eq!(label(&db), "Teal");

    let tx = conn.transaction().unwrap();
    assert_eq!(
        ColorVariantRows::new(&tx)
            .rename("user.a", "Lagoon")
            .unwrap(),
        1
    );
    tx.commit().unwrap();
    assert_eq!(label(&db), "Lagoon");
}

#[test]
fn each_row_function_answers_for_a_stored_and_a_missing_row() {
    let db = in_memory_db();
    let rows = db.color_variants();
    assert_eq!(rows.load("user.a").unwrap(), None);
    rows.save(&variant("user.a", "Sapphire", "Teal", "one"))
        .unwrap();
    assert!(rows.load("user.a").unwrap().is_some());
    assert_eq!(rows.of_material("SAPPHIRE").unwrap().len(), 1);
    assert_eq!(rows.of_material("Ruby").unwrap().len(), 0);
    assert_eq!(rows.rename("user.zz", "X").unwrap(), 0);
    assert_eq!(rows.delete("user.a").unwrap(), 1);
    assert_eq!(rows.delete("user.a").unwrap(), 0);
    for key in ["user.1", "user.2"] {
        rows.save(&variant(key, "Sapphire", key, "two")).unwrap();
    }
    assert_eq!(rows.delete_of_material("sapphire").unwrap(), 2);
    assert_eq!(rows.delete_of_material("sapphire").unwrap(), 0);

    let mut copy = variant("user.copy", "Sapphire", "Copy", "three");
    copy.created_utc = "2000-01-01T00:00:00Z".to_owned();
    copy.updated_utc = "2001-01-01T00:00:00Z".to_owned();
    rows.insert_as_is(&copy).unwrap();
    let mut second = copy.clone();
    second.label = "Other".to_owned();
    assert!(rows.insert_as_is(&second).is_err());
    assert_eq!(rows.load("user.copy").unwrap(), Some(copy.clone()));

    let path = temp_db_path("color_variant_rows_missing");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        db.conn
            .execute_batch("DROP TABLE material_color_variants;")
            .unwrap();
    }
    let ro = Database::open_read_only(path_text).expect("open read-only");
    let rows = ro.color_variants();
    assert_eq!(rows.load("user.a").unwrap(), None);
    assert_eq!(rows.of_material("Sapphire").unwrap().len(), 0);
    assert_eq!(rows.rename("user.a", "X").unwrap(), 0);
    assert_eq!(rows.delete("user.a").unwrap(), 0);
    assert_eq!(rows.delete_of_material("Sapphire").unwrap(), 0);
    assert!(rows.save(&copy).is_err());
    assert!(rows.insert_as_is(&copy).is_err());
}

/// A damaged row is counted; every other error is passed on.
#[test]
fn one_damaged_row_leaves_the_others_listed() {
    let db = in_memory_db();
    for (key, label) in [("user.1", "A"), ("user.2", "B"), ("user.3", "C")] {
        db.save_color_variant(&variant(key, "Sapphire", label, "x"))
            .unwrap();
    }
    db.conn
        .execute(
            "UPDATE material_color_variants SET version = -1 WHERE key = 'user.2'",
            [],
        )
        .unwrap();
    let found = db.color_variants().listing("sapphire").unwrap();
    let keys: Vec<&str> = found.rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["user.1", "user.3"]);
    assert_eq!(found.damaged, 1);
    assert!(db.color_variants().of_material("Sapphire").is_err());
    assert_eq!(
        db.color_variants().listing("Ruby").unwrap(),
        ColorVariantListing::default()
    );
    db.conn
        .execute_batch("ALTER TABLE material_color_variants RENAME COLUMN label TO name")
        .unwrap();
    assert!(db.color_variants().listing("Sapphire").is_err());

    let path = temp_db_path("color_variant_listing_missing");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        db.conn
            .execute_batch("DROP TABLE material_color_variants;")
            .unwrap();
    }
    let ro = Database::open_read_only(path_text).expect("open read-only");
    assert_eq!(
        ro.color_variants().listing("Sapphire").unwrap(),
        ColorVariantListing::default()
    );
}

#[test]
fn a_read_only_connection_reads_nothing_and_refuses_writes() {
    let path = temp_db_path("color_variant_read_only");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        db.save_color_variant(&variant("user.ro", "Ro", "A", "a"))
            .unwrap();
        db.conn
            .execute_batch("DROP TABLE material_color_variants;")
            .unwrap();
    }
    let ro = Database::open_read_only(path_text).expect("open read-only");
    assert_eq!(ro.load_color_variant("user.ro").unwrap(), None);
    assert_eq!(
        ro.load_color_variants_of_material("Ro").unwrap(),
        [] as [MaterialColorVariantRow; 0]
    );
    assert_eq!(ro.delete_color_variant("user.ro").unwrap(), 0);
    assert_eq!(ro.delete_color_variants_of_material("Ro").unwrap(), 0);
    assert_eq!(ro.rename_color_variant_label("user.ro", "B").unwrap(), 0);
    assert!(
        ro.save_color_variant(&variant("user.no", "No", "A", "a"))
            .is_err()
    );
    drop(ro);
}
