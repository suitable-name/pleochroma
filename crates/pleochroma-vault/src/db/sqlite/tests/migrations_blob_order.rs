//! Tests of the blob-columns-last rebuild migrations.
//!
//! The migrations cover `diagram_details`, `diagram_previews` and `diagram_tilt_curves`: column
//! order after the rebuild, byte-for-byte row
//! preservation, child rows, the AUTOINCREMENT sequence and idempotence -- proven
//! against a fixture seeded in the pre-rebuild column order.
//!
//! Which function does the work differs by table. `diagram_details` is rebuilt by
//! `migrate_blob_columns_last` itself. A blob-first `diagram_previews` or `diagram_tilt_curves`
//! lacks `params_fingerprint`, and the migration that adds it rebuilds the table in its final
//! order, so only a tilt table that already has its blobs last and then gets the column behind
//! them (the wide fixture below) reaches `migrate_blob_columns_last`'s own tilt rebuild.

use super::{
    super::*,
    fixtures::{seed_pre_migration_db, temp_db_path},
};

/// Builds a database file in the old blob-first column order: `diagram_details` (via the
/// [`seed_pre_migration_db`] fixture, plus one `angle_settings` pair and one
/// `attached_files` row), and `diagram_previews`/`diagram_tilt_curves` seeded directly.
/// `create_tables_if_not_exist` uses `CREATE TABLE IF NOT EXISTS`, so a table present
/// before `Database::new` stays as seeded until `Database::migrate_blob_columns_last`
/// rebuilds it. One design, with `entry_id` `1` in all three tables. Each
/// `migrate_blob_columns_last_*` test asserts one aspect of the rebuild.
pub(super) fn seed_blob_columns_last_fixture(label: &str) -> super::fixtures::TempDbPath {
    let path = temp_db_path(label);
    seed_pre_migration_db(
        &path,
        &[(
            "Solo",
            "url-solo",
            Some("1.62"),
            Some("1.1"),
            Some("0.3"),
            Some("96"),
            Some("55+6"),
        )],
    );

    let conn = Connection::open(&path).unwrap();
    let detail_id: i64 = conn
        .query_row("SELECT id FROM diagram_details", [], |r| r.get(0))
        .unwrap();
    conn.execute(
        "INSERT INTO angle_settings (detail_id, order_idx, facet, angle, index_val, notes)
         VALUES (?1, 0, 'P1', '41', '0', ''), (?1, 1, 'P2', '41', '24', '')",
        params![detail_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO attached_files (detail_id, name, url, content)
         VALUES (?1, 'solo.asc', '', X'01020304')",
        params![detail_id],
    )
    .unwrap();

    conn.execute_batch(
        "CREATE TABLE diagram_previews (
            entry_id INTEGER PRIMARY KEY,
            preview_front BLOB,
            preview_top BLOB,
            preview_material TEXT,
            preview_generated_at INTEGER,
            FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
        );
        CREATE TABLE diagram_tilt_curves (
            entry_id INTEGER PRIMARY KEY,
            curves BLOB,
            curve_image BLOB,
            generated_at INTEGER,
            perf_brilliance_global_min REAL,
            perf_brilliance_global_max REAL,
            perf_extinction_global_min REAL,
            perf_extinction_global_max REAL,
            perf_windowing_global_min REAL,
            perf_windowing_global_max REAL,
            FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
        );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO diagram_previews (entry_id, preview_front, preview_top, preview_material, preview_generated_at)
         VALUES (1, X'0102', X'0304', 'Quartz', 1700000000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO diagram_tilt_curves (entry_id, curves, curve_image, generated_at,
            perf_brilliance_global_min, perf_brilliance_global_max,
            perf_extinction_global_min, perf_extinction_global_max,
            perf_windowing_global_min, perf_windowing_global_max)
         VALUES (1, X'0506', X'0708', 1700000001, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO custom_gem_materials
            (name, refractive_index, dispersion, birefringence,
             absorption_r, absorption_g, absorption_b)
         VALUES ('Old Quartz', 1.55, 0.013, 0.009, 0.25, 0.5, 0.75)",
        [],
    )
    .unwrap();
    drop(conn);
    path
}

/// The physical column order of `table` in `db`, via `PRAGMA table_info`.
fn column_order(db: &Database, table: &str) -> Vec<String> {
    let mut stmt = db
        .conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>("name"))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// `diagram_image_data` must end up as `diagram_details`' LAST column.
#[test]
fn migrate_blob_columns_last_moves_diagram_image_data_last() {
    let path = seed_blob_columns_last_fixture("blob_last_details_order");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    let names = column_order(&db, "diagram_details");
    assert_eq!(names.last().map(String::as_str), Some("diagram_image_data"));
}

/// A blob-first `diagram_previews` ends up with `preview_material`/`preview_generated_at`
/// before the `preview_front`/`preview_top` blobs (the fingerprint rebuild does it).
#[test]
fn a_blob_first_previews_table_is_rebuilt_with_the_material_before_the_blobs() {
    let path = seed_blob_columns_last_fixture("blob_last_previews_order");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    let names = column_order(&db, "diagram_previews");
    let material_pos = names.iter().position(|n| n == "preview_material").unwrap();
    let front_pos = names.iter().position(|n| n == "preview_front").unwrap();
    assert!(material_pos < front_pos);
}

/// A blob-first `diagram_tilt_curves` ends up with `generated_at`/the derived `perf_*`
/// columns before the `curves`/`curve_image` blobs (the fingerprint rebuild does it).
#[test]
fn a_blob_first_tilt_curves_table_is_rebuilt_with_generated_at_before_the_blobs() {
    let path = seed_blob_columns_last_fixture("blob_last_tilt_curves_order");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    let names = column_order(&db, "diagram_tilt_curves");
    let generated_pos = names.iter().position(|n| n == "generated_at").unwrap();
    let curves_pos = names.iter().position(|n| n == "curves").unwrap();
    assert!(generated_pos < curves_pos);
}

/// Every byte of every rebuilt row must survive: the preview images, material and timestamp,
/// the tilt-curve image, and the detail row's own data.
#[test]
fn migrate_blob_columns_last_preserves_every_rebuilt_row_byte_for_byte() {
    let path = seed_blob_columns_last_fixture("blob_last_data_survives");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    let preview = db.get_preview_images(1).unwrap();
    assert_eq!(preview.front, Some(vec![1, 2]));
    assert_eq!(preview.top, Some(vec![3, 4]));
    assert_eq!(preview.material.as_deref(), Some("Quartz"));
    assert_eq!(preview.generated_at, Some(1_700_000_000));
    let sql = "SELECT curve_image FROM diagram_tilt_curves";
    let image: Option<Vec<u8>> = db.conn.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(image, Some(vec![7, 8]));
    assert!(db.has_tilt_curves(1).unwrap());

    let full = db.get_diagram_full(1).unwrap().unwrap();
    assert_eq!(full.title, "Solo");
    let ri: f64 = full
        .refractive_index
        .as_deref()
        .expect("refractive_index must survive the rebuild")
        .parse()
        .unwrap();
    assert!((ri - 1.62).abs() < 1e-9);
}

/// Rebuilding `diagram_details` must never cascade-delete its `angle_settings` and
/// `attached_files` children. A `DROP TABLE diagram_details` with `foreign_keys = ON`
/// would cause exactly that wipe.
#[test]
fn migrate_blob_columns_last_never_loses_child_rows() {
    let path = seed_blob_columns_last_fixture("blob_last_child_rows");
    let (angle_count_before, attached_count_before): (i64, i64) = {
        let conn = Connection::open(&path).unwrap();
        (
            conn.query_row("SELECT COUNT(*) FROM angle_settings", [], |r| r.get(0))
                .unwrap(),
            conn.query_row("SELECT COUNT(*) FROM attached_files", [], |r| r.get(0))
                .unwrap(),
        )
    };
    assert_eq!(
        angle_count_before, 2,
        "fixture must have seeded 2 angle rows"
    );
    assert_eq!(
        attached_count_before, 1,
        "fixture must have seeded 1 attachment row"
    );

    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    let angle_count_after: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM angle_settings", [], |r| r.get(0))
        .unwrap();
    let attached_count_after: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM attached_files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(angle_count_before, angle_count_after);
    assert_eq!(attached_count_before, attached_count_after);
}

/// The rebuilt `diagram_details` must keep its `AUTOINCREMENT` sequence, so new ids are
/// never reused. The fixture advances the sequence to 50 with a deleted row. A rebuild that
/// recomputed the sequence from the surviving rows would restart it at 1.
#[test]
fn migrate_blob_columns_last_preserves_the_autoincrement_sequence() {
    const ADVANCED_SEQUENCE: i64 = 50;
    let path = seed_blob_columns_last_fixture("blob_last_autoincrement");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO diagram_entries (title, url) VALUES ('Scratch', 'url-scratch')",
            [],
        )
        .unwrap();
        let scratch_entry: i64 = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO diagram_details (id, entry_id, page_url) VALUES (?1, ?2, '')",
            params![ADVANCED_SEQUENCE, scratch_entry],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM diagram_details WHERE id = ?1",
            params![ADVANCED_SEQUENCE],
        )
        .unwrap();
        let seeded: i64 = conn
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name = 'diagram_details'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            seeded, ADVANCED_SEQUENCE,
            "fixture must advance the sequence"
        );
    }

    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    let old_max_id: i64 = db
        .conn
        .query_row("SELECT MAX(id) FROM diagram_details", [], |r| r.get(0))
        .unwrap();
    assert_eq!(old_max_id, 1, "only the original detail row survives");
    let sequence_after: i64 = db
        .conn
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name = 'diagram_details'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        sequence_after, ADVANCED_SEQUENCE,
        "the rebuild must carry the AUTOINCREMENT sequence over"
    );

    db.save_diagram_detail(&crate::model::detail::FacetingDiagramDetail::default(), 1)
        .expect("save_diagram_detail must still work after the rebuild");
    let new_detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        new_detail_id,
        ADVANCED_SEQUENCE + 1,
        "the next insert must get the carried-over sequence + 1"
    );
}

