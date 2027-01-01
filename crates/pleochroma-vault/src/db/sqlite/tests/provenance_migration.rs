//! Tests of the material provenance migration.
//!
//! The migration is `Database::migrate_preview_material_provenance`, over
//! `diagram_previews.preview_girdle_mm` and `preview_material_source`: the
//! columns appear ahead of the PNG blobs, every cached row survives, the cached results of
//! designs that carry a native design file are marked outdated in both cache tables, and
//! none of that repeats on a later open.

use super::{
    super::*,
    fixtures::{seed_pre_migration_db, temp_db_path},
};
use crate::model::preview::{PreviewMaterialSource, PreviewMaterialState};

/// A database file in the shape before the provenance columns existed, written by hand: the
/// oldest catalogue tables ([`seed_pre_migration_db`]) with three designs (entry ids 1 to 3)
/// -- one with a self-contained `.psdd` file, one with a `.psdd` file under an upper-case
/// name, one with an `.asc` and a PDF only -- and the two cache tables as they were then
/// (`diagram_previews` without the material size and source, `diagram_tilt_curves` with its
/// fingerprint), each holding a row per design stored under the fingerprint `fp`. Closed, so
/// the next `Database::new` runs every migration, this one included.
///
/// The designs state a refractive index: without one the open drops the cached results of
/// an index pick as stand-ins, which is another step than the one tested here.
fn seed_pre_provenance_db(label: &str) -> super::fixtures::TempDbPath {
    let path = temp_db_path(label);
    seed_pre_migration_db(
        &path,
        &[
            ("native", "local://native.asc", Some("1.54"), None, None, None, None),
            ("psdd", "local://psdd.asc", Some("1.54"), None, None, None, None),
            ("plain", "local://plain.asc", Some("1.54"), None, None, None, None),
        ],
    );
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO attached_files (detail_id, name, url, content)
         VALUES (1, 'a.asc', '', X'01'), (1, 'a.psdd', '', X'01'),
                (2, 'b.asc', '', X'01'), (2, 'B.PSDD', '', X'01'),
                (3, 'c.asc', '', X'01'), (3, 'c.pdf', '', X'01');
         CREATE TABLE diagram_previews (
             entry_id INTEGER PRIMARY KEY,
             preview_material TEXT,
             preview_generated_at INTEGER,
             params_fingerprint TEXT,
             preview_front BLOB,
             preview_top BLOB,
             FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
         );
         INSERT INTO diagram_previews
             (entry_id, preview_material, preview_generated_at, params_fingerprint,
              preview_front, preview_top)
         VALUES (1, 'Quartz', 10, 'fp', X'01', X'02'),
                (2, 'Quartz', 10, 'fp', X'01', X'02'),
                (3, 'Quartz', 10, 'fp', X'01', X'02');
         CREATE TABLE diagram_tilt_curves (
             entry_id INTEGER PRIMARY KEY,
             generated_at INTEGER,
             params_fingerprint TEXT,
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
         INSERT INTO diagram_tilt_curves (entry_id, generated_at, params_fingerprint)
         VALUES (1, 10, 'fp'), (2, 10, 'fp'), (3, 10, 'fp');",
    )
    .unwrap();
    // A stored sweep is believed only with a curves record of the right length.
    conn.execute_batch(&format!(
        "UPDATE diagram_tilt_curves SET curves = zeroblob({});",
        crate::model::tilt_curves::TILT_CURVE_BLOB_BYTES
    ))
    .unwrap();
    drop(conn);
    path
}

/// `table`'s column names in physical order.
fn column_names(db: &Database, table: &str) -> Vec<String> {
    let mut stmt = db
        .conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap()
}

/// `table`'s stored fingerprints in entry-id order.
fn fingerprints(db: &Database, table: &str) -> Vec<Option<String>> {
    let mut stmt = db
        .conn
        .prepare(&format!(
            "SELECT params_fingerprint FROM {table} ORDER BY entry_id"
        ))
        .unwrap();
    stmt.query_map([], |row| row.get::<_, Option<String>>(0))
        .unwrap()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap()
}

