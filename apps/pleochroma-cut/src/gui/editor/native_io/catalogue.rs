//! The catalogue write-back after a save's `.psdd` file is on disk.
//!
//! It builds the same [`pleochroma_vault::local::ImportedAsc`] a re-import of the design's files
//! would, then updates the design's row or inserts a new one. See [`write_back_to_catalogue`] for
//! what is overwritten and what is kept.

use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};
use tracing::warn;

/// The outcome of [`write_back_to_catalogue`], used for the toast of
/// [`finish_save_native_success`]. A plain update gets no extra toast; the other cases
/// are called out.
pub(super) enum CatalogueWriteBack {
    /// The known `source_entry_id` still named a real row, which was updated in place.
    /// `stale_cache_invalidation_failed` is true when its cached previews, tilt curves,
    /// solid extents or hull could not be cleared. The cutter is told on screen, since stale cached
    /// geometry would otherwise go unnoticed.
    UpdatedExisting {
        stale_cache_invalidation_failed: bool,
    },
    /// This design had no known source row -- a brand-new one was inserted.
    NewRow,
    /// This design's known `source_entry_id` no longer named a real row (deleted
    /// while the design was open) -- a brand-new row was inserted instead of an
    /// update, same as [`Self::NewRow`], but worth telling the cutter about.
    SourceRowGoneNewRowCreated,
    /// The design's catalogue url (`local://<file name>`) already belongs to a different
    /// catalogue design, so nothing was written. The upsert is keyed by url and would have
    /// renamed that design and replaced its angle table and attachments. `title` is that
    /// other design's title. The id returned with this outcome belongs to the other design,
    /// so a caller must not adopt it as this design's source row.
    UrlCollision { existing_id: i64, title: String },
}

/// Writes this design's catalogue row after the save's file is on disk.
///
/// Called by [`finish_save_native_success`] only after [`write_file_atomically`] succeeded:
/// the file is the design of record, so a failure here never means the save failed.
///
/// The row is built by the same parse-and-measure path as an Import of the design's files
/// ([`pleochroma_vault::local::import_asc`] and
/// [`crate::gui::library::local::apply_measured_metadata`]), so it describes the design
/// exactly as a re-import would.
///
/// # What gets overwritten versus preserved
///
/// - `source_entry_id: Some(id)` and `id` still names a row: the angle table, the attached
///   files and every geometry-derived column (indices, facet count, symmetry, the measured
///   ratios, shape) are replaced with this save's values. Other fields such as
///   `designer_info`, a hand-corrected shape and the competition or citation columns are
///   merged from the existing row (`pleochroma_vault::local::reconcile_import`), as on a
///   re-import. The title is never changed. Previews, tilt curves, solid extents and the hull
///   are deleted, since they describe the geometry from before this save.
/// - `source_entry_id: Some(id)` but the row is gone (deleted while the design was open):
///   handled as `None`, so the save still lands in a new row.
/// - `source_entry_id: None`: a new row is inserted with its entry, detail and the row state of
///   the design file in one transaction (`Database::save_design_with_extras`).
/// - In either case, if the url (`local://<file name>`) belongs to a different row, nothing
///   is written and the outcome is [`CatalogueWriteBack::UrlCollision`]. Otherwise the
///   upsert would rename that design and replace its data. An explicit Import, which asks
///   for confirmation, is the way to overwrite it.
///
/// Returns the row id, which the caller stores as [`EditorState::source_entry_id`], so
/// later saves update the same row. For [`CatalogueWriteBack::UrlCollision`] the id belongs
/// to the other design and must not be stored.
///
/// # Errors
///
/// A ready-to-toast message. A failure here never rolls back the files
/// [`write_file_atomically`] already wrote -- the design is safely on disk either
/// way; this only affects whether the library list reflects it yet.
pub(super) fn write_back_to_catalogue(
    db: &Arc<Mutex<Database>>,
    source_entry_id: Option<i64>,
    asc_filename: &str,
    asc_text: &str,
    design_filename: &str,
    design_text: &str,
) -> Result<(i64, CatalogueWriteBack), String> {
    // Parse and measure run inside `catch_file_panic`, as in a `.asc` import, because the
    // measurement reaches into `pleochroma`'s geometry code. This runs on Save's background
    // thread, which has no `catch_unwind`: an uncaught panic would kill that thread and the
    // completion would never run. An `Err` is reported by `spawn_native_save_write` instead.
    // The files on disk are already safe at this point.
    let mut parsed =
        match crate::gui::library::local::catch_file_panic(std::panic::AssertUnwindSafe(|| {
            pleochroma_vault::local::import_asc(
                asc_filename,
                asc_text,
                Some((design_filename, design_text.as_bytes())),
            )
            .and_then(|mut parsed| {
                // The design file just written carries the descriptive metadata and
                // the attachments (PDF, `.gem`, diagram image, ...): the row gets them
                // the way a re-import of the file would give them.
                let (file, blobs) = pleochroma_formats::native::design::parse_verified(design_text)
                    .map_err(|e| e.to_string())?;
                pleochroma_vault::local::apply_verified_design_file_meta(&mut parsed, &file, blobs);
                crate::gui::library::local::apply_measured_metadata(&mut parsed.detail);
                Ok(parsed)
            })
        })) {
            Ok(Ok(parsed)) => parsed,
            Ok(Err(e)) => {
                return Err(format!(
                    "Saved to disk, but could not update the catalog: {e}"
                ));
            }
            Err(panic_msg) => {
                warn!(
                    "Save: catalog write-back panicked while measuring '{asc_filename}': \
                 {panic_msg}"
                );
                return Err(format!(
                    "Saved to disk, but updating the catalog failed unexpectedly ({panic_msg}) -- \
                 the file itself is safe; try Save again to retry the catalog update."
                ));
            }
        };

    // The lock covers the database work and nothing else: the caller goes on to
    // toast and refresh the library list, and holding the catalogue mutex across
    // that would serialise it against every other reader.
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    write_back_locked(&db, source_entry_id, &mut parsed)
}