/// Opening a database twice must not reorder anything the second time, and must not error.
#[test]
fn migrate_blob_columns_last_is_idempotent_across_a_second_open() {
    let path = seed_blob_columns_last_fixture("blob_last_idempotent");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    drop(db);

    let db2 = Database::new(Some(path.to_str().unwrap())).expect("reopen + re-migrate (no-op)");
    let preview2 = db2.get_preview_images(1).unwrap();
    assert_eq!(preview2.material.as_deref(), Some("Quartz"));
    assert_eq!(
        column_order(&db2, "diagram_details")
            .last()
            .map(String::as_str),
        Some("diagram_image_data")
    );
}

/// Each `ALTER` of the proportions batch autocommits, so an interrupted run can leave only
/// `hw_ratio` behind. The next open must add the rest rather than skip the batch.
#[test]
fn a_partly_applied_proportions_migration_is_completed_on_open() {
    let path = temp_db_path("partial_proportions");
    seed_pre_migration_db(&path, &[("A", "url-a", None, None, None, None, None)]);
    Connection::open(&path)
        .unwrap()
        .execute_batch("ALTER TABLE diagram_details ADD COLUMN hw_ratio REAL;")
        .unwrap();

    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    let columns = column_order(&db, "diagram_details");
    assert!(
        columns.iter().any(|c| c == "mirror_symmetry"),
        "{columns:?}"
    );
    assert_eq!(columns.len(), 29, "{columns:?}");
}

