//! The library work of cutting mode, off the UI thread.
//!
//! Loading, saving and clearing a design's marks run on one `OrderedWorker` in the order they
//! were asked, so a load that follows a save sees it, and the screen only shows what the library
//! answered. [`run`] is the window-free core; [`Actions`] is the per-action revision token that
//! lets a late answer be told from the current one, and the presses that wait for it: a press
//! that comes meanwhile is kept with its step and runs on that step.

use super::store;
use pleochroma_editor::cutting_mode::{
    CuttingPlan,
    progress::{MarkChange, Progress},
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Mutex, Weak};

/// One piece of library work, for the design with this normalised UUID.
pub(super) enum Job {
    /// Read and upgrade the stored marks while the window still awaits this plan.
    Load {
        uuid: String,
        plan: Weak<CuttingPlan>,
    },
    /// Store these changes as one unit.
    Save {
        uuid: String,
        changes: Vec<MarkChange>,
    },
    /// Remove every mark.
    Clear { uuid: String },
}

/// What the library answered.
pub(super) enum Done {
    /// The marks read.
    Loaded(Result<Progress, String>),
    /// The changes are stored.
    Saved,
    /// The marks are removed.
    Cleared,
    /// A write was refused. An upgrade returns the original snapshot from its savepoint.
    /// Other writes read the stored marks back after rollback.
    Failed {
        error: String,
        stored: Result<Progress, String>,
    },
}

/// Does `job` against `db`; `now` is the Unix seconds a stored mark gets.
pub(super) fn run(db: &Mutex<Database>, job: &Job, now: i64) -> Done {
    match job {
        Job::Load { uuid, plan } => match store::load_for_plan(db, uuid, plan) {
            Ok(progress) => Done::Loaded(Ok(progress)),
            Err(failure) => match failure.original {
                Some(progress) => Done::Failed {
                    error: failure.error,
                    stored: Ok(progress),
                },
                None => Done::Loaded(Err(failure.error)),
            },
        },
        Job::Save { uuid, changes } => {
            written(db, uuid, store::save(db, uuid, changes, now), Done::Saved)
        }
        Job::Clear { uuid } => written(db, uuid, store::clear(db, uuid), Done::Cleared),
    }
}

/// The answer to a write: `ok` when it was stored, else the failure with the marks stored now.
fn written(db: &Mutex<Database>, uuid: &str, outcome: Result<(), String>, ok: Done) -> Done {
    match outcome {
        Ok(()) => ok,
        Err(error) => Done::Failed {
            error,
            stored: store::load(db, uuid),
        },
    }
}

/// What a press asks for, as the screen sends it: a button or a chip number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Intent {
    /// The done button on a step that is not done, or taking a done mark back.
    ToggleDone,
    /// "Mark done and next".
    MarkDoneNext,
    /// A click on index chip `n`.
    Chip(usize),
    /// Remove every mark.
    Reset,
}

/// A press, bound to what it was made on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Press {
    /// A mark on the step with this `CuttingStep::key`.
    Mark { step: String, mark: Mark },
    /// Remove every mark.
    Reset,
}

/// What a press marks on its step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Mark {
    /// The done button on a step that is not done, or taking a done mark back.
    ToggleDone,
    /// "Mark done and next".
    DoneAndNext,
    /// A click on the index with this `StepIndex::key`.
    Index(String),
}

/// The revision token of the marking actions: at most one write is in flight, and its answer
/// counts only while its token is the one waited for. A press that comes while a write is in
/// flight is kept and runs when the answer lands (marks in order; a reset replaces the marks
/// waiting before it).
#[derive(Debug, Default)]
pub(super) struct Actions {
    revision: u64,
    pending: Option<u64>,
    queued: std::collections::VecDeque<Press>,
}

impl Actions {
    /// Starts an action: its token, or `None` while another one is still in flight.
    pub(super) const fn begin(&mut self) -> Option<u64> {
        if self.pending.is_some() {
            return None;
        }
        self.revision += 1;
        self.pending = Some(self.revision);
        Some(self.revision)
    }

    /// Ends the action `token`; `true` iff it was the one in flight (its answer is current).
    pub(super) fn complete(&mut self, token: u64) -> bool {
        if self.pending == Some(token) {
            self.pending = None;
            true
        } else {
            false
        }
    }

    /// The steps or the design changed under any action in flight: its answer is no longer current.
    pub(super) fn invalidate(&mut self) {
        self.revision += 1;
        self.pending = None;
        self.queued.clear();
    }

    /// Whether no write is in flight.
    pub(super) const fn is_idle(&self) -> bool {
        self.pending.is_none()
    }

    /// Whether action `token` is the one whose write is in flight.
    pub(super) const fn in_flight(&self, token: u64) -> bool {
        matches!(self.pending, Some(pending) if pending == token)
    }

    /// Keeps a press made while a write is in flight, in the order of the presses. A reset drops
    /// the marks waiting before it, because it is about to remove them.
    pub(super) fn queue(&mut self, press: Press) {
        if press == Press::Reset {
            self.queued.clear();
        }
        self.queued.push_back(press);
    }

    /// The oldest kept press, once nothing is in flight.
    pub(super) fn take_queued(&mut self) -> Option<Press> {
        if self.pending.is_some() {
            return None;
        }
        self.queued.pop_front()
    }
}

#[cfg(test)]
mod tests;
