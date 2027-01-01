//! Storage for `diagram_solid_extents`.
//!
//! See `DIAGRAM_SOLID_EXTENTS_TABLE_SQL`
//! (in `super::migrations::schema`) for why this is a side table keyed by `entry_id`
//! rather than columns on `diagram_details`, and `crate::model::solid_extents` for the
//! types this module encodes into it and the measuring rule that fills it.

use super::{Database, solid_hull::write_hull};
use crate::model::{
    solid_extents::{SOLID_EXTENTS_VERSION, SolidExtents, SolidExtentsSource, StoredSolidExtents},
    solid_hull::SolidHull,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::{collections::BTreeMap, sync::atomic::Ordering};
use tracing::warn;

/// `ids` as the JSON array text that one `json_each` bound parameter carries, so a lookup by
/// any number of ids is one statement with no chunking and one scan.
pub(super) fn ids_json(ids: &[i64]) -> String {
    format!(
        "[{}]",
        ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
    )
}

/// `texts` as the JSON array text that one `json_each` bound parameter carries.
///
/// Each text stands in double quotes, with the quote, the backslash and the control characters
/// escaped as JSON asks. The crate has no JSON dependency outside its tests, and an array of
/// texts is all a lookup needs.
pub(super) fn texts_json<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    use std::fmt::Write as _;

    let mut json = String::from("[");
    for (position, text) in texts.into_iter().enumerate() {
        if position > 0 {
            json.push(',');
        }
        json.push('"');
        for character in text.chars() {
            match character {
                '"' => json.push_str("\\\""),
                '\\' => json.push_str("\\\\"),
                control if u32::from(control) < 0x20 => {
                    // Writing to a `String` cannot fail.
                    let _ = write!(json, "\\u{:04x}", u32::from(control));
                }
                other => json.push(other),
            }
        }
        json.push('"');
    }
    json.push(']');
    json
}

/// What a measurement was read from, for [`Database::save_solid_extents_and_hull_if_current`].
///
/// Holds the connection's invalidation epoch ([`Database::solid_extents_epoch`]) and the
/// design row's revision stamp ([`Database::entry_updated_at`], `None` for a row that
/// predates the column), both read together with the geometry the measurement was made
/// from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolidExtentsRevision {
    /// The invalidation epoch read with the design's geometry.
    pub vault_epoch: u64,
    /// The design's revision stamp read with its geometry.
    pub updated_at: Option<i64>,
}

/// Reads one `SELECT entry_id, width_caliper, length_caliper, width_axis, length_axis,
/// height, volume, source` row. `None` for a row whose `source` text is not a known
/// [`SolidExtentsSource`], or whose six measurements are only partly present (a damaged row,
/// treated as missing so the scan re-measures it); a row with all six `NULL` is "measured,
/// unusable" and reads as extents `None`.
fn read_row(row: &Row<'_>) -> rusqlite::Result<Option<(i64, StoredSolidExtents)>> {
    let entry_id: i64 = row.get(0)?;
    let mut dims: [Option<f64>; 6] = [None; 6];
    for (offset, dim) in dims.iter_mut().enumerate() {
        *dim = row.get(offset + 1)?;
    }
    let source_text: String = row.get(7)?;
    let Some(source) = SolidExtentsSource::parse(&source_text) else {
        return Ok(None);
    };
    let extents = match dims {
        [
            Some(width_caliper),
            Some(length_caliper),
            Some(width_axis),
            Some(length_axis),
            Some(height),
            Some(volume),
        ] => Some(SolidExtents {
            width_caliper,
            length_caliper,
            width_axis,
            length_axis,
            height,
            volume,
        }),
        [None, None, None, None, None, None] => None,
        _ => {
            warn!(
                "the solid extents of entry {entry_id} have only some of their six measurements; the row is treated as missing"
            );
            return Ok(None);
        }
    };
    Ok(Some((entry_id, StoredSolidExtents { extents, source })))
}

/// Upserts `entry_id`'s extents row on `conn` (a plain connection or an open transaction),
/// stamping it with [`SOLID_EXTENTS_VERSION`]. Every column is written together.
fn write_extents(
    conn: &Connection,
    entry_id: i64,
    extents: Option<SolidExtents>,
    source: SolidExtentsSource,
    measured_at_unix: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO diagram_solid_extents (
             entry_id, width_caliper, length_caliper, width_axis, length_axis,
             height, volume, source, measured_at, extents_version
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(entry_id) DO UPDATE SET
             width_caliper = excluded.width_caliper,
             length_caliper = excluded.length_caliper,
             width_axis = excluded.width_axis,
             length_axis = excluded.length_axis,
             height = excluded.height,
             volume = excluded.volume,
             source = excluded.source,
             measured_at = excluded.measured_at,
             extents_version = excluded.extents_version",
        params![
            entry_id,
            extents.map(|e| e.width_caliper),
            extents.map(|e| e.length_caliper),
            extents.map(|e| e.width_axis),
            extents.map(|e| e.length_axis),
            extents.map(|e| e.height),
            extents.map(|e| e.volume),
            source.as_str(),
            measured_at_unix,
            i64::from(SOLID_EXTENTS_VERSION),
        ],
    )
    .with_context(|| format!("Failed to save solid extents for entry_id: {entry_id}"))?;
    Ok(())
}