/// The raw tables every hand-built old-shape fixture below shares: the entries table and the two
/// child tables of `diagram_details`, in their oldest shape.
const OLD_ENTRY_AND_CHILD_TABLES: &str = "
    CREATE TABLE diagram_entries (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL,
        url TEXT NOT NULL UNIQUE,
        design_id TEXT
    );
    CREATE TABLE angle_settings (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        order_idx INTEGER NOT NULL,
        detail_id INTEGER NOT NULL,
        facet TEXT NOT NULL,
        angle TEXT NOT NULL,
        index_val TEXT NOT NULL,
        notes TEXT NOT NULL,
        FOREIGN KEY (detail_id) REFERENCES diagram_details (id) ON DELETE CASCADE
    );
    CREATE TABLE attached_files (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        detail_id INTEGER NOT NULL,
        name TEXT NOT NULL,
        url TEXT NOT NULL,
        content BLOB NOT NULL,
        FOREIGN KEY (detail_id) REFERENCES diagram_details (id) ON DELETE CASCADE
    );
";

/// A library that an earlier build already rebuilt with the image BLOB last, before concave
/// tiers existed: `diagram_details` ends with `diagram_image_data` and has no `concave_*`
/// columns, `angle_settings` has no `tool` columns. One design with a three-byte image and two
/// angle rows and one attached file.
pub(super) fn seed_blob_last_without_concave(label: &str) -> super::fixtures::TempDbPath {
    let path = temp_db_path(label);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(OLD_ENTRY_AND_CHILD_TABLES).unwrap();
    conn.execute_batch(
        "CREATE TABLE diagram_details (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            entry_id INTEGER NOT NULL UNIQUE,
            page_url TEXT NOT NULL,
            diagram_image_name TEXT,
            competition_diagram TEXT,
            lw_ratio REAL,
            refractive_index REAL,
            index_gear INTEGER,
            volume REAL,
            facets_count TEXT,
            facets INTEGER,
            girdle_facets INTEGER,
            shape TEXT,
            designer_info TEXT,
            hw_ratio REAL,
            tw_ratio REAL,
            uw_ratio REAL,
            pw_ratio REAL,
            cw_ratio REAL,
            symmetry_order INTEGER,
            mirror_symmetry BOOLEAN,
            designer TEXT,
            source_citation TEXT,
            pdf_file TEXT,
            gem_file TEXT,
            shape_category INTEGER,
            diagram_image_data BLOB,
            FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
        );
        INSERT INTO diagram_entries (title, url) VALUES ('Solo', 'url-solo');
        INSERT INTO diagram_details
            (entry_id, page_url, facets_count, facets, girdle_facets, shape, shape_category,
             diagram_image_data)
        VALUES (1, '', '55+6', 55, 6, 'Round', 3, X'AABBCC');
        INSERT INTO angle_settings (detail_id, order_idx, facet, angle, index_val, notes)
        VALUES (1, 0, 'P1', '41', '0', ''), (1, 1, 'P2', '41', '24', '');
        INSERT INTO attached_files (detail_id, name, url, content)
        VALUES (1, 'solo.asc', '', X'0A0B0C');",
    )
    .unwrap();
    path
}

