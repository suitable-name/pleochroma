//! The tilt curves of one saved design: the library batch for exactly one row, with the same
//! stone, material, size, label and save, and a sweep that reports every step.

use super::{
    BatchContext, HeldRow, ResolvedDesign,
    outcome::{SaveOutcome, store_with_retry},
    resolve_design,
    save::save_curves_while,
    storage_wait,
    sweep::compute_tilt_curves_locally_stepped,
};
use crate::{
    bridge::preview_render,
    gui::batch::{
        catalogue_material::CatalogueMaterialSource, design_tally::Outcome,
        failures::BatchFailures, skipped_designs::SkippedDesigns,
        stored_materials::StoredMaterials,
    },
};
use pleochroma::color::metrics::{FinishedStone, SweepProgress, WorkerSpawnError};
use pleochroma_vault::{db::sqlite::Database, model::tilt_curves::TiltPerformanceCurves};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// How the sweep of one saved design ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SingleOutcome {
    /// The curves are in the library.
    Stored {
        /// The material the library picked, for a design that names none.
        chosen: Option<String>,
    },
    /// The run was cancelled; nothing was stored.
    Cancelled,
    /// The row is gone or no longer holds the design; nothing was stored.
    RowChanged,
    /// Why nothing was computed or stored, without its full stop.
    Refused(String),
}

/// [`SingleOutcome::Refused`] with `why`, without its full stop.
fn refused(why: &str) -> SingleOutcome {
    SingleOutcome::Refused(why.trim_end_matches('.').to_owned())
}

/// Sweeps the design of library row `entry_id` and stores its tilt curves.
///
/// `row_now` answers the row while it still holds the design the caller means. It is asked before
/// any work and again inside the save. `on_step` is called before each evaluation of a pose. This
/// blocks for the whole sweep and takes the database lock only for short reads and writes, so it
/// runs on a worker.
pub fn compute_saved_design(
    db: &Mutex<Database>,
    entry_id: i64,
    row_now: &dyn Fn(&Database) -> anyhow::Result<Option<HeldRow>>,
    cancel: &AtomicBool,
    on_step: &mut dyn FnMut(SweepProgress),
) -> SingleOutcome {
    let held = row_now(&db.lock().unwrap_or_else(PoisonError::into_inner));
    match held {
        Ok(Some(_)) => {}
        Ok(None) => return SingleOutcome::RowChanged,
        Err(error) => return refused(&format!("{error:#}")),
    }
    let materials = match StoredMaterials::read(db) {
        Ok(materials) => materials,
        Err(error) => return refused(&format!("{error:#}")),
    };
    let candidates = preview_render::ri_candidates();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        db,
        material_candidates: &candidates,
        materials: &materials,
        skipped: SkippedDesigns::default(),
        retry_wait: &storage_wait,
        angle_table_entries: &angle_table_entries,
        failures: BatchFailures::default(),
    };
    let resolved = match resolve_design(&ctx, entry_id, cancel) {
        Ok(resolved) => resolved,
        Err(outcome) => return unresolved(&ctx, entry_id, outcome),
    };
    let finishes = resolved.finishes();
    let answer = compute_tilt_curves_locally_stepped(
        FinishedStone::new(resolved.stone(), &finishes),
        &resolved.material,
        cancel,
        on_step,
    );
    match swept(answer, cancel.load(Ordering::Relaxed)) {
        Ok(curves) => store(&ctx, entry_id, &resolved, &curves, row_now, cancel),
        Err(outcome) => outcome,
    }
}

/// Stores the curves of `resolved` against the row `row_now` answers, trying a refused write
/// again.
fn store(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    resolved: &ResolvedDesign,
    curves: &TiltPerformanceCurves,
    row_now: &dyn Fn(&Database) -> anyhow::Result<Option<HeldRow>>,
    cancel: &AtomicBool,
) -> SingleOutcome {
    let saved = store_with_retry(
        || {
            save_curves_while(
                ctx.db,
                entry_id,
                curves,
                resolved.fingerprint_material(),
                Some(resolved.inputs),
                row_now,
            )
        },
        |delay| (ctx.retry_wait)(delay, cancel),
    );
    match saved {
        SaveOutcome::Stored => SingleOutcome::Stored {
            chosen: (resolved.material_source == CatalogueMaterialSource::RefractiveIndex)
                .then(|| resolved.material_name.clone()),
        },
        SaveOutcome::Stale => SingleOutcome::RowChanged,
        SaveOutcome::StorageFailed(sentence) => refused(&sentence),
    }
}

/// The curves of a sweep, or how the design ends without them.
fn swept(
    answer: Result<Option<TiltPerformanceCurves>, WorkerSpawnError>,
    cancelled: bool,
) -> Result<TiltPerformanceCurves, SingleOutcome> {
    match answer {
        Ok(Some(curves)) => Ok(curves),
        Ok(None) if cancelled => Err(SingleOutcome::Cancelled),
        Ok(None) => Err(refused("the stone has nothing to measure")),
        Err(error) => Err(refused(&error.to_string())),
    }
}

/// How a design that could not be resolved ends, with the first reason the batch context holds.
fn unresolved(ctx: &BatchContext<'_>, entry_id: i64, outcome: Outcome) -> SingleOutcome {
    match outcome {
        Outcome::Cancelled => SingleOutcome::Cancelled,
        Outcome::Gone | Outcome::Stale => SingleOutcome::RowChanged,
        Outcome::Computed | Outcome::UpToDate | Outcome::Skipped | Outcome::Failed => {
            let why = ctx
                .skipped
                .reason(entry_id)
                .or_else(|| ctx.failures.first_reason())
                .unwrap_or_else(|| {
                    "its stone could not be built from the saved file".to_owned()
                });
            refused(&why)
        }
    }
}

#[cfg(test)]
mod tests;
