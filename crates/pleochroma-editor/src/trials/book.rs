//! The Trials book: the numbered list with its labels, pending figures, two re-score rules and
//! "Record Every Change" rules, and the view it builds for a front end.
//!
//! A front end owns one [`TrialBook`] and feeds it what only it knows: the clock in
//! milliseconds ([`TrialBook::wants_edit_trial`]), the strip's figures
//! ([`TrialBook::fill_pending`], [`TrialBook::push`]), the Baseline's design and figures and
//! its stamps. Everything else -- numbering, the automatic labels, which trials need a re-score
//! and what each is scored under, pattern stamps and the view rows -- lives here, so every
//! front end applies the same rules. A hook that applied an edit and recorded its own trials
//! says so with [`TrialBook::own_edit_recorded`].

mod view;

pub use view::{ViewInputs, comparable_baseline};

use super::{
    HeldTrial, MeasuredPattern, Trial, TrialDraft, TrialList, TrialPattern,
    keys::{Mismatch, material_part, mismatch, with_axis_of},
    trial_label,
    watch::{EditWatch, RecordGate, newest_done, owed_after},
};
use crate::sweep::RowMetrics;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use std::collections::{BTreeMap, BTreeSet};

/// What a pattern measurement of a trial was made against: the material part of the design's
/// trial key and the Baseline's epoch. Another material or another Baseline makes it stale.
pub type PatternStamp = (String, u64);

/// One trial "Re-score Trials" scores: the trial's number, its design with the Crystal Axis of
/// the design now, and its solved masts when it has them.
#[derive(Debug, Clone)]
pub struct RescoreItem {
    /// The trial's number: its figures are filed back under it.
    pub number: u32,
    /// The trial's design with the Crystal Axis of the design now: what is scored.
    pub design: Design,
    /// Its masts when it has them; without, the scoring solves the design itself.
    pub solved: Option<Vec<SolvedTier>>,
}

/// The Trials list of one window's design, with the rules around it.
///
/// It holds the trials, their order and selection, the rules of "Record Every Change", the
/// figures a re-score and a pattern measurement wait for, and the keys they are filed under.
#[derive(Debug)]
pub struct TrialBook {
    /// The trials, numbered in the order they were kept.
    pub list: TrialList,
    /// The drop-down's entry.
    pub sort_index: i32,
    /// The selected trial's number.
    pub selected: Option<u32>,
    /// Whether "Record Every Change" is on.
    pub every_change: bool,
    /// Which history revisions were seen, so only a committed edit counts.
    pub watch: EditWatch,
    /// Lets at most one recorded edit through per second.
    pub gate: RecordGate,
    /// An edit landed that "Record Every Change" has not recorded yet (the gate was shut): the
    /// revision of the step it made. It is recorded only while that step is still the newest
    /// done one, so an Undo or a Restore in between cancels it instead of recording whatever
    /// the design is later.
    pub owed: Option<u64>,
    /// Trials waiting for the strip's figures: `(number, design generation)`.
    pub pending: Vec<(u32, u64)>,
    /// Trials a re-score found to give no stone: scored, with nothing to show.
    pub no_stone: BTreeSet<u32>,
    /// Trials whose scoring failed, with the key of the design it failed under: no re-score is
    /// offered for them again under that key.
    failed: BTreeMap<u32, String>,
    /// What each trial's measured pattern was made against, and the key of its figures when the
    /// measurement started; a trial whose entry differs from the current stamp, or from the key
    /// of its figures now (it was scored again), shows as not measured.
    pub measured: BTreeMap<u32, (PatternStamp, String)>,
    /// The material key of the design now, as last seen.
    pub current_key: String,
}

impl Default for TrialBook {
    fn default() -> Self {
        Self::new()
    }
}

impl TrialBook {
    /// An empty book: no trials, number order, nothing selected, "Record Every Change" off.
    #[must_use]
    pub fn new() -> Self {
        Self {
            list: TrialList::new(),
            sort_index: 0,
            selected: None,
            every_change: false,
            watch: EditWatch::default(),
            gate: RecordGate::default(),
            owed: None,
            pending: Vec::new(),
            no_stone: BTreeSet::new(),
            failed: BTreeMap::new(),
            measured: BTreeMap::new(),
            current_key: String::new(),
        }
    }

    /// Another design opened: the trials of the one before are gone. The selection, the watch,
    /// anything owed and pending, the no-stone marks and the pattern stamps are cleared.
    pub fn clear_for_new_design(&mut self) {
        self.list.clear();
        self.selected = None;
        self.watch.reset();
        self.owed = None;
        self.pending.clear();
        self.no_stone.clear();
        self.failed.clear();
        self.measured.clear();
    }

