//! Revision-checked writers of a plan's color, photos and pose choices.
//!
//! A writer reads a revision ([`Database::colour_revision`], [`Database::pose_revision`]),
//! works without any lock, and hands the revision back with its write. The write re-reads the
//! revision inside its own `IMMEDIATE` transaction, so no other connection can commit between
//! the comparison and the write; a difference writes nothing.

use super::{upsert_photo, upsert_rough_colour};
use crate::{
    db::sqlite::Database,
    model::zoning::{
        ColourRevision, PhotoStamp, PoseRevision, PoseWrite, RoughColourPhotoRow, RoughColourRow,
        SavedPlanStamp, StonePoseChoiceRow, StoredColour,
    },
};
use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Refuses photos that belong to another plan than the color row.
fn check_photo_owners(row: &RoughColourRow, photos: &[RoughColourPhotoRow]) -> Result<()> {
    if let Some(stray) = photos.iter().find(|photo| photo.plan_id != row.plan_id) {
        anyhow::bail!(
            "A photo of plan {} cannot be stored with the color of plan {}",
            stray.plan_id,
            row.plan_id
        );
    }
    Ok(())
}

/// Upserts the color row and replaces the plan's photos on `conn` (a transaction).
fn write_colour_with_photos(
    conn: &Connection,
    row: &RoughColourRow,
    photos: &[RoughColourPhotoRow],
) -> Result<()> {
    upsert_rough_colour(conn, row)?;
    conn.execute(
        "DELETE FROM rough_colour_photo WHERE plan_id = ?1",
        params![row.plan_id],
    )
    .with_context(|| format!("Failed to clear the old images of plan {}", row.plan_id))?;
    for photo in photos {
        upsert_photo(conn, photo)?;
    }
    Ok(())
}

/// What identifies the cached photo of `row` without its bytes.
fn photo_stamp(row: &RoughColourPhotoRow) -> PhotoStamp {
    let mut hasher = DefaultHasher::new();
    row.data.hash(&mut hasher);
    PhotoStamp {
        view: row.view,
        kind: row.kind.clone(),
        width: row.width,
        height: row.height,
        encoding: row.encoding.clone(),
        byte_len: u64::try_from(row.data.len()).unwrap_or(u64::MAX),
        digest: hasher.finish(),
    }
}

impl Database {
    /// Replaces the rough color of plan `row.plan_id` AND its cached photos in one transaction,
    /// only while the stored plan, color and photos are still `expected`.
    ///
    /// The color row is upserted, every photo row the plan had is deleted, and `photos` are
    /// inserted. Either all of it happens or none of it: a failure midway (a damaged blob, a full
    /// disk) leaves the previous color with its previous photos, never a new color with a mix
    /// of old and new views. Views the plan had before and `photos` omits are gone afterwards.
    /// Pose choices are not touched.
    ///
    /// Returns the revision after the write, or `None` when the stored data differs from
    /// `expected` (nothing is then changed).
    ///
    /// # Errors
    ///
    /// Returns an error if a photo belongs to another plan than `row`, if a JSON text of `row`
    /// is longer than 16 MiB or a photo longer than 64 MiB, if the caller already holds a
    /// transaction on this connection, or if any statement fails (the transaction is then
    /// rolled back).
    pub fn replace_rough_colour_if_unchanged(
        &self,
        row: &RoughColourRow,
        photos: &[RoughColourPhotoRow],
        expected: &ColourRevision,
    ) -> Result<Option<ColourRevision>> {
        check_photo_owners(row, photos)?;
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .context("Failed to start the checked rough color replacement")?;
        if self.read_colour_revision(row.plan_id)? != *expected {
            return Ok(None);
        }
        write_colour_with_photos(&transaction, row, photos)?;
        let written = self.read_colour_revision(row.plan_id)?;
        transaction
            .commit()
            .context("Failed to commit the checked rough color replacement")?;
        Ok(Some(written))
    }

