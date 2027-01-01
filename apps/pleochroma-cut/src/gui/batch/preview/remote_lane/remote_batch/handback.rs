//! The pure decisions of the batched mode about pictures it hands back:
//! where a picture the batch request cannot carry goes, and which pictures of the flights in the
//! air are still unanswered when the run ends.

use super::Flight;
use crate::gui::batch::preview::engine::PreviewItem;
use std::collections::VecDeque;

/// Where a picture goes that the batched request cannot carry (a zoned picture for a worker
/// without the zoning capability, an item alone larger than one request).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    /// The local lane's retry pile (`Both`).
    LocalPile,
    /// A single-picture remote request: `RemoteOnly` has no local lane, so the picture is not
    /// counted failed before the one-picture path has tried it.
    SingleRemote,
}

/// The route of a picture the batch cannot carry.
pub(super) const fn route_refused(fallback_to_local: bool) -> Route {
    if fallback_to_local {
        Route::LocalPile
    } else {
        Route::SingleRemote
    }
}

/// Marks every unanswered picture of `flights` answered and returns them, so a run that ends (by an
/// exit or an unwind) hands each of them back exactly once.
pub(super) fn drain_unanswered(flights: &mut VecDeque<Flight>) -> Vec<PreviewItem> {
    let mut pending = Vec::new();
    for flight in flights.iter_mut() {
        pending.extend(take_unanswered(flight));
    }
    flights.clear();
    pending
}

/// Marks every unanswered picture of `flight` answered and returns them.
pub(super) fn take_unanswered(flight: &mut Flight) -> Vec<PreviewItem> {
    flight
        .items
        .iter_mut()
        .filter(|picture| !picture.answered)
        .map(|picture| {
            picture.answered = true;
            picture.item
        })
        .collect()
}

#[cfg(test)]
mod tests;
