//! `diagram_entries` CRUD: creating/upserting an entry lives here; the rest of the
//! table's operations are split into sibling modules by concern:
//!
//! - [`detail`]: saving a design's full detail row (and its angle-setting/attached-file
//!   children) in one transaction.
//! - [`read`]: loading a full design record back out, for local and remote-metadata
//!   callers.
//! - `concave_repair`: the one-time repair of designs stored without their concave tiers.
//! - [`edit`]: the small, targeted mutations a cutter can make to an already-imported
//!   design (rename, hand-corrected metadata, provenance, ignore, delete).
//! - `lookups`: single values of one design or one attachment.
//! - [`import`]: an import written in one transaction (entry, detail and the row state of its
//!   extras), and the lookup of a local file name.
//! - `patch`: the write of single metadata fields, marked as edited by hand.

use super::Database;
use crate::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use tracing::debug;

mod concave_repair;
mod detail;
mod edit;
mod import;
mod lookups;
mod patch;
mod read;
pub(super) use read::real_column_text;
mod snapshot;

#[cfg(test)]
pub(in crate::db::sqlite) use import::{FAMILY_SQL, NAME_SQL};
pub use concave_repair::ConcaveRows;
pub use import::{FamilyGuard, FamilyRow, ImportEffect, ImportWrite, StoredImport};
pub use snapshot::DesignSnapshot;

/// The error an edit of one design returns when no `diagram_entries` row has the id.
///
/// A caller tells "that design does not exist" from a database failure with
/// `error.downcast_ref::<EntryNotFound>()`; the message is the text of the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryNotFound {
    /// The id no row has.
    pub entry_id: i64,
}

impl std::fmt::Display for EntryNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "No diagram entry with id {}.", self.entry_id)
    }
}

impl std::error::Error for EntryNotFound {}

/// The error a metadata edit returns when the design exists but has no `diagram_details` row
/// (an entry that was saved without a detail).
///
/// A caller tells it from a database failure with `error.downcast_ref::<DetailRowNotFound>()`;
/// the message is the text of the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailRowNotFound {
    /// The entry whose detail row is missing.
    pub entry_id: i64,
}

impl std::fmt::Display for DetailRowNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "No diagram detail row for entry_id {}.", self.entry_id)
    }
}

impl std::error::Error for DetailRowNotFound {}

