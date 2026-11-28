//! Storage for `diagram_frosting`: the frosted tiers and facets of a library design.
//!
//! `.asc` has no notation for frosting, so a design imported from a `.gcs` file (or saved
//! from the editor) keeps it here, keyed by `entry_id` and the tier's position in the design's
//! schedule. See [`Database::migrate_diagram_frosting_table`] for the schema, and
//! `crate::model::frosting` for the model.
//!
//! Like `diagram_planner_exclusions` this is a side table cascading off `diagram_entries`:
//! writing it never touches the entry row or its `updated_at`, and a `diagram_details`
//! re-sync leaves it alone. A caller that replaces a design's geometry replaces its frosting
//! with [`Database::set_diagram_frosting`] in the same step.

use super::{
    Database, migrations::DIAGRAM_FROSTING_TABLE_SQL, preview_axis::tolerate_missing_table,
};
use crate::model::frosting::{StoredTierFrosting, normalised};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
use tracing::warn;

/// `slots` as the comma-separated text the table stores (`""` for a whole tier).
fn slots_text(slots: &[u32]) -> String {
    slots
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// The slots `text` lists; `None` when a token is not a number. A blank text is the whole
/// tier (an empty list), so a list with a damaged token is refused instead of reduced: the
/// reduced list would frost more of the tier than the row ever said.
fn slots_from_text(text: &str) -> Option<Vec<u32>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|token| token.trim().parse().ok())
        .collect()
}

/// The frosting row `(tier, facet_slots)` of design `entry_id` as the model holds it. A row
/// whose tier is outside the `u32` range, or whose slot list has a token that is not a number,
/// is damaged: it is logged and skipped, never widened and never an error, so one damaged row
/// does not block opening the design.
fn row_of(entry_id: i64, tier: i64, slots: &str) -> Option<StoredTierFrosting> {
    let Ok(tier) = u32::try_from(tier) else {
        warn!(
            "a frosting row of entry {entry_id} has the tier {tier}, which is out of range, and is skipped"
        );
        return None;
    };
    let Some(facets) = slots_from_text(slots) else {
        warn!(
            "the frosting row of tier {tier} of entry {entry_id} lists {slots:?}, which is not a list of slots, and is skipped"
        );
        return None;
    };
    Some(StoredTierFrosting { tier, facets })
}

/// Replaces the frosting of design `entry_id` on `conn`, which must be inside a transaction (the
/// delete and the inserts are one change): [`Database::set_diagram_frosting`]'s body, shared
/// with [`Database::save_design_with_extras`], which runs it in its own transaction.
pub(super) fn write_diagram_frosting(
    conn: &Connection,
    entry_id: i64,
    frosting: &[StoredTierFrosting],
) -> Result<()> {
    let rows = normalised(frosting.to_vec());
    conn.execute(
        "DELETE FROM diagram_frosting WHERE entry_id = ?1",
        params![entry_id],
    )
    .with_context(|| format!("Failed to clear the frosting of diagram entry {entry_id}"))?;
    for row in &rows {
        conn.execute(
            "INSERT INTO diagram_frosting (entry_id, tier, facet_slots) VALUES (?1, ?2, ?3)",
            params![entry_id, row.tier, slots_text(&row.facets)],
        )
        .with_context(|| {
            format!(
                "Failed to store the frosting of tier {} of diagram entry {entry_id}",
                row.tier
            )
        })?;
    }
    Ok(())
}

impl Database {
    /// Creates `diagram_frosting` for a database created before a library design could keep
    /// the frosting its `.gcs` file (or its design file) states.
    ///
    /// Keyed by `entry_id`, cascading off `diagram_entries`, for the reasons given on
    /// [`Self::migrate_planner_exclusion_table`]. Adds nothing to any existing table, so
    /// every design that predates it reads as unfrosted, which is the only sound reading
    /// (`.asc` never stated any). Naturally idempotent via `CREATE TABLE IF NOT EXISTS`.
    ///
    /// # Errors
    ///
    /// Returns an error if creating the table fails.
    pub(in crate::db::sqlite) fn migrate_diagram_frosting_table(&self) -> Result<()> {
        self.conn
            .execute_batch(DIAGRAM_FROSTING_TABLE_SQL)
            .context("Failed to create diagram_frosting table")?;
        Ok(())
    }

    /// Replaces the frosting of design `entry_id` with `frosting`; an empty list makes the
    /// design unfrosted. `frosting` is normalised first (one row per tier, ascending), so
    /// the order and repeats of the list do not matter.
    ///
    /// Deliberately does NOT bump `diagram_entries.updated_at`, for the reason given on
    /// [`Self::set_planner_excluded`]: a caller that replaces the design writes this right
    /// after [`Self::save_design`], which already moved the stamp.
    ///
    /// # Errors
    ///
    /// Returns an error if a write fails, including a non-empty `frosting` for an
    /// `entry_id` that matches no `diagram_entries` row (the table's `FOREIGN KEY`); nothing
    /// is changed in that case.
    pub fn set_diagram_frosting(
        &self,
        entry_id: i64,
        frosting: &[StoredTierFrosting],
    ) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the frosting transaction")?;
        write_diagram_frosting(&tx, entry_id, frosting)?;
        tx.commit()
            .with_context(|| format!("Failed to store the frosting of diagram entry {entry_id}"))
    }

    /// The frosting of design `entry_id`, tiers ascending; empty for a design without any
    /// (and for an `entry_id` that matches no design).
    ///
    /// A read-only database of a file this build has not opened yet may lack the table
    /// ([`Self::open_read_only`] runs no migration): that reads as unfrosted too.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying query fails.
    pub fn diagram_frosting(&self, entry_id: i64) -> Result<Vec<StoredTierFrosting>> {
        let rows = tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT tier, facet_slots FROM diagram_frosting
                     WHERE entry_id = ?1 ORDER BY tier",
                )
                .and_then(|mut stmt| {
                    stmt.query_map(params![entry_id], |row| {
                        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .with_context(|| format!("Failed to read the frosting of entry {entry_id}"))?;
        Ok(normalised(
            rows.iter()
                .filter_map(|(tier, slots)| row_of(entry_id, *tier, slots))
                .collect(),
        ))
    }

    /// Every frosted design's rows, keyed by entry id, tiers ascending.
    ///
    /// One query instead of one [`Self::diagram_frosting`] per design. Designs without
    /// frosting are absent; the map is empty when the table does not exist (a read-only
    /// database this build has not opened yet), like the per-design read.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying query fails.
    pub fn all_diagram_frosting(&self) -> Result<BTreeMap<i64, Vec<StoredTierFrosting>>> {
        let rows = tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT entry_id, tier, facet_slots FROM diagram_frosting
                     ORDER BY entry_id, tier",
                )
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .context("Failed to read the stored frosting")?;
        let mut by_entry: BTreeMap<i64, Vec<StoredTierFrosting>> = BTreeMap::new();
        for (entry_id, tier, slots) in &rows {
            if let Some(row) = row_of(*entry_id, *tier, slots) {
                by_entry.entry(*entry_id).or_default().push(row);
            }
        }
        Ok(by_entry
            .into_iter()
            .map(|(entry_id, rows)| (entry_id, normalised(rows)))
            .collect())
    }
}