/// Deletes `existing_id`'s cached previews, tilt curves, solid extents and hull, which
/// describe the design this save just overwrote, in one transaction. A failure is logged and
/// not propagated. Returns whether the deletion failed, for
/// `CatalogueWriteBack::UpdatedExisting`.
fn invalidate_stale_caches(db: &Database, existing_id: i64) -> bool {
    db.invalidate_design_caches(existing_id)
        .inspect_err(|e| {
            warn!("Save: failed to invalidate the stale caches for entry #{existing_id}: {e}");
        })
        .is_err()
}

/// The catalogue row that owns the file name of `url` when that row is not `own_id`, already
/// shaped as the write-back outcome that declines to touch it. `None` when the name is free
/// or is `own_id`'s own. A name that differs from a stored one only in letter case or in the
/// Unicode form of an accented letter is the same name
/// (`Database::local_entry_id_for_file_name`).
fn url_owned_by_another(
    db: &Database,
    url: &str,
    own_id: Option<i64>,
) -> Result<Option<(i64, CatalogueWriteBack)>, String> {
    let file_name = url.strip_prefix("local://").unwrap_or(url);
    let check_failed = |e: anyhow::Error| {
        format!(
            "Saved to disk, but could not check the catalog for a design with the same \
             file name: {e}"
        )
    };
    let owner = db
        .local_entry_id_for_file_name(file_name)
        .map_err(check_failed)?;
    let Some(existing_id) = owner.filter(|id| Some(*id) != own_id) else {
        return Ok(None);
    };
    let title = db
        .get_diagram_full(existing_id)
        .map_err(check_failed)?
        .map_or_else(String::new, |owner| owner.title);
    Ok(Some((
        existing_id,
        CatalogueWriteBack::UrlCollision { existing_id, title },
    )))
}

/// [`write_back_to_catalogue`]'s database half, with the lock already taken --
/// split out so the guard's scope is exactly this call rather than the remainder of
/// its caller.
///
/// Returns the row id written and which of the cases happened: the design's own row
/// updated in place, its row found missing and a fresh one inserted, a first-ever
/// insert for a design that had no row, or a declined write because another design
/// owns the url (see [`write_back_to_catalogue`]'s doc comment).
fn write_back_locked(
    db: &Database,
    source_entry_id: Option<i64>,
    parsed: &mut pleochroma_vault::local::ImportedAsc,
) -> Result<(i64, CatalogueWriteBack), String> {
    // What the saved file itself states, before it is settled against a stored row.
    let supplied = pleochroma_vault::local::supplied_fields(&parsed.entry, &parsed.detail);
    if let Some(existing_id) = source_entry_id {
        match db.get_diagram_full(existing_id) {
            Ok(Some(existing)) => {
                // "Save As" to a file name another design already owns would
                // move this row's url onto it; decline before changing anything.
                if let Some(collision) =
                    url_owned_by_another(db, &parsed.entry.url, Some(existing_id))?
                {
                    return Ok(collision);
                }
                // The hand-entered fields of the row are kept, as on a re-import. The saved file
                // stamps this row's id, so it is this row's design; a file that is not leaves the
                // row alone.
                if pleochroma_vault::local::reconcile_import(
                    &mut parsed.entry,
                    &mut parsed.detail,
                    Some(&existing),
                    false,
                ) == pleochroma_vault::local::ImportTarget::OtherDesign
                {
                    return Err(
                        "Saved to disk, but the catalog entry of this design holds a different \
                         design, so it was left as it is."
                            .to_owned(),
                    );
                }
                // The title of the row is never changed by a save.
                parsed.entry.title.clone_from(&existing.title);
                db.update_diagram_entry_url(existing_id, &parsed.entry.url)
                    .map_err(|e| e.to_string())?;
                db.save_design_with_extras(
                    &parsed.entry,
                    &parsed.detail,
                    &parsed.extras,
                    supplied,
                    pleochroma_vault::local::LOCAL_SOURCE_ID,
                )
                .map_err(|e| e.to_string())?;
                let stale_cache_invalidation_failed = invalidate_stale_caches(db, existing_id);
                return Ok((
                    existing_id,
                    CatalogueWriteBack::UpdatedExisting {
                        stale_cache_invalidation_failed,
                    },
                ));
            }
            Ok(None) => {
                // Source row deleted while this design was open -- fall through to
                // insert a fresh row below, rather than updating nothing or erroring.
            }
            Err(e) => {
                return Err(format!(
                    "Saved to disk, but could not read this design's catalog row to \
                     update it: {e}"
                ));
            }
        }
    }

    // This design owns no row (none known, or the known one is gone), so any row that
    // holds its url belongs to another design: `save_design` upserts by url and would
    // overwrite that design's title, angle table and attachments.
    if let Some(collision) = url_owned_by_another(db, &parsed.entry.url, None)? {
        return Ok(collision);
    }
    let new_id = db
        .save_design_with_extras(
            &parsed.entry,
            &parsed.detail,
            &parsed.extras,
            supplied,
            pleochroma_vault::local::LOCAL_SOURCE_ID,
        )
        .map_err(|e| e.to_string())?;
    let outcome = if source_entry_id.is_some() {
        CatalogueWriteBack::SourceRowGoneNewRowCreated
    } else {
        CatalogueWriteBack::NewRow
    };
    Ok((new_id, outcome))
}
