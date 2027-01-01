//! Done marks and index ticks of a design's cutting steps.
//!
//! [`Progress`] holds what the library remembers for one design: for each mark a key and the
//! fingerprint of the step's cutting values at the moment it was set. A mark counts only while
//! that fingerprint matches the current step, including the older v2 hash if the same wheel
//! position used to give two chips. Both comparisons use the original mast and depth tolerances.
//! Otherwise the step reads [`StepState::Changed`] ("Changed since you marked it") and is not
//! done.
//!
//! Every action (mark, undo, tick) is a pure function of the progress and the step that returns
//! the [`MarkChange`]s to store; the caller stores them and hands the same list to
//! [`Progress::apply`], so the screen and the library cannot disagree.

use super::{CuttingStep, StepIndex, fingerprint::signatures_match};
use std::collections::BTreeMap;

/// Whether a step is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    /// Not marked.
    NotDone,
    /// A valid whole-step mark or tick coverage of every position after merging chips.
    Done,
    /// Marked once, but its cutting values changed since. It does not count as done.
    Changed,
}

impl StepState {
    /// The number the Slint model carries: 0 not done, 1 done, 2 changed since marked.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::NotDone => 0,
            Self::Done => 1,
            Self::Changed => 2,
        }
    }
}

/// How many steps are done, and how many changed since they were marked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepCounts {
    /// The steps that are done.
    pub done: usize,
    /// The steps that were marked once but have changed since.
    pub changed: usize,
}

/// One change to the stored marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkChange {
    /// Marks `key` with the step fingerprint `signature` (replacing an older mark).
    Mark {
        /// The step key, or a step's index key.
        key: String,
        /// The step's fingerprint, retaining the original mast and depth on a v2 upgrade.
        signature: String,
    },
    /// Removes the mark of `key`.
    Unmark {
        /// The step key, or a step's index key.
        key: String,
    },
}

/// The marks of one design, by key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    marks: BTreeMap<String, String>,
}

impl Progress {
    /// Builds the progress from stored `(key, signature)` pairs.
    #[must_use]
    pub fn from_marks<I>(marks: I) -> Self
    where
        I: IntoIterator<Item = (String, String)>,
    {
        Self {
            marks: marks.into_iter().collect(),
        }
    }

    fn has_mark(&self, step: &CuttingStep, key: &str) -> bool {
        self.marks.get(key).is_some_and(|stored| {
            signatures_match(stored, &step.signature) || matches_previous(step, stored)
        })
    }

    fn has_tick(&self, step: &CuttingStep, index: &StepIndex) -> bool {
        tick_keys(index).any(|key| self.has_mark(step, key))
    }

    /// Whether `step` is done, not done, or changed since it was marked.
    #[must_use]
    pub fn state(&self, step: &CuttingStep) -> StepState {
        if self.has_mark(step, &step.key) {
            return StepState::Done;
        }
        if self.marks.contains_key(&step.key) {
            return StepState::Changed;
        }
        // The last unticked chip may have been a second spelling of an already ticked
        // position. Count that completion without inventing a stored whole-step mark.
        if step.previous_signature.is_some()
            && !step.indices.is_empty()
            && step.indices.iter().all(|index| self.has_tick(step, index))
        {
            StepState::Done
        } else {
            StepState::NotDone
        }
    }

    /// Whether the chip for index `chip` of `step` shows ticked: the whole step is done, or the
    /// index has a tick made while the step still had its present cutting values.
    #[must_use]
    pub fn chip_ticked(&self, step: &CuttingStep, chip: usize) -> bool {
        let Some(index) = step.indices.get(chip) else {
            return false;
        };
        self.has_mark(step, &step.key) || self.has_tick(step, index)
    }

    /// How many of `steps` are done and how many changed, in one pass over them.
    #[must_use]
    pub fn counts(&self, steps: &[CuttingStep]) -> StepCounts {
        let mut counts = StepCounts::default();
        for step in steps {
            match self.state(step) {
                StepState::Done => counts.done += 1,
                StepState::Changed => counts.changed += 1,
                StepState::NotDone => {}
            }
        }
        counts
    }

    /// How many of `steps` are done. A step marked before its values changed does not count.
    #[must_use]
    pub fn done_count(&self, steps: &[CuttingStep]) -> usize {
        self.counts(steps).done
    }

    /// How many of `steps` were marked once but have changed since.
    #[must_use]
    pub fn changed_count(&self, steps: &[CuttingStep]) -> usize {
        self.counts(steps).changed
    }

    /// The first step that is not done (a changed step is not done), if there is one.
    #[must_use]
    pub fn first_open(&self, steps: &[CuttingStep]) -> Option<usize> {
        steps
            .iter()
            .position(|step| self.state(step) != StepState::Done)
    }

    /// Where cutting mode opens: the first step not done, or the last step when every step is
    /// done (so the screen says so), or the first when there are no steps.
    #[must_use]
    pub fn resume_position(&self, steps: &[CuttingStep]) -> usize {
        self.first_open(steps)
            .unwrap_or_else(|| steps.len().saturating_sub(1))
    }

    fn unmark_if_stored(&self, key: &str) -> Option<MarkChange> {
        self.marks.contains_key(key).then(|| MarkChange::Unmark {
            key: key.to_owned(),
        })
    }

