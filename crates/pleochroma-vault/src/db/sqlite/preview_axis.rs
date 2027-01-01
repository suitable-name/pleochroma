//! Storage for `diagram_preview_axes`: the crystal axis a library design's own file sets.
//!
//! The staleness scans (`Database::entry_ids_missing_previews` /
//! `entry_ids_missing_tilt_curves_with`) never open a design file, so the axis the cached renders
//! were made with is read from here, as the frosting is read from `diagram_frosting`. Written
//! with the rest of a design's row state when the design is imported or saved
//! (`crate::local::apply_imported_extras`).
//!
//! A side table cascading off `diagram_entries`, like `diagram_frosting`: writing it never
//! touches the entry row or its `updated_at`. A design without a row has no axis of its own,
//! which is also what every design that predates the table reads as.

use super::{
    Database,
    inclusion_effects::{DIAGRAM_INCLUSION_EFFECTS_TABLE_SQL, write_inclusion_effects},
    surface_finish::{SURFACE_FINISH_TABLES_SQL, write_surface_finish},
};
use crate::model::preview::PreviewAxis;
use anyhow::{Context, Result};
use pleochroma_formats::native::design;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};
use tracing::warn;

/// `diagram_preview_axes`' `CREATE TABLE IF NOT EXISTS` text. No BLOB column, so no
/// `__reordered` variant.
const DIAGRAM_PREVIEW_AXES_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS diagram_preview_axes (
        entry_id INTEGER PRIMARY KEY,
        tilt_deg REAL NOT NULL,
        azimuth_deg REAL NOT NULL,
        second_deg REAL,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// Which of the three side tables that are filled from the stored design files a migration
/// pass creates and fills: the crystal axis, the surface finish and the inclusion effects.
#[derive(Debug, Clone, Copy)]
pub(super) struct DesignFileTables {
    /// `diagram_preview_axes`.
    pub(super) axes: bool,
    /// `diagram_surface_finish` and `diagram_edge_abrasion`.
    pub(super) finish: bool,
    /// `diagram_inclusion_effects`.
    pub(super) effects: bool,
}

impl DesignFileTables {
    /// Whether any of the tables is selected.
    const fn any(self) -> bool {
        self.axes || self.finish || self.effects
    }
}

/// Whether `err` says that a stored value could not be read in the type the reader asked for
/// (a `.psdd` attachment whose `content` is not a BLOB, a name that is not text): the row is
/// damaged, and only that row is lost. Any other error (busy, I/O, corruption) is not.
pub(super) const fn is_unreadable_row(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::IntegralValueOutOfRange(..)
            | rusqlite::Error::Utf8Error(..)
    )
}

/// Whether `err` is, or is caused by, a constraint failure of SQLite (a foreign key, a
/// `NOT NULL`, a unique index): the one row being written is refused, and the database is
/// sound.
fn is_constraint_failure(err: &anyhow::Error) -> bool {
    err.chain()
        .filter_map(|cause| cause.downcast_ref::<rusqlite::Error>())
        .any(|cause| {
            matches!(
                cause,
                rusqlite::Error::SqliteFailure(failure, _)
                    if failure.code == rusqlite::ffi::ErrorCode::ConstraintViolation
            )
        })
}

/// Turns the answer of a read on a table this build has not created yet (a read-only open
/// of a file an older build wrote runs no migration) into `when_missing`; every other error
/// stays an error. Lets a reader run its query directly instead of looking in
/// `sqlite_master` before every read.
///
/// SQLite reports a missing table as its general error (no code of its own), whose message is
/// `no such table: <name>`; that message, as an error of SQLite itself and not the text of any
/// other error, is the only sign it gives, and a probe would cost every successful read a
/// statement. Only a failure SQLite itself raised, whose message starts with that wording,
/// counts.
pub(super) fn tolerate_missing_table<T>(
    result: rusqlite::Result<T>,
    when_missing: T,
) -> rusqlite::Result<T> {
    match result {
        Err(rusqlite::Error::SqliteFailure(failure, Some(message)))
            if failure.code == rusqlite::ffi::ErrorCode::Unknown
                && message.starts_with("no such table: ") =>
        {
            Ok(when_missing)
        }
        other => other,
    }
}

