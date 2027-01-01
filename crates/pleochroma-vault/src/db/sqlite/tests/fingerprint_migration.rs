//! Tests of the `params_fingerprint` column migration of `diagram_previews` and
//! `diagram_tilt_curves`: the column appears ahead of the BLOBs, every row survives, a second
//! open changes nothing, and a cache row without a design never stops the rebuild.

use super::{
    super::*,
    fixtures::{seed_pre_migration_db, temp_db_path},
};

/// A database file written by hand in the shape it had before `params_fingerprint` existed: the
/// oldest catalogue tables ([`seed_pre_migration_db`]) with one design (entry 1), and
/// `diagram_previews`/`diagram_tilt_curves` with their BLOBs already last, holding one row each
/// for entry 1. Closed, so the next `Database::new` runs the migration.
///
/// The design states a refractive index: without one the open drops the cached results of
/// an index pick as stand-ins, which is another step than the one tested here.
fn seed_pre_fingerprint_db(label: &str) -> super::fixtures::TempDbPath {
    let path = temp_db_path(&format!("fingerprint_{label}"));
    seed_pre_migration_db(
        &path,
        &[(
            "Legacy",
            "local://legacy.asc",
            Some("1.54"),
            None,
            None,
            None,
            None,
        )],
    );
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE diagram_previews (
                 entry_id INTEGER PRIMARY KEY,
                 preview_material TEXT,
                 preview_generated_at INTEGER,
                 preview_front BLOB,
                 preview_top BLOB,
                 FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
             );
             INSERT INTO diagram_previews
                 (entry_id, preview_material, preview_generated_at, preview_front, preview_top)
             VALUES (1, 'Quartz', 1700000000, X'0102', X'0304');
             CREATE TABLE diagram_tilt_curves (
                 entry_id INTEGER PRIMARY KEY,
                 generated_at INTEGER,
                 perf_brilliance_global_min REAL,
                 perf_brilliance_global_max REAL,
                 perf_extinction_global_min REAL,
                 perf_extinction_global_max REAL,
                 perf_windowing_global_min REAL,
                 perf_windowing_global_max REAL,
                 curves BLOB,
                 curve_image BLOB,
                 FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
             );
             INSERT INTO diagram_tilt_curves
                 (entry_id, generated_at, perf_brilliance_global_min,
                  perf_brilliance_global_max, perf_extinction_global_min,
                  perf_extinction_global_max, perf_windowing_global_min,
                  perf_windowing_global_max, curves, curve_image)
             VALUES (1, 1700000001, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, X'0506', X'0708');",
    )
    .unwrap();
    drop(conn);
    path
}

/// `table.column`'s 0-based physical position.
fn position(db: &Database, table: &str, column: &str) -> usize {
    Database::column_names(&db.conn, table)
        .unwrap()
        .iter()
        .position(|name| name == column)
        .unwrap_or_else(|| panic!("{table}.{column} must exist"))
}

#[test]
fn a_pre_fingerprint_database_gains_the_column_ahead_of_the_blobs_and_keeps_every_row() {
    let path = seed_pre_fingerprint_db("gains_column");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    assert!(
        position(&db, "diagram_previews", "params_fingerprint")
            < position(&db, "diagram_previews", "preview_front")
    );
    assert!(
        position(&db, "diagram_tilt_curves", "params_fingerprint")
            < position(&db, "diagram_tilt_curves", "curves")
    );

    // Every byte of the old rows survived, with no fingerprint.
    let preview = db.get_preview_images(1).unwrap();
    assert_eq!(preview.front, Some(vec![1, 2]));
    assert_eq!(preview.top, Some(vec![3, 4]));
    assert_eq!(preview.material.as_deref(), Some("Quartz"));
    assert_eq!(preview.generated_at, Some(1_700_000_000));
    let (curves, image, global_min): (Vec<u8>, Vec<u8>, f64) = db
        .conn
        .query_row(
            "SELECT curves, curve_image, perf_brilliance_global_min
             FROM diagram_tilt_curves WHERE entry_id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(curves, vec![5, 6]);
    assert_eq!(image, vec![7, 8]);
    assert!((global_min - 1.0).abs() < 1e-12);
    for table in ["diagram_previews", "diagram_tilt_curves"] {
        let fingerprint: Option<String> = db
            .conn
            .query_row(
                &format!("SELECT params_fingerprint FROM {table} WHERE entry_id = 1"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fingerprint, None, "{table}");
    }

    // A row with no fingerprint is outdated, so it is listed for regeneration.
    assert_eq!(
        db.entry_ids_missing_previews(|_| "current".to_string())
            .unwrap(),
        vec![1]
    );
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| "current".to_string())
            .unwrap(),
        vec![1]
    );

    drop(db);
}

#[test]
fn adding_the_fingerprint_column_is_idempotent() {
    let path = seed_pre_fingerprint_db("idempotent");
    drop(Database::new(Some(path.to_str().unwrap())).expect("first open migrates"));
    let db = Database::new(Some(path.to_str().unwrap())).expect("second open is a no-op");

    for table in ["diagram_previews", "diagram_tilt_curves"] {
        assert!(
            Database::column_exists(&db.conn, table, "params_fingerprint").unwrap(),
            "{table}"
        );
    }
    assert_eq!(db.get_preview_images(1).unwrap().front, Some(vec![1, 2]));

    drop(db);
}

#[test]
fn a_fresh_database_has_the_column_before_the_blobs() {
    let path = temp_db_path("fingerprint_fresh");
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();

    assert!(
        position(&db, "diagram_previews", "params_fingerprint")
            < position(&db, "diagram_previews", "preview_front")
    );
    assert!(
        position(&db, "diagram_tilt_curves", "params_fingerprint")
            < position(&db, "diagram_tilt_curves", "curves")
    );

    drop(db);
}

/// A cache row whose design is gone can only come from a tool that ran with foreign keys off.
/// The rebuild copies rows with foreign keys on, so an orphan would fail the copy and with it
/// `Database::new`, on every start. Now the orphan is left behind and every real row is kept.
#[test]
fn an_orphan_cache_row_does_not_stop_the_fingerprint_rebuild() {
    let path = seed_pre_fingerprint_db("orphan_rows");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO diagram_previews
                 (entry_id, preview_material, preview_generated_at, preview_front, preview_top)
             VALUES (99, 'Orphan', 1, X'09', X'0A');
             INSERT INTO diagram_tilt_curves
                 (entry_id, generated_at, perf_brilliance_global_min,
                  perf_brilliance_global_max, perf_extinction_global_min,
                  perf_extinction_global_max, perf_windowing_global_min,
                  perf_windowing_global_max, curves, curve_image)
             VALUES (99, 2, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, X'0B', X'0C');",
        )
        .unwrap();
    }

    let db = Database::new(Some(path.to_str().unwrap()))
        .expect("an orphan cache row must not fail the migration");

    assert_eq!(db.get_preview_images(1).unwrap().front, Some(vec![1, 2]));
    assert!(db.has_tilt_curves(1).unwrap());
    for table in ["diagram_previews", "diagram_tilt_curves"] {
        let rows: Vec<i64> = {
            let mut stmt = db
                .conn
                .prepare(&format!("SELECT entry_id FROM {table} ORDER BY entry_id"))
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(
            rows,
            vec![1],
            "{table}: only the row of a real design stays"
        );
    }

    drop(db);
}
