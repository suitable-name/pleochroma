//! The `figure_model` column of `diagram_tilt_curves`: how a library of either earlier
//! shape gains it, keeps what it holds, and is left alone when the rebuild fails.

use crate::{
    db::sqlite::{
        Database, TILT_FIGURE_MODEL_TRIGGER_SQL,
        tests::fixtures::{
            TempDbPath, temp_db_path, tilt_figure_models, upsert_tilt_curves_without_figure_model,
        },
    },
    model::{entry::FacetingDiagramEntry, tilt_curves::TILT_FIGURE_MODEL},
};
use rusqlite::{Connection, types::Value};

/// The tilt table as it was before the column, its BLOBs already last.
const ORDERED_WITHOUT_STAMP: &str = "CREATE TABLE diagram_tilt_curves (
    entry_id INTEGER PRIMARY KEY, generated_at INTEGER, params_fingerprint TEXT,
    perf_brilliance_global_min REAL, perf_brilliance_global_max REAL,
    perf_extinction_global_min REAL, perf_extinction_global_max REAL,
    perf_windowing_global_min REAL, perf_windowing_global_max REAL,
    curves BLOB, curve_image BLOB,
    FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE);
INSERT INTO diagram_tilt_curves VALUES
    (1, 10, 'fp-1', 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, X'0506', X'0708'),
    (2, 11, NULL, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, X'090A', NULL);";

/// A table with the BLOBs in front that already holds stamps: the current number, a later one
/// and none. An index and a trigger of another tool sit on it.
const DISORDERED_WITH_STAMPS: &str = "CREATE TABLE diagram_tilt_curves (
    entry_id INTEGER PRIMARY KEY, curves BLOB, curve_image BLOB, generated_at INTEGER,
    params_fingerprint TEXT,
    perf_brilliance_global_min REAL, perf_brilliance_global_max REAL,
    perf_extinction_global_min REAL, perf_extinction_global_max REAL,
    perf_windowing_global_min REAL, perf_windowing_global_max REAL,
    figure_model INTEGER,
    FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE);
INSERT INTO diagram_tilt_curves VALUES
    (1, X'0506', X'0708', 10, 'fp-1', 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 2),
    (2, X'090A', NULL, 11, 'fp-2', 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7),
    (3, X'0B0C', NULL, 12, NULL, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, NULL);
CREATE INDEX idx_tilt_generated ON diagram_tilt_curves (generated_at);
CREATE TRIGGER keep_me AFTER DELETE ON diagram_tilt_curves BEGIN SELECT 1; END;";

