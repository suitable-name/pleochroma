//! Read-only discovery and loading of the design library.

use std::path::PathBuf;

use super::{DatasetError, DbDesignRecord};

/// Databases are looked up here when `DIAGRAM_DB_PATH` is not set.
const DB_CANDIDATES: [&str; 4] = [
    "facet_diagrams.sqlite",
    "../facet_diagrams.sqlite",
    "../../facet_diagrams.sqlite",
    "../../../facet_diagrams.sqlite",
];

/// Resolves the path of `facet_diagrams.sqlite`: the `DIAGRAM_DB_PATH` environment variable when
/// set (and then it must exist), otherwise the first of a few relative locations.
///
/// # Errors
///
/// [`DatasetError::DatabaseNotFound`] naming what was tried.
pub fn find_db_path() -> Result<PathBuf, DatasetError> {
    if let Ok(env_path) = std::env::var("DIAGRAM_DB_PATH") {
        let path = PathBuf::from(&env_path);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(DatasetError::DatabaseNotFound(format!(
                "DIAGRAM_DB_PATH='{env_path}' is not a file"
            )))
        };
    }
    DB_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .ok_or_else(|| {
            DatasetError::DatabaseNotFound(format!(
                "set DIAGRAM_DB_PATH or place it at one of {}",
                DB_CANDIDATES.join(", ")
            ))
        })
}

/// Loads every ASC/native attachment of the design library at `path` (read-only).
///
/// # Errors
///
/// [`DatasetError`] for a missing database, an SQLite failure, or an empty library.
pub fn load_db_designs_from(path: &std::path::Path) -> Result<Vec<DbDesignRecord>, DatasetError> {
    if !path.is_file() {
        return Err(DatasetError::DatabaseNotFound(format!(
            "'{}' is not a file",
            path.display()
        )));
    }
    let db_err = |e: rusqlite::Error| DatasetError::Database(format!("{}: {e}", path.display()));
    let conn =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(db_err)?;
    let mut stmt = conn
        .prepare(
            "SELECT de.id, de.title, af.name, af.content \
             FROM diagram_entries de \
             JOIN diagram_details dd ON de.id = dd.entry_id \
             JOIN attached_files af ON dd.id = af.detail_id \
             WHERE lower(af.name) LIKE '%.asc' OR lower(af.name) LIKE '%.psdd' \
             ORDER BY de.id, af.name",
        )
        .map_err(db_err)?;
    let rows = stmt
        .query_map([], |row| {
            let bytes = match row.get_ref(3)? {
                rusqlite::types::ValueRef::Blob(b) | rusqlite::types::ValueRef::Text(b) => {
                    b.to_vec()
                }
                _ => Vec::new(),
            };
            Ok(DbDesignRecord {
                id: row.get(0)?,
                title: row.get(1)?,
                filename: row.get(2)?,
                asc_bytes: bytes,
            })
        })
        .map_err(db_err)?;
    let records = rows.collect::<Result<Vec<_>, _>>().map_err(db_err)?;
    if records.is_empty() {
        return Err(DatasetError::NoDesigns);
    }
    Ok(records)
}