    /// What a pattern measurement started now is made against: the material part of the
    /// current key and `baseline_epoch`, the Baseline's epoch.
    #[must_use]
    pub fn current_stamp(&self, baseline_epoch: u64) -> PatternStamp {
        (material_part(&self.current_key).to_owned(), baseline_epoch)
    }

    /// Adds `held` to the list and returns its number.
    ///
    /// A trial without a label takes the tier diff against the trial before, else against
    /// `baseline_design`, else "First trial".
    pub fn push(&mut self, held: HeldTrial, baseline_design: Option<&Design>) -> u32 {
        let label = held
            .label
            .unwrap_or_else(|| self.auto_label(&held.design, baseline_design));
        let number = self.list.push(TrialDraft {
            design: held.design,
            solved: held.solved,
            metrics: held.metrics,
            material_key: held.key,
            design_epoch: held.epoch,
            label,
            origin: held.origin,
        });
        if let Some(generation) = held.awaiting {
            self.pending.push((number, generation));
        }
        if held.scored_no_stone {
            // Scored already, and the design gives no stone: "Re-score Trials" has nothing to do.
            self.no_stone.insert(number);
        }
        number
    }

    /// The newest edit was made by a hook that records its own trials (an apply): "Record Every
    /// Change" does not record it again. Call it after the edit is in the history.
    pub fn own_edit_recorded(&mut self, epoch: u64, revisions: &[(u64, bool)]) {
        self.watch.absorb(epoch, revisions);
    }

    /// The label from the tier diff against the trial before, or the Baseline when there is
    /// none.
    fn auto_label(&self, design: &Design, baseline_design: Option<&Design>) -> String {
        let previous = self
            .list
            .iter()
            .last()
            .map(|trial| trial.design.clone())
            .or_else(|| baseline_design.cloned());
        previous.map_or_else(
            || "First trial".to_owned(),
            |previous| trial_label(&previous, design),
        )
    }

    /// Whether any trial would change by "Re-score Trials": scored in another material, with
    /// other optics or under another crystal axis than `key` names, or not scored at all (and
    /// not waiting for the strip's figures).
    #[must_use]
    pub fn needs_rescore(&self, key: &str) -> bool {
        !key.is_empty() && self.list.iter().any(|trial| self.wants_rescore(trial, key))
    }

    /// Whether `trial`'s figures were scored under other conditions than `key` names and a
    /// re-score can change that, or are missing and not on their way. One policy with the grey
    /// cells ([`mismatch`]): another material, other optics and another Crystal Axis are scored
    /// again under the design now; other effects are the trial's own, so no re-score clears
    /// them and they never offer one. A trial whose scoring failed under `key` is passed over.
    #[must_use]
    pub fn wants_rescore(&self, trial: &Trial, key: &str) -> bool {
        if self
            .failed
            .get(&trial.number)
            .is_some_and(|under| under == key)
        {
            return false;
        }
        mismatch(&trial.material_key, key).is_some_and(|reason| reason != Mismatch::Effects)
            || (trial.metrics.is_none()
                && !self.no_stone.contains(&trial.number)
                && !self
                    .pending
                    .iter()
                    .any(|(number, _)| *number == trial.number))
    }

    /// The trials "Re-score Trials" scores: the ones [`Self::needs_rescore`] names, each as its
    /// own design under the Crystal Axis of the design now (`now`), with its own effects kept.
    /// The caller files each score under the key of the conditions it scored it in.
    #[must_use]
    pub fn items_to_rescore(&self, key: &str, now: &Design) -> Vec<RescoreItem> {
        self.list
            .iter()
            .filter(|trial| self.wants_rescore(trial, key))
            .map(|trial| {
                let mut design = trial.design.clone();
                design.render_effects = with_axis_of(&design.render_effects, &now.render_effects);
                RescoreItem {
                    number: trial.number,
                    design,
                    solved: trial.solved.clone(),
                }
            })
            .collect()
    }

