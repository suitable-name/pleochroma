//! The one worker of an open window: only the newest request waits (a [`LatestWorker`]).
//!
//! A new request replaces the one still waiting, so at most one build runs and one waits;
//! closing the window (or dropping the worker) discards the waiting request and ends the thread.

use super::{
    opening::run_update,
    types::{Inputs, Outcome, Refusal, UpdateJob},
    update::finish_update,
};
use crate::{MainWindow, gui::latest_worker::LatestWorker};

/// What a build that panicked says to the window: a refusal, so the window shows a sentence
/// instead of a stone that never comes.
fn failed_outcome(wanted: &Inputs) -> Outcome {
    Outcome::blank(wanted).refused(Refusal::general(
        "The stone could not be built. Change a value and try again.",
    ))
}

/// The worker thread of one window. Dropping it cancels what waits and ends the thread.
pub(super) struct UpdateWorker {
    worker: LatestWorker<(u64, UpdateJob)>,
}

impl UpdateWorker {
    /// A worker whose results go to [`finish_update`] on the UI thread. Its thread starts with
    /// the first request.
    pub(super) fn new(ui: slint::Weak<MainWindow>) -> Self {
        Self::with_build(run_update, move |serial, outcome| {
            let _ = ui.upgrade_in_event_loop(move |ui| {
                finish_update(&ui, serial, outcome);
            });
        })
    }

    /// [`Self::new`] with the building work and the delivery given. A build that panics is
    /// delivered as a refusal. What a newer request or a closed window overtook is not
    /// delivered.
    pub(super) fn with_build(
        build: impl Fn(&UpdateJob) -> Outcome + Send + 'static,
        deliver: impl Fn(u64, Outcome) + Send + Clone + 'static,
    ) -> Self {
        let on_failure = deliver.clone();
        let worker = LatestWorker::new(
            "manual-paths-update",
            |(serial, job): &(u64, UpdateJob)| (*serial, job.wanted.clone()),
            move |(serial, job): (u64, UpdateJob), turn| {
                if turn.superseded() {
                    return;
                }
                let outcome = build(&job);
                if !turn.superseded() {
                    deliver(serial, outcome);
                }
            },
            move |(serial, wanted), _| on_failure(serial, failed_outcome(&wanted)),
        );
        Self { worker }
    }

    /// Asks for a build; the one still waiting is dropped. `false` when the thread could not
    /// be started.
    pub(super) fn post(&self, serial: u64, job: UpdateJob) -> bool {
        self.worker.submit((serial, job)).is_ok()
    }
}
