//! `diagram_entries.material_override_hash`: the hash of the material overrides a design's own
//! file states (a body color, a color variant, a refractive index, a custom-material snapshot).
//!
//! The staleness scan of the cached previews never opens a design file, so the overrides the
//! pictures were drawn with are read from here, as the crystal axis is read from
//! `diagram_preview_axes`. Written with the rest of a design's row state when the design is
//! imported or saved (`crate::local::apply_imported_extras`, `Database::save_design_with_extras`).
//!
//! `NULL` means unknown: a row a build without this column wrote, or a design nothing has
//! stated yet. `0` means the file states no override. [`Database::ensure_material_override_hash`]
//! settles an unknown value from the stored design file, so the first render of such a row
//! records it and the row is current afterwards.
//!
//! The column is additive and nullable, and writing it never moves the entry's `updated_at`: it
//! is a digest of the file the row already holds, not an edit of the design.

use super::{Database, preview_axis::for_each_design_file};
use crate::local::material_override_hash_of_bytes;
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

/// The hash as SQLite stores it: the same 64 bits, read as a signed integer.
const fn to_stored(hash: u64) -> i64 {
    i64::from_ne_bytes(hash.to_ne_bytes())
}

/// The hash a stored integer holds.
const fn from_stored(value: i64) -> u64 {
    u64::from_ne_bytes(value.to_ne_bytes())
}

/// Replaces the override hash of design `entry_id` on `conn` (a plain connection or an open
/// transaction); `None` marks it unknown again.
pub(super) fn write_material_override_hash(
    conn: &Connection,
    entry_id: i64,
    hash: Option<u64>,
) -> Result<()> {
    conn.execute(
        "UPDATE diagram_entries SET material_override_hash = ?1 WHERE id = ?2",
        params![hash.map(to_stored), entry_id],
    )
    .with_context(|| format!("Failed to store the material override hash of entry {entry_id}"))?;
    Ok(())
}

impl Database {
    /// Adds `diagram_entries.material_override_hash` (nullable `INTEGER`) to a database created
    /// before the hash of a design's own material overrides was kept.
    ///
    /// Existing rows stay `NULL` (unknown): a fabricated `0` would call a design with a body
    /// color override "without one", and its cached picture current. Idempotent: gated on the
    /// column.
    ///
    /// # Errors
    ///
    /// Returns an error if checking for the column or adding it fails.
    pub(super) fn migrate_material_override_hash(&self) -> Result<()> {
        if Self::column_exists(&self.conn, "diagram_entries", "material_override_hash")? {
            return Ok(());
        }
        self.conn
            .execute_batch("ALTER TABLE diagram_entries ADD COLUMN material_override_hash INTEGER;")
            .context("Failed to add diagram_entries.material_override_hash")
    }

    /// Records the hash of the material overrides design `entry_id`'s own file states (`Some(0)`
    /// for none); `None` marks it unknown. Replaces whatever the row held and leaves the
    /// entry's revision stamp alone.
    ///
    /// # Errors
    ///
    /// Returns an error if the write fails.
    pub fn set_material_override_hash(&self, entry_id: i64, hash: Option<u64>) -> Result<()> {
        write_material_override_hash(&self.conn, entry_id, hash)
    }

    /// The hash of the material overrides design `entry_id`'s own file states: `Some(0)` for
    /// none, `None` while unknown (and for a row that does not exist).
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn material_override_hash(&self, entry_id: i64) -> Result<Option<u64>> {
        let stored = self
            .conn
            .query_row(
                "SELECT material_override_hash FROM diagram_entries WHERE id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .with_context(|| {
                format!("Failed to read the material override hash of entry {entry_id}")
            })?;
        Ok(stored.flatten().map(from_stored))
    }

    /// Every design's known override hash, keyed by entry id, in one query. A design whose hash
    /// is unknown is absent.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying query fails.
    pub fn all_material_override_hashes(&self) -> Result<BTreeMap<i64, u64>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, material_override_hash FROM diagram_entries
                 WHERE material_override_hash IS NOT NULL ORDER BY id",
            )
            .context("Failed to prepare the material override hash scan")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, from_stored(row.get::<_, i64>(1)?)))
            })
            .context("Failed to run the material override hash scan")?;
        rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()
            .context("Failed to read the stored material override hashes")
    }

    /// The override hash of design `entry_id`, settled from the stored design file when it is
    /// unknown: the first `.psdd` attachment's hash ([`material_override_hash_of_bytes`]), `0`
    /// for a design with no readable design file (nothing states an override then). The settled
    /// value is stored, so the next call reads it.
    ///
    /// # Errors
    ///
    /// Returns an error if a read or the write fails.
    pub fn ensure_material_override_hash(&self, entry_id: i64) -> Result<u64> {
        if let Some(known) = self.material_override_hash(entry_id)? {
            return Ok(known);
        }
        let mut found = None;
        for_each_design_file(
            &self.conn,
            &format!("AND dd.entry_id = {entry_id}"),
            |_, content| {
                found = material_override_hash_of_bytes(content);
                Ok(())
            },
        )?;
        let hash = found.unwrap_or(0);
        write_material_override_hash(&self.conn, entry_id, Some(hash))?;
        Ok(hash)
    }
}

#[cfg(test)]
mod tests;
