//! The cached working-resolution photos (`rough_colour_photo`) and the stone pose choices
//! (`stone_pose_choice`) of a saved rough plan: the two tables of [`super`] that hold rows per
//! view or per stone. The module doc of [`super`] says why they have no foreign keys and what a
//! read-only database answers.

use super::collect_skipping_damaged;
#[cfg(test)]
use super::upsert_photo;
use crate::{
    db::sqlite::{
        Database,
        preview_axis::{tolerate_missing_table, u32_col},
    },
    model::zoning::{RoughColourPhotoMeta, RoughColourPhotoRow, StonePoseChoiceRow},
};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

impl Database {
    // ---- rough_colour_photo -------------------------------------------------------------

    /// Stores (inserts or replaces) one working-resolution image of a plan, on its own and
    /// outside any transaction: the other views and the colour stay as they are. The app stores
    /// a colour with its photos through [`Self::replace_rough_colour`], which is atomic.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails or the image is longer than 64 MiB.
    #[cfg(test)]
    pub(in crate::db::sqlite) fn save_rough_colour_photo(
        &self,
        row: &RoughColourPhotoRow,
    ) -> Result<()> {
        upsert_photo(&self.conn, row)
    }

    /// One stored image, bytes included, or `None` when it is not stored.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored size is out of range.
    pub fn load_rough_colour_photo(
        &self,
        plan_id: i64,
        view: u32,
        kind: &str,
    ) -> Result<Option<RoughColourPhotoRow>> {
        tolerate_missing_table(
            self.conn
                .query_row(
                    "SELECT width, height, encoding, data_blob
                     FROM rough_colour_photo WHERE plan_id = ?1 AND view = ?2 AND kind = ?3",
                    params![plan_id, i64::from(view), kind],
                    |row| {
                        Ok(RoughColourPhotoRow {
                            plan_id,
                            view,
                            kind: kind.to_string(),
                            width: u32_col(row, 0)?,
                            height: u32_col(row, 1)?,
                            encoding: row.get(2)?,
                            data: row.get(3)?,
                        })
                    },
                )
                .optional(),
            None,
        )
        .with_context(|| format!("Failed to read the {kind} image of view {view}"))
    }

    /// Every image stored for `plan_id` without its bytes, ordered by view then kind. A row whose
    /// stored size or view is out of range is left out and logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn list_rough_colour_photos(&self, plan_id: i64) -> Result<Vec<RoughColourPhotoMeta>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT view, kind, width, height, encoding, length(data_blob)
                     FROM rough_colour_photo WHERE plan_id = ?1 ORDER BY view, kind",
                )
                .and_then(|mut stmt| {
                    let rows = stmt.query_map(params![plan_id], |row| {
                        let byte_len: i64 = row.get(5)?;
                        Ok(RoughColourPhotoMeta {
                            plan_id,
                            view: u32_col(row, 0)?,
                            kind: row.get(1)?,
                            width: u32_col(row, 2)?,
                            height: u32_col(row, 3)?,
                            encoding: row.get(4)?,
                            byte_len: u64::try_from(byte_len).unwrap_or(0),
                        })
                    })?;
                    collect_skipping_damaged(rows, "photo listing")
                }),
            Vec::new(),
        )
        .context("Failed to read the photo listing")
    }

    /// Removes every stored image of `plan_id`; the colour itself stays.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete_rough_colour_photos(&self, plan_id: i64) -> Result<usize> {
        tolerate_missing_table(
            self.conn.execute(
                "DELETE FROM rough_colour_photo WHERE plan_id = ?1",
                params![plan_id],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete the images of plan {plan_id}"))
    }

    // ---- stone_pose_choice --------------------------------------------------------------

    /// Records the pose of one stone of a plan's layout.
    ///
    /// Stone `stone_index` of layout `layout_index` of plan `plan_id` uses pose `pose`. Pose `0`
    /// (the canonical pose) removes the row instead, so an unset stone and a canonical one are
    /// the same thing.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert or the delete fails.
    pub fn set_stone_pose_choice(
        &self,
        plan_id: i64,
        layout_index: u32,
        stone_index: u32,
        pose: u8,
    ) -> Result<()> {
        if pose == 0 {
            // A row that also carries a free pose, a lock or a Reason keeps those (see
            // `stone_choice_store`).
            self.reset_stone_pose(plan_id, layout_index, stone_index)?;
        } else {
            self.conn
                .execute(
                    "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(plan_id, layout_index, stone_index)
                     DO UPDATE SET pose = excluded.pose",
                    params![
                        plan_id,
                        i64::from(layout_index),
                        i64::from(stone_index),
                        i64::from(pose)
                    ],
                )
                .context("Failed to store a stone pose choice")?;
        }
        Ok(())
    }

    /// The non-canonical pose choices of plan `plan_id`, ordered by layout then stone. A row
    /// whose stored number is out of range is left out and logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn stone_pose_choices(&self, plan_id: i64) -> Result<Vec<StonePoseChoiceRow>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT layout_index, stone_index, pose FROM stone_pose_choice
                     WHERE plan_id = ?1 AND pose <> 0 ORDER BY layout_index, stone_index",
                )
                .and_then(|mut stmt| {
                    let rows = stmt.query_map(params![plan_id], |row| {
                        let pose: i64 = row.get(2)?;
                        Ok(StonePoseChoiceRow {
                            layout_index: u32_col(row, 0)?,
                            stone_index: u32_col(row, 1)?,
                            pose: u8::try_from(pose)
                                .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(2, pose))?,
                        })
                    })?;
                    collect_skipping_damaged(rows, "pose choice listing")
                }),
            Vec::new(),
        )
        .context("Failed to read the pose choice listing")
    }

    /// Removes every pose choice of `plan_id` (all stones back to the canonical pose).
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn clear_stone_pose_choices(&self, plan_id: i64) -> Result<usize> {
        tolerate_missing_table(
            self.conn.execute(
                "DELETE FROM stone_pose_choice WHERE plan_id = ?1",
                params![plan_id],
            ),
            0,
        )
        .with_context(|| format!("Failed to clear the pose choices of plan {plan_id}"))
    }
}
