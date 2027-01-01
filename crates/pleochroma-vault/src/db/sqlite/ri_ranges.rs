//! Storage for `ri_ranges`, a side table keyed by `entry_id`.
//!
//! The table's SQL is `RI_RANGES_TABLE_SQL` (in `super::migrations`); the row type is
//! `crate::model::ri_range::StoredRiRange`.

use super::{Database, preview_axis::tolerate_missing_table};
use crate::model::ri_range::StoredRiRange;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, Row, params};

/// The `diagram_entries` condition for a design the RI range covers: every design of the
/// library, "Mine" and catalog alike, except the ignored (hidden) ones.
const LIBRARY_CONDITION: &str = "de.ignored = 0";

/// The sort key that puts "Mine" designs (a `local://` url, not authorship) before the rest.
const MINE_FIRST: &str = "(substr(de.url, 1, 8) <> 'local://')";

/// The columns of one named range, in the order [`named_range`] reads them.
const NAMED_RANGE_COLUMNS: &str =
    "de.id, de.title, r.planes_hash, r.threshold_version, r.n_low, r.n_high, r.n0_e4";

/// Which stored ranges hold an index.
///
/// A range holds it when `n_low <= at_most`, and with `at_least` also when `n_high` is missing
/// or `>= at_least`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeQuery {
    /// Only rows of this threshold version count.
    pub threshold_version: i64,
    /// The largest low bound a matching range has.
    pub at_most: f64,
    /// The smallest high bound a matching range has, `None` to ignore the high bound.
    pub at_least: Option<f64>,
    /// How many matching rows are returned.
    pub limit: usize,
}

/// What [`Database::library_ranges_holding`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RangeMatches {
    /// Whether the library has any row of the asked threshold version, matching or not.
    pub any_computed: bool,
    /// How many designs match.
    pub total: usize,
    /// The first matching designs: entry id, title and range, in the library list's order.
    pub first: Vec<(i64, String, StoredRiRange)>,
}

/// One row of [`NAMED_RANGE_COLUMNS`].
fn named_range(row: &Row<'_>) -> rusqlite::Result<(i64, String, StoredRiRange)> {
    let entry_id: i64 = row.get(0)?;
    Ok((
        entry_id,
        row.get(1)?,
        StoredRiRange {
            entry_id,
            planes_hash: row.get(2)?,
            threshold_version: row.get(3)?,
            n_low: row.get(4)?,
            n_high: row.get(5)?,
            n0_e4: row.get(6)?,
        },
    ))
}

/// Refuses a range whose bound is not finite (SQLite would store it as `NULL`, which reads as
/// "no limit").
fn ensure_finite_bounds(range: &StoredRiRange) -> Result<()> {
    for (what, bound) in [("lower", range.n_low), ("upper", range.n_high)] {
        if bound.is_some_and(|value| !value.is_finite()) {
            anyhow::bail!(
                "the {what} bound of the RI range for entry_id {} is not a finite number",
                range.entry_id
            );
        }
    }
    Ok(())
}