/// A library of three designs whose tilt table is replaced by `table_sql`, closed, so the next
/// `Database::new` migrates it. Every other table, index and foreign key is the current one.
fn library_with_tilt_table(label: &str, table_sql: &str) -> TempDbPath {
    let path = temp_db_path(label);
    let db = Database::new(Some(path.to_str().unwrap())).expect("create the library");
    for name in ["one", "two", "three"] {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: name.to_string(),
                url: format!("local://{name}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    }
    drop(db);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE diagram_tilt_curves;")
        .unwrap();
    conn.execute_batch(table_sql).unwrap();
    drop(conn);
    path
}

/// Every column of every tilt row but the stamp, read by name.
fn rows(conn: &Connection) -> Vec<Vec<Value>> {
    let mut statement = conn
        .prepare(
            "SELECT entry_id, generated_at, params_fingerprint,
                    perf_brilliance_global_min, perf_brilliance_global_max,
                    perf_extinction_global_min, perf_extinction_global_max,
                    perf_windowing_global_min, perf_windowing_global_max, curves, curve_image
             FROM diagram_tilt_curves ORDER BY entry_id",
        )
        .unwrap();
    statement
        .query_map([], |row| (0..11).map(|column| row.get(column)).collect())
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// The names of the indexes and triggers on the tilt table, without SQLite's own.
fn tilt_objects(conn: &Connection) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE tbl_name = 'diagram_tilt_curves'
             AND type IN ('index', 'trigger') AND sql IS NOT NULL ORDER BY name",
        )
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// The column stands in front of the BLOBs, the BLOBs are last, the design is still the foreign
/// key's parent, the trigger is the vault's and the file is sound.
fn assert_the_tilt_table_is_current(conn: &Connection) {
    let names = Database::column_names(conn, "diagram_tilt_curves").unwrap();
    let position = |name: &str| names.iter().position(|n| n == name).unwrap();
    assert!(position("figure_model") < position("curves"), "{names:?}");
    assert_eq!(
        names[names.len() - 2..],
        ["curves", "curve_image"],
        "{names:?}"
    );
    let parent: (String, String, String) = conn
        .query_row(
            "SELECT \"table\", \"from\", on_delete
             FROM pragma_foreign_key_list('diagram_tilt_curves')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        parent,
        (
            "diagram_entries".to_string(),
            "entry_id".to_string(),
            "CASCADE".to_string()
        )
    );
    let trigger: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'trigger'
             AND name = 'clear_tilt_figure_model'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(trigger, TILT_FIGURE_MODEL_TRIGGER_SQL);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

/// A library of the shape before the column gains it in front of the BLOBs; every row
/// keeps its curves, image, fingerprint and extremes, and has no stamp. A second open changes
/// nothing, and deleting a design still removes its row. Fails when the rebuild does not run
/// for a table whose BLOBs are already last.
#[test]
fn an_old_tilt_table_gains_its_column_and_keeps_its_rows() {
    let path = library_with_tilt_table("figure_model_ordered", ORDERED_WITHOUT_STAMP);
    let before = rows(&Connection::open(&path).unwrap());
    assert_eq!(before.len(), 2);

    for open in 1..=2 {
        let db = Database::new(Some(path.to_str().unwrap()))
            .unwrap_or_else(|error| panic!("open {open}: {error:#}"));
        assert_eq!(rows(&db.conn), before, "open {open}");
        assert_eq!(tilt_figure_models(&db.conn), [None, None], "open {open}");
        assert_the_tilt_table_is_current(&db.conn);
    }

    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    db.delete_diagram_entry(1).unwrap();
    assert_eq!(rows(&db.conn).len(), 1, "the row goes with its design");
}

/// Stamps that are there are copied as they are when the BLOB order forces the rebuild, an
/// index and a trigger on the table stay, and afterwards an older upsert clears a stamp that
/// the next save restores. Fails when the copy writes `NULL` or infers a number, or when the
/// rebuild drops what hung on the table.
#[test]
fn migrate_and_overwrite_preserves_provenance() {
    let path = library_with_tilt_table("figure_model_stamped", DISORDERED_WITH_STAMPS);
    let before = rows(&Connection::open(&path).unwrap());
    assert_eq!(before.len(), 3);

    for open in 1..=2 {
        let db = Database::new(Some(path.to_str().unwrap()))
            .unwrap_or_else(|error| panic!("open {open}: {error:#}"));
        assert_eq!(rows(&db.conn), before, "open {open}");
        assert_eq!(
            tilt_figure_models(&db.conn),
            [Some(2), Some(7), None],
            "open {open}"
        );
        assert_eq!(
            tilt_objects(&db.conn),
            ["clear_tilt_figure_model", "idx_tilt_generated", "keep_me"],
            "open {open}"
        );
        assert_the_tilt_table_is_current(&db.conn);
    }

    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    let revision = db.entry_updated_at(1).unwrap();
    upsert_tilt_curves_without_figure_model(&db.conn, 1, &[5, 6], "fp-1", revision);
    assert_eq!(tilt_figure_models(&db.conn), [None, Some(7), None]);
    let curves = crate::db::sqlite::tilt_curves::flat_tilt_curves(10.0);
    assert!(
        db.save_tilt_curves(1, &curves, 1, "fp-1", TILT_FIGURE_MODEL, revision)
            .unwrap()
    );
    assert_eq!(tilt_figure_models(&db.conn), [Some(2), Some(7), None]);
}

/// A new library has the column and the trigger, a row an older program inserts has no
/// stamp, and a second open adds no second trigger.
#[test]
fn a_fresh_library_has_the_column_and_the_trigger() {
    let path = temp_db_path("figure_model_fresh");
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    assert_the_tilt_table_is_current(&db.conn);
    let id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Fresh".to_string(),
                url: "local://fresh.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    let revision = db.entry_updated_at(id).unwrap();
    upsert_tilt_curves_without_figure_model(&db.conn, id, &[1], "fp", revision);
    assert_eq!(tilt_figure_models(&db.conn), [None]);
    drop(db);

    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    assert_eq!(tilt_objects(&db.conn), ["clear_tilt_figure_model"]);
}

/// A rebuild that fails after it copied the rows and dropped the old table leaves the file
/// as it was, and the next open completes it. A view on the table makes the closing `RENAME`
/// fail: SQLite reads every view again there, while the table the view names does not exist.
/// Fails when the rebuild does not run in one transaction.
#[test]
fn a_failed_rebuild_leaves_the_tilt_table_as_it_was() {
    let path = library_with_tilt_table("figure_model_rollback", ORDERED_WITHOUT_STAMP);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE VIEW tilt_entries AS SELECT entry_id FROM diagram_tilt_curves;")
        .unwrap();
    let before = rows(&conn);
    let columns = Database::column_names(&conn, "diagram_tilt_curves").unwrap();
    drop(conn);

    assert!(
        Database::new(Some(path.to_str().unwrap())).is_err(),
        "the rename cannot succeed"
    );
    let conn = Connection::open(&path).unwrap();
    assert_eq!(
        Database::column_names(&conn, "diagram_tilt_curves").unwrap(),
        columns
    );
    assert_eq!(rows(&conn), before);
    assert_eq!(tilt_objects(&conn), [] as [String; 0]);
    assert!(!Database::table_exists(&conn, "diagram_tilt_curves__reordered").unwrap());
    conn.execute_batch("DROP VIEW tilt_entries;").unwrap();
    drop(conn);

    let db = Database::new(Some(path.to_str().unwrap())).expect("the next open completes it");
    assert_eq!(rows(&db.conn), before);
    assert_eq!(tilt_figure_models(&db.conn), [None, None]);
    assert_the_tilt_table_is_current(&db.conn);
}
