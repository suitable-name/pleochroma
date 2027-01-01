//! Whether a finished Deep Solve or Optimize run may still be shown.
//!
//! A run finishes minutes after it started, on a UI thread that may be showing something else.
//! Four facts decide, in this order:
//!
//! - the window that asked: the completion is delivered through that window's own weak handle
//!   (`Weak::upgrade_in_event_loop`), so a closed window never receives it;
//! - the ticket: Cancel, another design and the next run of the same kind take the run's ticket
//!   out of its `RunSlot`, so nobody waits for the run any more;
//! - the document: [`RunProvenance::design_replaced`] (New, Load, Open swapped the stone);
//! - the edits: [`RunProvenance::is_stale`] (the design changed since the run started).
//!
//! [`land`] decides all but the first. The solve service's own request id is checked inside
//! `solve_service` (a request that a later one displaced is answered as displaced).

use super::RunProvenance;
use crate::{MainWindow, gui::long_jobs::JobTicket};

/// What a finished run's completion handler does with its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Delivery {
    /// Nobody waits for the run: ignore it entirely, so a newer run's live status, hold and
    /// chip stay untouched.
    NotAwaited,
    /// New / Load / Open replaced the design while the run was in flight: the run is over, but
    /// the result describes nothing on screen, so the handler stays quiet.
    DesignReplaced,
    /// The design was edited since the run started: the result is still a verdict about this
    /// design a few edits ago, so it is shown with a caveat and never applied.
    EditedSince,
    /// The design is the one the run started from.
    Current,
}

/// The verdict of a run the window still waits for.
#[must_use]
const fn verdict(replaced: bool, edited: bool) -> Delivery {
    if replaced {
        Delivery::DesignReplaced
    } else if edited {
        Delivery::EditedSince
    } else {
        Delivery::Current
    }
}

/// Ends the run of `ticket` and says what its landing may do. `ticket` is what
/// [`super::run_slot::RunSlot::take_run`] gave: `None` when nobody waits for the run any more.
pub(super) fn land(
    ui: &MainWindow,
    ticket: Option<JobTicket>,
    provenance: &RunProvenance,
) -> Delivery {
    let Some(ticket) = ticket else {
        return Delivery::NotAwaited;
    };
    ticket.finish(ui);
    verdict(provenance.design_replaced(), provenance.is_stale())
}

#[cfg(test)]
mod tests;
