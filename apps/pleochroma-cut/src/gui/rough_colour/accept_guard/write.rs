//! The write of an accepted fit.
//!
//! Accept replaces the color and photos a plan holds only when they are the ones the wizard
//! loaded or wrote last; the comparison is part of the write's own transaction. The photos are
//! checked and encoded with the library unlocked.

use crate::gui::{
    rough_colour::{
        store,
        wizard::{
            flow::{commit_point, staged_commit},
            state::LoadedColour,
        },
    },
    vault_desk::Vault,
};
use pleochroma_cut_core::rough_plan::{photometry::ResampledImage, zoned_plan::RoughColour};
use pleochroma_vault::model::zoning::ColourRevision;
use std::sync::atomic::AtomicBool;

/// Why an Accept stored nothing.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::gui::rough_colour) enum AcceptError {
    /// The step stopped or failed; the sentence says why.
    Stopped(String),
    /// The plan holds other data than the window loaded.
    Conflict(StoredConflict),
}

impl From<String> for AcceptError {
    fn from(message: String) -> Self {
        Self::Stopped(message)
    }
}

/// What an Accept found in place of the data the window loaded.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::gui::rough_colour) struct StoredConflict {
    /// How the stored data differs.
    pub kind: ConflictKind,
    /// What the plan holds now.
    pub current: Box<ColourRevision>,
}

/// How the stored data differs from what the window loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::rough_colour) enum ConflictKind {
    /// The window loaded no stored color and the plan holds one.
    NotLoaded,
    /// The data changed since the window loaded it.
    Changed,
}

fn conflict(kind: ConflictKind, current: ColourRevision) -> AcceptError {
    AcceptError::Conflict(StoredConflict {
        kind,
        current: Box::new(current),
    })
}

/// What Accept writes.
pub(in crate::gui::rough_colour) struct FitWrite {
    /// The saved plan.
    pub plan_id: i64,
    /// The color of the fit.
    pub colour: RoughColour,
    /// The photos of the views the fit used.
    pub photos: Vec<(u32, ResampledImage)>,
    /// Whether the other cached views stay (a restored fit that was not fitted again).
    pub keep_cached: bool,
    /// What the window loaded or wrote last; `None` when it loaded no stored color.
    pub loaded: Option<LoadedColour>,
}

/// Whether the plan of `revision` holds a color or a photo.
fn holds_colour_data(revision: &ColourRevision) -> bool {
    let nothing = ColourRevision {
        plan: revision.plan.clone(),
        ..ColourRevision::default()
    };
    *revision != nothing
}

/// Why the write may not replace `current`, or `None` when it may.
///
/// A plan without color and photos has nothing to lose, unless the loaded ones were taken away
/// by something else than a save of the plan. A save rewrites the plan row, so after one only
/// the color and the photos are compared.
fn conflict_of(loaded: Option<&LoadedColour>, current: &ColourRevision) -> Option<ConflictKind> {
    if !holds_colour_data(current) {
        return loaded
            .is_some_and(|l| !l.plan_saved && holds_colour_data(&l.revision))
            .then_some(ConflictKind::Changed);
    }
    let Some(loaded) = loaded else {
        return Some(ConflictKind::NotLoaded);
    };
    let same = if loaded.plan_saved {
        loaded.revision.holds_same_colour(current)
    } else {
        loaded.revision == *current
    };
    (!same).then_some(ConflictKind::Changed)
}

/// Stores `fit`, or nothing.
///
/// `plan_check` refuses a plan that is not the fitted rough's. It is asked once, with the
/// library free, about the plan text that was read with the color (`None` when the plan is
/// gone). The read has a connection of its own, so it does not wait for a writer; the library
/// is held for the write only. The check and the encoding of the photos happen in between, and
/// the write itself refuses when the plan, its color or its photos changed meanwhile, so the
/// plan that gets the color is the one that passed the check. Returns what the plan holds
/// afterwards.
///
/// # Errors
///
/// [`AcceptError::Conflict`] when the plan holds other data than `fit.loaded`, with what it
/// holds now. [`AcceptError::Stopped`] for "Cancelled.", the refusal of `plan_check`, a damaged
/// cached photo, or a failed vault read or write. Nothing is stored in any of these cases.
pub(in crate::gui::rough_colour) fn write_fit(
    vault: &Vault,
    fit: FitWrite,
    cancel: &AtomicBool,
    plan_check: impl FnOnce(Option<&str>) -> Result<(), String>,
) -> Result<ColourRevision, AcceptError> {
    write_fit_observed(vault, fit, cancel, plan_check, || {})
}

/// [`write_fit`], running `unlocked` after the stored data was read, before anything is
/// encoded or written.
fn write_fit_observed(
    vault: &Vault,
    fit: FitWrite,
    cancel: &AtomicBool,
    plan_check: impl FnOnce(Option<&str>) -> Result<(), String>,
    unlocked: impl FnOnce(),
) -> Result<ColourRevision, AcceptError> {
    let FitWrite {
        plan_id,
        colour,
        photos,
        keep_cached,
        loaded,
    } = fit;
    let fitted: Vec<u32> = photos.iter().map(|(view, _)| *view).collect();
    let mut written = None;
    staged_commit::<_, AcceptError>(
        cancel,
        || {
            vault.read(|stored| -> Result<_, AcceptError> {
                let current = stored
                    .colour_revision(plan_id)
                    .map_err(|error| format!("{error:#}"))?;
                // A plan that is gone holds nothing to ask about: the plan check below
                // refuses it.
                if current.plan.is_some()
                    && let Some(kind) = conflict_of(loaded.as_ref(), &current)
                {
                    return Err(conflict(kind, current));
                }
                // A fit restored from the plan and accepted unchanged keeps the whole stored
                // set.
                let kept = if keep_cached {
                    store::kept_photo_rows(stored, plan_id, &fitted)
                        .map_err(|error| format!("{error:#}"))?
                } else {
                    Vec::new()
                };
                Ok((current, kept))
            })
        },
        |(current, kept)| {
            unlocked();
            // The library is free here: parsing the whole plan keeps nobody waiting.
            plan_check(current.plan.as_ref().map(|plan| plan.payload.as_str()))?;
            // A damaged cached photo stops the Accept instead of being stored again.
            for rows in kept.chunk_by(|a, b| a.view == b.view) {
                store::photos_of_rows(rows[0].view, rows)
                    .map_err(|error| format!("{error:#}"))?;
            }
            Ok(())
        },
        |(current, kept)| {
            let views: Vec<(u32, &ResampledImage)> =
                photos.iter().map(|(view, image)| (*view, image)).collect();
            let (row, mut rows) = store::colour_rows(plan_id, &colour, &views)
                .map_err(|error| format!("{error:#}"))?;
            rows.extend(kept);
            commit_point(cancel)?;
            vault.write(|stored| -> Result<(), AcceptError> {
                // One transaction: the comparison, the color and its photos together.
                written = stored
                    .replace_rough_colour_if_unchanged(&row, &rows, &current)
                    .map_err(|error| format!("{error:#}"))?;
                if written.is_none() {
                    // Read under the same lock: this is what the question will be about.
                    let newer = stored
                        .colour_revision(plan_id)
                        .map_err(|error| format!("{error:#}"))?;
                    return Err(conflict(ConflictKind::Changed, newer));
                }
                Ok(())
            })
        },
    )?;
    written.ok_or_else(|| AcceptError::from("Nothing was stored.".to_owned()))
}

#[cfg(test)]
mod tests;