/// Writes `entry_id`'s extents and its hull on `conn`, which must be inside the transaction
/// that guards the write: `hull == None` deletes any earlier hull row, so a stale hull cannot
/// outlive the extents that replaced it.
fn write_extents_and_hull(
    conn: &Connection,
    entry_id: i64,
    extents: Option<SolidExtents>,
    source: SolidExtentsSource,
    hull: Option<&SolidHull>,
    measured_at_unix: i64,
) -> Result<()> {
    write_extents(conn, entry_id, extents, source, measured_at_unix)?;
    match hull {
        Some(hull) => write_hull(conn, entry_id, hull, measured_at_unix)?,
        None => {
            conn.execute(
                "DELETE FROM diagram_solid_hull WHERE entry_id = ?1",
                params![entry_id],
            )
            .with_context(|| {
                format!("Failed to delete the stale solid hull for entry_id: {entry_id}")
            })?;
        }
    }
    Ok(())
}

impl Database {
    /// Reads the cached [`StoredSolidExtents`] of every id in `ids` that has a current
    /// row, in ONE statement however many ids there are (the ids travel as one JSON array
    /// bound to `json_each`).
    ///
    /// A missing row, one whose `extents_version` differs from
    /// [`SOLID_EXTENTS_VERSION`], or a damaged one (an unknown source, or only some of the six
    /// measurements) is ABSENT from the map -- the caller treats all of them as
    /// "not measured yet". A present entry whose `extents` is `None` means "measured,
    /// unusable" (its planes did not close), which a scan must not retry. A
    /// [`BTreeMap`], so iteration order is deterministic.
    ///
    /// # Errors
    ///
    /// Returns an error if the `SELECT` fails.
    pub fn solid_extents_for(&self, ids: &[i64]) -> Result<BTreeMap<i64, StoredSolidExtents>> {
        let mut found = BTreeMap::new();
        if ids.is_empty() {
            return Ok(found);
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT entry_id, width_caliper, length_caliper, width_axis, length_axis,
                        height, volume, source
                 FROM diagram_solid_extents
                 WHERE extents_version = ?1 AND entry_id IN (SELECT value FROM json_each(?2))",
            )
            .context("Failed to prepare the solid-extents lookup")?;
        let rows = stmt
            .query_map(
                params![i64::from(SOLID_EXTENTS_VERSION), ids_json(ids)],
                read_row,
            )
            .context("Failed to query solid extents")?;
        for row in rows {
            if let Some((entry_id, stored)) = row.context("Failed to read a solid-extents row")? {
                found.insert(entry_id, stored);
            }
        }
        Ok(found)
    }

    /// Test helper: persists `entry_id`'s measured extents alone in one
    /// `INSERT ... ON CONFLICT DO UPDATE`, stamping the row with [`SOLID_EXTENTS_VERSION`].
    /// It leaves an earlier hull of the design beside the new extents; the stores the
    /// application uses are [`Self::save_solid_extents_and_hull`] and
    /// [`Self::save_solid_extents_and_hull_if_current`].
    ///
    /// `extents == None` stores a "measured, unusable" row (all six measurements NULL),
    /// so a scan does not retry it every run. `measured_at_unix` is Unix seconds, like
    /// `diagram_tilt_curves.generated_at`. Every column is written together, so a row is
    /// never half-updated.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `INSERT ... ON CONFLICT` fails (for example,
    /// `entry_id` names no `diagram_entries` row).
    #[cfg(test)]
    pub(super) fn save_solid_extents(
        &self,
        entry_id: i64,
        extents: Option<SolidExtents>,
        source: SolidExtentsSource,
        measured_at_unix: i64,
    ) -> Result<()> {
        write_extents(&self.conn, entry_id, extents, source, measured_at_unix)
    }

    /// Persists a design's measured extents and its convex hull together, in ONE
    /// transaction: either both rows are written or neither is, so a crash or a failed
    /// second write can never leave extents without the hull that belongs to them.
    ///
    /// `hull == None` (a design measured without a usable outline) deletes any earlier
    /// hull row of `entry_id`, so a stale hull cannot outlive the extents that replaced it.
    /// The extents row is written with every column together, stamped with
    /// [`SOLID_EXTENTS_VERSION`]; `extents == None` stores a "measured, unusable" row.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or if either write
    /// fails (for example, `entry_id` names no `diagram_entries` row); nothing is kept then.
    pub fn save_solid_extents_and_hull(
        &self,
        entry_id: i64,
        extents: Option<SolidExtents>,
        source: SolidExtentsSource,
        hull: Option<&SolidHull>,
        measured_at_unix: i64,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction().with_context(|| {
            format!("Failed to start transaction to save solid extents for entry_id: {entry_id}")
        })?;
        write_extents_and_hull(&tx, entry_id, extents, source, hull, measured_at_unix)?;
        tx.commit().with_context(|| {
            format!("Failed to commit solid extents and hull for entry_id: {entry_id}")
        })?;
        Ok(())
    }