    /// The changes for the "Mark step done" button: marks a step that is not done, and takes
    /// the mark of one that is done back, together with all its index ticks.
    #[must_use]
    pub fn toggle_done(&self, step: &CuttingStep) -> Vec<MarkChange> {
        if self.state(step) == StepState::Done {
            step_keys(step)
                .filter_map(|key| self.unmark_if_stored(key))
                .collect()
        } else {
            vec![mark(&step.key, step)]
        }
    }

    /// The changes for Space or D: marks the step done. A step that is already done needs
    /// nothing, so the key can be pressed again to move on without taking anything back.
    #[must_use]
    pub fn mark_done(&self, step: &CuttingStep) -> Vec<MarkChange> {
        if self.state(step) == StepState::Done {
            Vec::new()
        } else {
            vec![mark(&step.key, step)]
        }
    }

    /// The changes for a click on index chip `chip` of `step`.
    ///
    /// - Ticking the last index that was not ticked also marks the step done.
    /// - Un-ticking an index of a step that is done un-marks the step and keeps the other
    ///   indices ticked, so no work is lost.
    /// - Otherwise it flips the one tick.
    ///
    /// A chip number past the step's indices changes nothing.
    #[must_use]
    pub fn toggle_chip(&self, step: &CuttingStep, chip: usize) -> Vec<MarkChange> {
        let Some(index) = step.indices.get(chip) else {
            return Vec::new();
        };
        let marked = self.has_mark(step, &step.key);
        if !marked && !self.has_tick(step, index) {
            let mut changes = vec![mark(&index.key, step)];
            let others_ticked = step
                .indices
                .iter()
                .enumerate()
                .all(|(other, position)| other == chip || self.has_tick(step, position));
            if others_ticked {
                changes.push(mark(&step.key, step));
            }
            return changes;
        }
        let mut changes = Vec::new();
        if marked {
            changes.push(MarkChange::Unmark {
                key: step.key.clone(),
            });
            for (other, position) in step.indices.iter().enumerate() {
                if other != chip && !self.has_tick(step, position) {
                    changes.push(mark(&position.key, step));
                }
            }
        }
        // Both keys may have been ticked independently before the chips were merged.
        changes.extend(tick_keys(index).filter_map(|key| self.unmark_if_stored(key)));
        changes
    }

    /// Returns replacements for legacy step marks and index ticks that match their current step.
    /// Keep each original key so the store can retain its timestamp. Store the changes
    /// before passing them to [`Self::apply`].
    #[must_use]
    pub fn upgrade(&self, steps: &[CuttingStep]) -> Vec<MarkChange> {
        let mut changes = Vec::new();
        for step in steps {
            for key in step_keys(step) {
                if let Some(stored) = self.marks.get(key)
                    && let Some(signature) = upgraded_signature(step, stored)
                {
                    changes.push(MarkChange::Mark {
                        key: key.to_owned(),
                        signature,
                    });
                }
            }
        }
        changes
    }

    /// Applies `changes` to the marks held here, the same way storing them changes the library.
    pub fn apply(&mut self, changes: &[MarkChange]) {
        for change in changes {
            match change {
                MarkChange::Mark { key, signature } => {
                    self.marks.insert(key.clone(), signature.clone());
                }
                MarkChange::Unmark { key } => {
                    self.marks.remove(key);
                }
            }
        }
    }

    /// Removes every mark.
    pub fn clear(&mut self) {
        self.marks.clear();
    }
}

fn tick_keys(index: &StepIndex) -> impl Iterator<Item = &str> {
    std::iter::once(index.key.as_str()).chain(index.alternate_key.as_deref())
}

fn step_keys(step: &CuttingStep) -> impl Iterator<Item = &str> {
    std::iter::once(step.key.as_str()).chain(step.indices.iter().flat_map(tick_keys))
}

fn matches_previous(step: &CuttingStep, stored: &str) -> bool {
    step.previous_signature
        .as_deref()
        .is_some_and(|previous| signatures_match(stored, previous))
}

fn upgraded_signature(step: &CuttingStep, stored: &str) -> Option<String> {
    if stored == step.legacy_signature
        && stored.len() == 16
        && stored
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Some(step.signature.clone());
    }
    if !matches_previous(step, stored) || signatures_match(stored, &step.signature) {
        return None;
    }
    // Only the hash changed. Keep the numbers from when the mark was made so that a
    // series of small changes cannot move the tolerance window on each upgrade.
    let hash = step.signature.split(':').nth(1)?;
    let (_, values) = stored.strip_prefix("2:")?.split_once(':')?;
    Some(format!("2:{hash}:{values}"))
}

fn mark(key: &str, step: &CuttingStep) -> MarkChange {
    MarkChange::Mark {
        key: key.to_owned(),
        signature: step.signature.clone(),
    }
}

/// The step after `position` among `count` steps, or `None` at the last one.
#[must_use]
pub const fn next_position(position: usize, count: usize) -> Option<usize> {
    if position + 1 < count {
        Some(position + 1)
    } else {
        None
    }
}

/// The step before `position`, or `None` at the first one.
#[must_use]
pub const fn previous_position(position: usize) -> Option<usize> {
    position.checked_sub(1)
}
