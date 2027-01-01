//! The two rules that decide when "Record Every Change" records a trial: which edits count,
//! and how often.
//!
//! [`EditWatch`] tells a committed edit from an Undo, a Redo or a jump along the history, so
//! only a new edit is recorded; [`revisions_of`] reads the history's `(revision, undone)`
//! pairs for it. [`RecordGate`] lets at most one trial through per [`MIN_GAP_MS`]. Both are
//! plain data with no clock in them: the caller passes the time in milliseconds.

use crate::EditorSession;
use std::collections::HashSet;

/// The shortest time between two trials of "Record Every Change".
pub const MIN_GAP_MS: u64 = 1000;

/// How many revisions an [`EditWatch`] remembers before it starts over (a long session of
/// drags makes one per merged nudge).
pub const WATCH_LIMIT: usize = 20_000;

/// The revisions of a session's history as `(revision, undone)`, for [`EditWatch::observe`].
#[must_use]
pub fn revisions_of(session: &EditorSession) -> Vec<(u64, bool)> {
    session
        .history_entries_ref()
        .iter()
        .map(|entry| (entry.revision, entry.undone))
        .collect()
}

/// Tells a committed edit from an Undo, a Redo or a jump along the history, so "Record Every
/// Change" never records one of the last three.
///
/// Every step of the history carries a revision that changes whenever the design at that step
/// does (a new step, or more nudges merged into the newest) and does not change when the step
/// is undone or redone. An edit therefore shows as a revision on the done side that was never
/// seen before; an Undo, a Redo and a jump only revisit revisions that were.
#[derive(Debug, Default)]
pub struct EditWatch {
    epoch: Option<u64>,
    seen: HashSet<u64>,
}

impl EditWatch {
    /// Looks at the history of the design opened at `epoch`: `true` when a committed edit
    /// landed since the last look. The first look at a design only learns what is there.
    pub fn observe(&mut self, epoch: u64, revisions: &[(u64, bool)]) -> bool {
        let first = self.epoch != Some(epoch);
        if first {
            self.epoch = Some(epoch);
            self.seen.clear();
        }
        let fresh = !first
            && revisions
                .iter()
                .any(|(revision, undone)| !undone && !self.seen.contains(revision));
        self.seen
            .extend(revisions.iter().map(|(revision, _)| *revision));
        if self.seen.len() > WATCH_LIMIT {
            // Rebase: a revision that left the history never comes back, so only the ones in
            // it are kept. Nothing in the history looks new afterwards.
            let present: HashSet<u64> = revisions.iter().map(|(revision, _)| *revision).collect();
            self.seen.retain(|revision| present.contains(revision));
        }
        fresh
    }

    /// Takes the history as it is as already seen: the change that was just made is a
    /// Restore or an apply that recorded its own trials, not an edit to record.
    pub fn absorb(&mut self, epoch: u64, revisions: &[(u64, bool)]) {
        let _ = self.observe(epoch, revisions);
    }

    /// Forgets everything (another design opened).
    pub fn reset(&mut self) {
        self.epoch = None;
        self.seen.clear();
    }
}

/// The revision of the newest step on the done side of a history (`(revision, undone)` pairs
/// in order), `None` for an empty one.
#[must_use]
pub fn newest_done(revisions: &[(u64, bool)]) -> Option<u64> {
    revisions
        .iter()
        .rev()
        .find(|(_, undone)| !undone)
        .map(|(revision, _)| *revision)
}

/// The edit "Record Every Change" still owes after one look.
///
/// A new edit owes the step it made (`newest`); an earlier one stays owed only while its step
/// is still the newest done one. An Undo, a jump or a Restore in between moves the newest step
/// and cancels it.
#[must_use]
pub fn owed_after(owed: Option<u64>, landed: bool, newest: Option<u64>) -> Option<u64> {
    if landed {
        newest
    } else {
        owed.filter(|owed| Some(*owed) == newest)
    }
}

/// The "at most one per second" rule of "Record Every Change".
#[derive(Debug, Default, Clone, Copy)]
pub struct RecordGate {
    last_ms: Option<u64>,
}

impl RecordGate {
    /// Whether a trial may be recorded at `now_ms` (milliseconds on any steady clock); when it
    /// may, the time is remembered.
    pub fn allow(&mut self, now_ms: u64) -> bool {
        let open = self
            .last_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= MIN_GAP_MS);
        if open {
            self.last_ms = Some(now_ms);
        }
        open
    }
}
