//! Checked row identity and row-scoped writes shared by catalogue actions.

use anyhow::{Context, Result, ensure};
use pleochroma_vault::db::sqlite::{
    Database, TILT_FIGURE_MODEL_TRIGGER_SQL, register_sql_functions,
};
use rusqlite::{Connection, OptionalExtension, params, types::ValueRef};
use sha2::{Digest, Sha256};

use crate::gui::vault_write::VaultWriter;

/// What a library operation says when the file of the window is not the one behind it any more.
/// Only a restart helps.
pub(in crate::gui) const LIBRARY_REPLACED: &str = "The library file was replaced while the \
     program was open. Restart Pleochroma Cut to go on with it";

/// The shown design is not the stored one any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum OutOfDate {
    /// Another title, address, stamp or value beside the row.
    Changed,
    /// There is no row any more.
    Gone,
}

impl std::fmt::Display for OutOfDate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Changed => "The design was changed elsewhere",
            Self::Gone => "The design is no longer in the library",
        })
    }
}

impl std::error::Error for OutOfDate {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui) struct RowRevision {
    pub(in crate::gui) id: i64,
    pub(in crate::gui) url: String,
    pub(in crate::gui) title: String,
    pub(in crate::gui) updated_at: Option<i64>,
    created_at: Option<i64>,
    side_revision: [u8; 32],
}

impl RowRevision {
    pub(in crate::gui) fn read(conn: &Connection, id: i64) -> Result<Option<Self>> {
        let base = conn
            .query_row(
                "SELECT id, url, title, created_at, updated_at FROM diagram_entries WHERE id = ?1",
                [id],
                |row| {
                    Ok(Self {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                        side_revision: [0; 32],
                    })
                },
            )
            .optional()
            .context("The design could not be read from the library")?;
        if let Some(mut row) = base {
            row.side_revision = side_revision(conn, id)?;
            return Ok(Some(row));
        }
        Ok(None)
    }

    /// A digest of everything this revision compares: equal revisions give equal digests.
    pub(in crate::gui) fn token(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(self.id.to_le_bytes());
        digest_bytes(&mut digest, 3, self.url.as_bytes());
        digest_bytes(&mut digest, 3, self.title.as_bytes());
        for stamp in [self.updated_at, self.created_at] {
            digest.update([u8::from(stamp.is_some())]);
            digest.update(stamp.unwrap_or_default().to_le_bytes());
        }
        digest.update(self.side_revision);
        digest.finalize().into()
    }

    pub(in crate::gui) fn require(&self, conn: &Connection) -> Result<()> {
        match Self::read(conn, self.id)? {
            Some(row) if row == *self => Ok(()),
            Some(_) => Err(OutOfDate::Changed.into()),
            None => Err(OutOfDate::Gone.into()),
        }
    }
}

/// Some side-table editors intentionally leave `updated_at` alone. Include the
/// actual named values and the detail/attachment identities in the checked row.
fn side_revision(conn: &Connection, id: i64) -> Result<[u8; 32]> {
    let mut digest = Sha256::new();
    for sql in [
        "SELECT ignored, hand_edits, file_fields FROM diagram_entries WHERE id = ?1",
        "SELECT id FROM diagram_details WHERE entry_id = ?1",
        "SELECT a.id, a.name, a.url, length(a.content) FROM attached_files AS a
         JOIN diagram_details AS d ON d.id = a.detail_id WHERE d.entry_id = ?1 ORDER BY a.id",
        "SELECT t.id, t.name FROM diagram_tag_links AS l JOIN tags AS t ON l.tag_id = t.id
         WHERE l.entry_id = ?1 ORDER BY t.id",
        "SELECT entry_id FROM diagram_planner_exclusions WHERE entry_id = ?1",
        "SELECT tier, facet_slots FROM diagram_frosting WHERE entry_id = ?1 ORDER BY tier",
        "SELECT tilt_deg, azimuth_deg, second_deg FROM diagram_preview_axes WHERE entry_id = ?1",
        "SELECT * FROM diagram_surface_finish WHERE entry_id = ?1 ORDER BY tier, slot",
        "SELECT * FROM diagram_edge_abrasion WHERE entry_id = ?1",
        "SELECT * FROM diagram_inclusion_effects WHERE entry_id = ?1",
    ] {
        digest.update((sql.len() as u64).to_le_bytes());
        digest.update(sql.as_bytes());
        let mut query = conn.prepare_cached(sql)?;
        let columns = query.column_count();
        let mut rows = query.query([id])?;
        while let Some(row) = rows.next()? {
            digest.update([0xFF]);
            for col in 0..columns {
                match row.get_ref(col)? {
                    ValueRef::Null => digest.update([0]),
                    ValueRef::Integer(value) => {
                        digest.update([1]);
                        digest.update(value.to_le_bytes());
                    }
                    ValueRef::Real(value) => {
                        digest.update([2]);
                        digest.update(value.to_bits().to_le_bytes());
                    }
                    ValueRef::Text(bytes) => digest_bytes(&mut digest, 3, bytes),
                    ValueRef::Blob(bytes) => digest_bytes(&mut digest, 4, bytes),
                }
            }
        }
    }
    Ok(digest.finalize().into())
}

