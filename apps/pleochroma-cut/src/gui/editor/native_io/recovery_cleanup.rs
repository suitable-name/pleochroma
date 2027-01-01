//! Removes the recovery snapshots that have to go: those of documents that ended, and those of
//! designs that are back at their saved state. The removal runs on a worker.

use super::recovery::{ContentRevision, DocumentEpoch};
use crate::gui::{thread_start::start_thread, window_local::window_local};
use std::{
    mem,
    sync::{Arc, Mutex, PoisonError},
};

/// One snapshot that has to go.
pub(super) enum Duty {
    /// The design is clean at this revision.
    Covered(Arc<DocumentEpoch>, ContentRevision),
    /// The document is gone.
    Ended(Arc<DocumentEpoch>),
}

impl Duty {
    /// Does the removal. Touches the disk. `false` when it has to be repeated.
    fn run(&self) -> bool {
        match self {
            Self::Covered(epoch, revision) => epoch.cover(*revision),
            Self::Ended(epoch) => epoch.end(),
        }
    }
}

/// The removals that wait for a worker.
#[derive(Clone, Default)]
pub(super) struct Duties(Arc<Mutex<Vec<Duty>>>);

impl Duties {
    pub(super) fn push(&self, duty: Duty) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(duty);
    }

    /// Whether a removal waits.
    pub(super) fn waits(&self) -> bool {
        !self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    fn take(&self) -> Vec<Duty> {
        mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

window_local! {
    /// Snapshots that still have to go.
    static DUTIES: Duties, holds: Duties::waits;
}

/// The document of `epoch` was replaced: its snapshot goes, and none is written after this.
pub(in crate::gui::editor) fn document_ended(epoch: &Arc<DocumentEpoch>) {
    if epoch.has_snapshot() {
        schedule(Duty::Ended(Arc::clone(epoch)));
    }
}

/// The document of `epoch` has no unsaved changes at `revision`: its snapshot goes.
pub(super) fn document_is_clean(epoch: &Arc<DocumentEpoch>, revision: ContentRevision) {
    if epoch.has_snapshot() {
        schedule(Duty::Covered(Arc::clone(epoch), revision));
    }
}

fn schedule(duty: Duty) {
    let duties = DUTIES.with(Clone::clone);
    duties.push(duty);
    // A refused removal stays listed and goes with the next one.
    if let Err(error) = start_thread("recovery-cleanup", move || run_due(&duties)) {
        tracing::warn!(%error, "Could not start removing a recovery file");
    }
}

/// Does the removals that wait; one that fails waits again. For a worker.
pub(super) fn run_due(duties: &Duties) {
    for duty in duties.take() {
        if !duty.run() {
            duties.push(duty);
        }
    }
}

/// Runs what waits for this window on the calling thread: at the end of the program, and in
/// tests.
pub(super) fn run_waiting(last: Option<Duty>) {
    let duties = DUTIES.with(Clone::clone);
    if let Some(duty) = last {
        duties.push(duty);
    }
    run_due(&duties);
}
