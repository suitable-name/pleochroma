//! Storage for `diagram_previews` -- see
//! `Database::migrate_diagram_previews_table`'s doc comment (in `super::migrations`)
//! for why this is a side table keyed by `entry_id` rather than columns on
//! `diagram_details`, and `crate::model::preview::PreviewImages` for the read-side
//! shape this module hands back. The material a design's renders are made in (name,
//! stone size, provenance) and the staleness scans that compare it with the stored
//! fingerprints are in `super::preview_material`.

use super::Database;
use crate::model::{
    material_match::{RiPresetCandidate, pick_ri_preset_by},
    preview::PreviewImages,
};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

impl Database {
    /// [`Self::ensure_preview_material_by`] with the tie between equally fitting candidates
    /// broken by a random draw from `random_unit`.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT`/`INSERT ... ON CONFLICT` fails.
    #[cfg(test)]
    pub(super) fn ensure_preview_material(
        &self,
        entry_id: i64,
        target_ri: f64,
        candidates: &[RiPresetCandidate],
        tolerance: f64,
        random_unit: &mut dyn FnMut() -> f64,
    ) -> Result<Option<String>> {
        self.ensure_preview_material_by(entry_id, target_ri, candidates, tolerance, &mut |s| {
            crate::model::material_match::uniform_index(s.len(), random_unit)
        })
    }

