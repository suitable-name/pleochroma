//! Reading what a saved plan holds back into the wizard (worker thread).
//!
//! The plan's color and its cached photos are read in one transaction. The zones, the fit
//! report and the photos are decoded afterwards, with the library free.

use crate::gui::{
    rough_colour::{
        store,
        wizard::{flow::commit_point, state::RestoredColour},
    },
    vault_desk::Vault,
};
use pleochroma_vault::model::zoning::StoredColour;
use std::sync::atomic::AtomicBool;

/// The sentence for stored color data that cannot be read.
fn unusable(error: &anyhow::Error) -> String {
    format!("The stored rough color cannot be used: {error:#}")
}

/// Reads what the vault holds for plan `plan_id`: `None` when it has no color.
///
/// # Errors
///
/// "Cancelled.", or a color that cannot be read or used.
pub(super) fn load_stored(
    vault: &Vault,
    plan_id: i64,
    cancel: &AtomicBool,
) -> Result<Option<RestoredColour>, String> {
    commit_point(cancel)?;
    let stored = vault
        .read(|db| db.colour_with_photos(plan_id))
        .map_err(|error| unusable(&error))?;
    decode_stored(stored, plan_id, cancel)
}

/// What the wizard takes from the rows of one read; what cannot be used goes to the problems.
fn decode_stored(
    stored: StoredColour,
    plan_id: i64,
    cancel: &AtomicBool,
) -> Result<Option<RestoredColour>, String> {
    let StoredColour { revision, photos } = stored;
    let Some(row) = revision.colour.clone() else {
        return Ok(None);
    };
    let colour = store::rough_colour_of(row, plan_id).map_err(|error| unusable(&error))?;
    let mut problems = Vec::new();
    let fit = match colour.fit() {
        Ok(fit) => Some(fit),
        Err(error) => {
            problems.push(format!("The stored fit report cannot be read: {error}."));
            None
        }
    };
    let mut views = Vec::new();
    for rows in photos.chunk_by(|a, b| a.view == b.view) {
        // A Cancel reaches the restore between the photos too.
        commit_point(cancel)?;
        let Some(view) = rows.first().map(|row| row.view) else {
            continue;
        };
        match store::photos_of_rows(view, rows) {
            Ok(Some(image)) => views.push((view, image)),
            Ok(None) => {}
            Err(error) => problems.push(format!("{error:#}.")),
        }
    }
    Ok(Some(RestoredColour {
        zoned: colour.zoned,
        fit,
        views,
        problems,
        revision,
    }))
}

#[cfg(test)]
mod tests;
