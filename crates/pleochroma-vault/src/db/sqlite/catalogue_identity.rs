//! The catalogue's own stable identity: `library_meta`.
//!
//! A saved or exported `.asc` carries the identity of the catalogue it came from (see
//! `crate::local::SourceStamp`), so a re-import can tell a row of this catalogue from a row
//! number that means another design in another catalogue. The identity is a random UUID made
//! once, by the migration that creates the table, and kept in a key/value row; a copy of the
//! database file keeps it.
//!
//! An additive table: an older build ignores it. A read-only open runs no migration, so a
//! file this build has not opened for writing answers `None`.

use super::Database;
use crate::{
    local::{SourceStamp, StampVerdict},
    model::design_key::catalogue_design_uuid,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};

/// What [`Database::record_stamped_provenance`] did with a file's provenance stamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvenanceOutcome {
    /// The stamp was proved by this catalogue: the link is stored as verified.
    Linked,
    /// An older stamp (the entry id alone) that proves nothing: the link is stored as unverified.
    LinkedUnverified,
    /// The stamp names another catalogue or another design than that row: no link is stored.
    Refused,
    /// The row the stamp names no longer exists: no link is stored.
    SourceGone,
}

/// The key of the catalogue identity row.
const CATALOGUE_ID_KEY: &str = "catalogue_id";

/// `library_meta`'s `CREATE TABLE IF NOT EXISTS` text.
const LIBRARY_META_TABLE_SQL: &str =
    "CREATE TABLE IF NOT EXISTS library_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)";

