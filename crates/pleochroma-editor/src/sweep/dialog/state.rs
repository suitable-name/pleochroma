//! What the Angle Sweep dialog remembers between callbacks: the rows being shown, which
//! lines the chart draws, and the selected and hovered rows.
//!
//! Plain data and decisions, no GUI toolkit types, so they are tested without a window.

use crate::{
    HistoryDesignId, ResultBasis, basis_is_stale,
    sweep::{SweepMetric, SweepOutcome, SweepRow, TierChoice, nearest_row},
};

/// The figures drawn as lines when the dialog is first opened.
pub const DEFAULT_SHOWN: [SweepMetric; 3] = [
    SweepMetric::Brilliance,
    SweepMetric::Windowing,
    SweepMetric::Extinction,
];

/// The angle "Use this angle" would set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    /// The row in the table.
    pub row: usize,
    /// The tier (position in the design) the sweep varied.
    pub tier: usize,
    /// The angle to set, degrees, signed as the tier stores it (a pavilion tier's is
    /// negative). Anything shown to a person uses its magnitude.
    pub angle_deg: f64,
}

/// Where a key moves the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStep {
    /// The row above.
    Previous,
    /// The row below.
    Next,
    /// The first row.
    First,
    /// The last row.
    Last,
}

impl RowStep {
    /// The step a front end numbers `code`: 0 previous, 1 next, 2 first, 3 last.
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Previous),
            1 => Some(Self::Next),
            2 => Some(Self::First),
            3 => Some(Self::Last),
            _ => None,
        }
    }
}

/// The dialog's state.
pub struct SweepDialog {
    /// The entries of the tier combo, in its order.
    choices: Vec<TierChoice>,
    /// The designs the shown or running sweep describes; "Use this angle" refuses once the
    /// open design is none of them.
    pub basis: Option<ResultBasis>,
    /// The finished or stopped sweep being shown.
    pub outcome: Option<SweepOutcome>,
    /// The figures whose lines the chart draws.
    pub shown: Vec<SweepMetric>,
    /// The selected row (a click on the table or the chart).
    pub selected: Option<usize>,
    /// The row under the pointer on the chart.
    pub hover: Option<usize>,
    /// How the sweep of this mode goes or ended; empty before one ran.
    pub status: String,
}

impl Default for SweepDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl SweepDialog {
    /// The dialog before it has opened: no tiers, no rows, the three main lines shown.
    #[must_use]
    pub fn new() -> Self {
        Self {
            choices: Vec::new(),
            basis: None,
            outcome: None,
            shown: DEFAULT_SHOWN.to_vec(),
            selected: None,
            hover: None,
            status: String::new(),
        }
    }

    /// Takes `choices` as the entries of the tier combo.
    pub fn list(&mut self, choices: Vec<TierChoice>) {
        self.choices = choices;
    }

    /// The design tier (position) of each entry of the tier combo.
    #[must_use]
    pub fn tiers(&self) -> Vec<usize> {
        self.choices.iter().map(|choice| choice.tier).collect()
    }

    /// The design tier (position) of the combo entry `entry`; `None` for no such entry.
    #[must_use]
    pub fn tier_at(&self, entry: i32) -> Option<usize> {
        self.choice(entry).map(|choice| choice.tier)
    }

    /// The combo entry of the design tier `tier`; `None` when the combo does not offer it.
    #[must_use]
    pub fn entry_of(&self, tier: usize) -> Option<i32> {
        let at = self.choices.iter().position(|choice| choice.tier == tier)?;
        i32::try_from(at).ok()
    }

    /// The entry of `choices` that is the tier `entry` stands for now; `None` when it is gone.
    #[must_use]
    pub fn follow(&self, choices: &[TierChoice], entry: i32) -> Option<i32> {
        let held = self.choice(entry)?;
        let at = choices
            .iter()
            .position(|offered| is_same_tier(held, offered))?;
        i32::try_from(at).ok()
    }

    /// The combo entry `entry`.
    fn choice(&self, entry: i32) -> Option<&TierChoice> {
        self.choices.get(usize::try_from(entry).ok()?)
    }

    /// Whether there are rows and the design `now` is not one they describe.
    #[must_use]
    pub fn is_old(&self, now: &HistoryDesignId) -> bool {
        self.outcome.is_some() && basis_is_stale(self.basis.as_ref(), now)
    }

    /// The rows being shown; none before a sweep has finished.
    #[must_use]
    pub fn rows(&self) -> &[SweepRow] {
        self.outcome
            .as_ref()
            .map_or(&[][..], |outcome| outcome.rows.as_slice())
    }

    /// Forgets the rows being shown, and the selection and hover with them.
    pub fn clear_results(&mut self) {
        self.outcome = None;
        self.selected = None;
        self.hover = None;
    }

    /// The figures the table has a column for: the fast ones, the yield when the rough has
    /// a volume, and the tilt averages when the sweep asked for them.
    #[must_use]
    pub fn columns(&self) -> Vec<SweepMetric> {
        self.outcome.as_ref().map_or_else(Vec::new, columns_of)
    }

