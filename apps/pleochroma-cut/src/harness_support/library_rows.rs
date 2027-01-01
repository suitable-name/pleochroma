//! The library file read independently of the app's search: the
//! video harness derives from it the page a query has to show.

use rusqlite::{Connection, OpenFlags};
use std::path::Path;

#[cfg(test)]
mod tests;

/// One entry of the library file with what the search and the filters look at.
#[derive(Clone, Debug)]
pub struct LibraryRow {
    /// The entry id.
    pub id: i64,
    /// The title.
    pub title: String,
    /// The designer as printed.
    pub designer_info: String,
    /// The designer's name alone.
    pub designer: String,
    /// The design id of the source catalogue.
    pub design_id: String,
    /// The notes of the tiers.
    pub notes: String,
    /// The shape.
    pub shape: Option<String>,
    /// The index gear.
    pub gear: Option<String>,
    /// The refractive index.
    pub ri: Option<f64>,
    /// The creation time.
    pub created_at: Option<i64>,
    /// Whether the design is ignored.
    pub ignored: bool,
}

/// Every entry of the library file at `path`, read over one read-only connection of its own.
///
/// # Errors
///
/// The file cannot be opened or queried, or a row cannot be read.
pub fn library_rows(path: &Path) -> Result<Vec<LibraryRow>, String> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let mut statement = connection
        .prepare(
            "SELECT de.id, de.title, dd.designer_info, dd.designer, CAST(de.design_id AS TEXT),
                    (SELECT group_concat(a.notes, char(10)) FROM angle_settings a
                     WHERE a.detail_id = dd.id AND a.notes <> ''),
                    dd.shape, CAST(dd.index_gear AS TEXT), CAST(dd.refractive_index AS REAL),
                    de.created_at, de.ignored
             FROM diagram_entries de
             LEFT JOIN diagram_details dd ON de.id = dd.entry_id",
        )
        .map_err(|e| format!("cannot query the library copy: {e}"))?;
    let rows = statement
        .query_map([], |row| {
            let text = |column: usize| {
                row.get::<_, Option<String>>(column)
                    .map(Option::unwrap_or_default)
            };
            Ok(LibraryRow {
                id: row.get(0)?,
                title: text(1)?,
                designer_info: text(2)?,
                designer: text(3)?,
                design_id: text(4)?,
                notes: text(5)?,
                shape: row.get(6)?,
                gear: row.get(7)?,
                ri: row.get(8)?,
                created_at: row.get(9)?,
                ignored: row.get(10)?,
            })
        })
        .map_err(|e| format!("cannot read the library copy: {e}"))?;
    rows.collect::<Result<_, _>>()
        .map_err(|e| format!("cannot read an entry of the library copy: {e}"))
}