/// A library already rebuilt blob-last gets the concave columns appended behind the image by
/// `ALTER TABLE`. With those columns behind the image BLOB every list read would walk the
/// image's overflow pages, so the rebuild runs whenever the BLOB is not the last column.
#[test]
fn a_blob_last_table_without_concave_columns_ends_with_the_blob_last() {
    let path = seed_blob_last_without_concave("blob_last_no_concave");
    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    let names = column_order(&db, "diagram_details");
    assert_eq!(names.last().map(String::as_str), Some("diagram_image_data"));
    let tiers = names.iter().position(|n| n == "concave_tiers").unwrap();
    let facets = names.iter().position(|n| n == "concave_facets").unwrap();
    assert!(
        tiers < names.len() - 1 && facets < names.len() - 1,
        "{names:?}"
    );

    let (image, shape, concave): (Vec<u8>, String, (i64, i64)) = db
        .conn
        .query_row(
            "SELECT diagram_image_data, shape, concave_tiers, concave_facets
             FROM diagram_details WHERE entry_id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, (r.get(2)?, r.get(3)?))),
        )
        .unwrap();
    assert_eq!(image, vec![0xAA, 0xBB, 0xCC]);
    assert_eq!(shape, "Round");
    assert_eq!(concave, (0, 0), "no existing design has a concave tier");
    let angles: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM angle_settings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(angles, 2);
    assert!(Database::column_exists(&db.conn, "angle_settings", "tool").unwrap());

    drop(db);
}

