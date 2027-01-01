//! Trials: the numbered list of the states a cutter tried by hand, with their figures, to
//! compare, restore or keep. Session only: nothing here is written to the library.
//!
//! This is the toolkit-free core; each front end holds one [`TrialBook`] and maps
//! [`TrialsView`] to its own rows.
//!
//! - [`TrialList`] numbers the trials (numbers only go up), caps the list at
//!   [`MAX_TRIALS`] (the oldest unstarred trial drops first, and a new trial is always
//!   kept), and keeps notes and stars.
//! - [`TrialBook`] is the list with the rules around it: automatic labels from the tier diff
//!   ([`trial_label`]), the figures a trial was scored under ([`trial_key`], [`mismatch`]),
//!   the one-per-second rule of "Record Every Change" ([`EditWatch`], [`RecordGate`]),
//!   which trials "Re-score Trials" scores ([`TrialBook::items_to_rescore`]) and the pattern
//!   stamps ([`TrialBook::file_pattern`]).
//! - [`hold_now`] and [`hold_other`] build the trial a hook records before it has a number.
//! - [`restore_edit`] turns a trial into the one-step edit that brings its design back,
//!   refusing a trial of a design that is no longer open.
//! - [`trial_rows`] is the table: per-figure text, the change against the Baseline (the
//!   [`crate::live_deltas`] rule), the origin, the star and the best mark per column. Only
//!   trials scored in the material of the current key ([`trial_material_part`]) compete for
//!   the best marks and the figure order; the others are marked not comparable.
//! - The `present` module builds the view's rows and figure groups, `texts` holds the action
//!   sentences and `pattern` traces a trial's and the Baseline's pattern under the
//!   Grading tray.

mod book;
#[cfg(test)]
mod book_tests;
mod held;
mod keys;
mod pattern;
mod present;
mod preview;
mod rows;
#[cfg(test)]
mod stamp_tests;
#[cfg(test)]
mod tests;
mod texts;
mod watch;

pub use book::{PatternStamp, RescoreItem, TrialBook, ViewInputs, comparable_baseline};
pub use held::{HeldTrial, StripState, hold_now, hold_other};
pub use keys::{
    Mismatch, StoredSections, axis_part, key_with_axis, material_key, material_part, mismatch,
    optics_stamp, scored_key, trial_key, trial_key_with_optics, with_axis_of,
};
pub use pattern::{
    BaselinePattern, NoPattern, RESCORE_FIRST_TEXT, at_own_width, measure_pattern,
    measure_pattern_of, measure_pattern_stack, measured_pattern, pattern_subject,
};
pub use present::{
    COLUMNS, CellView, EMPTY_TEXT, FigureGroup, FigureLine, FiguresBlock, NOT_SCORED, OTHER_AXIS,
    OTHER_EFFECTS, OTHER_MATERIAL, OTHER_OPTICS, PATTERN_CAPTION, PatternState, RescoreState,
    RowView, SCORED_TILT_CAPTION, SORTS, TABLE_UP_CAPTION, TrialsView, baseline_row_of, cell_of,
    figures_block, group, line_of, missing_cell, pattern_rows, percent_spec, row_of, run_groups,
    scintillation_group, scored_groups, sort_for, tilt_rows,
};
pub use preview::PreviewMark;
pub use rows::{BestMarks, TrialCell, TrialRowView, best_marks, trial_rows, trial_rows_sorted};
pub use texts::{
    ALL_SCORED_TEXT, CURRENT_DESIGN_LABEL, CURRENT_TRIAL_TEXT, EDITOR_BUSY_TEXT, LEGEND_TEXT,
    NO_DESIGN_TEXT, NO_SELECTION_TEXT, NO_STONE_PATTERN_TEXT, NOTE_LIMIT, PATTERN_BUSY_TEXT,
    PICKED_HINT, PICKED_SHOWN_HINT, PREVIEW_OTHER_VIEW_TEXT, PREVIEW_SHOWN_TEXT,
    PREVIEW_SOLVING_TEXT, TRIAL_GONE_TEXT, VS_BASELINE, VS_START, cannot_take_text, checked_note,
    kept_text, preview_failed_text, restore_label, restored_text, selected_label,
    trial_side_label, unscored_text,
};
pub use watch::{
    EditWatch, MIN_GAP_MS, RecordGate, WATCH_LIMIT, newest_done, owed_after, revisions_of,
};