fn digest_bytes(digest: &mut Sha256, kind: u8, bytes: &[u8]) {
    digest.update([kind]);
    digest.update((bytes.len() as u64).to_le_bytes());
    digest.update(bytes);
}

#[cfg(test)]
thread_local! {
    /// How often this thread called [`bind`].
    pub(in crate::gui) static BINDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(in crate::gui) fn bind(db: &Database) -> Result<VaultWriter> {
    #[cfg(test)]
    BINDS.set(BINDS.get() + 1);
    let writer = VaultWriter::bind(db)?;
    // The catalogue has expression indexes. All SQLite writers must use the same
    // functions the vault uses to maintain them and check normalized URL ownership.
    writer.read(db, register_sql_functions)?;
    Ok(writer)
}

pub(in crate::gui) fn check_entry_schema(conn: &Connection) -> Result<()> {
    check_columns(
        conn,
        "diagram_entries",
        &[
            ("id", "INTEGER"),
            ("url", "TEXT"),
            ("title", "TEXT"),
            ("created_at", "INTEGER"),
            ("updated_at", "INTEGER"),
            ("source_id", "TEXT"),
            ("design_id", "TEXT"),
            ("hand_edits", "INTEGER"),
            ("file_fields", "INTEGER"),
        ],
    )?;
    let stable_id: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name = 'diagram_entries'
          AND upper(sql) LIKE '%PRIMARY KEY AUTOINCREMENT%')
          AND EXISTS(SELECT 1 FROM pragma_table_info('diagram_entries') WHERE name = 'id' AND pk = 1)",
        [],
        |row| row.get(0),
    )?;
    ensure!(
        stable_id,
        "This library does not guarantee stable design IDs"
    );
    Ok(())
}

/// Validate named write columns without relying on column order after ALTER TABLE migrations.
///
/// A table with a trigger is refused, except for the one the vault itself installs
/// (`TILT_FIGURE_MODEL_TRIGGER_SQL`, compared by its whole text).
pub(in crate::gui) fn check_columns(
    conn: &Connection,
    table: &str,
    columns: &[(&str, &str)],
) -> Result<()> {
    let valid_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name = ?1 AND type = 'table')
         AND NOT EXISTS(SELECT 1 FROM sqlite_schema
             WHERE tbl_name = ?1 AND type = 'trigger' AND sql IS NOT ?2)",
        params![table, TILT_FIGURE_MODEL_TRIGGER_SQL],
        |row| row.get(0),
    )?;
    ensure!(
        valid_table,
        "This version of the program cannot edit the library table {table}"
    );
    let mut statement = conn.prepare(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo(?1) WHERE name = ?2 AND upper(type) = ?3 AND hidden = 0)"
    )?;
    for (column, affinity) in columns {
        let valid: bool =
            statement.query_row(params![table, column, affinity], |row| row.get(0))?;
        ensure!(
            valid,
            "This version of the program cannot edit the library column {table}.{column}"
        );
    }
    Ok(())
}

pub(in crate::gui) fn advance_revision(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn.execute(
        "UPDATE diagram_entries
         SET updated_at = max(unixepoch(), coalesce(updated_at, 0) + 1)
         WHERE id = ?1 AND coalesce(updated_at, 0) < 9223372036854775807",
        [id],
    )?;
    ensure!(changed == 1, "The design's edit stamp could not be moved");
    Ok(())
}