/// Collects the rows of a listing, leaving out (and logging) a row whose number is out of range
/// and failing on any other error.
///
/// One row with an impossible `version`, `view`, `width` or `pose` is a damaged file, not a
/// reason to lose the whole listing; the search of the tilt curves treats a damaged row the same
/// way.
pub(super) fn collect_skipping_damaged<T>(
    rows: impl Iterator<Item = rusqlite::Result<T>>,
    what: &str,
) -> rusqlite::Result<Vec<T>> {
    let mut kept = Vec::new();
    for row in rows {
        match row {
            Ok(row) => kept.push(row),
            Err(rusqlite::Error::IntegralValueOutOfRange(column, value)) => {
                tracing::warn!(
                    "skipping a row of the {what} whose column {column} holds {value}, which is \
                     out of range; the library file may be damaged"
                );
            }
            Err(other) => return Err(other),
        }
    }
    Ok(kept)
}

/// Reads the `INTEGER` column `index` of `row` as a `u32`; a stored value outside that range is
/// an [`rusqlite::Error::IntegralValueOutOfRange`]. The one reading of every count and index
/// column of the per-design side stores.
pub(super) fn u32_col(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u32> {
    let value: i64 = row.get(index)?;
    u32::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}

/// Runs `write` inside a savepoint of `conn`, which is in a transaction. A write that fails
/// with a constraint failure is undone, logged and skipped (`what` names it); a failure of
/// any other kind is undone and returned.
fn store_design_file_row(
    conn: &Connection,
    entry_id: i64,
    what: &str,
    write: impl FnOnce() -> Result<()>,
) -> Result<()> {
    conn.execute_batch("SAVEPOINT design_file_row")
        .context("Failed to start a savepoint for a design-file side row")?;
    match write() {
        Ok(()) => conn
            .execute_batch("RELEASE design_file_row")
            .context("Failed to release the savepoint of a design-file side row"),
        Err(err) => {
            conn.execute_batch("ROLLBACK TO design_file_row; RELEASE design_file_row")
                .context("Failed to undo a design-file side row")?;
            if is_constraint_failure(&err) {
                warn!(
                    "the {what} of design {entry_id} could not be stored and is skipped: {err:#}"
                );
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}

/// Records, for the one design file `content` of design `entry_id`, what each table in
/// `missing` keeps. The file is parsed once; a file that does not parse states nothing.
fn backfill_design_file(
    conn: &Connection,
    entry_id: i64,
    content: &[u8],
    missing: DesignFileTables,
) -> Result<()> {
    let Some(file) = std::str::from_utf8(content)
        .ok()
        .and_then(|text| design::parse(text).ok())
    else {
        return Ok(());
    };
    if missing.axes
        && let Some(axis) = crate::local::preview_axis_of(&file)
    {
        store_design_file_row(conn, entry_id, "preview axis", || {
            write_preview_axis(conn, entry_id, Some(axis))
        })?;
    }
    if missing.finish {
        let finish = crate::local::surface_finish_of(&file);
        if !finish.is_empty() {
            store_design_file_row(conn, entry_id, "surface finish", || {
                write_surface_finish(conn, entry_id, &finish)
            })?;
        }
    }
    if missing.effects
        && let Some(text) = crate::local::inclusion_effects_of(&file)
    {
        store_design_file_row(conn, entry_id, "inclusion effects", || {
            write_inclusion_effects(conn, entry_id, Some(&text))
        })?;
    }
    Ok(())
}

/// Fills the tables in `missing` from every entry's stored design file (an attached `.psdd`;
/// the first one, in attachment order), in one pass over the files. An entry without a design
/// file, or whose file states nothing for a table, gets no row there. A file that cannot be
/// read, or a row that cannot be stored, is logged and skipped.
fn backfill_from_design_files(conn: &Connection, missing: DesignFileTables) -> Result<()> {
    for_each_design_file(conn, "", |entry_id, content| {
        backfill_design_file(conn, entry_id, content, missing)
    })
}

/// Calls `each` with the entry id and bytes of the first design file (`.psdd` attachment, in
/// attachment order) of every entry that has one, restricted by `extra_filter` (SQL that
/// starts with `AND`, or empty). A file that cannot be read is logged and skipped.
pub(super) fn for_each_design_file(
    conn: &Connection,
    extra_filter: &str,
    mut each: impl FnMut(i64, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT dd.entry_id, af.name, af.content
             FROM attached_files af
             JOIN diagram_details dd ON dd.id = af.detail_id
             WHERE lower(af.name) LIKE '%.psdd' {extra_filter}
             ORDER BY dd.entry_id, af.id"
        ))
        .context("Failed to prepare the design-file backfill query")?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })
        .context("Failed to run the design-file backfill query")?;
    let mut done = BTreeSet::new();
    for row in rows {
        let (entry_id, name, content) = match row {
            Ok(row) => row,
            Err(err) if is_unreadable_row(&err) => {
                warn!(
                    "a stored design file could not be read for the side-table backfill and is skipped: {err}"
                );
                continue;
            }
            Err(err) => {
                return Err(err).context("Failed to read a design file for the backfill");
            }
        };
        if !crate::local::is_native_design_name(&name) || !done.insert(entry_id) {
            continue;
        }
        each(entry_id, &content)?;
    }
    Ok(())
}

/// What [`Database::migrate_inclusion_effects_text`] writes: for every entry whose stored
/// choice text is in the old form and whose first design file reads, the entry id and the
/// canonical text its file states (`None` removes the row).
fn inclusion_effects_text_decisions(conn: &Connection) -> Result<Vec<(i64, Option<String>)>> {
    let mut decisions = Vec::new();
    for_each_design_file(conn, &old_form_filter(), |entry_id, content| {
        if let Some(file) = std::str::from_utf8(content)
            .ok()
            .and_then(|text| design::parse(text).ok())
        {
            decisions.push((entry_id, crate::local::inclusion_effects_of(&file)));
        }
        Ok(())
    })?;
    Ok(decisions)
}

/// The rows of `diagram_inclusion_effects` whose text is not in the current form: the entries
/// whose first design file is read again by [`Database::migrate_inclusion_effects_text`].
fn old_form_filter() -> String {
    format!(
        "AND dd.entry_id IN (SELECT entry_id FROM diagram_inclusion_effects
                            WHERE effects_text NOT LIKE '{}|%')",
        crate::local::INCLUSION_EFFECTS_TEXT_VERSION
    )
}

