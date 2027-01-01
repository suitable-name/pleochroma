//! The shared record of the editor's history steps and the one-pass replay over it.
//!
//! The session and its snapshots share one [`SharedSteps`] behind an `Arc`. Each step is an
//! immutable [`StepData`] record: its forward words, its revision and the edits that move the
//! design across it. Taking a snapshot clones the `Arc` only. The first session change after a
//! snapshot takes a new list of the shared records (pointer copies, not copies of the words or
//! edits) for the session alone, so the snapshot keeps the steps it was taken with. A merge
//! into the newest step builds one new record for that step and leaves every earlier record
//! shared.
use super::{HistoryEntryRef, JumpError};
use pleochroma_cut_core::{Design, Edit, EditError, History, HistoryEntry};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

// Test-only per-thread counters: step records built, copies of the shared record list, and
// edits replayed by the walk in this module.
#[cfg(test)]
thread_local! {
    static RECORDS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LIST_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static REPLAYED_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Clears this thread's counters.
#[cfg(test)]
pub(super) fn reset_counters() {
    RECORDS_BUILT.with(|counter| counter.set(0));
    LIST_COPIES.with(|counter| counter.set(0));
    REPLAYED_STEPS.with(|counter| counter.set(0));
}

/// This thread's `(records built, list copies, edits replayed)` since the counters were last
/// reset.
#[cfg(test)]
pub(super) fn counters() -> (usize, usize, usize) {
    (
        RECORDS_BUILT.with(std::cell::Cell::get),
        LIST_COPIES.with(std::cell::Cell::get),
        REPLAYED_STEPS.with(std::cell::Cell::get),
    )
}

/// One recorded step as the editor keeps it for its views and for replay.
#[derive(Debug)]
pub struct StepData {
    /// What the step did, worded forwards: the words `History::apply_labeled` was given, or
    /// [`Edit::describe`]'s sentence for the edit when it was applied.
    pub(crate) label: Arc<str>,
    /// See [`HistoryEntry::revision`].
    pub(crate) revision: u64,
    /// The edit that moves the design from after this step to before it. `None` only for a
    /// history that could not be walked when it was supplied to the session.
    pub(crate) back: Option<Arc<Edit>>,
    /// The edit that moves the design from before this step to after it, once `History`
    /// computed it while undoing the step; `None` until the step was first undone.
    pub(crate) forward: Option<Arc<Edit>>,
}

/// The history steps the session and its snapshots share, and the next revision number.
#[derive(Debug)]
pub struct SharedSteps {
    /// Steps on the undo stack, oldest first; the last is the step undo takes back next.
    pub(crate) done: Vec<Arc<StepData>>,
    /// Steps on the redo stack; the last is the step redo brings back next.
    pub(crate) undone: Vec<Arc<StepData>>,
    /// The revision the next new step (or merge into the newest step) gets.
    pub(crate) next_revision: u64,
    /// Why a history supplied to [`crate::EditorSession::with_history`] could not be replayed
    /// while its edits were read. Every replay then reports this failure.
    pub(crate) broken: Option<JumpError>,
}

impl Clone for SharedSteps {
    fn clone(&self) -> Self {
        #[cfg(test)]
        LIST_COPIES.with(|copies| copies.set(copies.get() + 1));
        Self {
            done: self.done.clone(),
            undone: self.undone.clone(),
            next_revision: self.next_revision,
            broken: self.broken.clone(),
        }
    }
}

fn new_record(
    label: Arc<str>,
    revision: u64,
    back: Option<Arc<Edit>>,
    forward: Option<Arc<Edit>>,
) -> Arc<StepData> {
    #[cfg(test)]
    RECORDS_BUILT.with(|records| records.set(records.get() + 1));
    Arc::new(StepData {
        label,
        revision,
        back,
        forward,
    })
}

impl SharedSteps {
    /// The records for the steps of `history`, an empty history or a nonempty one.
    ///
    /// A supplied history holds its edits privately, so its steps are read once by walking a
    /// copy of it on a copy of `design`, from the session's position down to the start, up
    /// through every step and back to the position. The supplied history itself is not
    /// changed. When that walk fails, the records still carry the words and revisions, and
    /// [`Self::broken`] holds the replay failure.
    pub(crate) fn from_history(design: &Design, history: &History) -> Self {
        let entries = history.entries();
        let total = entries.len();
        let position = history.len_undo();
        let mut labels: Vec<Arc<str>> = Vec::with_capacity(total);
        let mut revisions: Vec<u64> = Vec::with_capacity(total);
        let mut next_revision = 0_u64;
        for entry in entries {
            next_revision = next_revision.max(entry.revision + 1);
            labels.push(Arc::from(entry.label));
            revisions.push(entry.revision);
        }
        let mut backs: Vec<Option<Arc<Edit>>> = vec![None; total];
        let mut forwards: Vec<Option<Arc<Edit>>> = vec![None; total];
        let broken = if total == 0 {
            None
        } else {
            read_edits(history, design, position, &mut backs, &mut forwards)
        };
        let intact = broken.is_none();
        let mut done = Vec::with_capacity(position);
        let mut undone = Vec::with_capacity(total - position);
        let mut build = |index: usize| {
            let back = if intact { backs[index].take() } else { None };
            let forward = if intact { forwards[index].take() } else { None };
            new_record(Arc::clone(&labels[index]), revisions[index], back, forward)
        };
        for index in 0..position {
            done.push(build(index));
        }
        for index in (position..total).rev() {
            undone.push(build(index));
        }
        Self {
            done,
            undone,
            next_revision,
            broken,
        }
    }

    /// Records a pushed step after `History::apply`, `apply_labeled` or a coalescing push.
    pub(crate) fn push_step(&mut self, label: String, history: &History) {
        let revision = self.take_revision();
        let back = history.peek_undo().map(|edit| Arc::new(edit.clone()));
        let record = new_record(Arc::from(label), revision, back, None);
        self.undone.clear();
        self.done.push(record);
        let held = history.len_undo();
        while self.done.len() > held {
            self.done.remove(0);
        }
    }

    /// Rewrites the newest step's words and revision after a coalescing merge. Its edits
    /// stay the ones the run started with, in the same record data the snapshots share.
    pub(crate) fn merge_step(&mut self, label: String) {
        let revision = self.take_revision();
        self.undone.clear();
        let Some(last) = self.done.last() else {
            return;
        };
        let record = new_record(
            Arc::from(label),
            revision,
            last.back.clone(),
            last.forward.clone(),
        );
        if let Some(slot) = self.done.last_mut() {
            *slot = record;
        }
    }

    /// Moves the newest done step to the redo side after `History::undo` returned `true`.
    pub(crate) fn moved_undo(&mut self, history: &History) {
        let forward = history.peek_redo().map(|edit| Arc::new(edit.clone()));
        let Some(step) = self.done.pop() else {
            return;
        };
        let record = new_record(
            Arc::clone(&step.label),
            step.revision,
            step.back.clone(),
            forward.or_else(|| step.forward.clone()),
        );
        self.undone.push(record);
    }

    /// Moves the newest undone step back to the done side after `History::redo` returned
    /// `true`, with the inverse edit `History` computed for its next undo.
    pub(crate) fn moved_redo(&mut self, history: &History) {
        let back = history.peek_undo().map(|edit| Arc::new(edit.clone()));
        let Some(step) = self.undone.pop() else {
            return;
        };
        let record = new_record(
            Arc::clone(&step.label),
            step.revision,
            back.or_else(|| step.back.clone()),
            step.forward.clone(),
        );
        self.done.push(record);
        let held = history.len_undo();
        while self.done.len() > held {
            self.done.remove(0);
        }
    }

    const fn take_revision(&mut self) -> u64 {
        let revision = self.next_revision;
        self.next_revision += 1;
        revision
    }

    /// The step the design stands at.
    pub(crate) const fn position(&self) -> usize {
        self.done.len()
    }

    /// The number of steps in all.
    pub(crate) const fn len_total(&self) -> usize {
        self.done.len() + self.undone.len()
    }

    /// The revision of the oldest done step, if there is one.
    pub(crate) fn oldest_done_revision(&self) -> Option<u64> {
        self.done.first().map(|step| step.revision)
    }

    /// The revision of the newest done step, if there is one.
    pub(crate) fn newest_done_revision(&self) -> Option<u64> {
        self.done.last().map(|step| step.revision)
    }

    /// Every step as a borrowed view, oldest first with the undone ones last.
    pub(crate) fn entry_refs(&self) -> Vec<HistoryEntryRef<'_>> {
        let done = self.done.len();
        let mut entries = Vec::with_capacity(self.len_total());
        for (index, step) in self.done.iter().enumerate() {
            entries.push(HistoryEntryRef {
                label: step.label.as_ref(),
                position: index + 1,
                revision: step.revision,
                undone: false,
            });
        }
        for (offset, step) in self.undone.iter().rev().enumerate() {
            entries.push(HistoryEntryRef {
                label: step.label.as_ref(),
                position: done + 1 + offset,
                revision: step.revision,
                undone: true,
            });
        }
        entries
    }

    /// Every step as an owned entry, oldest first with the undone ones last.
    pub(crate) fn entries(&self) -> Vec<HistoryEntry> {
        self.entry_refs()
            .into_iter()
            .map(|entry| HistoryEntry {
                label: entry.label.to_owned(),
                position: entry.position,
                revision: entry.revision,
                undone: entry.undone,
            })
            .collect()
    }

    /// The revision of every step, oldest first, without copying any words.
    pub(crate) fn revisions(&self) -> Vec<u64> {
        self.done
            .iter()
            .chain(self.undone.iter().rev())
            .map(|step| step.revision)
            .collect()
    }

    /// The revision of the step at `position`, counting the oldest step as 1, or `None`
    /// for position 0 and for a position past the last step. Undone steps keep the
    /// revision they had when they were done.
    pub(crate) fn revision_at(&self, position: usize) -> Option<u64> {
        if position == 0 {
            return None;
        }
        if let Some(step) = self.done.get(position - 1) {
            return Some(step.revision);
        }
        let offset = self.len_total().checked_sub(position)?;
        self.undone.get(offset).map(|step| step.revision)
    }

    /// The position of the step with `revision`, counted as [`Self::revision_at`] counts
    /// them, or `None` when no held step or undone step has that revision. Done revisions
    /// rise with their index; undone revisions fall with theirs, so both are found by
    /// binary search.
    pub(crate) fn position_of_revision(&self, revision: u64) -> Option<usize> {
        if let Ok(index) = self
            .done
            .binary_search_by_key(&revision, |step| step.revision)
        {
            return Some(index + 1);
        }
        let index = self
            .undone
            .binary_search_by(|step| revision.cmp(&step.revision))
            .ok()?;
        Some(self.len_total() - index)
    }
}