/// Asserts both provenance columns exist in `db` and sit ahead of the PNG blobs.
fn assert_columns_before_the_blobs(db: &Database) {
    let names = column_names(db, "diagram_previews");
    let front = names
        .iter()
        .position(|name| name == "preview_front")
        .expect("the front image column exists");
    for column in ["preview_girdle_mm", "preview_material_source"] {
        let position = names
            .iter()
            .position(|name| name == column)
            .unwrap_or_else(|| panic!("{column} must exist: {names:?}"));
        assert!(
            position < front,
            "{column} must precede the blobs: {names:?}"
        );
    }
}

/// The old-shape database is written by hand (not by `Database::new`), and migrating it
/// adds the provenance columns and keeps every row.
#[test]
fn a_database_without_the_provenance_columns_gains_them_and_keeps_every_row() {
    let path = seed_pre_provenance_db("provenance_gains_columns");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    assert_columns_before_the_blobs(&db);
    for entry_id in 1..=3 {
        let images = db.get_preview_images(entry_id).unwrap();
        assert_eq!(images.front, Some(vec![1]), "entry {entry_id}");
        assert_eq!(images.top, Some(vec![2]), "entry {entry_id}");
        assert_eq!(images.generated_at, Some(10), "entry {entry_id}");
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState {
                name: Some("Quartz".to_string()),
                girdle_mm: None,
                source: PreviewMaterialSource::RefractiveIndex,
            },
            "a row from before the columns reads as an unsized refractive-index pick"
        );
    }

    drop(db);
}

/// Older fingerprints ignored the material and size, which only a native design file can
/// name. So the migration clears the fingerprint of designs that carry one, in both cache
/// tables, and those are listed as outdated. The others keep theirs.
#[test]
fn designs_with_a_design_file_are_marked_outdated_once_and_the_others_are_not() {
    let path = seed_pre_provenance_db("provenance_marks_design_files");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    for table in ["diagram_previews", "diagram_tilt_curves"] {
        assert_eq!(
            fingerprints(&db, table),
            vec![None, None, Some("fp".to_string())],
            "{table}: the two .psdd designs lose it, the plain .asc keeps it"
        );
    }
    assert_eq!(
        db.entry_ids_missing_previews(|_| "fp".to_string()).unwrap(),
        vec![1, 2]
    );
    // The migration leaves every row without a figure model, which lists it whatever its
    // fingerprint; with the model set, the fingerprints alone decide.
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| "fp".to_string())
            .unwrap(),
        vec![1, 2, 3]
    );
    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET figure_model = ?1",
            [crate::model::tilt_curves::TILT_FIGURE_MODEL],
        )
        .unwrap();
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| "fp".to_string())
            .unwrap(),
        vec![1, 2]
    );

    // A render made after the migration is current, and a later open leaves it alone.
    db.conn
        .execute_batch(
            "UPDATE diagram_previews SET params_fingerprint = 'fresh' WHERE entry_id = 1;
             UPDATE diagram_tilt_curves SET params_fingerprint = 'fresh' WHERE entry_id = 1;",
        )
        .unwrap();
    drop(db);
    let db = Database::new(Some(path.to_str().unwrap())).expect("the second open is a no-op");
    for table in ["diagram_previews", "diagram_tilt_curves"] {
        assert_eq!(
            fingerprints(&db, table),
            vec![Some("fresh".to_string()), None, Some("fp".to_string())],
            "{table}: the migration does not run again"
        );
    }
    assert_columns_before_the_blobs(&db);

    drop(db);
}

#[test]
fn a_fresh_database_has_the_provenance_columns_before_the_blobs() {
    let db = Database::new(Some(":memory:")).expect("an in-memory database opens");
    assert_columns_before_the_blobs(&db);
}