/// Replaces design `entry_id`'s stored crystal axis on `conn` (a plain connection or an open
/// transaction); `None` removes it.
pub(super) fn write_preview_axis(
    conn: &Connection,
    entry_id: i64,
    axis: Option<PreviewAxis>,
) -> Result<()> {
    match axis {
        None => {
            conn.execute(
                "DELETE FROM diagram_preview_axes WHERE entry_id = ?1",
                params![entry_id],
            )
            .with_context(|| {
                format!("Failed to clear the preview axis of diagram entry {entry_id}")
            })?;
        }
        Some(axis) => {
            conn.execute(
                "INSERT INTO diagram_preview_axes (entry_id, tilt_deg, azimuth_deg, second_deg)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(entry_id) DO UPDATE SET
                    tilt_deg = excluded.tilt_deg,
                    azimuth_deg = excluded.azimuth_deg,
                    second_deg = excluded.second_deg",
                params![
                    entry_id,
                    f64::from(axis.tilt_deg),
                    f64::from(axis.azimuth_deg),
                    axis.second_deg.map(f64::from)
                ],
            )
            .with_context(|| {
                format!("Failed to store the preview axis of diagram entry {entry_id}")
            })?;
        }
    }
    Ok(())
}

impl Database {
    /// Creates `diagram_preview_axes` for a database created before a design's own crystal
    /// axis was tracked. Adds nothing to any existing table; naturally idempotent via
    /// `CREATE TABLE IF NOT EXISTS`.
    ///
    /// This is the first of the three migrations that fill a table from the design files the
    /// library stores (the axis, the surface finish and the inclusion effects), so one call
    /// creates whichever of the three tables is missing and fills the missing ones in ONE
    /// pass over the files, each file parsed once. Designs that already set an axis keep it
    /// in their renders. The surface-finish and inclusion-effects migrations that follow find
    /// their tables in place and do nothing; each of them also runs the same pass alone for a
    /// database in which only its own table is missing.
    ///
    /// Creating the tables and filling them is one transaction: a failure, or a process that
    /// is killed half way, leaves none of them behind, and the next open does the whole
    /// migration again.
    ///
    /// # Errors
    ///
    /// Returns an error if creating a table fails, or a write fails for a reason other than
    /// the one row (a busy or full database). A design file that cannot be read is logged and
    /// skipped (it has no axis to record), and so is a row the database refuses (for example
    /// a stored file of an entry that no longer exists).
    pub(in crate::db::sqlite) fn migrate_preview_axis_table(&self) -> Result<()> {
        self.migrate_design_file_tables(DesignFileTables {
            axes: true,
            finish: true,
            effects: true,
        })
    }