use crate::{
    comparison::{Comparison, DiffStatus, compare_concave, compare_flat},
    live_deltas::DeltaFigure,
    retarget::plan::tier_display_names,
    sweep::RowMetrics,
};
use pleochroma::{color::metrics::PatternFigures, geometry::meet_solver::SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, explore::PathFigures};

/// The most trials a list holds.
pub const MAX_TRIALS: usize = 50;

/// How many changes an automatic label names before it says "and N more".
const LABEL_CHANGES: usize = 3;

/// The refusal for a trial of another design.
const OTHER_DESIGN: &str = "This trial belongs to a design that is no longer open.";

/// The mark in a trial key before its orientation part starts ([`trial_axis_part`]).
pub const TRIAL_AXIS_MARK: &str = ";caxis=";

/// The material part of a trial key: the whole key when it names no orientation.
///
/// What tells trials scored in one material from those of another; only trials with the
/// same material part as the current key compete for the best marks and the figure order.
#[must_use]
pub fn trial_material_part(key: &str) -> &str {
    key.find(TRIAL_AXIS_MARK).map_or(key, |at| &key[..at])
}

/// The orientation part of a trial key (`;caxis=...`), empty when the key names none.
///
/// What tells a trial that differs only in its orientation from one of another material.
#[must_use]
pub fn trial_axis_part(key: &str) -> &str {
    key.find(TRIAL_AXIS_MARK).map_or("", |at| &key[at..])
}

/// Where a trial came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrialOrigin {
    /// Kept by hand ("Keep as Trial") or recorded after an edit.
    Manual,
    /// An angle taken from a one-tier sweep.
    Sweep,
    /// A pair of angles taken from a two-tier sweep.
    TwoTierSweep,
    /// A candidate applied from Optimize.
    OptimizeCandidate,
    /// The design as it was just before an Optimize apply.
    BeforeOptimize,
    /// The design as it was just before a Retarget apply.
    BeforeRetarget,
    /// A tier accepted in Tune.
    Tune,
    /// The design as it was just before a Design Paths apply.
    BeforePaths,
    /// A path applied from Design Paths.
    PathCandidate,
}

impl TrialOrigin {
    /// The name shown in the table.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Sweep => "Sweep",
            Self::TwoTierSweep => "Two-Tier Sweep",
            Self::OptimizeCandidate => "Optimize Candidate",
            Self::BeforeOptimize => "Before Optimize",
            Self::BeforeRetarget => "Before Retarget",
            Self::Tune => "Tune",
            Self::BeforePaths => "Before Design Paths",
            Self::PathCandidate => "Design Path",
        }
    }
}

/// The figures of a trial that comes from a Paths run, and those of the design that was open.
///
/// The Paths panel sets them when it records a trial of origin [`TrialOrigin::PathCandidate`] or
/// [`TrialOrigin::BeforePaths`] ([`TrialList::set_pattern`]): the figures of the path (or of the
/// open design, for the design before the apply) and of the design that was open at the run.
#[derive(Debug, Clone)]
pub struct RunFigures {
    /// The figures of the trial's design, as the run measured them.
    pub path: PathFigures,
    /// The figures of the design that was open at the run: the trial's changes are read against
    /// these.
    pub base: PathFigures,
}

/// The pattern figures of a trial measured on demand ("Measure the Pattern").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasuredPattern {
    /// The rock stack's figures of the trial's design.
    pub trial: PatternFigures,
    /// The Baseline's, when it has a design: the changes are read against these.
    pub baseline: Option<PatternFigures>,
}