/// Deletes the stored results of design `id` (preview pictures, tilt curves, solid extents,
/// hull and RI range): for a write that replaces the design of the row. A change of a label of
/// the row, the shape included, keeps them.
///
/// # Errors
///
/// Returns an error if one of the tables cannot be edited by this version or a delete fails.
pub(in crate::gui) fn invalidate_caches(conn: &Connection, id: i64) -> Result<()> {
    for table in [
        "diagram_previews",
        "diagram_tilt_curves",
        "diagram_solid_extents",
        "diagram_solid_hull",
        "ri_ranges",
    ] {
        check_columns(conn, table, &[("entry_id", "INTEGER")])?;
        conn.execute(&format!("DELETE FROM {table} WHERE entry_id = ?1"), [id])?;
    }
    Ok(())
}

/// A foreign key added by another schema must never turn this edit into an unrelated delete.
pub(in crate::gui) fn check_cascades(
    conn: &Connection,
    parent: &str,
    children: &[(&str, &str)],
) -> Result<()> {
    let mut statement = conn.prepare(
        "SELECT s.name, f.\"from\", f.\"to\", f.on_delete, f.on_update
         FROM sqlite_schema AS s, pragma_foreign_key_list(s.name) AS f
         WHERE s.type = 'table' AND f.\"table\" = ?1",
    )?;
    let actual = statement
        .query_map([parent], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        actual.len() == children.len(),
        "Unexpected references to {parent}"
    );
    for (child, column) in children {
        check_columns(conn, child, &[(column, "INTEGER")])?;
        ensure!(
            actual
                .iter()
                .any(|(table, from, to, on_delete, on_update)| {
                    table == child
                        && from == column
                        && to == "id"
                        && on_delete == "CASCADE"
                        && on_update == "NO ACTION"
                }),
            "Unexpected reference from {child} to {parent}"
        );
    }
    Ok(())
}

/// One stored result of each kind for a design, for the tests of the edits that keep them.
#[cfg(test)]
pub(in crate::gui) mod stored_results {
    use pleochroma_vault::{
        db::sqlite::Database,
        model::{
            ri_range::StoredRiRange,
            solid_extents::{SolidExtents, SolidExtentsSource},
            solid_hull::SolidHull,
            tilt_curves::{
                AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS,
                TILT_FIGURE_MODEL, TiltPerformanceCurves,
            },
        },
    };
    use std::path::Path;

    /// Stores a preview, an RI range, tilt curves, solid extents and a hull for design `id`.
    pub(in crate::gui) fn store(db: &Database, id: i64) {
        let stamp = db.entry_updated_at(id).expect("the stamp is read");
        assert!(
            db.save_preview_images(id, Some(&[1]), None, 1, "fp", stamp)
                .expect("the preview is stored")
        );
        let range = StoredRiRange {
            entry_id: id,
            planes_hash: 1,
            threshold_version: 1,
            n_low: Some(1.5),
            n_high: None,
            n0_e4: Some(15_400),
        };
        assert!(
            db.put_ri_range_at_stamp(&range, stamp)
                .expect("the RI range is stored")
        );
        let flat = [40.0; TILT_CURVE_POINTS_PER_AXIS];
        let curves = TiltPerformanceCurves {
            axes: [AxisTiltCurves {
                brilliance_pct: flat,
                extinction_pct: flat,
                windowing_pct: flat,
            }; TILT_CURVE_AXIS_COUNT],
        };
        assert!(
            db.save_tilt_curves(id, &curves, 1, "fp", TILT_FIGURE_MODEL, stamp)
                .expect("the tilt curves are stored")
        );
        let extents = SolidExtents {
            width_caliper: 1.0,
            length_caliper: 1.5,
            width_axis: 1.0,
            length_axis: 1.5,
            height: 0.7,
            volume: 0.9,
        };
        let hull = SolidHull {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        };
        db.save_solid_extents_and_hull(
            id,
            Some(extents),
            SolidExtentsSource::DesignFile,
            Some(&hull),
            1,
        )
        .expect("the extents and the hull are stored");
    }

