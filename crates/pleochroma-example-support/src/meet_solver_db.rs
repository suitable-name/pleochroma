//! Read-only `facet_diagrams.sqlite` access for the meet solver validation.
//!
//! Loads every `.asc`-schedule row from `attached_files` together with its printed proportions,
//! and locates the database file relative to the current working directory.

use rusqlite::{Connection, OpenFlags};

/// One `.asc` schedule row loaded from the database.
pub struct AscRow {
    /// Database id of the design the file belongs to.
    pub detail_id: i64,
    /// Raw bytes of the attached `.asc` file.
    pub content: Vec<u8>,
    /// Printed crown-height/width proportion from `diagram_details`; `None` when not recorded.
    /// Used only by `solve_one_ratio_anchored`; `solve_one` ignores it.
    pub cw_ratio: Option<f64>,
    /// Printed pavilion-depth/width proportion.
    pub pw_ratio: Option<f64>,
    /// Printed `Vol/W^3`, used only by the verified reports as a verification target.
    pub volume: Option<f64>,
    /// Printed length/width ratio.
    pub lw_ratio: Option<f64>,
    /// Printed height/width ratio.
    pub hw_ratio: Option<f64>,
}

/// The rows [`load_asc_rows`] read, and how many rows it could not convert.
pub struct LoadedRows {
    /// The converted rows, in query order.
    pub rows: Vec<AscRow>,
    /// How many rows were dropped because a column did not convert.
    pub dropped: usize,
    /// The first conversion error, when any row was dropped.
    pub first_error: Option<String>,
}

/// Opens the catalogue read-only: it never creates a file, so a missing database is an error
/// and not an empty file that the next run would find first.
///
/// # Errors
///
/// The sqlite error text when the file cannot be opened.
pub fn open_read_only(path: &str) -> Result<Connection, String> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("cannot open {path} read-only: {error}"))
}

/// Loads every `.asc` attachment row from the database in a stable order. A row whose column
/// does not convert is counted, with the first error kept, never dropped silently.
///
/// # Panics
///
/// When the catalogue lacks the `attached_files` or `diagram_details` tables or the columns the
/// query reads.
pub fn load_asc_rows(conn: &Connection) -> LoadedRows {
    let mut stmt = conn
        .prepare(
            "SELECT af.detail_id, af.content, dd.cw_ratio, dd.pw_ratio, \
                    dd.volume, dd.lw_ratio, dd.hw_ratio \
             FROM attached_files af \
             LEFT JOIN diagram_details dd ON af.detail_id = dd.id \
             WHERE af.name LIKE '%.asc' \
             ORDER BY af.detail_id, af.id",
        )
        .expect("prepare attached_files query");
    let rows = stmt
        .query_map([], |row| {
            Ok(AscRow {
                detail_id: row.get(0)?,
                content: row.get(1)?,
                cw_ratio: row.get(2)?,
                pw_ratio: row.get(3)?,
                volume: row.get(4)?,
                lw_ratio: row.get(5)?,
                hw_ratio: row.get(6)?,
            })
        })
        .expect("query attached_files");
    let mut loaded = LoadedRows {
        rows: Vec::new(),
        dropped: 0,
        first_error: None,
    };
    for row in rows {
        match row {
            Ok(row) => loaded.rows.push(row),
            Err(error) => {
                loaded.dropped += 1;
                loaded.first_error.get_or_insert_with(|| error.to_string());
            }
        }
    }
    loaded
}

/// Locates `facet_diagrams.sqlite`: `explicit` when given (it must exist), else the first of
/// three paths relative to the working directory that exists.
///
/// # Errors
///
/// A message naming what was looked for when nothing exists.
pub fn find_db_path(explicit: Option<&str>) -> Result<String, String> {
    if let Some(path) = explicit {
        return if std::path::Path::new(path).is_file() {
            Ok(path.to_string())
        } else {
            Err(format!("{path} does not exist"))
        };
    }
    let candidates = [
        "facet_diagrams.sqlite",
        "../../facet_diagrams.sqlite",
        "../facet_diagrams.sqlite",
    ];
    candidates
        .iter()
        .find(|candidate| std::path::Path::new(candidate).is_file())
        .map(|candidate| (*candidate).to_string())
        .ok_or_else(|| {
            format!(
                "no facet_diagrams.sqlite found (looked for {}); run from the workspace root or pass --db <path>",
                candidates.join(", ")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A design whose `diagram_details.volume` is stored as text does not vanish from the
    /// corpus unnoticed: the row is counted and the first error kept.
    #[test]
    fn a_row_that_does_not_convert_is_counted_not_dropped_silently() {
        let conn = Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER PRIMARY KEY, detail_id INTEGER, name TEXT, content BLOB); \
             CREATE TABLE diagram_details (id INTEGER PRIMARY KEY, cw_ratio, pw_ratio, volume, lw_ratio, hw_ratio); \
             INSERT INTO diagram_details VALUES (10, 0.3, 0.4, 0.5, 1.0, 0.6); \
             INSERT INTO diagram_details VALUES (11, 0.3, 0.4, 'text volume', 1.0, 0.6); \
             INSERT INTO attached_files VALUES (1, 10, 'a.asc', x'41'); \
             INSERT INTO attached_files VALUES (2, 11, 'b.asc', x'42');",
        )
        .expect("fixture tables");
        let loaded = load_asc_rows(&conn);
        assert_eq!(loaded.rows.len(), 1);
        assert_eq!(loaded.rows[0].detail_id, 10);
        assert_eq!(loaded.dropped, 1);
        assert!(loaded.first_error.is_some());
    }
}