/// Where a trial's pattern figures came from.
#[derive(Debug, Clone)]
pub enum TrialPattern {
    /// From a Paths run.
    Run(Box<RunFigures>),
    /// Measured on demand.
    Measured(Box<MeasuredPattern>),
}

/// One state the cutter tried.
#[derive(Debug, Clone)]
pub struct Trial {
    /// Its pattern figures; `None` until a Paths run hands them in or "Measure the Pattern" makes
    /// them. Session only, like the trial.
    pub pattern: Option<TrialPattern>,
    /// The trial's number: starts at 1, goes up, never reused while the list lives.
    pub number: u32,
    /// The design, as it was.
    pub design: Design,
    /// Its solved masts, when it had a solve.
    pub solved: Option<Vec<SolvedTier>>,
    /// Its scored figures; `None` when they were not scored (yet).
    pub metrics: Option<RowMetrics>,
    /// The material the figures were scored in; a trial of another material shows its
    /// figures grey until re-scored.
    pub material_key: String,
    /// The epoch of the design the trial belongs to (see [`restore_edit`]).
    pub design_epoch: u64,
    /// The automatic label, from the tier diff ([`trial_label`]).
    pub label: String,
    /// The cutter's own note.
    pub note: String,
    /// Where the trial came from.
    pub origin: TrialOrigin,
    /// Whether the cutter starred it; a starred trial outlives the cap.
    pub starred: bool,
}

/// What a caller hands to [`TrialList::push`]: a trial before it has a number.
#[derive(Debug, Clone)]
pub struct TrialDraft {
    /// The design to keep.
    pub design: Design,
    /// Its solved masts, when it had a solve.
    pub solved: Option<Vec<SolvedTier>>,
    /// Its scored figures, when scored.
    pub metrics: Option<RowMetrics>,
    /// The material the figures were scored in.
    pub material_key: String,
    /// The epoch of the design the trial belongs to.
    pub design_epoch: u64,
    /// The label (see [`trial_label`]).
    pub label: String,
    /// Where the trial came from.
    pub origin: TrialOrigin,
}

/// The order of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrialSort {
    /// By trial number, oldest first.
    Number,
    /// By one figure, best first among the trials of the current material; trials of
    /// another material come last.
    Figure(DeltaFigure),
}

/// The trials of one open design.
#[derive(Debug, Clone)]
pub struct TrialList {
    trials: Vec<Trial>,
    next_number: u32,
}

impl Default for TrialList {
    fn default() -> Self {
        Self::new()
    }
}

