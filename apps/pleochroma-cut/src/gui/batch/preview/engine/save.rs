//! Storing a finished design's picture pair, and folding the result into the batch's tally and
//! progress.

use super::{
    BatchContext, LaneShared, RecordRevision,
    accumulator::{FinishedViews, PairOutcome, record_item_result},
    progress::{Origin, increment_completed, push_progress},
    ray,
};
use crate::{
    MainWindow,
    bridge::preview_render::{self, FingerprintMaterial, PreviewView},
    gui::{
        background::guarded,
        batch::frosting_scan::{RefusedInputs, RenderInputs, checked_inputs, stored_material},
    },
};
use pleochroma_vault::{db::sqlite::Database, model::preview::PreviewMaterialState};
use slint::Weak;
use std::{
    sync::{PoisonError, atomic::Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::warn;

/// The fingerprint a finished design's pair is stored under: the batch's picture kind
/// (traced at the batch's size and sample count, or the solid stand-in) and the design's
/// persisted `material` -- its name, stone size and provenance
/// (`bridge::preview_render::cache_fingerprint`), plus the `frosting` hash of its stored
/// frosting (`RenderInputs`), its design's crystal axis and effects, the stored material's
/// optics stamp, and the digest of the overrides in the design file.
/// The staleness scan rebuilds the same text from the same persisted rows.
pub(in super::super) fn preview_fingerprint(
    ctx: &BatchContext<'_>,
    material: &PreviewMaterialState,
    inputs: &RenderInputs,
    design_override: u64,
) -> String {
    let kind = ray::cache_kind(ctx);
    preview_render::cache_fingerprint_with(
        ctx.optics,
        kind,
        FingerprintMaterial::from_state(material)
            .with_frosting(inputs.curves.frosting)
            .with_axis(inputs.curves.axis)
            .with_effects(inputs.effects)
            .with_optics(inputs.curves.optics.as_deref())
            .with_design_override(design_override),
    )
}

/// What became of a finished pair inside its transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    Stored,
    /// The design's stamp moved while it was rendered.
    DesignMoved,
    /// One view is missing, and the library holds a whole pair.
    OlderPairKept,
}

/// Stores a finished design's pair, unless the design changed while it was rendered, or one view
/// is missing and the library holds a whole pair. Returns whether the pair was stored.
///
/// The stored inputs are read once, inside the transaction of the write: an input that cannot be
/// read stores nothing.
///
/// The images go in only if the catalogue row still carries the `updated_at` the items
/// resolved their record at (`Database::save_preview_images`'s compare-and-swap), so a
/// re-import, metadata edit or re-sync that lands during the seconds of rendering is
/// never followed by a write of the old geometry's pictures. A design whose two items
/// disagree about the record version is refused the same way. An item pair that never
/// reported a revision (`RecordRevision::Unknown`) is saved against the row's current
/// stamp, i.e. without that protection.
pub(super) fn save_finished_design(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    done: &FinishedViews,
) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let revision = match done.revision {
        RecordRevision::Stamp(stamp, inputs) => Some((stamp, inputs)),
        RecordRevision::Unknown => None,
        RecordRevision::Conflicting => {
            warn!(
                "Discarded the previews rendered for entry {entry_id}: the design changed \
                 between its two views"
            );
            return false;
        }
    };
    let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
    let stored =
        guard.in_write_transaction(|db| write_pair(ctx, db, entry_id, done, revision, now));
    drop(guard);
    match stored {
        Ok(Written::Stored) => true,
        Ok(Written::DesignMoved) => {
            warn!(
                "Discarded the previews rendered for entry {entry_id}: the design changed \
                 while they were rendering"
            );
            false
        }
        Ok(Written::OlderPairKept) => {
            warn!(
                "Kept the stored previews of entry {entry_id}: only one new view could be made"
            );
            false
        }
        Err(RefusedInputs::Changed(sentence)) => {
            warn!("Discarded the previews: {sentence}");
            false
        }
        Err(RefusedInputs::Storage(sentence)) => {
            ctx.note_unread(format!("entry {entry_id}: {sentence}"));
            false
        }
    }
}

