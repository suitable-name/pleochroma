//! Storage for `ri_ranges`, a side table keyed by `entry_id`.
//!
//! The table's SQL is `RI_RANGES_TABLE_SQL` (in `super::migrations`); the row type is
//! `crate::model::ri_range::StoredRiRange`.

use super::{Database, preview_axis::tolerate_missing_table};
use crate::model::ri_range::StoredRiRange;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

/// The `diagram_entries` condition for a design the RI range covers: every design of the
/// library, "Mine" and catalog alike, except the ignored (hidden) ones.
const LIBRARY_CONDITION: &str = "de.ignored = 0";

/// The sort key that puts "Mine" designs (a `local://` url, not authorship) before the rest.
const MINE_FIRST: &str = "(substr(de.url, 1, 8) <> 'local://')";

impl Database {
    /// Stores `range` as the one range of `range.entry_id`, replacing an earlier row.
    ///
    /// # Errors
    ///
    /// Returns an error if a bound is not a finite number (SQLite would store it as `NULL`,
    /// which reads as "no limit"), if the entry does not exist (the foreign key refuses the
    /// row), or the underlying `INSERT ... ON CONFLICT` fails.
    pub fn put_ri_range(&self, range: &StoredRiRange) -> Result<()> {
        for (what, bound) in [("lower", range.n_low), ("upper", range.n_high)] {
            if bound.is_some_and(|value| !value.is_finite()) {
                anyhow::bail!(
                    "the {what} bound of the RI range for entry_id {} is not a finite number",
                    range.entry_id
                );
            }
        }
        self.conn
            .execute(
                "INSERT INTO ri_ranges (entry_id, planes_hash, threshold_version, n_low, n_high, n0_e4)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(entry_id) DO UPDATE SET
                     planes_hash = excluded.planes_hash,
                     threshold_version = excluded.threshold_version,
                     n_low = excluded.n_low,
                     n_high = excluded.n_high,
                     n0_e4 = excluded.n0_e4",
                params![
                    range.entry_id,
                    range.planes_hash,
                    range.threshold_version,
                    range.n_low,
                    range.n_high,
                    range.n0_e4
                ],
            )
            .with_context(|| {
                format!(
                    "Failed to save the RI range for entry_id: {}",
                    range.entry_id
                )
            })?;
        Ok(())
    }

    /// Loads `entry_id`'s stored RI range, or `None` if none was computed yet.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn ri_range(&self, entry_id: i64) -> Result<Option<StoredRiRange>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT entry_id, planes_hash, threshold_version, n_low, n_high, n0_e4
                     FROM ri_ranges WHERE entry_id = ?1",
                )
                .and_then(|mut stmt| {
                    stmt.query_row(params![entry_id], |row| {
                        Ok(StoredRiRange {
                            entry_id: row.get(0)?,
                            planes_hash: row.get(1)?,
                            threshold_version: row.get(2)?,
                            n_low: row.get(3)?,
                            n_high: row.get(4)?,
                            n0_e4: row.get(5)?,
                        })
                    })
                    .optional()
                }),
            None,
        )
        .with_context(|| format!("Failed to load the RI range for entry_id: {entry_id}"))
    }

    /// The entries of the whole library (not ignored) with a row of `threshold_version`, with
    /// their names (the entry titles). "Mine" entries (`local://`) come first, then the
    /// catalog; each group is ordered by name and then id.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn library_ri_ranges(
        &self,
        threshold_version: i64,
    ) -> Result<Vec<(i64, String, StoredRiRange)>> {
        let sql = format!(
            "SELECT de.id, de.title, r.planes_hash, r.threshold_version, r.n_low, r.n_high, r.n0_e4
             FROM ri_ranges r
             JOIN diagram_entries de ON de.id = r.entry_id
             WHERE r.threshold_version = ?1 AND {LIBRARY_CONDITION}
             ORDER BY {MINE_FIRST}, de.title COLLATE NOCASE, de.id"
        );
        tolerate_missing_table(
            self.conn.prepare_cached(&sql).and_then(|mut stmt| {
                stmt.query_map(params![threshold_version], |row| {
                    let entry_id: i64 = row.get(0)?;
                    Ok((
                        entry_id,
                        row.get::<_, String>(1)?,
                        StoredRiRange {
                            entry_id,
                            planes_hash: row.get(2)?,
                            threshold_version: row.get(3)?,
                            n_low: row.get(4)?,
                            n_high: row.get(5)?,
                            n0_e4: row.get(6)?,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            }),
            Vec::new(),
        )
        .context("Failed to read the library RI ranges")
    }

    /// The entries of the whole library (not ignored) with no row, or a row of another
    /// `threshold_version`: "Mine" entries (`local://`) first, then the catalog, each in id
    /// order.
    ///
    /// A changed `planes_hash` is not found here: the batch compares it when it loads the
    /// entry.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn entries_missing_ri_range(&self, threshold_version: i64) -> Result<Vec<i64>> {
        let sql = format!(
            "SELECT de.id
             FROM diagram_entries de
             LEFT JOIN ri_ranges r ON r.entry_id = de.id
             WHERE {LIBRARY_CONDITION}
               AND (r.entry_id IS NULL OR r.threshold_version <> ?1)
             ORDER BY {MINE_FIRST}, de.id"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .context("Failed to prepare the missing RI-range query")?;
        stmt.query_map(params![threshold_version], |row| row.get(0))
            .context("Failed to query the entries missing an RI range")?
            .collect::<rusqlite::Result<Vec<i64>>>()
            .context("Failed to read the entries missing an RI range")
    }
}
