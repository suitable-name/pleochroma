//! The cutter's full choice for a stone of a saved rough plan: pose, free pose, lock, Reason.
//!
//! The pose lives in the `stone_pose_choice` table of `zoning_store`. Three NULLABLE columns
//! extend it, added by a guarded `ALTER TABLE`
//! ([`Database::migrate_stone_choice_columns`], called by `migrate_zoning_tables`):
//!
//! | column | content |
//! |---|---|
//! | `free_pose_json` | a free pose (centre, axes, scale) as application-owned JSON, or NULL |
//! | `locked` | 1 when the stone is locked, else NULL |
//! | `reason` | the cutter's Reason, or NULL |
//!
//! A pose-only row keeps all three NULL, so it is what an older build wrote, and an older build
//! opens the file unchanged: it never reads the columns, and its own INSERT leaves them NULL. A
//! row whose pose is `0` stays when it carries a free pose, a lock or a Reason (`pose = 0` is the
//! canonical pose), and is removed when it carries nothing.

use super::{
    Database,
    preview_axis::{tolerate_missing_table, u32_col},
};
use crate::model::zoning::StoneChoiceRow;
use anyhow::{Context, Result};
use rusqlite::params;

/// The nullable columns added to `stone_pose_choice`, with their `ALTER TABLE` text.
const CHOICE_COLUMNS: [(&str, &str); 4] = [
    (
        "free_pose_json",
        "ALTER TABLE stone_pose_choice ADD COLUMN free_pose_json TEXT",
    ),
    (
        "locked",
        "ALTER TABLE stone_pose_choice ADD COLUMN locked INTEGER",
    ),
    (
        "reason",
        "ALTER TABLE stone_pose_choice ADD COLUMN reason TEXT",
    ),
    // The pose the colour wizard chose, apart from the planner's own `pose`. NULL is a row
    // an older build wrote, whose one pose counts as the wizard's alone.
    (
        "wizard_pose",
        "ALTER TABLE stone_pose_choice ADD COLUMN wizard_pose INTEGER",
    ),
];

impl Database {
    /// Adds the nullable choice columns to `stone_pose_choice` when it lacks them.
    ///
    /// Idempotent; called by `migrate_zoning_tables`, after the table exists.
    ///
    /// # Errors
    ///
    /// Returns an error if an `ALTER TABLE` fails.
    pub(in crate::db::sqlite) fn migrate_stone_choice_columns(&self) -> Result<()> {
        for (column, sql) in CHOICE_COLUMNS {
            if !Self::column_exists(&self.conn, "stone_pose_choice", column)? {
                self.conn
                    .execute(sql, [])
                    .with_context(|| format!("Failed to add the {column} column"))?;
            }
        }
        Ok(())
    }

    /// Sets the colour wizard's pose of one stone back to the canonical one. Only the
    /// wizard's slot is cleared: the planner's own box pose, free pose, lock and Reason of the
    /// stone stay. The row is removed when nothing is left in it.
    ///
    /// # Errors
    ///
    /// Returns an error if the update or the delete fails.
    pub(in crate::db::sqlite) fn reset_stone_pose(
        &self,
        plan_id: i64,
        layout_index: u32,
        stone_index: u32,
    ) -> Result<()> {
        let (layout, stone) = (i64::from(layout_index), i64::from(stone_index));
        self.conn
            .execute(
                // A row an older build wrote (NULL `wizard_pose`) holds the
                // wizard's pose in `pose`, so clearing the wizard's slot clears it too; left in
                // `pose` it would read as a planner choice.
                "UPDATE stone_pose_choice
                 SET pose = CASE WHEN wizard_pose IS NULL THEN 0 ELSE pose END, wizard_pose = 0
                 WHERE plan_id = ?1 AND layout_index = ?2 AND stone_index = ?3",
                params![plan_id, layout, stone],
            )
            .context("Failed to reset a stone pose")?;
        self.delete_empty_stone_row(plan_id, layout, stone)
    }