/// Walks a copy of `history` on a copy of `design` from `position` down to 0, up through
/// every step and back to `position`, noting each step's back and forward edit. Returns the
/// first replay failure, if any.
fn read_edits(
    history: &History,
    design: &Design,
    position: usize,
    backs: &mut [Option<Arc<Edit>>],
    forwards: &mut [Option<Arc<Edit>>],
) -> Option<JumpError> {
    let total = backs.len();
    let mut probe = history.clone();
    let mut walk = design.clone();
    while probe.len_undo() > 0 {
        let at = probe.len_undo();
        match probe.undo(&mut walk) {
            Ok(true) => note_forward(&probe, forwards, at - 1),
            Ok(false) => break,
            Err(error) => return Some(JumpError::Replay { at, error }),
        }
    }
    for slot in backs.iter_mut().take(total) {
        let at = probe.len_undo();
        match probe.redo(&mut walk) {
            Ok(true) => *slot = probe.peek_undo().map(|edit| Arc::new(edit.clone())),
            Ok(false) => break,
            Err(error) => return Some(JumpError::Replay { at, error }),
        }
    }
    while probe.len_undo() > position {
        let at = probe.len_undo();
        match probe.undo(&mut walk) {
            Ok(true) => note_forward(&probe, forwards, at - 1),
            Ok(false) => break,
            Err(error) => return Some(JumpError::Replay { at, error }),
        }
    }
    None
}

