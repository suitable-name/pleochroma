//! A library file in the column layout the migrations of [`super::Database::new`] repair, for
//! tests that start from such a file.

use rusqlite::Connection;
use std::path::Path;

/// The design tables, with the picture column in the middle of `diagram_details`.
const DESIGN_TABLES_SQL: &str = "
    CREATE TABLE diagram_entries (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL,
        url TEXT NOT NULL UNIQUE,
        design_id TEXT
    );
    CREATE TABLE diagram_details (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        entry_id INTEGER NOT NULL UNIQUE,
        page_url TEXT NOT NULL,
        diagram_image_name TEXT,
        diagram_image_data BLOB,
        competition_diagram TEXT,
        lw_ratio TEXT,
        refractive_index TEXT,
        index_gear TEXT,
        volume TEXT,
        facets_count TEXT,
        shape TEXT,
        designer_info TEXT,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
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
    CREATE TABLE custom_gem_materials (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE,
        refractive_index REAL NOT NULL,
        dispersion REAL NOT NULL,
        birefringence REAL NOT NULL,
        absorption_r REAL NOT NULL,
        absorption_g REAL NOT NULL,
        absorption_b REAL NOT NULL
    );
";

/// The two cache tables, with their pictures and curves first.
const CACHE_TABLES_SQL: &str = "
    CREATE TABLE diagram_previews (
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
    );
";

/// Creates the design tables alone on `conn`, without the cache tables.
///
/// # Errors
///
/// Returns the database's error, for one when a table exists already.
#[cfg(test)]
pub(super) fn create_design_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(DESIGN_TABLES_SQL)
}

/// Creates the file at `path` with the design tables and the cache tables of the old layout,
/// without opening it as a [`super::Database`], which would migrate it.
///
/// # Errors
///
/// Returns the database's error when the file cannot be opened or a table exists already.
pub fn create_old_layout(path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(path)?;
    conn.execute_batch(DESIGN_TABLES_SQL)?;
    conn.execute_batch(CACHE_TABLES_SQL)
}

#[cfg(test)]
mod tests {
    use super::{super::Database, super::tests::fixtures::temp_db_path, create_old_layout};
    use rusqlite::Connection;

    /// The column names of `table`, in their physical order.
    fn columns(conn: &Connection, table: &str) -> Vec<String> {
        let mut statement = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .expect("prepares");
        statement
            .query_map([], |row| row.get::<_, String>("name"))
            .expect("queries")
            .collect::<rusqlite::Result<_>>()
            .expect("reads")
    }

    fn has_library_meta(conn: &Connection) -> bool {
        let sql = "SELECT count(*) FROM sqlite_schema WHERE name = 'library_meta'";
        let count: i64 = conn.query_row(sql, [], |row| row.get(0)).expect("counts");
        count == 1
    }

    #[test]
    fn the_old_layout_really_is_the_old_one() {
        let path = temp_db_path("legacy_library");
        create_old_layout(&path).expect("creates");
        let again = create_old_layout(&path).expect_err("the tables exist");
        assert!(again.to_string().contains("already exists"), "{again}");

        let conn = Connection::open(&*path).expect("opens");
        let details = columns(&conn, "diagram_details");
        assert_eq!(details.iter().position(|c| c == "diagram_image_data"), Some(4));
        let previews = columns(&conn, "diagram_previews");
        assert_eq!(previews.iter().position(|c| c == "preview_front"), Some(1));
        assert!(!has_library_meta(&conn));
        drop(conn);

        drop(Database::new(path.to_str()).expect("the migrations run"));
        let conn = Connection::open(&*path).expect("opens");
        let details = columns(&conn, "diagram_details");
        assert_eq!(details.last().map(String::as_str), Some("diagram_image_data"));
        assert!(has_library_meta(&conn));
    }
}