    /// The figures drawn as lines: the shown ones that have a column.
    #[must_use]
    pub fn lines(&self) -> Vec<SweepMetric> {
        self.columns()
            .into_iter()
            .filter(|metric| self.shown.contains(metric))
            .collect()
    }

    /// Shows or hides the line of `metric`.
    pub fn toggle(&mut self, metric: SweepMetric) {
        if let Some(at) = self.shown.iter().position(|shown| *shown == metric) {
            self.shown.remove(at);
        } else {
            self.shown.push(metric);
        }
    }

    /// Selects row `index`; `false` (and nothing changes) when there is no such row.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.rows().len() {
            self.selected = Some(index);
            true
        } else {
            false
        }
    }

    /// Moves the selection by a key and stops at the ends. With nothing selected, `Previous` and
    /// `Next` take the first row. A pointer resting on the chart gives way to the keys, so that
    /// the readout names the angle they chose. `false` when neither the selection nor the hover
    /// changed.
    pub fn step_selection(&mut self, step: RowStep) -> bool {
        let Some(last) = self.rows().len().checked_sub(1) else {
            return false;
        };
        let target = match (step, self.selected) {
            (RowStep::First, _) | (RowStep::Previous | RowStep::Next, None) => 0,
            (RowStep::Last, _) => last,
            (RowStep::Previous, Some(at)) => at.saturating_sub(1),
            (RowStep::Next, Some(at)) => at.saturating_add(1).min(last),
        };
        let changed = self.selected != Some(target) || self.hover.is_some();
        self.selected = Some(target);
        self.hover = None;
        changed
    }

    /// Points at the row nearest to `fraction` of the way across the plot (`None` for a
    /// pointer that has left it). Returns whether the hovered row changed.
    pub fn hover_at(&mut self, fraction: Option<f64>) -> bool {
        let hovered = fraction.and_then(|fraction| nearest_row(self.rows(), fraction));
        let changed = hovered != self.hover;
        self.hover = hovered;
        changed
    }

    /// The angle "Use this angle" sets: the selected row, when it is a valid angle other
    /// than the one the design already has.
    #[must_use]
    pub fn pick(&self) -> Option<Pick> {
        let outcome = self.outcome.as_ref()?;
        let row = self.selected?;
        let selected = outcome.rows.get(row)?;
        // A record's angle is a real, finite angle off flat and below a vertical facet
        // before it is ever handed to an edit.
        let usable = selected.angle_deg.is_finite() && selected.angle_deg.abs() < 90.0;
        (usable && selected.is_valid() && !selected.is_current).then_some(Pick {
            row,
            tier: outcome.tier,
            angle_deg: selected.angle_deg,
        })
    }

    /// The name the swept tier had when the sweep ran.
    #[must_use]
    pub fn swept_tier_name(&self) -> Option<&str> {
        self.outcome
            .as_ref()
            .map(|outcome| outcome.tier_name.as_str())
    }

    /// Records that row `row` was made the design's angle: it is now the current row, and
    /// `basis` is the design after that edit (the other rows stay true, because each is the
    /// design with only that tier's angle changed).
    pub fn mark_applied(&mut self, row: usize, basis: ResultBasis) {
        if let Some(outcome) = &mut self.outcome {
            for (at, entry) in outcome.rows.iter_mut().enumerate() {
                entry.is_current = at == row;
            }
            if let Some(angle_deg) = outcome.rows.get(row).map(|entry| entry.angle_deg) {
                outcome.current_deg = angle_deg;
            }
        }
        self.basis = Some(basis);
    }
}

/// Whether `offered` is the tier `held` was: by id, else by position and name (the label's
/// angle changes with every edit).
fn is_same_tier(held: &TierChoice, offered: &TierChoice) -> bool {
    match (held.id, offered.id) {
        (Some(held_id), Some(offered_id)) => held_id == offered_id,
        _ => held.tier == offered.tier && name_in(&held.label) == name_in(&offered.label),
    }
}

/// The tier's name in a combo label: the text between "N. " and " (".
fn name_in(label: &str) -> &str {
    let rest = label.split_once(". ").map_or(label, |(_, rest)| rest);
    rest.rsplit_once(" (").map_or(rest, |(name, _)| name)
}

/// The entry a tier combo stands on after its list changed, and whether its tier was gone:
/// `found` when the tier is still there, else `fallback`.
#[must_use]
pub fn followed(found: Option<i32>, fallback: usize) -> (i32, bool) {
    found.map_or_else(
        || (i32::try_from(fallback).unwrap_or(0), true),
        |entry| (entry, false),
    )
}

/// The figures `outcome` has a column for: every figure, except the tilt averages of a sweep
/// without them and the yield and Contrast of a sweep that has no value for them.
#[must_use]
pub fn columns_of(outcome: &SweepOutcome) -> Vec<SweepMetric> {
    SweepMetric::ALL
        .into_iter()
        .filter(|metric| match metric {
            SweepMetric::TiltBrilliance
            | SweepMetric::TiltWindowing
            | SweepMetric::TiltExtinction => outcome.tilt_average,
            SweepMetric::Yield | SweepMetric::Contrast => {
                outcome.rows.iter().any(|row| metric.value(row).is_some())
            }
            _ => true,
        })
        .collect()
}