/// A tilt-curve table in the older wide shape (36 per-radius columns) that already has its BLOBs
/// last gets `params_fingerprint` appended behind them. The prune then drops the 30 obsolete
/// columns and `migrate_blob_columns_last` must rebuild the table so the fingerprint sits
/// before the BLOBs: this is the one fixture that reaches that function's tilt rebuild.
#[test]
fn a_wide_blob_last_tilt_table_gets_its_fingerprint_before_the_blobs() {
    use std::fmt::Write as _;

    let path = temp_db_path("wide_tilt_blob_last");
    {
        let conn = Connection::open(&path).unwrap();
        let mut radius_columns = String::new();
        for metric in ["brilliance", "extinction", "windowing"] {
            for radius in [15, 30, 45, 90] {
                for statistic in ["min", "max", "mean"] {
                    // Writing to a String cannot fail.
                    let _ = write!(radius_columns, "perf_{metric}_{radius}_{statistic} REAL, ");
                }
            }
        }
        conn.execute_batch(&format!(
            "CREATE TABLE diagram_entries (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 title TEXT NOT NULL,
                 url TEXT NOT NULL UNIQUE,
                 design_id TEXT
             );
             CREATE TABLE diagram_tilt_curves (
                 entry_id INTEGER PRIMARY KEY,
                 generated_at INTEGER,
                 {radius_columns}
                 curves BLOB,
                 curve_image BLOB,
                 FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
             );
             INSERT INTO diagram_entries (title, url) VALUES ('A', 'url-a');
             INSERT INTO diagram_tilt_curves
                 (entry_id, generated_at, perf_brilliance_90_min, perf_brilliance_90_max,
                  curves, curve_image)
             VALUES (1, 1700000001, 12.5, 87.5, X'0506', X'0708');"
        ))
        .unwrap();
    }

    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");

    let names = column_order(&db, "diagram_tilt_curves");
    let position = |name: &str| names.iter().position(|n| n == name).unwrap();
    assert!(
        position("params_fingerprint") < position("curves"),
        "{names:?}"
    );
    assert_eq!(
        names.last().map(String::as_str),
        Some("curve_image"),
        "{names:?}"
    );
    assert_eq!(names.len(), 12, "{names:?}");

    let (min, max, curves, image): (f64, f64, Vec<u8>, Vec<u8>) = db
        .conn
        .query_row(
            "SELECT perf_brilliance_global_min, perf_brilliance_global_max, curves, curve_image
             FROM diagram_tilt_curves WHERE entry_id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert!((min - 12.5).abs() < 1e-9 && (max - 87.5).abs() < 1e-9);
    assert_eq!(curves, vec![5, 6]);
    assert_eq!(image, vec![7, 8]);

    drop(db);
}

/// An orphan child row (a tool with foreign keys off made it) in a table the rebuild does not
/// touch is not the rebuild's to refuse: the closing foreign-key check fails only for a
/// violation the rebuild made. Every real row is kept, and so is the orphan.
#[test]
fn a_foreign_key_violation_that_was_already_there_does_not_stop_the_rebuild() {
    let path = seed_blob_columns_last_fixture("blob_last_orphan_children");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO angle_settings (detail_id, order_idx, facet, angle, index_val, notes)
             VALUES (999, 0, 'P1', '41', '0', '');
             INSERT INTO attached_files (detail_id, name, url, content)
             VALUES (999, 'orphan.asc', '', X'01');",
        )
        .unwrap();
    }

    let db = Database::new(Some(path.to_str().unwrap()))
        .expect("an orphan row must not fail the migration");

    let names = column_order(&db, "diagram_details");
    assert_eq!(names.last().map(String::as_str), Some("diagram_image_data"));
    let counts: (i64, i64) = db
        .conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM angle_settings),
                    (SELECT COUNT(*) FROM attached_files)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        counts,
        (3, 2),
        "the two real angle rows and the file stay, and the orphans"
    );
    let violations: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        violations, 2,
        "the migration leaves the orphans as they were"
    );
    let enforced: i64 = db
        .conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(enforced, 1, "foreign keys are enforced again afterwards");

    drop(db);
}

/// The rebuild refuses to commit when the child row counts differ from those taken before
/// it, because the closing `foreign_key_check` reports orphans and not rows that vanished.
#[test]
fn a_rebuild_that_lost_child_rows_is_refused() {
    assert!(Database::require_same_child_row_counts((2, 1), (2, 1)).is_ok());
    for after in [(0, 1), (2, 0), (3, 1)] {
        let error = Database::require_same_child_row_counts((2, 1), after)
            .expect_err("a changed child count must be refused");
        assert!(
            error.to_string().contains("refusing to commit"),
            "{after:?}: {error}"
        );
    }
}