    /// Returns `entry_id`'s persisted `preview_material` if one is already on file,
    /// without consulting `candidates`/`tolerance`/`choose` at all. Otherwise picks one via
    /// `crate::model::material_match::pick_ri_preset_by`, with the tie between equally
    /// fitting candidates broken by `choose` (index into the shortlist it is given),
    /// persists it, and returns it. Returns `Ok(None)` only when `candidates` is empty.
    ///
    /// # The "rolled once, reused forever" contract
    ///
    /// The pick itself has no memory -- called twice it can answer differently. This method
    /// makes `preview_material` stable for a design's whole lifetime: the existing-value
    /// check runs first and returns immediately without calling `choose` if found, so a
    /// second call is a cheap read, never a second roll. `choose` is not called either when
    /// the shortlist has at most one entry. `ON CONFLICT ... DO UPDATE SET preview_material
    /// = COALESCE(...)` makes the write race-safe (the existing value wins), and the
    /// read-back returns what actually persisted, so concurrent callers for one `entry_id`
    /// cannot disagree.
    ///
    /// `target_ri` is the design's own refractive index, evaluated by the caller (see
    /// `crate::model::material_match`'s module doc for why evaluating a `GemMaterial`'s
    /// dispersion curve at the sodium D line is the caller's job, not this crate's).
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT`/`INSERT ... ON CONFLICT` fails.
    pub fn ensure_preview_material_by(
        &self,
        entry_id: i64,
        target_ri: f64,
        candidates: &[RiPresetCandidate],
        tolerance: f64,
        choose: &mut dyn FnMut(&[&RiPresetCandidate]) -> usize,
    ) -> Result<Option<String>> {
        if let Some(existing) = self.get_preview_material(entry_id)? {
            return Ok(Some(existing));
        }

        let Some(picked) = pick_ri_preset_by(target_ri, candidates, tolerance, choose) else {
            return Ok(None);
        };

        self.conn
            .execute(
                "INSERT INTO diagram_previews (entry_id, preview_material)
                 VALUES (?1, ?2)
                 ON CONFLICT(entry_id) DO UPDATE SET
                    preview_material = COALESCE(diagram_previews.preview_material, excluded.preview_material)",
                params![entry_id, picked.name],
            )
            .with_context(|| format!("Failed to persist preview_material for entry_id: {entry_id}"))?;

        // Re-read rather than trust `picked.name`: a concurrent call may have won the COALESCE.
        self.get_preview_material(entry_id)
    }

    /// `entry_id`'s persisted `preview_material`, without consulting
    /// [`Self::ensure_preview_material_by`]'s candidate machinery at all -- a plain
    /// read for a caller (e.g. a batch preview scan) that only wants to know what's
    /// already on file.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn get_preview_material(&self, entry_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT preview_material FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .with_context(|| format!("Failed to read preview_material for entry_id: {entry_id}"))?
            .flatten())
    }

    /// Records `front_png`/`top_png` (PNG bytes, independently `None` if that view's
    /// render failed -- see [`crate::model::preview::PreviewImages`]'s doc comment), the
    /// unix-seconds timestamp generation was attempted at, and `params_fingerprint` (what
    /// the render was made with; see [`Self::entry_ids_missing_previews`]). Creates
    /// `entry_id`'s `diagram_previews` row if it doesn't exist yet, or overwrites these
    /// four columns if it does -- `preview_material`, if already set on an existing row,
    /// is left completely untouched (this statement's `ON CONFLICT` clause never mentions
    /// it), so calling this after
    /// [`Self::ensure_preview_material_by`](Database::ensure_preview_material_by) can never
    /// clobber the material that call picked.
    ///
    /// # Compare-and-swap on the design's revision
    ///
    /// A render takes seconds with the database lock released, so the design can be
    /// re-imported, edited or re-synced in between; an unconditional write would then
    /// store a picture of geometry that no longer exists, after the invalidation that
    /// should have removed it already ran. `expected_updated_at` is the
    /// `diagram_entries.updated_at` the caller read together with the record it rendered
    /// ([`Self::entry_updated_at`]); the write happens only while the row still carries
    /// exactly that value (`None` matching a `NULL` stamp). The check and the upsert are
    /// one SQL statement, so nothing can slip between them. The compare sees a change made
    /// through any connection of the file, which is why a picture uses it: the design row is
    /// the one thing every change to the design advances. The solid extents guard their write
    /// with an in-memory counter instead ([`Self::solid_extents_epoch`]).
    ///
    /// Returns `Ok(true)` when the images were stored, and `Ok(false)` -- nothing written
    /// -- when the design changed since `expected_updated_at` was read or no longer
    /// exists. The caller should discard its result: the next scan sees the design as
    /// missing its previews and renders them from the current geometry.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `INSERT ... ON CONFLICT` fails.
    pub fn save_preview_images(
        &self,
        entry_id: i64,
        front_png: Option<&[u8]>,
        top_png: Option<&[u8]>,
        generated_at_unix: i64,
        params_fingerprint: &str,
        expected_updated_at: Option<i64>,
    ) -> Result<bool> {
        let written = self
            .conn
            .execute(
                "INSERT INTO diagram_previews (
                     entry_id, preview_front, preview_top, preview_generated_at, params_fingerprint
                 )
                 SELECT id, ?2, ?3, ?4, ?5 FROM diagram_entries
                 WHERE id = ?1 AND updated_at IS ?6
                 ON CONFLICT(entry_id) DO UPDATE SET
                    preview_front = excluded.preview_front,
                    preview_top = excluded.preview_top,
                    preview_generated_at = excluded.preview_generated_at,
                    params_fingerprint = excluded.params_fingerprint",
                params![
                    entry_id,
                    front_png,
                    top_png,
                    generated_at_unix,
                    params_fingerprint,
                    expected_updated_at
                ],
            )
            .with_context(|| format!("Failed to save preview images for entry_id: {entry_id}"))?;
        Ok(written > 0)
    }

    /// Loads `entry_id`'s cached preview state. A design with no `diagram_previews` row
    /// at all (preview generation never attempted, and
    /// [`Self::ensure_preview_material_by`](Database::ensure_preview_material_by) never
    /// called either) returns [`PreviewImages::default`] -- every field `None` -- not
    /// an error; "no previews yet" is an ordinary, expected state for the large
    /// majority of a freshly-migrated real catalogue, not a failure.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn get_preview_images(&self, entry_id: i64) -> Result<PreviewImages> {
        let row = self
            .conn
            .query_row(
                "SELECT preview_front, preview_top, preview_material, preview_generated_at
                 FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
                |row| {
                    Ok(PreviewImages {
                        front: row.get(0)?,
                        top: row.get(1)?,
                        material: row.get(2)?,
                        generated_at: row.get(3)?,
                    })
                },
            )
            .optional()
            .with_context(|| format!("Failed to load preview images for entry_id: {entry_id}"))?;
        Ok(row.unwrap_or_default())
    }

    /// `entry_id`'s front preview PNG alone: the `preview_front` column without the top
    /// image, the material or the timestamps. `Ok(None)` when the design has no row or
    /// no front image. For a caller that lists many designs and needs one thumbnail each,
    /// where [`Self::get_preview_images`] would read the top blob as well.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn get_front_preview(&self, entry_id: i64) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT preview_front FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()
            .with_context(|| format!("Failed to read the front preview for entry_id: {entry_id}"))?
            .flatten())
    }

    /// Deletes `entry_id`'s entire `diagram_previews` row (images, generation
    /// timestamp, AND the persisted `preview_material` choice), if one exists.
    ///
    /// `diagram_previews` is keyed by `entry_id` and survives a `diagram_details` re-sync,
    /// so images rendered from the old geometry would otherwise describe a design that no
    /// longer exists.
    ///
    /// [`Self::save_design`](Database::save_design) keeps the entry and detail rows in step
    /// but not this table, so whoever replaces a design's geometry or renderer-relevant
    /// metadata (refractive index, gear, facets) calls this afterwards. A render in flight is
    /// covered separately: [`Self::save_preview_images`] refuses its stale write.
    ///
    /// A missing row is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `DELETE` fails.
    pub fn delete_preview_images(&self, entry_id: i64) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
            )
            .with_context(|| format!("Failed to delete preview images for entry_id: {entry_id}"))?;
        Ok(())
    }

    /// Removes everything cached from design `entry_id`'s geometry, in ONE transaction: the
    /// preview images (and the stored material choice and fingerprint of their row), the tilt
    /// curves, the solid extents and the hull. Whoever replaces a design's geometry or
    /// renderer-relevant metadata calls this afterwards, instead of the three deletes
    /// ([`Self::delete_preview_images`], [`Self::delete_tilt_curves`],
    /// [`Self::delete_solid_extents`]) one by one.
    ///
    /// Like [`Self::delete_solid_extents`] it moves [`Self::solid_extents_epoch`] first, so a
    /// measurement that read the old geometry earlier cannot be stored over this invalidation;
    /// a render in flight is covered by [`Self::save_preview_images`]. A design with nothing
    /// cached is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or a `DELETE` fails; nothing
    /// is removed then.
    pub fn invalidate_design_caches(&self, entry_id: i64) -> Result<()> {
        self.extents_epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let tx = self.conn.unchecked_transaction().with_context(|| {
            format!("Failed to start the cache invalidation for entry_id: {entry_id}")
        })?;
        for table in [
            "diagram_previews",
            "diagram_tilt_curves",
            "diagram_solid_extents",
            "diagram_solid_hull",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE entry_id = ?1"),
                params![entry_id],
            )
            .with_context(|| format!("Failed to delete {table} for entry_id: {entry_id}"))?;
        }
        tx.commit().with_context(|| {
            format!("Failed to commit the cache invalidation for entry_id: {entry_id}")
        })
    }
}

#[cfg(test)]
mod tests;