/// Notes the edit that brings step `index` back, after `History::undo` undid it.
fn note_forward(probe: &History, forwards: &mut [Option<Arc<Edit>>], index: usize) {
    if let Some(slot) = forwards.get_mut(index) {
        *slot = probe.peek_redo().map(|edit| Arc::new(edit.clone()));
    }
}

/// The design at each position of `positions`, worked out from `design` (which stands at the
/// list's current position). Each step between the current position and the furthest
/// requested position is replayed once, backwards for requested positions at or below the
/// current one and forwards — through the undone steps — for those above it. `design` and the
/// steps are read only.
///
/// # Errors
///
/// [`JumpError::OutOfRange`] when a position is past the last step; [`JumpError::Replay`]
/// when a step on the way cannot be replayed.
pub(super) fn designs_along(
    design: &Design,
    steps: &SharedSteps,
    positions: &[usize],
) -> Result<Vec<Design>, JumpError> {
    let total = steps.len_total();
    if let Some(&position) = positions.iter().find(|&&position| position > total) {
        return Err(JumpError::OutOfRange {
            position,
            steps: total,
        });
    }
    if positions.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(error) = &steps.broken {
        return Err(error.clone());
    }
    let mut wanted: BTreeSet<usize> = positions.iter().copied().collect();
    let current = steps.position();
    let mut designs: BTreeMap<usize, Design> = BTreeMap::new();
    walk_backward(design, steps, current, &mut wanted, &mut designs)?;
    walk_forward(design, steps, current, &mut wanted, &mut designs)?;
    let mut out = Vec::with_capacity(positions.len());
    for &position in positions {
        let Some(found) = designs.get(&position) else {
            return Err(JumpError::OutOfRange {
                position,
                steps: total,
            });
        };
        out.push(found.clone());
    }
    Ok(out)
}