/// The parent table is never dropped with `foreign_keys` on: the rebuild reads the pragma back
/// before its `DROP` (SQLite ignores the pragma inside a transaction without saying so), and
/// refuses. Nothing is deleted.
#[test]
fn the_details_rebuild_refuses_to_run_with_foreign_keys_on() {
    let path = seed_blob_columns_last_fixture("blob_last_pragma_on");
    {
        let mut conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        let tx = conn.transaction().unwrap();
        let error = Database::rebuild_diagram_details_blob_last(&tx)
            .expect_err("the rebuild must refuse while foreign_keys is on");
        assert!(error.to_string().contains("foreign_keys"), "{error}");
        drop(tx);

        let angles: i64 = conn
            .query_row("SELECT COUNT(*) FROM angle_settings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(angles, 2, "no child row was deleted");
    }
}

/// A column this build does not know (a newer build wrote it) is never dropped by the rebuild:
/// the table is left as it is, and the column keeps its value.
#[test]
fn a_details_table_with_an_unknown_column_is_not_rebuilt() {
    let path = seed_blob_columns_last_fixture("blob_last_unknown_column");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "ALTER TABLE diagram_details ADD COLUMN future_column TEXT;
             UPDATE diagram_details SET future_column = 'kept';",
        )
        .unwrap();

    for open in 1..=2 {
        let db = Database::new(Some(path.to_str().unwrap()))
            .unwrap_or_else(|error| panic!("open {open} must succeed: {error}"));
        let kept: String = db
            .conn
            .query_row("SELECT future_column FROM diagram_details", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(kept, "kept", "open {open}");
        let names = column_order(&db, "diagram_details");
        let position = |name: &str| names.iter().position(|n| n == name).unwrap();
        assert!(
            position("diagram_image_data") < position("shape_category"),
            "the table is left blob-first rather than rebuilt without the column: {names:?}"
        );
    }
}

/// A rebuild that fails half-way leaves the old table, its row and its children in place, and
/// the next open (once the cause is gone) completes it and enforces foreign keys again.
#[test]
fn a_failed_rebuild_rolls_back_and_the_next_open_completes_it() {
    let path = seed_blob_columns_last_fixture("blob_last_rollback");
    // The rebuild's first statement, `DROP TABLE IF EXISTS diagram_details__reordered`, fails
    // on a view of that name.
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE VIEW diagram_details__reordered AS SELECT 1 AS x;")
        .unwrap();

    assert!(
        Database::new(Some(path.to_str().unwrap())).is_err(),
        "the rebuild cannot run while a view has its staging name"
    );
    {
        let conn = Connection::open(&path).unwrap();
        let names = Database::column_names(&conn, "diagram_details").unwrap();
        let position = |name: &str| names.iter().position(|n| n == name).unwrap();
        assert!(
            position("diagram_image_data") < position("shape_category"),
            "the failed rebuild left the old, blob-first table: {names:?}"
        );
        let counts: (i64, i64, i64) = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM diagram_details),
                        (SELECT COUNT(*) FROM angle_settings),
                        (SELECT COUNT(*) FROM attached_files)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(counts, (1, 2, 1));
        conn.execute_batch("DROP VIEW diagram_details__reordered;")
            .unwrap();
    }

    let db = Database::new(Some(path.to_str().unwrap())).expect("the next open completes it");
    let names = column_order(&db, "diagram_details");
    assert_eq!(names.last().map(String::as_str), Some("diagram_image_data"));
    let enforced: i64 = db
        .conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(enforced, 1);
    drop(db);
}

/// A `diagram_details` that an earlier, non-transactional build left half-way through the
/// numeric step (the four columns retyped, `facets`/`girdle_facets` not added yet) is finished
/// by the next open: a check of the first retyped column alone would skip it, and the next rebuild
/// would fail on the missing column, on every open.
#[test]
fn a_half_applied_numeric_migration_is_completed_on_open() {
    let path = temp_db_path("half_numeric");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(OLD_ENTRY_AND_CHILD_TABLES).unwrap();
        conn.execute_batch(
            "CREATE TABLE diagram_details (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                entry_id INTEGER NOT NULL UNIQUE,
                page_url TEXT NOT NULL,
                diagram_image_name TEXT,
                diagram_image_data BLOB,
                competition_diagram TEXT,
                facets_count TEXT,
                shape TEXT,
                designer_info TEXT,
                lw_ratio REAL,
                refractive_index REAL,
                index_gear INTEGER,
                volume REAL,
                FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
            );
            INSERT INTO diagram_entries (title, url) VALUES ('Half', 'url-half');
            INSERT INTO diagram_details (entry_id, page_url, facets_count, refractive_index)
            VALUES (1, '', '55+6', 1.62);",
        )
        .unwrap();
    }

    let db = Database::new(Some(path.to_str().unwrap())).expect("open + migrate");
    let (facets, girdle, ri): (i64, i64, f64) = db
        .conn
        .query_row(
            "SELECT facets, girdle_facets, refractive_index FROM diagram_details",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((facets, girdle), (55, 6));
    assert!((ri - 1.62).abs() < 1e-9);

    drop(db);
}
