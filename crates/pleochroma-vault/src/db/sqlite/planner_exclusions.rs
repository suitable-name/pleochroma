//! Storage for `diagram_planner_exclusions`: the designs the Rough Planner must leave out
//! of its candidate set.
//!
//! See `DIAGRAM_PLANNER_EXCLUSIONS_TABLE_SQL` (in `super::migrations::schema`) for
//! the schema, and why this is a side table keyed by `entry_id` rather than a column on
//! `diagram_entries`.
//!
//! The mark is independent of `diagram_entries.ignored`: an excluded design stays in the
//! library list, in `all_entry_ids` and in every search; only the planner reads this table.

use super::{Database, preview_axis::tolerate_missing_table, solid_extents::ids_json};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::collections::BTreeSet;

impl Database {
    /// [`Self::set_planner_excluded`] on `conn`, a plain connection or the transaction of the
    /// caller. Returns whether a mark was inserted or deleted. `updated_at` stays, because the
    /// design itself does not change.
    ///
    /// # Errors
    ///
    /// As [`Self::set_planner_excluded`].
    pub fn set_planner_excluded_conn(
        conn: &Connection,
        entry_id: i64,
        excluded: bool,
    ) -> Result<bool> {
        let changed = if excluded {
            conn.execute(
                "INSERT OR IGNORE INTO diagram_planner_exclusions (entry_id) VALUES (?1)",
                params![entry_id],
            )
            .with_context(|| {
                format!("Failed to exclude diagram entry {entry_id} from the planner")
            })?
        } else {
            conn.execute(
                "DELETE FROM diagram_planner_exclusions WHERE entry_id = ?1",
                params![entry_id],
            )
            .with_context(|| {
                format!("Failed to include diagram entry {entry_id} in the planner")
            })?
        };
        Ok(changed == 1)
    }

    /// Marks `entry_id` as excluded from the Rough Planner (`excluded == true`) or lets
    /// the planner use it again (`excluded == false`).
    ///
    /// Excluding a design that is already excluded, and restoring one that is not, are
    /// both no-ops that succeed. Excluding an `entry_id` that names no design fails
    /// through the table's `FOREIGN KEY`; restoring one succeeds, since there is nothing
    /// to remove.
    ///
    /// Deliberately does NOT bump `diagram_entries.updated_at` (see
    /// [`Self::set_diagram_ignored`], which makes the same choice): that column is the
    /// revision stamp the mesh cache, the preview and tilt-curve compare-and-swap
    /// writes and every mirror's refetch key on, and the exclusion mark changes nothing
    /// they depend on. Bumping it would invalidate cached renders and re-trigger syncs
    /// for a design whose recorded content did not change.
    ///
    /// # Errors
    ///
    /// Returns an error if the `INSERT` or `DELETE` fails, including when excluding an
    /// `entry_id` that matches no `diagram_entries` row.
    pub fn set_planner_excluded(&self, entry_id: i64, excluded: bool) -> Result<()> {
        Self::set_planner_excluded_conn(&self.conn, entry_id, excluded).map(|_| ())
    }

    /// [`Self::set_planner_excluded`] for every id of `entry_ids` in ONE transaction: either
    /// every mark changes or, when one write fails (an id that names no design), none does
    ///
    /// # Errors
    ///
    /// As [`Self::set_planner_excluded`]; the transaction is rolled back then.
    pub fn set_planner_excluded_many(&self, entry_ids: &[i64], excluded: bool) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the planner exclusion transaction")?;
        for &entry_id in entry_ids {
            Self::set_planner_excluded_conn(&tx, entry_id, excluded)?;
        }
        tx.commit()
            .context("Failed to commit the planner exclusion transaction")
    }

    /// The id of every design excluded from the Rough Planner, ascending.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn planner_excluded_ids(&self) -> Result<BTreeSet<i64>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached("SELECT entry_id FROM diagram_planner_exclusions ORDER BY entry_id")
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| row.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<BTreeSet<i64>>>()
                }),
            BTreeSet::new(),
        )
        .context("Failed to read the planner exclusions")
    }

    /// The members of `entry_ids` that are excluded from the Rough Planner, ascending.
    /// Ids that are not excluded, and ids that match no design, are absent from the
    /// result; an empty `entry_ids` returns an empty set without querying.
    ///
    /// ONE query however many ids there are: the ids travel as a single JSON array bound
    /// to `json_each`, the way [`Self::tags_for_entries`] does it, so a whole page of
    /// library rows (or a whole catalogue) needs no chunking.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn planner_excluded_among(&self, entry_ids: &[i64]) -> Result<BTreeSet<i64>> {
        if entry_ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT entry_id FROM diagram_planner_exclusions
                     WHERE entry_id IN (SELECT value FROM json_each(?1))
                     ORDER BY entry_id",
                )
                .and_then(|mut stmt| {
                    stmt.query_map(params![ids_json(entry_ids)], |row| row.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<BTreeSet<i64>>>()
                }),
            BTreeSet::new(),
        )
        .context("Failed to read the planner exclusions lookup")
    }
}
