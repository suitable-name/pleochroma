//! A migrated library has the schema a fresh one has.
//!
//! The columns of the tables the migrations rebuild or extend, in physical order with their
//! types, defaults and `NOT NULL` flags, and the indexes, compared between a fresh database and
//! two old-shape fixtures that `Database::new` migrates.

use super::{
    super::*,
    fixtures::temp_db_path,
    migrations_blob_order::{seed_blob_columns_last_fixture, seed_blob_last_without_concave},
};

/// A column as `(name, type, not null, default, primary key)`.
type ColumnSignature = (String, String, i64, Option<String>, i64);

/// `table`'s columns in physical order.
fn column_signature(conn: &Connection, table: &str) -> Vec<ColumnSignature> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |r| {
        Ok((
            r.get("name")?,
            r.get("type")?,
            r.get("notnull")?,
            r.get("dflt_value")?,
            r.get("pk")?,
        ))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// The index names of `conn`'s database with the table each one is on, without SQLite's own.
fn index_names(conn: &Connection) -> Vec<(String, String)> {
    let mut stmt = conn
        .prepare(
            "SELECT name, tbl_name FROM sqlite_master
             WHERE type = 'index' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// A migrated library must have the schema a fresh one has: same columns in the same physical
/// order (the order is what keeps the BLOBs behind every searched column), types, defaults,
/// `NOT NULL` flags and indexes. One table differs in the order of its columns by design
/// (`diagram_entries`: provenance was added behind the timestamps), so it is compared as a set.
#[test]
fn a_migrated_library_has_the_schema_of_a_fresh_one() {
    let fresh_path = temp_db_path("schema_compare_fresh");
    let fresh = Database::new(Some(fresh_path.to_str().unwrap())).expect("create fresh db");
    let old_path = seed_blob_columns_last_fixture("schema_compare_migrated");
    let migrated = Database::new(Some(old_path.to_str().unwrap())).expect("open + migrate");

    for table in [
        "diagram_details",
        "angle_settings",
        "attached_files",
        "custom_gem_materials",
        "diagram_previews",
        "diagram_tilt_curves",
    ] {
        assert_eq!(
            column_signature(&migrated.conn, table),
            column_signature(&fresh.conn, table),
            "{table}: a migrated library must have the columns of a fresh one, in the same order"
        );
    }
    let sorted = |db: &Database| {
        let mut columns = column_signature(&db.conn, "diagram_entries");
        columns.sort();
        columns
    };
    assert_eq!(sorted(&migrated), sorted(&fresh), "diagram_entries");

    let indexes = index_names(&migrated.conn);
    assert_eq!(indexes, index_names(&fresh.conn));
    for expected in [
        "idx_angle_settings_detail_id",
        "idx_angle_settings_detail_notes",
        "idx_diagram_tag_links_tag_id",
        "idx_attached_files_detail_id",
    ] {
        assert!(
            indexes.iter().any(|(name, _)| name == expected),
            "{expected} must exist: {indexes:?}"
        );
    }

    drop(fresh);
    drop(migrated);
    let _ = std::fs::remove_file(&fresh_path);
    let _ = std::fs::remove_file(&old_path);
}

/// The same comparison for the library that an earlier build rebuilt blob-last before concave
/// tiers existed (the file that used to keep the concave columns behind the image).
#[test]
fn a_library_rebuilt_before_concave_tiers_has_the_schema_of_a_fresh_one() {
    let fresh = Database::new(Some(":memory:")).expect("create fresh db");
    let old_path = seed_blob_last_without_concave("schema_compare_blob_last");
    let migrated = Database::new(Some(old_path.to_str().unwrap())).expect("open + migrate");

    for table in ["diagram_details", "angle_settings", "attached_files"] {
        assert_eq!(
            column_signature(&migrated.conn, table),
            column_signature(&fresh.conn, table),
            "{table}"
        );
    }

    drop(migrated);
    let _ = std::fs::remove_file(&old_path);
}
