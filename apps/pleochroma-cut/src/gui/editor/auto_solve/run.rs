//! The background solve the window waits for: what stands for it, and the ways it ends.
//!
//! "A solve is running" is one value, [`Running`], together with its ticket
//! (`Runtime::ticket`), which holds the chip and the running flag. They are set together by the
//! dispatch and taken together by [`end`].

use super::{dispatch::cancel_solve, runtime::RUNTIME};
use crate::MainWindow;

/// The background solve the window waits for.
pub(super) struct Running {
    /// The number of its dispatch.
    pub(super) seq: u64,
    /// The design generation it was started at.
    pub(super) started_generation: u64,
    /// Moves the elapsed time of the banner; dropped when the solve ends.
    pub(super) _banner: slint::Timer,
}

/// The ticket of the exact solve the window still awaits, when one is running.
pub(in crate::gui::editor) fn running_ticket() -> Option<u64> {
    RUNTIME.with(|rt| rt.running.as_ref().map(|running| running.seq))
}

/// Whether the running solve is the one dispatched as `seq`.
pub(super) fn is_current(seq: u64) -> bool {
    running_ticket() == Some(seq)
}

/// Ends what runs: the banner, the ticket with its chip, and the "running" state end together,
/// in the same turn. Answers whether a background solve ran. Writes no status and leaves the
/// debounce alone.
pub(super) fn end(ui: &MainWindow) -> bool {
    let (running, ticket) = RUNTIME.with_mut(|rt| (rt.running.take(), rt.ticket.take()));
    debug_assert!(running.is_none() || ticket.is_some());
    let ran = running.is_some();
    drop(running);
    // Outside the borrow: ending a job runs Slint code.
    if let Some(ticket) = ticket {
        ticket.finish(ui);
    }
    ran
}

/// Retires the solve: drops the armed debounce, tells the worker to stop and drops its waiting
/// request, then [`end`]s what runs. Writes no status. Answers whether a background solve ran.
pub(in crate::gui::editor) fn retire_solve(ui: &MainWindow) -> bool {
    RUNTIME.with_mut(|rt| {
        rt.of_design.debounce = None;
        if let Some(worker) = &rt.worker {
            worker.cancel();
        }
    });
    end(ui)
}

/// The Cancel of the chip of the solve `seq`: nothing when that solve is over, so an old chip
/// never reaches the solve of another design.
pub(super) fn cancel_this_solve(ui: &MainWindow, seq: u64) {
    if is_current(seq) {
        cancel_solve(ui);
    }
}

/// Retires the running solve when an edit to `generation` made its result useless, and answers
/// whether it did. A generation with the same masts (see `carry`) keeps the solve.
pub(super) fn retire_obsolete(ui: &MainWindow, generation: u64) -> bool {
    let obsolete = RUNTIME.with(|rt| {
        let same_masts = rt.of_design.same_masts;
        rt.running.as_ref().is_some_and(|running| {
            same_masts.now(running.started_generation) != same_masts.now(generation)
        })
    });
    if obsolete {
        retire_solve(ui);
    }
    obsolete
}

/// Whether a solve runs that finds the masts of the design at `generation`.
#[must_use]
pub(in crate::gui::editor) fn solves_the_masts_of(generation: u64) -> bool {
    RUNTIME.with(|rt| {
        let same_masts = rt.of_design.same_masts;
        rt.running.as_ref().is_some_and(|running| {
            same_masts.now(running.started_generation) == same_masts.now(generation)
        })
    })
}
