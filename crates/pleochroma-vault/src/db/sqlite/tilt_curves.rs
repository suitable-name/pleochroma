//! Storage for `diagram_tilt_curves`, a side table keyed by `entry_id`.
//!
//! The schema reasoning is in `Database::migrate_diagram_tilt_curves_table` (in
//! `super::migrations`); the types encoded here are in `crate::model::tilt_curves` and
//! `crate::model::performance`.
//!
//! A row is keyed by `entry_id` and carries no revision of the design: the revision is checked
//! when a sweep is written ([`Database::save_tilt_curves`]), and a geometry change removes the
//! row by deleting it: [`Database::save_diagram_detail`] does so, in its own transaction, when
//! the angle table it stores differs from the one it replaces (see also
//! [`Database::delete_tilt_curves`] and [`Database::invalidate_design_caches`]). The scan
//! ([`Database::entry_ids_missing_tilt_curves_with`]) believes a stamp only for a record of the
//! exact stored length and the current fingerprint; the search reads whatever record is there.

use super::Database;
use crate::model::{
    performance::{
        Extreme, PerformanceFilter, all_global_extreme_columns, global_extreme_column_name,
    },
    preview::PreviewMaterialState,
    tilt_curves::{TILT_CURVE_BLOB_BYTES, TiltPerformanceCurves},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, ToSql, params, types::ValueRef};
use std::sync::OnceLock;

/// The `INSERT ... ON CONFLICT` of [`Database::save_tilt_curves`], built once.
///
/// `?1` is the entry id (selected from `diagram_entries`, which is also where the revision
/// check reads); the row values follow as `?2..`, and the expected revision is the last
/// parameter. Every column except `entry_id` is overwritten on conflict. The derived columns
/// are located through [`all_global_extreme_columns`] rather than listed here, so their names
/// have a single source.
fn upsert_sql() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        let mut columns: Vec<String> = ["entry_id", "curves", "generated_at", "params_fingerprint"]
            .into_iter()
            .map(str::to_string)
            .collect();
        columns.extend(
            all_global_extreme_columns()
                .map(|(metric, extreme)| global_extreme_column_name(metric, extreme)),
        );
        let values: Vec<String> = (2..=columns.len()).map(|i| format!("?{i}")).collect();
        let update_assignments: Vec<String> = columns[1..]
            .iter()
            .map(|c| format!("{c} = excluded.{c}"))
            .collect();
        format!(
            "INSERT INTO diagram_tilt_curves ({}) SELECT id, {} FROM diagram_entries
             WHERE id = ?1 AND updated_at IS ?{}
             ON CONFLICT(entry_id) DO UPDATE SET {}",
            columns.join(", "),
            values.join(", "),
            columns.len() + 1,
            update_assignments.join(", "),
        )
    })
}

impl Database {
    /// Stores `entry_id`'s full tilt-performance record in one statement.
    ///
    /// Writes the packed curve BLOB ([`TiltPerformanceCurves::to_bytes`]), the generation
    /// time, `params_fingerprint` (what the sweep was computed with; see
    /// [`Self::entry_ids_missing_tilt_curves_with`]) and the six derived global min/max columns
    /// ([`TiltPerformanceCurves::global_extremes`]). The search filters read those columns as
    /// a sound but incomplete SQL-level narrowing step; the exact per-filter test runs in Rust
    /// over the decoded curve.
    ///
    /// All of these columns are written together, so `generated_at IS NOT NULL` means every
    /// derived column is populated too. The search exclusion count relies on that. The `curve_image`
    /// column is never written, since nothing renders a stored graph. It is kept so existing
    /// databases need no rebuild.
    ///
    /// The derived columns are located through
    /// [`crate::model::performance::all_global_extreme_columns`] rather than listed here, so
    /// their names have a single source.
    ///
    /// # Compare-and-swap on the design's revision
    ///
    /// A sweep takes seconds with the database lock released, so the design can be
    /// re-imported, edited or re-synced in between; an unconditional write would then
    /// store curves of geometry that no longer exists, after the invalidation that
    /// should have removed them already ran. `expected_updated_at` is the
    /// `diagram_entries.updated_at` the caller read together with the record it swept
    /// ([`Self::entry_updated_at`]); the write happens only while the row still carries
    /// exactly that value (`None` matching a `NULL` stamp). The check and the upsert are
    /// one SQL statement, so nothing can slip between them.
    ///
    /// Returns `Ok(true)` when the curves were stored, and `Ok(false)` -- nothing
    /// written -- when the design changed since `expected_updated_at` was read or no
    /// longer exists. The caller should discard its result: the next scan sees the
    /// design as missing its curves and sweeps the current geometry.
    ///
    /// # Errors
    ///
    /// Returns an error if any sample of `curves` is not finite (a stored record must
    /// decode again, see [`TiltPerformanceCurves::from_bytes`]), or the underlying
    /// `INSERT ... ON CONFLICT` fails.
    pub fn save_tilt_curves(
        &self,
        entry_id: i64,
        curves: &TiltPerformanceCurves,
        generated_at_unix: i64,
        params_fingerprint: &str,
        expected_updated_at: Option<i64>,
    ) -> Result<bool> {
        ensure!(
            curves.is_finite(),
            "refusing to store tilt curves with a non-finite sample for entry_id: {entry_id}"
        );
        let extremes = curves.global_extremes();

        let mut params: Vec<Box<dyn ToSql>> = vec![
            Box::new(entry_id),
            Box::new(curves.to_bytes()),
            Box::new(generated_at_unix),
            Box::new(params_fingerprint.to_string()),
        ];
        // The same order as the columns of `upsert_sql`.
        for (metric, extreme) in all_global_extreme_columns() {
            let global = extremes.get(metric);
            let value = match extreme {
                Extreme::Min => global.min,
                Extreme::Max => global.max,
            };
            params.push(Box::new(f64::from(value)));
        }
        params.push(Box::new(expected_updated_at));

        let mut stmt = self
            .conn
            .prepare_cached(upsert_sql())
            .context("Failed to prepare tilt-curve upsert")?;
        let bound: Vec<&dyn ToSql> = params.iter().map(std::convert::AsRef::as_ref).collect();
        let written = stmt
            .execute(bound.as_slice())
            .with_context(|| format!("Failed to save tilt curves for entry_id: {entry_id}"))?;
        Ok(written > 0)
    }