/// Replays the done steps from `current` down to the lowest requested position at or below
/// it, keeping the design at each requested position it passes.
fn walk_backward(
    design: &Design,
    steps: &SharedSteps,
    current: usize,
    wanted: &mut BTreeSet<usize>,
    designs: &mut BTreeMap<usize, Design>,
) -> Result<(), JumpError> {
    let Some(lowest) = wanted.range(..=current).next().copied() else {
        return Ok(());
    };
    let mut at = current;
    let mut work = design.clone();
    if wanted.remove(&at) {
        designs.insert(at, work.clone());
    }
    while at > lowest {
        let step = &steps.done[at - 1];
        let Some(back) = &step.back else {
            return Err(missing_edit(design, at));
        };
        apply_step(&mut work, back, at)?;
        at -= 1;
        if wanted.remove(&at) {
            designs.insert(at, work.clone());
        }
    }
    Ok(())
}

/// Replays the undone steps from `current` up to the highest requested position above it,
/// keeping the design at each requested position it passes.
fn walk_forward(
    design: &Design,
    steps: &SharedSteps,
    current: usize,
    wanted: &mut BTreeSet<usize>,
    designs: &mut BTreeMap<usize, Design>,
) -> Result<(), JumpError> {
    let Some(highest) = wanted.range((current + 1)..).next_back().copied() else {
        return Ok(());
    };
    let mut at = current;
    let mut work = design.clone();
    while at < highest {
        let step = &steps.undone[steps.undone.len() - 1 - (at - current)];
        let Some(forward) = &step.forward else {
            return Err(missing_edit(design, at));
        };
        apply_step(&mut work, forward, at)?;
        at += 1;
        if wanted.remove(&at) {
            designs.insert(at, work.clone());
        }
    }
    Ok(())
}

/// Applies one recorded step edit to `work`; a refusal is reported at `at`, the position the
/// design stood at before the step.
fn apply_step(work: &mut Design, edit: &Edit, at: usize) -> Result<(), JumpError> {
    #[cfg(test)]
    REPLAYED_STEPS.with(|replayed| replayed.set(replayed.get() + 1));
    work.apply_edit(edit.clone())
        .map(|_| ())
        .map_err(|error| JumpError::Replay { at, error })
}

/// The failure of a walk that reaches a step whose edit was never recorded, which happens
/// only with a history supplied to the session that could not be replayed.
const fn missing_edit(design: &Design, at: usize) -> JumpError {
    JumpError::Replay {
        at,
        error: EditError::whole_design(design.tiers.len()),
    }
}
