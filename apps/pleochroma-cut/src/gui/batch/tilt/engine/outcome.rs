//! What became of one design's sweep: how the fetch from the coordinator ended ([`FetchEnd`]),
//! how the save ended ([`SaveOutcome`]), and the tries of a refused save.

use crate::gui::batch::{design_tally::Outcome, remote_peer::Shortfall};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// What storing a computed sweep came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui::batch::tilt) enum SaveOutcome {
    /// The curves are in the catalogue.
    Stored,
    /// The design moved on while the sweep ran (re-import, edit, or a changed frosting, crystal axis
    /// or material): the curves describe a stone that no longer exists and were refused.
    Stale,
    /// The database could not take the write; the curves are still right.
    StorageFailed(String),
}

impl SaveOutcome {
    /// Whether the curves were stored.
    #[cfg(test)]
    pub(in crate::gui::batch::tilt) const fn is_stored(&self) -> bool {
        matches!(self, Self::Stored)
    }

    /// How a design whose sweep reached the save ends.
    pub(in crate::gui::batch::tilt) const fn outcome(&self) -> Outcome {
        match self {
            Self::Stored => Outcome::Computed,
            Self::Stale => Outcome::Stale,
            Self::StorageFailed(_) => Outcome::Failed,
        }
    }
}

/// Why a request for one design brought no curves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui::batch::tilt) enum FetchEnd {
    /// The batch was cancelled.
    Cancelled,
    /// The stone has no facets: there is nothing to measure, and nothing was sent.
    NotMeasurable,
    /// The coordinator fell short; the reason says what the batch does with the design.
    Short(Shortfall),
}

/// The pauses between the tries of one save, on every lane: three retries after the first try.
pub(in crate::gui::batch::tilt) const STORAGE_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(250),
    Duration::from_secs(1),
    Duration::from_secs(4),
];

/// Stores with `store`, trying again after each of [`STORAGE_RETRY_DELAYS`] while the database
/// fails. `wait` sleeps one delay and answers `true` when the wait must end the retries (a cancel),
/// so the batch's Cancel never waits for the last retry. The caller's curves are never recomputed.
pub(in crate::gui::batch::tilt) fn store_with_retry(
    mut store: impl FnMut() -> SaveOutcome,
    mut wait: impl FnMut(Duration) -> bool,
) -> SaveOutcome {
    let mut outcome = store();
    for delay in STORAGE_RETRY_DELAYS {
        if !matches!(outcome, SaveOutcome::StorageFailed(_)) || wait(delay) {
            break;
        }
        outcome = store();
    }
    outcome
}