    /// Files the figures the strip scored for trials that were recorded before it had them.
    ///
    /// `generation_now` is the design generation now (`None` when no design is open). For each
    /// pending trial whose generation `figures_of` has figures for, the metrics and the key
    /// they were scored under are stored and the trial leaves the pending list. A trial whose
    /// generation has passed without figures leaves the pending list too, so "Re-score Trials"
    /// scores it.
    ///
    /// The answer is `true` when a waiting trial got its figures or left the waiting list.
    pub fn fill_pending(
        &mut self,
        generation_now: Option<u64>,
        figures_of: &dyn Fn(u64) -> Option<(String, Option<RowMetrics>)>,
    ) -> bool {
        let Some(generation_now) = generation_now else {
            return false;
        };
        let waiting = self.pending.len();
        let list = &mut self.list;
        self.pending.retain(|&(number, generation)| {
            if let Some((key, metrics)) = figures_of(generation) {
                // The key the strip scored them under: the design the trial recorded.
                list.set_metrics(number, metrics, &key);
                return false;
            }
            // The design moved on without the strip scoring that generation: "Re-score Trials"
            // does it.
            generation_now == generation && list.get(number).is_some()
        });
        self.pending.len() != waiting
    }

    /// Files the figures a re-score has delivered for `number`: scored under `key`, or `None`
    /// for a design that gives no stone (marked so that no re-score is offered again).
    pub fn file_rescored(&mut self, number: u32, metrics: Option<RowMetrics>, key: &str) {
        if metrics.is_none() {
            self.no_stone.insert(number);
        }
        self.failed.remove(&number);
        // Filed under the key of the orientation the trial was scored in.
        self.list.set_metrics(number, metrics, key);
    }

    /// Notes that the scoring of trial `number` failed under the design key `key`, so that no
    /// re-score offers it again under that key; `false`, and nothing kept, when the list holds
    /// no such trial.
    pub fn file_failed(&mut self, number: u32, key: &str) -> bool {
        if self.list.get(number).is_none() {
            return false;
        }
        self.failed.insert(number, key.to_owned());
        true
    }

    /// Files the pattern figures a "Measure the Pattern" has delivered for `number`, measured
    /// against `stamp` while the trial's figures were filed under `filed`: a measurement made
    /// against another material or another Baseline than the ones now, or before the trial was
    /// scored again, is not shown.
    pub fn file_pattern(
        &mut self,
        number: u32,
        measured: MeasuredPattern,
        stamp: PatternStamp,
        filed: String,
    ) {
        if self
            .list
            .set_pattern(number, TrialPattern::Measured(Box::new(measured)))
        {
            self.measured.insert(number, (stamp, filed));
        }
    }

    /// Stores pattern figures that are not an on-demand measurement (a Paths run's) on trial
    /// `number`: they cannot go stale.
    pub fn set_pattern(&mut self, number: u32, pattern: TrialPattern) {
        if self.list.set_pattern(number, pattern) {
            self.measured.remove(&number);
        }
    }

    /// One look at the history for "Record Every Change": `true` when the caller should hold a
    /// Manual trial at `now_ms` and push it.
    ///
    /// `epoch` is the design epoch, `revisions` the history's `(revision, undone)` pairs, and
    /// `has_design` whether a design is open. A committed edit is seen once; an Undo, a Redo or
    /// a jump is never one, and neither is an edit a hook told the book about
    /// ([`Self::own_edit_recorded`]). An edit made while the one-per-second gate is shut stays
    /// owed until the gate opens or the step ceases to be the newest done one.
    pub fn wants_edit_trial(
        &mut self,
        epoch: u64,
        revisions: &[(u64, bool)],
        has_design: bool,
        now_ms: u64,
    ) -> bool {
        let landed = self.watch.observe(epoch, revisions);
        if !self.every_change || !has_design {
            return false;
        }
        self.owed = owed_after(self.owed, landed, newest_done(revisions));
        if self.owed.is_none() {
            return false;
        }
        if self.gate.allow(now_ms) {
            self.owed = None;
            return true;
        }
        false
    }

    /// Selects trial `number`, or clears the selection with `None`.
    pub const fn select(&mut self, number: Option<u32>) {
        self.selected = number;
    }

    /// Flips a trial's star and returns the new state; `None` when there is no such trial.
    pub fn toggle_star(&mut self, number: u32) -> Option<bool> {
        self.list.toggle_star(number)
    }

    /// Sets a trial's note; whether there was such a trial.
    pub fn set_note(&mut self, number: u32, note: &str) -> bool {
        self.list.set_note(number, note)
    }

    /// Removes trial `number`, with whatever was waiting for it; whether there was such a
    /// trial. A removed selected trial is no longer selected.
    pub fn remove(&mut self, number: u32) -> bool {
        let removed = self.list.remove(number);
        self.pending.retain(|(pending, _)| *pending != number);
        self.no_stone.remove(&number);
        self.failed.remove(&number);
        self.measured.remove(&number);
        if self.selected == Some(number) {
            self.selected = None;
        }
        removed
    }
}
