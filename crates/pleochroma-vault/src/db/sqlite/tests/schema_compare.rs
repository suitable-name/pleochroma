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
/// A migrated library has the schema of a fresh one.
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
    let triggers = |db: &Database| -> Vec<(String, String)> {
        db.conn
            .prepare("SELECT name, sql FROM sqlite_master WHERE type = 'trigger' ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(triggers(&migrated), triggers(&fresh));
    assert_eq!(
        triggers(&fresh),
        [(
            "clear_tilt_figure_model".to_string(),
            crate::db::sqlite::TILT_FIGURE_MODEL_TRIGGER_SQL.to_string()
        )]
    );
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
}

/// The same comparison for the library that an earlier build rebuilt blob-last before concave
/// tiers existed (a file with the concave columns behind the image).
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
}

/// One table as `(name, rows)`, every value printed, rows in rowid order.
type TableDump = (String, Vec<Vec<String>>);

/// Every stored row in table-name order, including SQLite's `sqlite_sequence`.
///
/// Closing the connection runs `PRAGMA optimize`, which can create or refresh the
/// query planner's statistics. Only those two internal tables are outside the comparison.
fn dump_all_tables(conn: &Connection) -> Vec<TableDump> {
    let names: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table'
             AND name NOT IN ('sqlite_stat1', 'sqlite_stat4') ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    names
        .into_iter()
        .map(|name| {
            let mut stmt = conn
                .prepare(&format!("SELECT * FROM \"{name}\" ORDER BY rowid"))
                .unwrap();
            let width = stmt.column_count();
            let rows: Vec<Vec<String>> = stmt
                .query_map([], |row| {
                    (0..width)
                        .map(|i| row.get_ref(i).map(|value| format!("{value:?}")))
                        .collect()
                })
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            (name, rows)
        })
        .collect()
}

/// Planner statistics can change without altering a library. Sequence values and
/// every application table, including similarly named ones, still count.
#[test]
fn the_dump_ignores_only_planner_statistics_and_keeps_sequence_values() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE library_stat1(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT);
         INSERT INTO library_stat1(title) VALUES ('Round');",
    )
    .unwrap();
    let before = dump_all_tables(&conn);
    assert_eq!(before.len(), 2);
    assert_eq!(before[0].0, "library_stat1");
    assert_eq!(before[1].0, "sqlite_sequence");
    conn.execute_batch("ANALYZE").unwrap();
    assert!(row_count(&conn, "sqlite_stat1") > 0);
    assert_eq!(dump_all_tables(&conn), before);
    conn.execute_batch(
        "INSERT INTO library_stat1(title) VALUES ('Oval');
         DELETE FROM library_stat1 WHERE title = 'Oval';",
    )
    .unwrap();
    let after = dump_all_tables(&conn);
    assert_eq!(before[0], after[0]);
    assert_ne!(before[1], after[1]);
}