/// A random version-4 UUID, as lowercase `8-4-4-4-12` hexadecimal, from the standard
/// library's per-process random hasher keys mixed with the clock.
fn fresh_uuid() -> String {
    use std::{
        fmt::Write as _,
        hash::{BuildHasher, Hasher},
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut bytes = [0u8; 16];
    let (chunks, _) = bytes.as_chunks_mut::<8>();
    for (half, chunk) in chunks.iter_mut().enumerate() {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        hasher.write_usize(half);
        *chunk = hasher.finish().to_be_bytes();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut text = String::with_capacity(36);
    for (position, byte) in bytes.iter().enumerate() {
        if matches!(position, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// The identity stored on `conn`, or `None` when there is no table or no row.
fn read_catalogue_id(conn: &Connection) -> Result<Option<String>> {
    if !Database::table_exists(conn, "library_meta")? {
        return Ok(None);
    }
    conn.query_row(
        "SELECT value FROM library_meta WHERE key = ?1",
        [CATALOGUE_ID_KEY],
        |row| row.get(0),
    )
    .optional()
    .context("Failed to read the catalogue identity")
}

impl Database {
    /// Gives the library its stable catalogue identity once: creates `library_meta` and,
    /// when it holds no identity yet, writes a fresh one. An existing identity is never
    /// replaced, so every later open (and every copy of the file) keeps it.
    ///
    /// # Errors
    ///
    /// Returns an error if the table cannot be created or the row cannot be written.
    pub(super) fn migrate_catalogue_identity(&self) -> Result<()> {
        // A library that has its identity is not written to (a complete
        // library opens while another connection holds the write lock).
        if read_catalogue_id(&self.conn)?.is_some() {
            return Ok(());
        }
        self.conn
            .execute_batch(LIBRARY_META_TABLE_SQL)
            .context("Failed to create the library_meta table")?;
        // `INSERT OR IGNORE` keeps the first identity even when two connections race.
        self.conn
            .execute(
                "INSERT OR IGNORE INTO library_meta (key, value) VALUES (?1, ?2)",
                [CATALOGUE_ID_KEY, fresh_uuid().as_str()],
            )
            .context("Failed to record the catalogue identity")?;
        Ok(())
    }

    /// The catalogue's stable identity (a UUID), or `None` for a file no build with this
    /// migration has opened for writing (a read-only open runs no migration).
    ///
    /// # Errors
    ///
    /// Returns an error if the read fails.
    pub fn catalogue_id(&self) -> Result<Option<String>> {
        read_catalogue_id(&self.conn)
    }

    /// Adds `diagram_entries.derived_from_verified` (nullable `INTEGER`): `1` when the
    /// "derived from" link was proved by a provenance stamp of this catalogue (see
    /// [`Self::set_verified_derived_from_entry_id`]), `NULL` otherwise. Every existing row stays
    /// `NULL`, so an old link reads as unverified: nothing is guessed. Idempotent, and run
    /// before the blob-column rebuild like every column-add.
    ///
    /// # Errors
    ///
    /// Returns an error if probing or adding the column fails.
    pub(super) fn migrate_derived_from_verified(&self) -> Result<()> {
        if Self::column_exists(&self.conn, "diagram_entries", "derived_from_verified")? {
            return Ok(());
        }
        self.conn
            .execute_batch("ALTER TABLE diagram_entries ADD COLUMN derived_from_verified INTEGER;")
            .context("Failed to add diagram_entries.derived_from_verified")
    }

    /// Records that `entry_id` was derived from `source_id` AND that a provenance stamp of this
    /// catalogue proved it ([`StampVerdict::Verified`]). A link recorded by
    /// [`Self::set_derived_from_entry_id`] alone stays unverified.
    ///
    /// # Errors
    ///
    /// Returns an error if the `UPDATE` fails or `entry_id` matches no row.
    pub fn set_verified_derived_from_entry_id(&self, entry_id: i64, source_id: i64) -> Result<()> {
        self.set_derived_from_entry_id(entry_id, Some(source_id))?;
        self.conn
            .execute(
                "UPDATE diagram_entries SET derived_from_verified = 1 WHERE id = ?1",
                [entry_id],
            )
            .with_context(|| format!("Failed to mark the derived-from link of #{entry_id}"))?;
        Ok(())
    }

    /// Whether the "derived from" link of `entry_id` was proved by a stamp. `false` for an
    /// unverified link, for no link at all, and for a file this build has not migrated (no
    /// column yet): an old link is never presented as proved.
    ///
    /// # Errors
    ///
    /// Returns an error if the read fails.
    pub fn derived_from_is_verified(&self, entry_id: i64) -> Result<bool> {
        if !Self::column_exists(&self.conn, "diagram_entries", "derived_from_verified")? {
            return Ok(false);
        }
        let flag: Option<Option<i64>> = self
            .conn
            .query_row(
                "SELECT derived_from_verified FROM diagram_entries WHERE id = ?1",
                [entry_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| format!("Failed to read the derived-from proof of #{entry_id}"))?;
        Ok(flag.flatten() == Some(1))
    }

    /// Records that the imported row `entry_id` was derived from the row `stamp` names, as far
    /// as the stamp proves it: one rule for every importer (desktop, mobile). A verified stamp
    /// stores a verified link, an old unprovable one an unverified link (read back by
    /// [`Self::derived_from_is_verified`]), a mismatching one nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if a read or the write fails.
    pub fn record_stamped_provenance(
        &self,
        entry_id: i64,
        stamp: &SourceStamp,
    ) -> Result<ProvenanceOutcome> {
        Ok(match self.verify_source_stamp(stamp)? {
            None => ProvenanceOutcome::SourceGone,
            Some(StampVerdict::Mismatch) => ProvenanceOutcome::Refused,
            Some(StampVerdict::Verified) => {
                self.set_verified_derived_from_entry_id(entry_id, stamp.entry_id)?;
                ProvenanceOutcome::Linked
            }
            Some(StampVerdict::Unverified) => {
                self.set_derived_from_entry_id(entry_id, Some(stamp.entry_id))?;
                ProvenanceOutcome::LinkedUnverified
            }
        })
    }

    /// The `url` of row `entry_id`, or `None` when there is no such row. A light read: no
    /// detail, no attachments.
    fn entry_url(&self, entry_id: i64) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT url FROM diagram_entries WHERE id = ?1",
                [entry_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| format!("Failed to read the url of entry #{entry_id}"))
    }

    /// The provenance stamp a file derived from row `entry_id` carries: the id, this
    /// catalogue's identity and the row's stable design identity
    /// ([`catalogue_design_uuid`] of its url). A row that is gone, or a file with no catalogue
    /// identity, gives the older stamp with the entry id alone.
    ///
    /// # Errors
    ///
    /// Returns an error if a read fails.
    pub fn source_stamp_for_entry(&self, entry_id: i64) -> Result<SourceStamp> {
        let catalogue_id = self.catalogue_id()?;
        let design_uuid = self
            .entry_url(entry_id)?
            .map(|url| catalogue_design_uuid(&url));
        Ok(SourceStamp {
            entry_id,
            catalogue_id: catalogue_id.filter(|_| design_uuid.is_some()),
            design_uuid,
        })
    }

    /// What `stamp` proves about the row it names in THIS catalogue: `None` when that row no
    /// longer exists, otherwise the [`SourceStamp::verdict`] against this catalogue's identity
    /// and the row's design identity. A catalogue with no identity yet (a read-only open of
    /// an old file) cannot check anything: [`StampVerdict::Unverified`].
    ///
    /// # Errors
    ///
    /// Returns an error if a read fails.
    pub fn verify_source_stamp(&self, stamp: &SourceStamp) -> Result<Option<StampVerdict>> {
        let Some(url) = self.entry_url(stamp.entry_id)? else {
            return Ok(None);
        };
        let Some(catalogue_id) = self.catalogue_id()? else {
            return Ok(Some(StampVerdict::Unverified));
        };
        Ok(Some(
            stamp.verdict(&catalogue_id, &catalogue_design_uuid(&url)),
        ))
    }
}

#[cfg(test)]
mod tests;