    /// Stores the colour wizard's non-canonical pose of one stone, apart from the
    /// planner's own pose of the stone, which is left as it is.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails.
    pub(in crate::db::sqlite) fn set_wizard_pose(
        &self,
        plan_id: i64,
        layout_index: u32,
        stone_index: u32,
        pose: u8,
    ) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose, wizard_pose)
                 VALUES (?1, ?2, ?3, 0, ?4)
                 ON CONFLICT(plan_id, layout_index, stone_index)
                 DO UPDATE SET wizard_pose = excluded.wizard_pose",

                params![
                    plan_id,
                    i64::from(layout_index),
                    i64::from(stone_index),
                    i64::from(pose)
                ],
            )
            .context("Failed to store a stone pose choice")?;
        Ok(())
    }

    /// Removes the row of a stone that says nothing in either slot.
    fn delete_empty_stone_row(&self, plan_id: i64, layout: i64, stone: i64) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM stone_pose_choice
                 WHERE plan_id = ?1 AND layout_index = ?2 AND stone_index = ?3
                   AND pose = 0 AND free_pose_json IS NULL AND locked IS NULL AND reason IS NULL
                   AND COALESCE(wizard_pose, 0) = 0",
                params![plan_id, layout, stone],
            )
            .context("Failed to clear a stone pose choice")?;
        Ok(())
    }

    /// Stores the full choice `row` for a stone of plan `plan_id` (inserts or replaces).
    ///
    /// A row that says nothing ([`StoneChoiceRow::is_default`]) removes the stone's row
    /// instead, so an unset stone and a default one are the same thing.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert or the delete fails (a read-only database, say).
    pub fn set_stone_choice(&self, plan_id: i64, row: &StoneChoiceRow) -> Result<()> {
        let (layout, stone) = (i64::from(row.layout_index), i64::from(row.stone_index));
        if row.is_default() {
            // The planner's slot is emptied; the colour wizard's pose of the stone stays.
            self.conn
                .execute(
                    "UPDATE stone_pose_choice
                     SET pose = 0, free_pose_json = NULL, locked = NULL, reason = NULL
                     WHERE plan_id = ?1 AND layout_index = ?2 AND stone_index = ?3",
                    params![plan_id, layout, stone],
                )
                .context("Failed to clear a stone choice")?;
            return self.delete_empty_stone_row(plan_id, layout, stone);
        }
        // A new row is the planner's alone (`wizard_pose` 0); on a row an older build wrote the
        // old pose moves to the wizard's slot before the planner's pose replaces it.
        self.conn
            .execute(
                "INSERT INTO stone_pose_choice
                    (plan_id, layout_index, stone_index, pose, free_pose_json, locked, reason,
                     wizard_pose)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
                 ON CONFLICT(plan_id, layout_index, stone_index) DO UPDATE SET
                    wizard_pose = COALESCE(wizard_pose, pose),
                    pose = excluded.pose,
                    free_pose_json = excluded.free_pose_json,
                    locked = excluded.locked,
                    reason = excluded.reason",
                params![
                    plan_id,
                    layout,
                    stone,
                    i64::from(row.pose),
                    row.free_pose_json,
                    row.locked.then_some(1_i64),
                    (!row.reason.is_empty()).then_some(row.reason.as_str()),
                ],
            )
            .context("Failed to store a stone choice")?;
        Ok(())
    }

    /// Every stone choice of plan `plan_id`, ordered by layout then stone: the stones with a
    /// non-canonical pose, a free pose, a lock or a Reason. Empty when the table does not exist
    /// (a read-only file this build has not opened yet); a table without the choice columns
    /// answers with its poses alone.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored value is out of range.
    pub fn stone_choices(&self, plan_id: i64) -> Result<Vec<StoneChoiceRow>> {
        let list = |sql: &str| -> rusqlite::Result<Vec<StoneChoiceRow>> {
            let mut stmt = self.conn.prepare_cached(sql)?;
            stmt.query_map(params![plan_id], |row| {
                let pose: i64 = row.get(2)?;
                let locked: Option<i64> = row.get(4)?;
                let reason: Option<String> = row.get(5)?;
                Ok(StoneChoiceRow {
                    layout_index: u32_col(row, 0)?,
                    stone_index: u32_col(row, 1)?,
                    pose: u8::try_from(pose)
                        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(2, pose))?,
                    free_pose_json: row.get(3)?,
                    locked: locked.is_some_and(|value| value != 0),
                    reason: reason.unwrap_or_default(),
                })
            })?
            .collect()
        };
        // The query runs as it is, with no look at `sqlite_master` first. Only when it fails is
        // the table's layout asked (never the wording of the error): a table of the older layout
        // is read in the second form, and a table that does not exist reads as no choices.
        let extended = list(
            "SELECT layout_index, stone_index, pose, free_pose_json, locked, reason
             FROM stone_pose_choice WHERE plan_id = ?1
               AND (pose <> 0 OR free_pose_json IS NOT NULL OR locked IS NOT NULL
                    OR reason IS NOT NULL)
               AND (wizard_pose IS NOT NULL OR free_pose_json IS NOT NULL
                    OR locked IS NOT NULL OR reason IS NOT NULL)
             ORDER BY layout_index, stone_index",
        );
        // A legacy row (NULL `wizard_pose`, nothing else set) holds a pose an older build wrote
        // for the colour wizard: it is the wizard's alone, never a planner choice.
        let rows = match extended {
            // A table of the oldest layout has only such poses: no planner choice at all.
            Err(_) if self.stone_pose_choice_is_legacy() => Ok(Vec::new()),
            // A file with the choice columns but not migrated to `wizard_pose` yet.
            Err(_) if self.stone_pose_choice_lacks_wizard_pose() => list(
                "SELECT layout_index, stone_index, pose, free_pose_json, locked, reason
                 FROM stone_pose_choice WHERE plan_id = ?1
                   AND (free_pose_json IS NOT NULL OR locked IS NOT NULL OR reason IS NOT NULL)
                 ORDER BY layout_index, stone_index",
            ),
            other => other,
        };
        tolerate_missing_table(rows, Vec::new())
            .with_context(|| format!("Failed to read the stone choices of plan {plan_id}"))
    }

    /// Whether `stone_pose_choice` exists with its pose columns but without one of the later
    /// `free_pose_json`, `locked` or `reason` columns: the layout an older build wrote. Read from
    /// the schema; a table that does not exist, or a schema that cannot be read, is not that
    /// layout.
    pub(in crate::db::sqlite) fn stone_pose_choice_is_legacy(&self) -> bool {
        Self::column_names(&self.conn, "stone_pose_choice").is_ok_and(|columns| {
            let has = |name: &str| columns.iter().any(|column| column == name);
            has("layout_index")
                && has("stone_index")
                && has("pose")
                && !(has("free_pose_json") && has("locked") && has("reason"))
        })
    }

    /// Whether `stone_pose_choice` exists with its pose column but without `wizard_pose`:
    /// a file this build has not migrated yet (a read-only one). Its one pose counts as the
    /// colour wizard's.
    pub(in crate::db::sqlite) fn stone_pose_choice_lacks_wizard_pose(&self) -> bool {
        Self::column_names(&self.conn, "stone_pose_choice").is_ok_and(|columns| {
            let has = |name: &str| columns.iter().any(|column| column == name);
            has("pose") && !has("wizard_pose")
        })
    }
}