impl Database {
    /// Saves a diagram entry tagged with `source_id`.
    /// If `url` already exists, updates its title/`design_id`/`source_id` instead.
    /// Returns the inserted or updated row's ID. Dedupes only *within* `url` --
    /// different sources describing the same physical design under different URLs
    /// each get their own row.
    ///
    /// The upsert does not distinguish "the same design again" from "a different design
    /// that happens to share the url": a second design saved under a taken url lands on
    /// the first one's row, and a following [`Self::save_diagram_detail`] replaces that
    /// row's detail, angle table and attachments. A caller that must not do that asks
    /// [`Self::diagram_entry_for_url`] first and declines to write on a hit it does not
    /// own. Prefer [`Self::save_design`] when a detail is saved alongside.
    ///
    /// The insert-or-update and the id lookup run in one transaction.
    ///
    /// # Errors
    ///
    /// Returns an error if the `INSERT`, `UPDATE`, or follow-up ID `SELECT` fails.
    pub fn save_diagram_entry(&self, entry: &FacetingDiagramEntry, source_id: &str) -> Result<i64> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start save_diagram_entry transaction")?;
        let id = Self::save_diagram_entry_conn(&tx, entry, source_id)?;
        tx.commit()
            .context("Failed to commit save_diagram_entry transaction")?;
        Ok(id)
    }

    /// [`Self::save_diagram_entry`]'s body, taking `conn: &Connection` rather than
    /// `&self` so [`Self::save_design`] can run it against an in-progress
    /// [`rusqlite::Transaction`] (which derefs to `&Connection`) instead of always
    /// opening/committing its own.
    fn save_diagram_entry_conn(
        conn: &Connection,
        entry: &FacetingDiagramEntry,
        source_id: &str,
    ) -> Result<i64> {
        let now = unix_now();
        // `INSERT OR IGNORE` won't update on conflict, so update is handled explicitly below.
        let mut stmt_insert = conn.prepare_cached(
            "INSERT OR IGNORE INTO diagram_entries (title, url, design_id, source_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let changes = stmt_insert
            .execute(params![
                entry.title,
                entry.url,
                entry.design_id,
                source_id,
                now,
                now
            ])
            .with_context(|| {
                format!(
                    "Failed to INSERT OR IGNORE diagram entry with URL: {}",
                    entry.url
                )
            })?;

        if changes > 0 {
            let id = conn.last_insert_rowid();
            debug!(
                "Inserted new diagram entry '{}' (URL: {}, source: {}) with ID: {}",
                entry.title, entry.url, source_id, id
            );
            Ok(id)
        } else {
            debug!(
                "Diagram entry with URL '{}' already exists. Updating title, design_id, and source_id.",
                entry.url
            );
            // `created_at` is deliberately left untouched -- this branch is a re-sync
            // of an existing row, not a new design.
            let mut stmt_update = conn.prepare_cached(
                "UPDATE diagram_entries SET title = ?1, design_id = ?2, source_id = ?3, updated_at = MAX(?4, COALESCE(updated_at, 0) + 1) WHERE url = ?5",
            )?;
            stmt_update
                .execute(params![
                    entry.title,
                    entry.design_id,
                    source_id,
                    now,
                    entry.url
                ])
                .with_context(|| {
                    format!(
                        "Failed to UPDATE existing diagram entry with URL: {}",
                        entry.url
                    )
                })?;

            let mut stmt_select =
                conn.prepare_cached("SELECT id FROM diagram_entries WHERE url = ?1")?;
            let id: i64 = stmt_select
                .query_row(params![entry.url], |row| row.get(0))
                .with_context(|| {
                    format!(
                        "Failed to SELECT ID of existing diagram entry with URL: {}",
                        entry.url
                    )
                })?;
            debug!(
                "Updated existing diagram entry '{}' (URL: {}), existing ID: {}",
                entry.title, entry.url, id
            );
            Ok(id)
        }
    }

    /// Saves `entry` and `detail` together in ONE transaction: either both land, or neither
    /// does. This is [`Self::save_diagram_entry`] followed by [`Self::save_diagram_detail`],
    /// except that a failure between the two cannot leave an entry row without its detail row.
    /// Such a row reads as "not yet imported" to the import collision check, and as a
    /// half-saved design to the mirror's local-row guard. The two separate methods still commit
    /// on their own, for callers that save only one of them.
    ///
    /// Returns the entry's id (new or existing, same meaning as
    /// [`Self::save_diagram_entry`]'s own return value).
    ///
    /// # Errors
    ///
    /// Returns an error, with nothing committed, if starting/committing the
    /// transaction or either underlying save fails.
    pub fn save_design(
        &self,
        entry: &FacetingDiagramEntry,
        detail: &FacetingDiagramDetail,
        source_id: &str,
    ) -> Result<i64> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start save_design transaction")?;
        let entry_id = Self::save_diagram_entry_conn(&tx, entry, source_id)?;
        Self::save_diagram_detail_tx(&tx, detail, entry_id)?;
        tx.commit()
            .context("Failed to commit save_design transaction")?;
        Ok(entry_id)
    }

    /// Looks up `diagram_entries.id` for `url`, or `None` if no row has it yet.
    ///
    /// A plain existence check with no side effect -- unlike [`Self::save_diagram_entry`],
    /// this never inserts or updates a row. Exists so a caller that must decide WHETHER
    /// to save (e.g. `apps/pleochroma-cut`'s mirror sync, guarding against overwriting a
    /// hand-imported local row that happens to share a remote design's `url` -- see
    /// `crate::model::mirror`'s module doc comment) can ask "does this row already
    /// exist" without the upsert-and-report-id shape `save_diagram_entry` always commits
    /// to.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn diagram_entry_id_for_url(&self, url: &str) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT id FROM diagram_entries WHERE url = ?1",
                params![url],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| format!("Failed to look up diagram entry id for url: {url}"))
    }

    /// [`Self::diagram_entry_id_for_url`] plus the row's title: `(id, title)` of the
    /// entry that owns `url`, or `None` if no row has it. For a caller that declines to
    /// write over a row it does not own and wants to name that row to the user.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn diagram_entry_for_url(&self, url: &str) -> Result<Option<(i64, String)>> {
        self.conn
            .query_row(
                "SELECT id, title FROM diagram_entries WHERE url = ?1",
                params![url],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .with_context(|| format!("Failed to look up diagram entry for url: {url}"))
    }
}

/// Moves `entry_id`'s revision stamp (`diagram_entries.updated_at`) strictly upward, on `conn`,
/// which must be inside the transaction that writes the data the stamp stands for.
///
/// For the side-table writes whose data a `DesignRecord` carries (the frosting, the preview
/// material): a token taken before such a write must not validate after it, so the write and the
/// bump commit together.
///
/// # Errors
///
/// Returns an error if the `UPDATE` fails.
pub(in crate::db::sqlite) fn bump_entry_stamp(conn: &Connection, entry_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE diagram_entries SET updated_at = MAX(?1, COALESCE(updated_at, 0) + 1) WHERE id = ?2",
        params![unix_now(), entry_id],
    )
    .with_context(|| format!("Failed to move the revision stamp of entry_id: {entry_id}"))?;
    Ok(())
}

/// The current time as Unix seconds, for `diagram_entries.created_at`/`updated_at`.
///
/// Read here rather than passed in, so the public save methods keep their signatures.
/// Returns `0` for a clock set before the Unix epoch; this only avoids a panic.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