impl Database {
    /// Stores `range` as the one range of `range.entry_id`, replacing an earlier row.
    ///
    /// # Errors
    ///
    /// Returns an error if a bound is not a finite number (SQLite would store it as `NULL`,
    /// which reads as "no limit"), if the entry does not exist (the foreign key refuses the
    /// row), or the underlying `INSERT ... ON CONFLICT` fails.
    pub fn put_ri_range(&self, range: &StoredRiRange) -> Result<()> {
        ensure_finite_bounds(range)?;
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

    /// Stores `range` only while `range.entry_id`'s revision stamp (`diagram_entries.updated_at`,
    /// [`Self::entry_updated_at`]) is still `expected_updated_at` (`None` matching a `NULL` stamp).
    ///
    /// A range is traced with the database lock released, so the design can be reimported or
    /// edited meanwhile; an unconditional write would store the range of geometry (or of a
    /// material) that no longer exists. The check and the upsert are one SQL statement, as in
    /// [`Self::save_tilt_curves`].
    ///
    /// Returns `Ok(true)` when the range was stored and `Ok(false)` -- nothing written -- when
    /// the design changed since the stamp was read or no longer exists.
    ///
    /// # Errors
    ///
    /// Returns an error if a bound is not a finite number or the statement fails.
    pub fn put_ri_range_at_stamp(
        &self,
        range: &StoredRiRange,
        expected_updated_at: Option<i64>,
    ) -> Result<bool> {
        ensure_finite_bounds(range)?;
        let written = self
            .conn
            .execute(
                "INSERT INTO ri_ranges (entry_id, planes_hash, threshold_version, n_low, n_high, n0_e4)
                 SELECT id, ?2, ?3, ?4, ?5, ?6 FROM diagram_entries
                 WHERE id = ?1 AND updated_at IS ?7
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
                    range.n0_e4,
                    expected_updated_at
                ],
            )
            .with_context(|| {
                format!(
                    "Failed to save the RI range for entry_id: {}",
                    range.entry_id
                )
            })?;
        Ok(written > 0)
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
            "SELECT {NAMED_RANGE_COLUMNS}
             FROM ri_ranges r
             JOIN diagram_entries de ON de.id = r.entry_id
             WHERE r.threshold_version = ?1 AND {LIBRARY_CONDITION}
             ORDER BY {MINE_FIRST}, de.title COLLATE NOCASE, de.id"
        );
        tolerate_missing_table(
            self.conn.prepare_cached(&sql).and_then(|mut stmt| {
                stmt.query_map(params![threshold_version], named_range)?
                    .collect::<rusqlite::Result<Vec<_>>>()
            }),
            Vec::new(),
        )
        .context("Failed to read the library RI ranges")
    }

    /// The designs of the library (as in [`Self::library_ri_ranges`]) whose stored range holds
    /// an index: how many there are and the first `query.limit` of them, all read from one
    /// snapshot. A library without the table of ranges has nothing computed.
    ///
    /// # Errors
    ///
    /// Returns an error if a bound of `query` is not a finite number or a query fails.
    pub fn library_ranges_holding(&self, query: &RangeQuery) -> Result<RangeMatches> {
        if !query.at_most.is_finite() || query.at_least.is_some_and(|bound| !bound.is_finite()) {
            anyhow::bail!("the index asked of the RI ranges is not a finite number");
        }
        let read = self.in_read_snapshot(|db| db.ranges_holding(query))?;
        tolerate_missing_table(read, RangeMatches::default())
            .context("Failed to read the RI ranges that hold an index")
    }

    /// The statements of [`Self::library_ranges_holding`].
    fn ranges_holding(&self, query: &RangeQuery) -> rusqlite::Result<RangeMatches> {
        let from = format!(
            "FROM ri_ranges r
             JOIN diagram_entries de ON de.id = r.entry_id
             WHERE r.threshold_version = ?1 AND {LIBRARY_CONDITION}"
        );
        let holds = "r.n_low <= ?2 AND (?3 IS NULL OR r.n_high IS NULL OR r.n_high >= ?3)";
        let counted: i64 = self
            .conn
            .prepare_cached(&format!("SELECT COUNT(*) {from} AND {holds}"))?
            .query_row(
                params![query.threshold_version, query.at_most, query.at_least],
                |row| row.get(0),
            )?;
        let total = usize::try_from(counted).unwrap_or(usize::MAX);
        if total == 0 {
            let any_computed = self
                .conn
                .prepare_cached(&format!("SELECT EXISTS(SELECT 1 {from})"))?
                .query_row(params![query.threshold_version], |row| row.get(0))?;
            return Ok(RangeMatches {
                any_computed,
                total,
                first: Vec::new(),
            });
        }
        let limit = i64::try_from(query.limit).unwrap_or(i64::MAX);
        let first = self
            .conn
            .prepare_cached(&format!(
                "SELECT {NAMED_RANGE_COLUMNS} {from} AND {holds}
                 ORDER BY {MINE_FIRST}, de.title COLLATE NOCASE, de.id LIMIT ?4"
            ))?
            .query_map(
                params![query.threshold_version, query.at_most, query.at_least, limit],
                named_range,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(RangeMatches {
            any_computed: true,
            total,
            first,
        })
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
            .prepare_cached(&sql)
            .context("Failed to prepare the missing RI-range query")?;
        stmt.query_map(params![threshold_version], |row| row.get(0))
            .context("Failed to query the entries missing an RI range")?
            .collect::<rusqlite::Result<Vec<i64>>>()
            .context("Failed to read the entries missing an RI range")
    }
}
