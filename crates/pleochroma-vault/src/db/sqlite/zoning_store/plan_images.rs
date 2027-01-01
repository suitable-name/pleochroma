//! The cached working-resolution photos (`rough_colour_photo`) and the stone pose choices
//! (`stone_pose_choice`) of a saved rough plan: the two tables of [`super`] that hold rows per
//! view or per stone. The module doc of [`super`] says why they have no foreign keys and what a
//! read-only database answers.

use crate::{
    db::sqlite::{
        Database,
        preview_axis::{collect_skipping_damaged, tolerate_missing_table, u32_col},
    },
    model::zoning::{RoughColourPhotoMeta, RoughColourPhotoRow, StonePoseChoiceRow},
};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

impl Database {
    // ---- rough color photo --------------------------------------------------------------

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

    /// The images stored for `plan_id` whose view `wanted` accepts, bytes included, ordered by
    /// view then kind. One statement serves all of them; a view that is not wanted has nothing
    /// else of its row read. A wanted row whose stored size or view is out of range is left out
    /// and logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn rough_colour_photos_where(
        &self,
        plan_id: i64,
        wanted: impl Fn(u32) -> bool,
    ) -> Result<Vec<RoughColourPhotoRow>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT view, kind, width, height, encoding, data_blob
                     FROM rough_colour_photo WHERE plan_id = ?1 ORDER BY view, kind",
                )
                .and_then(|mut stmt| {
                    let rows = stmt.query_map(params![plan_id], |row| {
                        let view = u32_col(row, 0)?;
                        if !wanted(view) {
                            return Ok(None);
                        }
                        Ok(Some(RoughColourPhotoRow {
                            plan_id,
                            view,
                            kind: row.get(1)?,
                            width: u32_col(row, 2)?,
                            height: u32_col(row, 3)?,
                            encoding: row.get(4)?,
                            data: row.get(5)?,
                        }))
                    })?;
                    collect_skipping_damaged(rows, "photo rows")
                }),
            Vec::new(),
        )
        .map(|rows| rows.into_iter().flatten().collect())
        .context("Failed to read the photos")
    }

    // ---- best_color_plan ----------------------------------------------------------------

    /// Whether the cutter chose "Best Color" for plan `plan_id`. Stored poses of the color
    /// wizard say so as well: a library may hold them without this table.
    ///
    /// # Errors
    ///
    /// Returns an error if a query fails.
    pub fn plan_best_color(&self, plan_id: i64) -> Result<bool> {
        let row = tolerate_missing_table(
            self.conn
                .query_row(
                    "SELECT 1 FROM best_color_plan WHERE plan_id = ?1",
                    params![plan_id],
                    |_| Ok(()),
                )
                .optional(),
            None,
        )
        .with_context(|| format!("Failed to read the stone orientation of plan {plan_id}"))?;
        Ok(row.is_some() || !self.stone_pose_choices(plan_id)?.is_empty())
    }

    // ---- stone_pose_choice --------------------------------------------------------------

    /// Records the colour wizard's pose of one stone of a plan's layout (its own slot,
    /// apart from the pose the planner chose for the stone, see `set_stone_choice`).
    ///
    /// Stone `stone_index` of layout `layout_index` of plan `plan_id` uses pose `pose`. Pose `0`
    /// (the canonical pose) clears the wizard's pose (and the row when it holds nothing else), so
    /// an unset stone and a canonical one are the same thing.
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
            self.set_wizard_pose(plan_id, layout_index, stone_index, pose)?;
        }
        Ok(())
    }

    /// The colour wizard's non-canonical pose choices of plan `plan_id`, ordered by layout then
    /// stone. A row an older build wrote (no wizard slot, NULL) holds one pose that counts
    /// as the wizard's too. A row whose stored number is out of range is left out and logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn stone_pose_choices(&self, plan_id: i64) -> Result<Vec<StonePoseChoiceRow>> {
        let list = |sql: &str| -> rusqlite::Result<Vec<StonePoseChoiceRow>> {
            let mut stmt = self.conn.prepare_cached(sql)?;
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
        };
        let current = list(
            "SELECT layout_index, stone_index, COALESCE(wizard_pose, pose) FROM stone_pose_choice
             WHERE plan_id = ?1 AND COALESCE(wizard_pose, pose) <> 0
             ORDER BY layout_index, stone_index",
        );
        let rows = match current {
            Err(_) if self.stone_pose_choice_lacks_wizard_pose() => list(
                "SELECT layout_index, stone_index, pose FROM stone_pose_choice
                 WHERE plan_id = ?1 AND pose <> 0 ORDER BY layout_index, stone_index",
            ),
            other => other,
        };
        tolerate_missing_table(rows, Vec::new()).context("Failed to read the pose choice listing")
    }
}