    /// Loads and decodes `entry_id`'s full packed tilt-curve record, or `None` if it
    /// has never been generated (no `diagram_tilt_curves` row, or a row whose `curves`
    /// column is `NULL`).
    ///
    /// The whole decoded record, for a caller that needs the curves themselves (the Tilt
    /// Performance dialog). The search runs a `PerformanceFilter`'s exact, arbitrary-radius test
    /// against every candidate row that survives SQL-level narrowing with
    /// [`Self::tilt_curves_match`], which does not decode the record -- see that module's doc
    /// comment for the two-stage design.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails, or if the stored BLOB fails
    /// to decode (see [`TiltPerformanceCurves::from_bytes`] -- this would mean the
    /// stored bytes don't match this crate's current canonical shape, not an ordinary
    /// "not generated yet" state).
    pub fn get_tilt_curves(&self, entry_id: i64) -> Result<Option<TiltPerformanceCurves>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT curves FROM diagram_tilt_curves WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| format!("Failed to load tilt curves for entry_id: {entry_id}"))?
            .flatten();
        bytes
            .map(|b| TiltPerformanceCurves::from_bytes(&b))
            .transpose()
    }

    /// Whether every one of `filters` accepts `entry_id`'s stored tilt curves, judged on the
    /// stored bytes without decoding them.
    ///
    /// `Ok(None)` when the design has no curves (no `diagram_tilt_curves` row, or a row whose
    /// `curves` column is `NULL`), which the search counts as "excluded for missing curves".
    /// The statement is cached, the blob is read in place, and only the samples inside each
    /// filter's tilt window are looked at (see
    /// [`TiltPerformanceCurves::blob_matches_performance_filters`]); the answer is the one
    /// [`Self::get_tilt_curves`] followed by
    /// [`TiltPerformanceCurves::matches_performance_filter`] gives.
    ///
    /// # Errors
    ///
    /// Returns an error if the `SELECT` fails, or the stored bytes are not a tilt-curve record
    /// of the current shape (the wrong length, or a sample the filters read is not finite). A
    /// caller treats that as "no curves" and logs it; a new sweep overwrites the row, and
    /// [`Self::entry_ids_missing_tilt_curves_with`] lists a row of the wrong length for one.
    pub fn tilt_curves_match(
        &self,
        entry_id: i64,
        filters: &[PerformanceFilter],
    ) -> Result<Option<bool>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT curves FROM diagram_tilt_curves WHERE entry_id = ?1")
            .context("Failed to prepare the tilt-curve read")?;
        let verdict = stmt
            .query_row(params![entry_id], |row| match row.get_ref(0)? {
                ValueRef::Null => Ok(None),
                ValueRef::Blob(bytes) => Ok(Some(
                    TiltPerformanceCurves::blob_matches_performance_filters(bytes, filters),
                )),
                other => Ok(Some(Err(anyhow::anyhow!(
                    "tilt-curve column holds a {:?} value, not a BLOB",
                    other.data_type()
                )))),
            })
            .optional()
            .with_context(|| format!("Failed to load tilt curves for entry_id: {entry_id}"))?
            .flatten();
        verdict.transpose()
    }

    /// Whether `entry_id` has ever had tilt curves generated -- `generated_at IS NOT
    /// NULL`, which [`Self::save_tilt_curves`](Database::save_tilt_curves)'s doc
    /// comment establishes as equivalent to "every derived global-extreme column is
    /// populated too". Never reads or decodes the curve BLOB.
    ///
    /// Only the vault's tests ask this; the batch pass asks
    /// [`Self::entry_ids_missing_tilt_curves_with`] for every design at once.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    #[cfg(test)]
    pub(in crate::db::sqlite) fn has_tilt_curves(&self, entry_id: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT generated_at FROM diagram_tilt_curves WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .with_context(|| {
                format!("Failed to check tilt-curve presence for entry_id: {entry_id}")
            })?
            .flatten()
            .is_some())
    }

    /// Deletes `entry_id`'s entire `diagram_tilt_curves` row, if one exists.
    ///
    /// Like `diagram_previews`, this is a side table keyed by
    /// `entry_id` that survives a `diagram_details` re-sync (see
    /// [`Self::save_diagram_detail`](Database::save_diagram_detail)'s own doc
    /// comment) -- so re-importing a `.asc` over an existing row, which changes the
    /// design's actual geometry, otherwise leaves a stale tilt-performance curve
    /// computed from the OLD schedule sitting on the row unchanged. Called after a
    /// re-import collision so the curves are regenerated from the new geometry
    /// instead of silently kept.
    ///
    /// A missing row is not an error -- deleting nothing (a design that never had
    /// tilt curves computed) is the ordinary, expected outcome for most re-imports.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `DELETE` fails.
    pub fn delete_tilt_curves(&self, entry_id: i64) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM diagram_tilt_curves WHERE entry_id = ?1",
                params![entry_id],
            )
            .with_context(|| format!("Failed to delete tilt curves for entry_id: {entry_id}"))?;
        Ok(())
    }

    /// Every non-ignored `diagram_entries.id` whose tilt curves are missing or outdated.
    ///
    /// Uses the same blob-free `LEFT JOIN` shape as
    /// [`Self::entry_ids_missing_previews`](Database::entry_ids_missing_previews), so the
    /// batch tilt pass can test "needs (re)generating" without decoding every packed curve.
    ///
    /// A design needs a sweep when it has no row, the row's `generated_at` is `NULL`, its
    /// `curves` column is `NULL` or not exactly [`TILT_CURVE_BLOB_BYTES`] long (a record of
    /// another shape, which every search reads as "no curves"), or the row's
    /// `params_fingerprint` differs from `current_fingerprint(entry_id, material)`, the
    /// fingerprint a sweep made now would store. `material` is the design's persisted material
    /// state (name, stone size and source; `PreviewMaterialState::default()` when there is
    /// none). The sweep runs in that material at that size and is cached in `diagram_previews`,
    /// not in this table. A `NULL` fingerprint counts as outdated. The entry id is handed to the
    /// fingerprint function for a fingerprint that depends on the design as well as its
    /// material.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn entry_ids_missing_tilt_curves_with(
        &self,
        current_fingerprint: impl Fn(i64, &PreviewMaterialState) -> String,
    ) -> Result<Vec<i64>> {
        // A stamp is only believed for a record of the right length: `length(NULL)` is `NULL`,
        // so a missing or `NULL` blob reads as "no stamp" as well.
        let sql = format!(
            "SELECT de.id,
                    CASE WHEN length(tc.curves) IS {TILT_CURVE_BLOB_BYTES}
                         THEN tc.generated_at END,
                    tc.params_fingerprint, p.preview_material,
                    p.preview_girdle_mm, p.preview_material_source
             FROM diagram_entries de
             LEFT JOIN diagram_tilt_curves tc ON tc.entry_id = de.id
             LEFT JOIN diagram_previews p ON p.entry_id = de.id
             WHERE de.ignored = 0
             ORDER BY de.id"
        );
        self.outdated_entry_ids_with(&sql, current_fingerprint)
            .context("Failed to read entry ids missing tilt curves")
    }
}

/// A record whose every sample is `value`, for the tests of this module and of the search
/// (`tests::performance`), where only the aggregate value matters.
#[cfg(test)]
pub(in crate::db::sqlite) const fn flat_tilt_curves(value: f32) -> TiltPerformanceCurves {
    use crate::model::tilt_curves::{
        AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS,
    };
    TiltPerformanceCurves {
        axes: [AxisTiltCurves {
            brilliance_pct: [value; TILT_CURVE_POINTS_PER_AXIS],
            extinction_pct: [value; TILT_CURVE_POINTS_PER_AXIS],
            windowing_pct: [value; TILT_CURVE_POINTS_PER_AXIS],
        }; TILT_CURVE_AXIS_COUNT],
    }
}

#[cfg(test)]
mod tests;
