//! Whether a comparison's change may be applied from it, and why not.

use super::{CompareSession, CompareSide};

/// Why a change cannot be applied while the sides are being solved.
pub const KEEP_WAITS: &str = "Available when both stones are solved.";

impl<S: AsRef<CompareSide>> CompareSession<S> {
    /// Why the change cannot be applied from this comparison; `None` when it can: only for an
    /// origin that has something to keep, and only when BOTH sides are there and solved --
    /// keeping a change whose result (or whose baseline) cannot even be shown would be keeping
    /// it blind.
    #[must_use]
    pub fn keep_problem(&self) -> Option<&'static str> {
        if !self.origin.offers_keep() {
            return Some("This comparison only shows two stones.");
        }
        let [before, after] = self.sides();
        let Some(after) = after else {
            return Some("Pick a candidate first.");
        };
        let Some(before) = before else {
            return Some(
                "The design it is compared with is missing, so the change cannot be judged.",
            );
        };
        if !after.is_solved() {
            return Some("The changed design does not solve, so there is nothing to apply.");
        }
        if !before.is_solved() {
            return Some(
                "The design it is compared with does not solve, so the change cannot be judged.",
            );
        }
        None
    }

    /// Whether the candidate may be applied from here ([`Self::keep_problem`]).
    #[must_use]
    pub fn can_keep(&self) -> bool {
        self.keep_problem().is_none()
    }
}