    /// The stored plan, color and photos of plan `plan_id` as one consistent read.
    ///
    /// # Errors
    ///
    /// Returns an error if a read fails or the caller already holds a transaction on this
    /// connection.
    pub fn colour_revision(&self, plan_id: i64) -> Result<ColourRevision> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Deferred)
            .context("Failed to start reading the rough color revision")?;
        let revision = self.read_colour_revision(plan_id)?;
        transaction
            .commit()
            .context("Failed to finish reading the rough color revision")?;
        Ok(revision)
    }

    /// The stored color of plan `plan_id` and its cached photos from one read transaction, in
    /// which each photo is read once.
    ///
    /// # Errors
    ///
    /// As [`Self::colour_revision`].
    pub fn colour_with_photos(&self, plan_id: i64) -> Result<StoredColour> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Deferred)
            .context("Failed to start reading the rough color")?;
        let mut stamps = Vec::new();
        let mut photos = Vec::new();
        self.each_photo(plan_id, |row| {
            stamps.push(photo_stamp(&row));
            photos.push(row);
        })?;
        let revision = self.revision_of(plan_id, stamps)?;
        transaction
            .commit()
            .context("Failed to finish reading the rough color")?;
        Ok(StoredColour { revision, photos })
    }

    /// The stored plan, color and pose choices of plan `plan_id` as one consistent read.
    ///
    /// # Errors
    ///
    /// As [`Self::colour_revision`].
    pub fn pose_revision(&self, plan_id: i64) -> Result<PoseRevision> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Deferred)
            .context("Failed to start reading the pose revision")?;
        let revision = self.read_pose_revision(plan_id)?;
        transaction
            .commit()
            .context("Failed to finish reading the pose revision")?;
        Ok(revision)
    }

    /// Stores the color wizard's pose of every stone in `choices` and the plan's Stone
    /// Orientation (`best_color`) in one transaction, only while the stored plan, color and pose
    /// choices are still `expected`. Pose `0` clears a choice.
    ///
    /// Answers [`PoseWrite::Stored`] when every row was written, [`PoseWrite::Changed`] when
    /// the stored data differs from `expected` and [`PoseWrite::Withdrawn`] when `still_wanted`
    /// answers `false`; the last two write nothing. `still_wanted` is asked once, directly
    /// before the commit, and not at all when the data changed.
    ///
    /// # Errors
    ///
    /// Returns an error if a read or write fails or the caller already holds a transaction on
    /// this connection; the transaction is then rolled back.
    pub fn set_stone_pose_choices_if_unchanged(
        &self,
        plan_id: i64,
        expected: &PoseRevision,
        choices: &[StonePoseChoiceRow],
        best_color: bool,
        still_wanted: &dyn Fn() -> bool,
    ) -> Result<PoseWrite> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .context("Failed to start storing the pose choices")?;
        if self.read_pose_revision(plan_id)? != *expected {
            return Ok(PoseWrite::Changed);
        }
        for choice in choices {
            self.set_stone_pose_choice(
                plan_id,
                choice.layout_index,
                choice.stone_index,
                choice.pose,
            )?;
        }
        let option = if best_color {
            "INSERT OR IGNORE INTO best_color_plan (plan_id) VALUES (?1)"
        } else {
            "DELETE FROM best_color_plan WHERE plan_id = ?1"
        };
        transaction
            .execute(option, params![plan_id])
            .with_context(|| format!("Failed to store the stone orientation of plan {plan_id}"))?;
        // Dropping the transaction rolls it back.
        if !still_wanted() {
            return Ok(PoseWrite::Withdrawn);
        }
        transaction
            .commit()
            .context("Failed to commit the pose choices")?;
        Ok(PoseWrite::Stored)
    }

    /// The saved plan row as a writer compares it; the list summary is derived and left out.
    fn read_plan_stamp(&self, plan_id: i64) -> Result<Option<SavedPlanStamp>> {
        Ok(self
            .get_saved_rough_plan(plan_id)?
            .map(|plan| SavedPlanStamp {
                updated_at: plan.meta.updated_at,
                payload_version: plan.payload_version,
                payload: plan.payload,
            }))
    }

    /// [`Self::colour_revision`] inside the caller's transaction.
    fn read_colour_revision(&self, plan_id: i64) -> Result<ColourRevision> {
        let mut stamps = Vec::new();
        self.each_photo(plan_id, |row| stamps.push(photo_stamp(&row)))?;
        self.revision_of(plan_id, stamps)
    }

    /// Hands every cached photo of plan `plan_id` to `take`, ordered by view then kind, inside
    /// the caller's transaction. A row the listing leaves out as damaged is not handed over.
    fn each_photo(&self, plan_id: i64, mut take: impl FnMut(RoughColourPhotoRow)) -> Result<()> {
        for meta in self.list_rough_colour_photos(plan_id)? {
            if let Some(photo) = self.load_rough_colour_photo(plan_id, meta.view, &meta.kind)? {
                take(photo);
            }
        }
        Ok(())
    }

    /// The revision of plan `plan_id` whose photos have the stamps `photos`, inside the
    /// caller's transaction.
    fn revision_of(&self, plan_id: i64, photos: Vec<PhotoStamp>) -> Result<ColourRevision> {
        Ok(ColourRevision {
            plan: self.read_plan_stamp(plan_id)?,
            colour: self.load_rough_colour(plan_id)?,
            photos,
        })
    }

    /// [`Self::pose_revision`] inside the caller's transaction.
    fn read_pose_revision(&self, plan_id: i64) -> Result<PoseRevision> {
        Ok(PoseRevision {
            plan: self.read_plan_stamp(plan_id)?,
            colour: self.load_rough_colour(plan_id)?,
            wizard: self.stone_pose_choices(plan_id)?,
            planner: self.stone_choices(plan_id)?,
            best_color: self.plan_best_color(plan_id)?,
        })
    }
}