    /// Creates the tables of `wanted` that do not exist yet and fills the new ones from the
    /// stored design files, all in one transaction (see [`Self::migrate_preview_axis_table`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, a table cannot be created,
    /// or the backfill fails for a reason other than one unreadable or refused row.
    pub(super) fn migrate_design_file_tables(&self, wanted: DesignFileTables) -> Result<()> {
        // Every open runs this three times. A library that already holds the tables has nothing
        // to create or fill, so it must not take the write lock (a second process holding it, or
        // a read-only medium, would fail the open for nothing). The pass below checks again under
        // the lock, so a table another process creates in between is not filled twice.
        if Self::design_file_tables_present(&self.conn, wanted)? {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the design-file side-table migration")?;
        let missing = DesignFileTables {
            axes: wanted.axes && !Self::table_exists(&tx, "diagram_preview_axes")?,
            finish: wanted.finish && !Self::table_exists(&tx, "diagram_surface_finish")?,
            effects: wanted.effects && !Self::table_exists(&tx, "diagram_inclusion_effects")?,
        };
        if wanted.axes {
            tx.execute_batch(DIAGRAM_PREVIEW_AXES_TABLE_SQL)
                .context("Failed to create diagram_preview_axes table")?;
        }
        if wanted.finish {
            tx.execute_batch(SURFACE_FINISH_TABLES_SQL)
                .context("Failed to create the surface finish tables")?;
        }
        if wanted.effects {
            tx.execute_batch(DIAGRAM_INCLUSION_EFFECTS_TABLE_SQL)
                .context("Failed to create diagram_inclusion_effects table")?;
        }
        if missing.any() {
            backfill_from_design_files(&tx, missing)?;
        }
        tx.commit()
            .context("Failed to commit the design-file side-table migration")
    }

    /// Whether every table of `wanted` exists on `conn` (both finish tables included).
    fn design_file_tables_present(conn: &Connection, wanted: DesignFileTables) -> Result<bool> {
        let mut tables = Vec::new();
        if wanted.axes {
            tables.push("diagram_preview_axes");
        }
        if wanted.finish {
            tables.push("diagram_surface_finish");
            tables.push("diagram_edge_abrasion");
        }
        if wanted.effects {
            tables.push("diagram_inclusion_effects");
        }
        for table in tables {
            if !Self::table_exists(conn, table)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Rewrites every `diagram_inclusion_effects` row whose text is not in the current
    /// canonical form (it does not start with `v1|`; the older builds stored the `Debug` form
    /// of the two tables) from the design's stored design file: a file that states a choice
    /// gives the row its canonical text, a file that states none removes the row, and a row
    /// whose design has no readable design file stays as it is. All in one transaction, and
    /// idempotent: a second run finds no row in the old form that it can read.
    ///
    /// Runs on every writable open, after [`Self::migrate_inclusion_effects_table`].
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or a read or write fails
    /// for a reason other than one unreadable file.
    pub(super) fn migrate_inclusion_effects_text(&self) -> Result<()> {
        // Read first, without the write lock: a library with nothing in the old form (every
        // open after the first) is not written to, and does not wait for another writer.
        if inclusion_effects_text_decisions(&self.conn)?.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the inclusion-effects text migration")?;
        // Read again under the lock: another process may have converted the rows meanwhile.
        let decisions = inclusion_effects_text_decisions(&tx)?;
        for (entry_id, text) in decisions {
            write_inclusion_effects(&tx, entry_id, text.as_deref())?;
        }
        tx.commit()
            .context("Failed to commit the inclusion-effects text migration")
    }

    /// Records the crystal axis design `entry_id`'s own file sets; `None` removes it (the
    /// design draws with its material's own axis). Replaces whatever the row held.
    ///
    /// # Errors
    ///
    /// Returns an error if the write fails, including a `Some` for an `entry_id` that
    /// matches no `diagram_entries` row (the table's `FOREIGN KEY`).
    pub fn set_preview_axis(&self, entry_id: i64, axis: Option<PreviewAxis>) -> Result<()> {
        write_preview_axis(&self.conn, entry_id, axis)
    }

    /// The crystal axis design `entry_id`'s own file sets; `None` for a design without one
    /// (and for a database that lacks the table, which a read-only open of an older file
    /// does).
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn preview_axis(&self, entry_id: i64) -> Result<Option<PreviewAxis>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT tilt_deg, azimuth_deg, second_deg FROM diagram_preview_axes
                     WHERE entry_id = ?1",
                )
                .and_then(|mut stmt| stmt.query_row(params![entry_id], axis_of_row).optional()),
            None,
        )
        .with_context(|| format!("Failed to read the preview axis of entry {entry_id}"))
    }