impl TrialList {
    /// An empty list; the first trial is number 1.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            trials: Vec::new(),
            next_number: 1,
        }
    }

    /// Adds a trial and returns its number.
    ///
    /// Makes room first: when the list is full, the oldest unstarred trial drops; if every
    /// trial is starred, the oldest one drops as a last resort. The new trial is always kept.
    pub fn push(&mut self, draft: TrialDraft) -> u32 {
        let number = self.next_number;
        self.next_number = self.next_number.saturating_add(1);
        while self.trials.len() >= MAX_TRIALS {
            let drop = self
                .trials
                .iter()
                .position(|trial| !trial.starred)
                .unwrap_or(0);
            self.trials.remove(drop);
        }
        self.trials.push(Trial {
            number,
            design: draft.design,
            solved: draft.solved,
            metrics: draft.metrics,
            material_key: draft.material_key,
            design_epoch: draft.design_epoch,
            label: draft.label,
            note: String::new(),
            pattern: None,
            origin: draft.origin,
            starred: false,
        });
        number
    }

    /// Removes a trial; whether there was one.
    pub fn remove(&mut self, number: u32) -> bool {
        let before = self.trials.len();
        self.trials.retain(|trial| trial.number != number);
        self.trials.len() != before
    }

    /// Sets a trial's note; whether there was such a trial.
    pub fn set_note(&mut self, number: u32, note: &str) -> bool {
        self.get_mut(number).is_some_and(|trial| {
            note.clone_into(&mut trial.note);
            true
        })
    }

    /// Flips a trial's star and returns the new state; `None` when there is no such trial.
    pub fn toggle_star(&mut self, number: u32) -> Option<bool> {
        let trial = self.get_mut(number)?;
        trial.starred = !trial.starred;
        Some(trial.starred)
    }

    /// Stores re-scored figures (and the material they were scored in) on a trial; whether
    /// there was such a trial.
    pub fn set_metrics(
        &mut self,
        number: u32,
        metrics: Option<RowMetrics>,
        material_key: &str,
    ) -> bool {
        self.get_mut(number).is_some_and(|trial| {
            trial.metrics = metrics;
            material_key.clone_into(&mut trial.material_key);
            true
        })
    }

    /// Stores the pattern figures of a trial; whether there was such a trial.
    pub fn set_pattern(&mut self, number: u32, pattern: TrialPattern) -> bool {
        self.get_mut(number).is_some_and(|trial| {
            trial.pattern = Some(pattern);
            true
        })
    }

    /// Empties the list, for a newly opened design. Numbering starts again at 1.
    pub fn clear(&mut self) {
        self.trials.clear();
        self.next_number = 1;
    }

    /// The trial with `number`.
    #[must_use]
    pub fn get(&self, number: u32) -> Option<&Trial> {
        self.trials.iter().find(|trial| trial.number == number)
    }

    fn get_mut(&mut self, number: u32) -> Option<&mut Trial> {
        self.trials.iter_mut().find(|trial| trial.number == number)
    }

    /// The trials, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Trial> {
        self.trials.iter()
    }

    /// How many trials the list holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.trials.len()
    }

    /// Whether the list is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.trials.is_empty()
    }

    /// The trials in the order of `sort`: by number, or by one figure.
    ///
    /// In figure order the trials scored in the material of `current_key`
    /// ([`trial_material_part`]) that have the figure come first, best first (ties by
    /// number), then the other trials of that material, then the trials of other materials
    /// by number.
    #[must_use]
    pub fn sort_by(&self, sort: TrialSort, current_key: &str) -> Vec<&Trial> {
        let mut sorted: Vec<&Trial> = self.trials.iter().collect();
        if let TrialSort::Figure(figure) = sort {
            let material = trial_material_part(current_key);
            sorted.sort_by(|a, b| figure_order(a, b, figure, material));
        }
        sorted
    }
}

/// Orders two trials by one figure within the material `material`: the trials with the
/// figure come first, best first (ties and the rest by number); see [`TrialList::sort_by`].
fn figure_order(a: &Trial, b: &Trial, figure: DeltaFigure, material: &str) -> std::cmp::Ordering {
    let ranked = |trial: &Trial| -> (u8, Option<f64>) {
        if trial_material_part(&trial.material_key) == material {
            let value = trial.metrics.as_ref().and_then(|m| figure.value(m));
            (u8::from(value.is_none()), value)
        } else {
            (2, None)
        }
    };
    match (ranked(a), ranked(b)) {
        ((0, Some(x)), (0, Some(y))) => {
            let order = x.total_cmp(&y);
            let order = if figure.higher_is_better() {
                order.reverse()
            } else {
                order
            };
            order.then(a.number.cmp(&b.number))
        }
        (first, second) => first.0.cmp(&second.0).then(a.number.cmp(&b.number)),
    }
}