    /// How many rows of design `id` each table of stored results holds, read over a plain
    /// connection to the library at `path`.
    #[must_use]
    pub(in crate::gui) fn rows(path: &Path, id: i64) -> [i64; 5] {
        let conn = rusqlite::Connection::open(path).expect("a plain connection opens");
        [
            "diagram_previews",
            "ri_ranges",
            "diagram_tilt_curves",
            "diagram_solid_extents",
            "diagram_solid_hull",
        ]
        .map(|table| {
            conn.query_row(
                &format!("SELECT count(*) FROM {table} WHERE entry_id = ?1"),
                [id],
                |row| row.get(0),
            )
            .expect("the rows are counted")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusals_say_what_happened_and_name_no_missing_control() {
        assert_eq!(
            OutOfDate::Changed.to_string(),
            "The design was changed elsewhere"
        );
        assert_eq!(
            OutOfDate::Gone.to_string(),
            "The design is no longer in the library"
        );
        assert!(LIBRARY_REPLACED.contains("Restart Pleochroma Cut"));
        for text in [
            OutOfDate::Changed.to_string(),
            OutOfDate::Gone.to_string(),
            LIBRARY_REPLACED.to_owned(),
        ] {
            assert!(!text.contains("Refresh") && !text.contains("Reopen"), "{text}");
        }
    }

    /// Every library has the vault's figure-model trigger on the tilt curves, so the checked
    /// edits must go on with it, and still refuse a trigger they do not know. Fails when any
    /// trigger is refused (the first two calls) or when every trigger passes (the last one).
    #[test]
    fn the_checked_write_accepts_the_vaults_tilt_trigger_and_no_other() {
        let directory = tempfile::tempdir().expect("a temporary folder");
        let path = directory.path().join("trigger.db");
        drop(Database::new(path.to_str()).expect("the library is created"));
        let conn = Connection::open(&path).expect("a second connection opens");
        let columns = [("entry_id", "INTEGER"), ("figure_model", "INTEGER")];

        check_columns(&conn, "diagram_tilt_curves", &columns).expect("the vault's own trigger");
        invalidate_caches(&conn, 1).expect("the caches of a design are removed");

        conn.execute_batch(
            "CREATE TRIGGER foreign_tilt AFTER DELETE ON diagram_tilt_curves
             BEGIN SELECT 1; END;",
        )
        .expect("the foreign trigger is created");
        assert!(check_columns(&conn, "diagram_tilt_curves", &columns).is_err());
    }

    #[test]
    fn library_refusals_speak_of_the_library() {
        let conn = Connection::open_in_memory().expect("a connection");
        conn.execute_batch(
            "CREATE TABLE diagram_entries (id INTEGER PRIMARY KEY, url TEXT, title TEXT,
             created_at INTEGER, updated_at INTEGER, source_id TEXT, design_id TEXT,
             hand_edits INTEGER, file_fields INTEGER);",
        )
        .expect("a table without AUTOINCREMENT");
        let text = |result: Result<()>| result.expect_err("refused").to_string();

        assert_eq!(
            text(check_columns(&conn, "nothing", &[])),
            "This version of the program cannot edit the library table nothing"
        );
        assert_eq!(
            text(check_columns(&conn, "diagram_entries", &[("nothing", "TEXT")])),
            "This version of the program cannot edit the library column diagram_entries.nothing"
        );
        assert_eq!(
            text(check_entry_schema(&conn)),
            "This library does not guarantee stable design IDs"
        );
        assert_eq!(
            text(advance_revision(&conn, 1)),
            "The design's edit stamp could not be moved"
        );
    }

    /// The checked writer knows the functions the index over the file name keys needs, also
    /// where schemas are not trusted; a connection without them cannot add a design.
    #[test]
    fn a_writer_connection_of_the_app_keeps_the_index_right() {
        const INSERT: &str = "INSERT INTO diagram_entries (title, url) VALUES ('Round', ?1)";
        let directory = tempfile::tempdir().expect("a temporary folder");
        let path = directory.path().join("index.db");
        let db = Database::new(path.to_str()).expect("the library is created");
        let mut writer = bind(&db).expect("binds");
        let id = writer
            .write(&db, |tx| {
                tx.execute_batch("PRAGMA trusted_schema = OFF;")?;
                tx.execute(INSERT, ["local://Round.asc"])?;
                Ok(tx.last_insert_rowid())
            })
            .expect("writes");
        assert_eq!(
            db.local_entry_id_for_file_name("round.asc").expect("reads"),
            Some(id)
        );
        let check = writer
            .read(&db, |conn| {
                Ok(conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?)
            })
            .expect("checks");
        assert_eq!(check, "ok");

        let bare = Connection::open(&path).expect("a second connection opens");
        let error = bare
            .execute(INSERT, ["local://plain.asc"])
            .expect_err("the function is missing");
        assert!(error.to_string().contains("name_key"), "{error}");
        assert_eq!(
            db.local_entry_id_for_file_name("plain.asc").expect("reads"),
            None
        );
    }
}