/// The reads and the write of [`save_finished_design`], all inside its transaction.
///
/// `revision` is the stamp and the inputs digest the views were rendered at; `None` (no item
/// reported one) saves against the row's current stamp. A pair with a missing view never
/// replaces a whole stored pair.
fn write_pair(
    ctx: &BatchContext<'_>,
    db: &Database,
    entry_id: i64,
    done: &FinishedViews,
    revision: Option<(Option<i64>, u64)>,
    now: i64,
) -> Result<Written, RefusedInputs> {
    let (expected_updated_at, rendered) = match revision {
        Some((stamp, inputs)) => (stamp, Some(inputs)),
        None => (db.entry_updated_at(entry_id)?, None),
    };
    // The material, size and provenance `resolve_design` persisted for this design.
    let material = stored_material(db, entry_id).map_err(RefusedInputs::Storage)?;
    // The stored inputs the fingerprint names are not part of the revision stamp: a picture
    // rendered before one of them changed is refused, and the values compared are the
    // values the fingerprint is made of.
    let inputs = checked_inputs(
        db,
        entry_id,
        material.name.as_deref(),
        rendered,
        &ctx.machine,
    )?;
    // The overrides the design's own file states, read from the row (settled from the stored
    // file when the row predates the column) as the scan reads them.
    let design_override = db.ensure_material_override_hash(entry_id)?;
    let fingerprint = preview_fingerprint(ctx, &material, &inputs, design_override);
    if (done.front.is_none() || done.top.is_none()) && db.has_both_preview_images(entry_id)? {
        return Ok(Written::OlderPairKept);
    }
    let stored = db.save_preview_images(
        entry_id,
        done.front.as_deref(),
        done.top.as_deref(),
        now,
        &fingerprint,
        expected_updated_at,
    )?;
    Ok(if stored {
        Written::Stored
    } else {
        Written::DesignMoved
    })
}

/// [`finish_item_at_revision`] for an item with no record revision to report. Right for
/// a failure hand-back (`bytes` is `None`, so there is nothing to protect); a caller
/// holding rendered bytes should pass its design's `ResolvedDesign::revision` to
/// [`finish_item_at_revision`] instead, since an item without one leaves its half of the
/// pair unchecked against edits made during the render.
pub(in super::super) fn finish_item(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    entry_id: i64,
    view: PreviewView,
    bytes: Option<Vec<u8>>,
) {
    finish_item_at_revision(
        shared,
        ui_weak,
        entry_id,
        view,
        bytes,
        RecordRevision::Unknown,
    );
}

/// Persists a finished design's front/top pair (both views, or one view of a design that has
/// no whole pair) and
/// folds the result into `shared.tally`/`shared.progress` -- called once a design's
/// LAST outstanding item comes back, from whichever lane that happens to be (see
/// [`record_item_result`]). `revision` is the record version this item's `bytes` were
/// rendered from (`ResolvedDesign::revision`); see [`save_finished_design`] for how
/// the design's items' revisions gate the save.
///
/// This is the remote lanes' entry: the design counts toward the remote ETA estimator. The
/// local lanes call [`finish_from`] with [`Origin::Local`].
pub(in super::super) fn finish_item_at_revision(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    entry_id: i64,
    view: PreviewView,
    bytes: Option<Vec<u8>>,
    revision: RecordRevision,
) {
    finish_from(
        shared,
        ui_weak,
        entry_id,
        view,
        bytes,
        revision,
        Origin::Remote,
    );
}

/// [`finish_item_at_revision`] for a view finished by `origin`'s engine.
pub(super) fn finish_from(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    entry_id: i64,
    view: PreviewView,
    bytes: Option<Vec<u8>>,
    revision: RecordRevision,
    origin: Origin,
) {
    let Some(done) = record_item_result(shared.design_state, entry_id, view, bytes, revision)
    else {
        // This design still has its other view in flight elsewhere -- nothing to save
        // or tally yet.
        return;
    };

    let saved = (done.front.is_some() || done.top.is_some())
        && guarded("saving the previews of a design", || {
            #[cfg(test)]
            if let Some(hook) = shared.ctx.on_save {
                hook(entry_id);
            }
            save_finished_design(shared.ctx, entry_id, &done)
        })
        .unwrap_or_else(|text| {
            shared.ctx.note_unread(format!(
                "the previews of entry {entry_id} could not be saved: {text}"
            ));
            false
        });

    match done.outcome(saved) {
        PairOutcome::Complete => {
            shared.tally.generated.fetch_add(1, Ordering::Relaxed);
        }
        PairOutcome::Partial => {
            shared.tally.partial.fetch_add(1, Ordering::Relaxed);
        }
        PairOutcome::Failed if !shared.ctx.skipped.holds(entry_id) => {
            shared.tally.failed.fetch_add(1, Ordering::Relaxed);
        }
        PairOutcome::Failed => {}
    }
    if saved {
        // The library card re-queries this design's thumbnails on its next frame,
        // replacing the placeholder or the stale image.
        shared.thumbnail_cache.invalidate(ui_weak, entry_id);
    }
    increment_completed(shared.progress, origin);
    push_progress(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );
}

#[cfg(test)]
mod tests;