/// Summarizes the tier changes from `previous` to `design` without solving either design.
///
/// Flat tiers come first, followed by concave tiers. Within each family, rows follow the
/// new design's order. Runs of removals follow the surviving tier that preceded them
/// in the old design, or appear first if there was no predecessor. A tier that moved
/// and changed is listed once by its change. Flat angles use magnitudes, e.g.
/// `P1 40.75 → 41.25`.
///
/// Reordering alone is summarized as "Moved N tiers". Other labels name up to three
/// differing rows before "and N more", using the old name or table code for removals
/// and the new one for other rows. When no tier differs, the label is "No angle change".
#[must_use]
pub fn trial_label(previous: &Design, design: &Design) -> String {
    let flat = compare_flat(previous, None, design, None);
    let concave = compare_concave(previous, design);
    let statuses = flat
        .iter()
        .map(|row| row.status)
        .chain(concave.iter().map(|row| row.status))
        .filter(|&status| status != DiffStatus::Same);
    let (total, moved) = statuses.fold((0_usize, 0), |(total, moved), status| {
        (total + 1, moved + usize::from(status == DiffStatus::Moved))
    });
    if total == 0 {
        return "No angle change".to_owned();
    }
    if moved == total {
        return moved_label(moved);
    }

    let before_names = tier_display_names(previous);
    let after_names = tier_display_names(design);
    let flat_changes = flat
        .iter()
        .filter_map(|row| flat_label_change(row, &before_names, &after_names));
    let before_codes = previous.tier_codes().concave;
    let after_codes = design.tier_codes().concave;
    let concave_changes = concave.iter().filter_map(|row| {
        let name = row.after.or(row.before)?.name.trim();
        let name = if name.is_empty() {
            let code = row
                .after_index
                .and_then(|i| after_codes.get(i))
                .or_else(|| row.before_index.and_then(|i| before_codes.get(i)))?;
            code.code.as_str()
        } else {
            name
        };
        named_label_change(name, row.status)
    });
    let changes: Vec<_> = flat_changes
        .chain(concave_changes)
        .take(LABEL_CHANGES)
        .collect();
    let mut label = changes.join(", ");
    let more = total.saturating_sub(LABEL_CHANGES);
    if more > 0 {
        label = format!("{label} and {more} more");
    }
    label
}

fn moved_label(count: usize) -> String {
    let tiers = if count == 1 { "tier" } else { "tiers" };
    format!("Moved {count} {tiers}")
}

fn flat_label_change(
    row: &Comparison<'_, ConstraintTier>,
    before_names: &[String],
    after_names: &[String],
) -> Option<String> {
    let name = row
        .after_index
        .and_then(|i| after_names.get(i))
        .or_else(|| row.before_index.and_then(|i| before_names.get(i)))?;
    if row.angle_changed
        && let (Some(was), Some(now)) = (row.before, row.after)
    {
        return Some(format!(
            "{name} {:.2} \u{2192} {:.2}",
            was.angle_deg.abs(),
            now.angle_deg.abs()
        ));
    }
    if row.indices_changed {
        return Some(format!("{name} indices"));
    }
    named_label_change(name, row.status)
}

fn named_label_change(name: &str, status: DiffStatus) -> Option<String> {
    let action = match status {
        DiffStatus::Added => "added",
        DiffStatus::Removed => "removed",
        DiffStatus::Changed => "changed",
        DiffStatus::Moved => "moved",
        DiffStatus::Same => return None,
    };
    Some(format!("{name} {action}"))
}

/// Why a design made at epoch `design_epoch` (a trial's, a path's) cannot be restored or
/// saved while the design of `current_epoch` is open; `None` when it is the same design.
#[must_use]
pub const fn other_design_refusal(design_epoch: u64, current_epoch: u64) -> Option<&'static str> {
    if design_epoch == current_epoch {
        None
    } else {
        Some(OTHER_DESIGN)
    }
}

/// The edit that brings `trial`'s design back into `current`, for the caller to apply with
/// `try_apply_mapped(edit, Some(format!("Restore Trial {n}")))` (one undo step).
///
/// `Ok(None)` means the trial is the current design: nothing to apply. A trial of another
/// epoch (a design that is no longer open) is refused.
///
/// # Errors
/// The refusal text for a trial of another epoch, or the reason the two designs cannot be
/// bridged by an edit.
pub fn restore_edit(
    current: &Design,
    trial: &Trial,
    current_epoch: u64,
) -> Result<Option<Edit>, String> {
    if let Some(refusal) = other_design_refusal(trial.design_epoch, current_epoch) {
        return Err(refusal.to_owned());
    }
    crate::variants::replacement_edit(current, &trial.design)
        .map_err(|refusal| refusal.sentence(crate::variants::ReplacementSource::Trial))
}