    /// How many times cached extents were invalidated through
    /// [`Self::delete_solid_extents`] since this connection opened.
    ///
    /// A measurement reads it in the same lock hold that reads the design's geometry, and
    /// stores its result with [`Self::save_solid_extents_and_hull_if_current`], which
    /// refuses the write when the count moved in between (an import or a native save
    /// replaced the geometry meanwhile, so the figures are of the old one).
    ///
    /// The extents are invalidated by deleting their rows, and a deleted row leaves nothing
    /// in the file that a compare in the `INSERT` could read, so the invalidations made
    /// through this connection are counted in memory. The count sees only this connection;
    /// a picture ([`Self::save_preview_images`]) compares the design's `updated_at`
    /// instead, which sees a change made through any connection.
    /// [`Self::save_solid_extents_and_hull_if_current`] checks both: the count and the
    /// design's stamp re-read inside the write transaction.
    #[must_use]
    pub fn solid_extents_epoch(&self) -> u64 {
        self.extents_epoch.load(Ordering::SeqCst)
    }

    /// [`Self::save_solid_extents_and_hull`], but only while the measurement is still of
    /// the design that exists: `self.solid_extents_epoch()` still equals
    /// `observed.vault_epoch` and `entry_id`'s `diagram_entries.updated_at` is still
    /// `observed.updated_at` (`None` matching a `NULL` stamp). Both come from
    /// [`SolidExtentsRevision`], read together with the record.
    ///
    /// Both checks and the write happen inside ONE `BEGIN IMMEDIATE` transaction (the
    /// connection's default): the stamp is re-read there, so a design replaced, edited or
    /// deleted through any other connection -- another window or process, whose
    /// invalidation cannot move this connection's epoch -- is seen and refused. Every
    /// write that replaces a design advances its stamp, and a deleted design has no row.
    /// Returns `Ok(true)` when the measurement was stored and `Ok(false)`, nothing
    /// written, when the design changed or vanished since it was read: the caller discards
    /// the figures and the next scan measures the design again.
    ///
    /// # Errors
    ///
    /// Same as [`Self::save_solid_extents_and_hull`], and if the stamp cannot be read.
    pub fn save_solid_extents_and_hull_if_current(
        &self,
        entry_id: i64,
        observed: SolidExtentsRevision,
        extents: Option<SolidExtents>,
        source: SolidExtentsSource,
        hull: Option<&SolidHull>,
        measured_at_unix: i64,
    ) -> Result<bool> {
        let tx = self.conn.unchecked_transaction().with_context(|| {
            format!("Failed to start transaction to save solid extents for entry_id: {entry_id}")
        })?;
        if self.solid_extents_epoch() != observed.vault_epoch {
            return Ok(false);
        }
        let current = tx
            .query_row(
                "SELECT updated_at FROM diagram_entries WHERE id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .with_context(|| {
                format!(
                    "Failed to read the revision stamp of entry_id: {entry_id} before saving its solid extents"
                )
            })?;
        if current != Some(observed.updated_at) {
            return Ok(false);
        }
        write_extents_and_hull(&tx, entry_id, extents, source, hull, measured_at_unix)?;
        tx.commit().with_context(|| {
            format!("Failed to commit solid extents and hull for entry_id: {entry_id}")
        })?;
        Ok(true)
    }

    /// Deletes the design's cached extents and hull (`entry_id`'s `diagram_solid_extents`
    /// and `diagram_solid_hull` rows), if either exists.
    ///
    /// Like `diagram_previews`/`diagram_tilt_curves`, these side tables survive a
    /// `diagram_details` re-sync, so a change to a design's geometry (a re-import over
    /// an existing row, a native save write-back, a mirror sync of a changed design)
    /// must call this to force a re-measure instead of keeping extents or a hull
    /// measured from the OLD planes. Entry deletion needs no call: the rows cascade away.
    ///
    /// A missing row is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying transaction or `DELETE` statements fail.
    pub fn delete_solid_extents(&self, entry_id: i64) -> Result<()> {
        // Bumped before the delete so a measurement that read the geometry earlier can
        // never be stored over this invalidation, even if the delete itself fails.
        self.extents_epoch.fetch_add(1, Ordering::SeqCst);
        let tx = self.conn.unchecked_transaction().with_context(|| {
            format!("Failed to start transaction to delete solid extents for entry_id: {entry_id}")
        })?;
        tx.execute(
            "DELETE FROM diagram_solid_extents WHERE entry_id = ?1",
            params![entry_id],
        )
        .with_context(|| format!("Failed to delete solid extents for entry_id: {entry_id}"))?;
        tx.execute(
            "DELETE FROM diagram_solid_hull WHERE entry_id = ?1",
            params![entry_id],
        )
        .with_context(|| format!("Failed to delete solid hull for entry_id: {entry_id}"))?;
        tx.commit().with_context(|| {
            format!("Failed to commit deleting solid extents and hull for entry_id: {entry_id}")
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
