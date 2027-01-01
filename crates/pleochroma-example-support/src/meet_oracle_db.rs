//! Read-only `facet_diagrams.sqlite` access: loads every `.asc`-schedule row from
//! `attached_files`, and locates the database file relative to the current working
//! directory.

use rusqlite::{Connection, OpenFlags};

/// One `.asc` schedule row loaded from the database.
pub struct AscRow {
    /// Database id of the design the file belongs to.
    pub detail_id: i64,
    /// Raw bytes of the attached `.asc` file.
    pub content: Vec<u8>,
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
/// When the catalogue has no `attached_files` table with the columns the query reads.
pub fn load_asc_rows(conn: &Connection) -> LoadedRows {
    let mut stmt = conn
        .prepare("SELECT detail_id, content FROM attached_files WHERE name LIKE '%.asc' ORDER BY detail_id, id")
        .expect("prepare attached_files query");
    let rows = stmt
        .query_map([], |row| {
            Ok(AscRow {
                detail_id: row.get(0)?,
                content: row.get(1)?,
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

    /// A row whose column does not convert is counted with its first error, so the
    /// "Loaded N rows" line is never smaller without a trace.
    #[test]
    fn a_row_that_does_not_convert_is_counted_not_dropped_silently() {
        let conn = Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER PRIMARY KEY, detail_id, name TEXT, content BLOB); \
             INSERT INTO attached_files VALUES (1, 10, 'a.asc', x'41'); \
             INSERT INTO attached_files VALUES (2, 'not a number', 'b.asc', x'42'); \
             INSERT INTO attached_files VALUES (3, 11, 'c.asc', x'43');",
        )
        .expect("fixture tables");
        let loaded = load_asc_rows(&conn);
        assert_eq!(loaded.rows.len(), 2);
        assert_eq!(loaded.dropped, 1);
        assert!(loaded.first_error.is_some());
    }
}
