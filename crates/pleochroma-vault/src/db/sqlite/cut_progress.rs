//! Storage for `design_cut_progress`: the steps of a design a cutter marked done.
//!
//! Kept per design UUID. See `DESIGN_CUT_PROGRESS_TABLE_SQL`
//! (in `super::migrations::schema`) for the schema, and `crate::model::cut_progress` for the model.
//!
//! None of this touches `diagram_entries`.

use super::{Database, preview_axis::tolerate_missing_table};
use crate::model::{cut_progress::CutProgressMark, design_key::require_design_uuid};
use anyhow::{Context, Result, bail};
use rusqlite::params;

/// `text` without surrounding spaces.
///
/// # Errors
///
/// Returns an error when nothing is left; `what` names the field in the message.
fn non_blank(text: &str, what: &str) -> Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        bail!("The {what} must not be blank");
    }
    Ok(trimmed.to_string())
}

impl Database {
    /// Marks step `step_key` of the design with UUID `design_uuid` as done at `done_at`
    /// (Unix seconds), remembering `step_signature`, the fingerprint of the step's cutting
    /// values at this moment.
    ///
    /// Marking a step that is already marked replaces its signature and time, which is how
    /// a cutter confirms a step again after the design changed.
    ///
    /// # Errors
    ///
    /// Returns an error if `design_uuid` is not a UUID, the step key or signature is
    /// blank, or the write fails.
    pub fn mark_step_done(
        &self,
        design_uuid: &str,
        step_key: &str,
        step_signature: &str,
        done_at: i64,
    ) -> Result<()> {
        let key = require_design_uuid(design_uuid)?;
        let step_key = non_blank(step_key, "step key")?;
        let step_signature = non_blank(step_signature, "step signature")?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO design_cut_progress
                     (design_uuid, step_key, step_signature, done_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![key, step_key, step_signature, done_at],
            )
            .with_context(|| format!("Failed to mark step '{step_key}' of design {key} as done"))?;
        Ok(())
    }

    /// Runs `writes` as one group. If a write or the final release fails, rolls back
    /// the group without undoing earlier work in a surrounding transaction.
    ///
    /// # Errors
    ///
    /// Returns the write or savepoint error, with additional context if rollback fails.
    pub fn cut_progress_atomically<T>(&self, writes: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let outermost = self.conn.is_autocommit();
        self.conn
            .execute_batch("SAVEPOINT cut_progress_group")
            .context("Failed to start a group of cutting-progress writes")?;
        let result = writes(self).and_then(|value| {
            self.conn
                .execute_batch("RELEASE cut_progress_group")
                .context("Failed to finish a group of cutting-progress writes")?;
            Ok(value)
        });
        result.map_err(|error| {
            // A failed outer RELEASE can leave the transaction open. Roll it back
            // directly so cleanup never needs to retry that commit.
            if self.conn.is_autocommit() {
                return error;
            }
            let rollback = if outermost {
                "ROLLBACK"
            } else {
                "ROLLBACK TO cut_progress_group; RELEASE cut_progress_group"
            };
            match self.conn.execute_batch(rollback) {
                Ok(()) => error,
                Err(cleanup) => error.context(format!(
                    "Failed to roll back cutting-progress writes ({cleanup})"
                )),
            }
        })
    }

    /// Removes the done mark of step `step_key`. Returns how many rows were deleted: 0
    /// when the step was not marked, which is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if `design_uuid` is not a UUID or the `DELETE` fails.
    pub fn unmark_step(&self, design_uuid: &str, step_key: &str) -> Result<usize> {
        let key = require_design_uuid(design_uuid)?;
        self.conn
            .execute(
                "DELETE FROM design_cut_progress WHERE design_uuid = ?1 AND step_key = ?2",
                params![key, step_key.trim()],
            )
            .with_context(|| format!("Failed to unmark step '{step_key}' of design {key}"))
    }

    /// Every step of the design with UUID `design_uuid` that is marked done, oldest mark
    /// first (`done_at`, then step key).
    ///
    /// # Errors
    ///
    /// Returns an error if `design_uuid` is not a UUID or the query fails.
    pub fn cut_progress(&self, design_uuid: &str) -> Result<Vec<CutProgressMark>> {
        let key = require_design_uuid(design_uuid)?;
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT step_key, step_signature, done_at
                     FROM design_cut_progress
                     WHERE design_uuid = ?1
                     ORDER BY done_at, step_key",
                )
                .and_then(|mut stmt| {
                    stmt.query_map(params![key], |row| {
                        Ok(CutProgressMark {
                            step_key: row.get(0)?,
                            step_signature: row.get(1)?,
                            done_at: row.get(2)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .with_context(|| format!("Failed to read the cutting progress of design {key}"))
    }

    /// Removes every done mark of the design with UUID `design_uuid`. Returns how many
    /// rows were deleted.
    ///
    /// # Errors
    ///
    /// Returns an error if `design_uuid` is not a UUID or the `DELETE` fails.
    pub fn clear_cut_progress(&self, design_uuid: &str) -> Result<usize> {
        let key = require_design_uuid(design_uuid)?;
        self.conn
            .execute(
                "DELETE FROM design_cut_progress WHERE design_uuid = ?1",
                params![key],
            )
            .with_context(|| format!("Failed to clear the cutting progress of design {key}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, Result};

    const DESIGN: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";

    #[test]
    fn failed_release_restores_marks_and_allows_retry() -> Result<()> {
        let db = Database::new(Some(":memory:"))?;
        db.mark_step_done(DESIGN, "tier-1", "legacy", 10)?;
        let prior = db.cut_progress(DESIGN)?;
        db.conn.execute_batch(
            "CREATE TEMP TABLE parents (id INTEGER PRIMARY KEY);
             CREATE TEMP TABLE children (
                 parent_id INTEGER REFERENCES parents(id) DEFERRABLE INITIALLY DEFERRED
             );",
        )?;

        let error = db
            .cut_progress_atomically(|group| {
                group.mark_step_done(DESIGN, "tier-1", "upgraded", 10)?;
                group
                    .conn
                    .execute("INSERT INTO children VALUES (1)", [])
                    .expect("foreign key enforcement is deferred until release");
                Ok(())
            })
            .expect_err("the deferred constraint must fail at release");
        assert_eq!(
            error
                .downcast_ref::<rusqlite::Error>()
                .and_then(rusqlite::Error::sqlite_extended_error_code),
            Some(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY)
        );
        assert_eq!(db.cut_progress(DESIGN)?, prior);
        assert!(db.conn.is_autocommit());

        db.cut_progress_atomically(|group| group.mark_step_done(DESIGN, "tier-1", "upgraded", 10))?;
        assert!(db.conn.is_autocommit());
        assert_eq!(db.cut_progress(DESIGN)?[0].step_signature, "upgraded");
        Ok(())
    }

    #[test]
    fn failed_nested_write_keeps_the_callers_transaction_open() -> Result<()> {
        let db = Database::new(Some(":memory:"))?;
        let outer = db.conn.unchecked_transaction()?;
        db.mark_step_done(DESIGN, "tier-1", "original", 10)?;
        let prior = db.cut_progress(DESIGN)?;
        let error = db
            .cut_progress_atomically(|group| {
                group.clear_cut_progress(DESIGN)?;
                group.mark_step_done(DESIGN, "tier-2", "", 20)
            })
            .expect_err("a blank signature must fail");
        assert_eq!(error.to_string(), "The step signature must not be blank");
        assert!(!db.conn.is_autocommit());
        outer.commit()?;
        assert_eq!(db.cut_progress(DESIGN)?, prior);
        Ok(())
    }
}