/// The one row `sql` returns, mapped by `map`.
fn one<T>(
    conn: &Connection,
    sql: &str,
    map: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> T {
    conn.query_row(sql, [], map).unwrap()
}

/// The number of rows of `table`.
fn row_count(conn: &Connection, table: &str) -> i64 {
    one(conn, &format!("SELECT COUNT(*) FROM {table}"), |r| r.get(0))
}

/// The `(facet, angle, index)` rows of `angle_settings` in their order, the retyped columns read
/// by value.
fn angle_rows(conn: &Connection) -> Vec<(String, i64, i64)> {
    conn.prepare(
        "SELECT facet, CAST(CAST(angle AS REAL) AS INTEGER), CAST(index_val AS INTEGER)
         FROM angle_settings ORDER BY order_idx",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// The name and bytes of every attached file.
fn attachments(conn: &Connection) -> Vec<(String, Vec<u8>)> {
    conn.prepare("SELECT name, content FROM attached_files ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// What the migrated blob-columns-last fixture (every table of the old shape holds a row) must
/// still hold.
fn check_the_blob_columns_last_rows(conn: &Connection) {
    for (table, rows) in [
        ("diagram_entries", 1),
        ("diagram_details", 1),
        ("angle_settings", 2),
        ("attached_files", 1),
        ("custom_gem_materials", 1),
        ("diagram_previews", 1),
        ("diagram_tilt_curves", 1),
    ] {
        assert_eq!(row_count(conn, table), rows, "{table}");
    }
    let entry: (String, String) = one(conn, "SELECT title, url FROM diagram_entries", |r| {
        Ok((r.get(0)?, r.get(1)?))
    });
    assert_eq!(entry, ("Solo".to_string(), "url-solo".to_string()));
    let detail: (String, String, String, i64, String) = one(
        conn,
        "SELECT CAST(refractive_index AS TEXT), CAST(lw_ratio AS TEXT), CAST(volume AS TEXT),
                CAST(index_gear AS INTEGER), CAST(facets_count AS TEXT)
         FROM diagram_details",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    );
    let expected = ("1.62", "1.1", "0.3", 96, "55+6");
    assert_eq!(
        (&*detail.0, &*detail.1, &*detail.2, detail.3, &*detail.4),
        expected
    );
    assert_eq!(
        angle_rows(conn),
        [("P1".to_string(), 41, 0), ("P2".to_string(), 41, 24)]
    );
    assert_eq!(
        attachments(conn),
        [("solo.asc".to_string(), vec![1, 2, 3, 4])]
    );
    let material: [String; 7] = one(
        conn,
        "SELECT name, CAST(refractive_index AS TEXT), CAST(dispersion AS TEXT),
                CAST(birefringence AS TEXT), CAST(absorption_r AS TEXT),
                CAST(absorption_g AS TEXT), CAST(absorption_b AS TEXT)
         FROM custom_gem_materials",
        |r| {
            Ok([
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ])
        },
    );
    assert_eq!(
        material,
        [
            "Old Quartz",
            "1.55",
            "0.013",
            "0.009",
            "0.25",
            "0.5",
            "0.75"
        ]
    );
    check_preview_and_tilt_rows(conn);
}

fn check_preview_and_tilt_rows(conn: &Connection) {
    let preview: (String, Vec<u8>, Vec<u8>, i64) = one(
        conn,
        "SELECT preview_material, preview_front, preview_top, preview_generated_at
         FROM diagram_previews",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    );
    assert_eq!(
        preview,
        ("Quartz".to_string(), vec![1, 2], vec![3, 4], 1_700_000_000)
    );
    let curves: (Vec<u8>, Vec<u8>, i64) = one(
        conn,
        "SELECT curves, curve_image, generated_at FROM diagram_tilt_curves",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    );
    assert_eq!(curves, (vec![5, 6], vec![7, 8], 1_700_000_001));
    let figure_model: Option<i64> =
        one(conn, "SELECT figure_model FROM diagram_tilt_curves", |r| {
            r.get(0)
        });
    assert_eq!(figure_model, None, "a row without a stamp gets none");
    let global: [f64; 6] = one(
        conn,
        "SELECT perf_brilliance_global_min, perf_brilliance_global_max,
                perf_extinction_global_min, perf_extinction_global_max,
                perf_windowing_global_min, perf_windowing_global_max
         FROM diagram_tilt_curves",
        |r| {
            Ok([
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ])
        },
    );
    assert_eq!(global, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
}

/// What the migrated blob-last-without-concave fixture must still hold.
fn check_the_blob_last_rows(conn: &Connection) {
    for (table, rows) in [
        ("diagram_entries", 1),
        ("diagram_details", 1),
        ("angle_settings", 2),
        ("attached_files", 1),
    ] {
        assert_eq!(row_count(conn, table), rows, "{table}");
    }
    let entry: (String, String) = one(conn, "SELECT title, url FROM diagram_entries", |r| {
        Ok((r.get(0)?, r.get(1)?))
    });
    assert_eq!(entry, ("Solo".to_string(), "url-solo".to_string()));
    let category: i64 = one(
        conn,
        "SELECT CAST(shape_category AS INTEGER) FROM diagram_details",
        |r| r.get(0),
    );
    assert_eq!(category, 3, "shape_category is copied by the rebuild");
    let detail: (String, i64, i64, String, Vec<u8>) = one(
        conn,
        "SELECT CAST(facets_count AS TEXT), facets, girdle_facets, shape, diagram_image_data
         FROM diagram_details",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    );
    assert_eq!(
        detail,
        (
            "55+6".to_string(),
            55,
            6,
            "Round".to_string(),
            vec![0xAA, 0xBB, 0xCC]
        )
    );
    assert_eq!(
        angle_rows(conn),
        [("P1".to_string(), 41, 0), ("P2".to_string(), 41, 24)]
    );
    assert_eq!(
        attachments(conn),
        [("solo.asc".to_string(), vec![10, 11, 12])]
    );
}

/// A migrated library is whole: `integrity_check` says `ok` and `foreign_key_check` reports
/// nothing.
fn assert_the_library_is_sound(conn: &Connection) {
    let integrity: String = one(conn, "PRAGMA integrity_check", |r| r.get(0));
    assert_eq!(integrity, "ok");
    assert_eq!(row_count(conn, "pragma_foreign_key_check"), 0);
}

/// An old library with a row in every table it has keeps every row and value through the
/// migration, is sound afterwards, and a second open preserves all stored rows.
#[test]
fn an_old_library_with_rows_in_every_table_keeps_them_through_the_migration() {
    type Fixture = (super::fixtures::TempDbPath, fn(&Connection));
    let fixtures: [Fixture; 2] = [
        (
            seed_blob_columns_last_fixture("schema_compare_rows_wide"),
            check_the_blob_columns_last_rows,
        ),
        (
            seed_blob_last_without_concave("schema_compare_rows_blob_last"),
            check_the_blob_last_rows,
        ),
    ];
    for (path, check_rows) in fixtures {
        let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
        assert_the_library_is_sound(&db.conn);
        check_rows(&db.conn);
        let first = dump_all_tables(&db.conn);
        drop(db);

        let db = Database::new(Some(path.to_str().unwrap())).expect("a second open");
        assert_the_library_is_sound(&db.conn);
        check_rows(&db.conn);
        assert_eq!(
            dump_all_tables(&db.conn),
            first,
            "a second open must preserve every stored row and sequence"
        );
    }
}