    /// Every design's own crystal axis, keyed by entry id: one query instead of one
    /// [`Self::preview_axis`] per design. Designs without one are absent; the map is empty
    /// when the table does not exist.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying query fails.
    pub fn all_preview_axes(&self) -> Result<BTreeMap<i64, PreviewAxis>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT tilt_deg, azimuth_deg, second_deg, entry_id FROM diagram_preview_axes
                     ORDER BY entry_id",
                )
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| Ok((row.get::<_, i64>(3)?, axis_of_row(row)?)))?
                        .collect::<rusqlite::Result<BTreeMap<_, _>>>()
                }),
            BTreeMap::new(),
        )
        .context("Failed to read the stored preview axes")
    }
}

/// The axis in the first three columns of `row` (`tilt`, `azimuth`, `second`).
/// The angles were stored from `f32` values, so they are read back as `f32`.
fn axis_of_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PreviewAxis> {
    Ok(PreviewAxis {
        tilt_deg: row.get(0)?,
        azimuth_deg: row.get(1)?,
        second_deg: row.get(2)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::entry::FacetingDiagramEntry;

    fn entry(db: &Database, name: &str) -> i64 {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: name.to_string(),
                url: format!("local://{name}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves")
    }

    #[test]
    fn a_design_without_a_row_has_no_axis_of_its_own() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let id = entry(&db, "plain");
        assert_eq!(db.preview_axis(id).unwrap(), None);
        assert!(db.all_preview_axes().unwrap().is_empty());
    }

    #[test]
    fn the_axis_round_trips_is_replaced_and_is_cleared() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let a = entry(&db, "a");
        let b = entry(&db, "b");
        let axis = PreviewAxis {
            tilt_deg: 30.0,
            azimuth_deg: 120.5,
            second_deg: Some(20.0),
        };
        db.set_preview_axis(a, Some(axis)).unwrap();
        assert_eq!(db.preview_axis(a).unwrap(), Some(axis));
        assert_eq!(db.preview_axis(b).unwrap(), None);

        let other = PreviewAxis {
            tilt_deg: 45.0,
            azimuth_deg: 0.0,
            second_deg: None,
        };
        db.set_preview_axis(a, Some(other)).unwrap();
        db.set_preview_axis(b, Some(axis)).unwrap();
        let all = db.all_preview_axes().unwrap();
        assert_eq!(all.get(&a), Some(&other));
        assert_eq!(all.get(&b), Some(&axis));

        db.set_preview_axis(a, None).unwrap();
        assert_eq!(db.preview_axis(a).unwrap(), None);
        assert_eq!(db.all_preview_axes().unwrap().len(), 1);
    }

    /// With the table missing, the migration that creates it records the axis of each stored
    /// design file that sets one; a design whose file leaves the override off gets no row,
    /// and a second run changes nothing.
    #[test]
    fn creating_the_table_backfills_the_axis_of_stored_design_files() {
        use crate::local::{LOCAL_SOURCE_ID, import_native_design, oriented_design_text};

        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let save = |file_name: &str, enabled: bool| {
            let text = oriented_design_text(enabled);
            let imported = import_native_design(file_name, text.as_bytes()).expect("imports");
            db.save_design(&imported.entry, &imported.detail, LOCAL_SOURCE_ID)
                .expect("saves")
        };
        let oriented = save("oriented.psdd", true);
        let plain = save("plain.psdd", false);
        // The state an older database is in: rows exist, the side table does not.
        db.conn
            .execute_batch("DROP TABLE diagram_preview_axes")
            .expect("drops");
        assert_eq!(db.preview_axis(oriented).unwrap(), None);

        db.migrate_preview_axis_table().expect("migrates");
        assert_eq!(
            db.preview_axis(oriented).unwrap(),
            Some(PreviewAxis {
                tilt_deg: 30.0,
                azimuth_deg: 120.0,
                second_deg: Some(20.0),
            })
        );
        assert_eq!(db.preview_axis(plain).unwrap(), None);

        // The table is there now: a later open does not rewrite what a save cleared.
        db.set_preview_axis(oriented, None).unwrap();
        db.migrate_preview_axis_table().expect("migrates again");
        assert_eq!(db.preview_axis(oriented).unwrap(), None);
    }

    /// A stored design file whose row cannot be written (its entry is gone) is skipped; the
    /// designs after it still get their rows, the migration succeeds, and a table that is not
    /// there reads as "no axis".
    #[test]
    fn a_row_that_cannot_be_stored_does_not_stop_the_backfill() {
        use crate::local::{LOCAL_SOURCE_ID, import_native_design, oriented_design_text};

        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let save = |file_name: &str| {
            let text = oriented_design_text(true);
            let imported = import_native_design(file_name, text.as_bytes()).expect("imports");
            db.save_design(&imported.entry, &imported.detail, LOCAL_SOURCE_ID)
                .expect("saves")
        };
        let first = save("first.psdd");
        let second = save("second.psdd");
        db.conn
            .execute_batch("DROP TABLE diagram_preview_axes")
            .expect("drops");
        assert_eq!(db.preview_axis(second).unwrap(), None);
        assert!(db.all_preview_axes().unwrap().is_empty());

        // The first design's entry goes while the foreign keys are off, so its stored design
        // file is still there and its axis row would break the foreign key.
        db.conn
            .execute_batch("PRAGMA foreign_keys = OFF")
            .expect("foreign keys off");
        db.conn
            .execute("DELETE FROM diagram_entries WHERE id = ?1", params![first])
            .expect("deletes");
        db.conn
            .execute_batch("PRAGMA foreign_keys = ON")
            .expect("foreign keys on");

        db.migrate_preview_axis_table()
            .expect("one refused row does not fail the migration");
        assert!(
            db.preview_axis(second).unwrap().is_some(),
            "the design after the refused one has its axis"
        );
        assert_eq!(db.all_preview_axes().unwrap().len(), 1);
    }

    #[test]
    fn deleting_the_entry_removes_its_axis() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let id = entry(&db, "gone");
        let axis = PreviewAxis::from_effects(true, 10.0, 20.0, None).expect("override is on");
        db.set_preview_axis(id, Some(axis)).unwrap();
        db.conn
            .execute("DELETE FROM diagram_entries WHERE id = ?1", params![id])
            .unwrap();
        assert!(db.all_preview_axes().unwrap().is_empty());
    }

    #[test]
    fn effects_bring_the_axis_into_range_and_off_means_none() {
        assert_eq!(
            PreviewAxis::from_effects(false, 10.0, 20.0, Some(5.0)),
            None
        );
        let axis = PreviewAxis::from_effects(true, f64::NAN, 720.0, Some(400.0)).expect("on");
        assert_eq!(axis.tilt_deg.to_bits(), 0.0f32.to_bits());
        assert_eq!(axis.azimuth_deg.to_bits(), 360.0f32.to_bits());
        assert_eq!(axis.second_deg, Some(180.0));
    }
}
