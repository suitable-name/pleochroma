//! What the Angle Sweep dialog's Two Tiers mode remembers between callbacks.
//!
//! The cells being shown, the figure on the map, the selected and hovered pairs, the form
//! check and the question about a long sweep with tilt averages. Plain data and decisions,
//! no GUI toolkit types, so they are tested without a window.

use super::text::pair_count;
use crate::{
    HistoryDesignId, ResultBasis, basis_is_stale,
    solve_policy::SolveCostEstimate,
    sweep::{
        Fields, Sweep2dError, Sweep2dOutcome, Sweep2dPlan, SweepDialog, SweepMetric, TierChoice,
        default_down_tier, default_range_2d, estimate_seconds_2d, format_angle_input,
        format_duration_estimate, parse_sweep_range, plan_sweep_2d,
    },
};
use pleochroma_cut_core::Design;

/// A tilt sweep of more cells than this asks before it runs.
pub const TILT_CONFIRM_CELLS: usize = 100;

/// What the Two Tiers form comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked2d {
    /// A grid that can run, with the line that tells the cutter what it will do.
    Ready {
        /// The grid the two ranges make.
        plan: Sweep2dPlan,
        /// How many angle pairs it tries and how long that takes.
        summary: String,
    },
    /// Why it cannot run, in a sentence for the dialog.
    Refused(String),
}

/// The range a tier starts with in Two Tiers: two degrees either side of its angle in
/// half-degree steps, as magnitudes, flattest first.
#[must_use]
pub fn default_fields_2d(angle_deg: f64) -> Fields {
    let range = default_range_2d(angle_deg);
    Fields {
        from: format_angle_input(range.from_deg),
        to: format_angle_input(range.to_deg),
        step: format_angle_input(range.step_deg),
    }
}

/// The entry of `tiers` the down tier starts on.
///
/// `tiers` lists design positions as the combo lists them. The down tier starts on the
/// first tier on the other side of the girdle from the across tier `a_choice`, else the
/// first other tier, else the across tier itself (the form then says why it cannot run).
#[must_use]
pub fn default_b_choice(design: &Design, tiers: &[usize], a_choice: usize) -> usize {
    default_down_tier(design, tiers, a_choice)
}

/// `Across tier: ...` or `Down tier: ...` before a sentence about one axis.
fn axis_message(across: bool, message: &str) -> String {
    let which = if across { "Across tier" } else { "Down tier" };
    format!("{which}: {message}")
}

/// The sentence for a grid that cannot run.
#[must_use]
pub fn refusal_text(error: &Sweep2dError) -> String {
    match error {
        Sweep2dError::Axis { across, error } => axis_message(*across, &error.to_string()),
        other => other.to_string(),
    }
}

/// `21 × 17 = 357 angle pairs · about 12 seconds`.
pub(super) fn summary_line(plan: &Sweep2dPlan, seconds: f64) -> String {
    format!(
        "{} \u{d7} {} = {} \u{b7} {}",
        plan.columns(),
        plan.rows(),
        pair_count(plan.len()),
        format_duration_estimate(seconds)
    )
}

/// Reads the form: each tier's three fields, the grid they make, and its summary line.
///
/// Cheap (it never solves), so the dialog calls it on every keystroke. `across` and `down`
/// are `(tier, fields)`.
#[must_use]
pub fn check_2d(
    design: &Design,
    across: (usize, &Fields),
    down: (usize, &Fields),
    tilt_average: bool,
    workers: usize,
) -> Checked2d {
    let read = |is_across: bool, fields: &Fields| {
        parse_sweep_range(&fields.from, &fields.to, &fields.step)
            .map_err(|error| axis_message(is_across, &error.to_string()))
    };
    let (range_a, range_b) = match (read(true, across.1), read(false, down.1)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(message), _) | (_, Err(message)) => return Checked2d::Refused(message),
    };
    plan_sweep_2d(design, across.0, &range_a, down.0, &range_b).map_or_else(
        |error| Checked2d::Refused(refusal_text(&error)),
        |plan| {
            let seconds = estimate_seconds_2d(
                plan.len(),
                tilt_average,
                workers,
                SolveCostEstimate::of(design),
            );
            let summary = summary_line(&plan, seconds);
            Checked2d::Ready { plan, summary }
        },
    )
}

/// Whether a sweep of `cells` angle pairs asks before it runs: it uses tilt averages and is
/// long.
#[must_use]
pub const fn needs_tilt_confirm(cells: usize, tilt_average: bool) -> bool {
    tilt_average && cells > TILT_CONFIRM_CELLS
}

/// The question the form asks before a long sweep with tilt averages.
#[must_use]
pub fn tilt_question(seconds: f64) -> String {
    format!(
        "This sweep takes {} with Tilt Averages. Run it?",
        format_duration_estimate(seconds)
    )
}

/// The three number fields that describe `angles` (signed as stored, ascending magnitude):
/// the first and last as magnitudes and the widest gap as the step. A single angle keeps
/// `previous_step`.
#[must_use]
pub fn axis_fields(angles: &[f64], previous_step: &str) -> Fields {
    let first = angles.first().map_or(0.0, |angle| angle.abs());
    let last = angles.last().map_or(0.0, |angle| angle.abs());
    let step = angles
        .windows(2)
        .map(|pair| (pair[1].abs() - pair[0].abs()).abs())
        .filter(|gap| *gap > 1e-9)
        .reduce(f64::max);
    Fields {
        from: format_angle_input(first),
        to: format_angle_input(last),
        step: step.map_or_else(|| previous_step.to_owned(), format_angle_input),
    }
}

/// The figures the map can show for `outcome`: the fast ones, the yield when the rough has a
/// volume, Contrast when a cell measured it, and the tilt averages when the sweep asked for them.
#[must_use]
pub fn figures_of(outcome: &Sweep2dOutcome) -> Vec<SweepMetric> {
    SweepMetric::ALL
        .into_iter()
        .filter(|metric| match metric {
            SweepMetric::TiltBrilliance
            | SweepMetric::TiltWindowing
            | SweepMetric::TiltExtinction => outcome.tilt_average,
            SweepMetric::Yield | SweepMetric::Contrast => outcome
                .cells
                .iter()
                .any(|cell| metric.value_of(cell.metrics.as_ref()).is_some()),
            _ => true,
        })
        .collect()
}

/// The pair of angles "Use These Angles" would set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick2d {
    /// The cell in the grid.
    pub col: usize,
    /// The cell's row in the grid.
    pub row: usize,
    /// The across tier (position in the design).
    pub tier_a: usize,
    /// The across angle to set, degrees, signed as the tier stores it.
    pub angle_a: f64,
    /// The down tier (position in the design).
    pub tier_b: usize,
    /// The down angle to set, degrees, signed as the tier stores it.
    pub angle_b: f64,
}

/// The Two Tiers form as it was when the dialog went back to One Tier, so coming back finds
/// it as it was left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedForm {
    /// The entries of the two tier combos.
    pub a_index: i32,
    /// The entry of the down tier combo.
    pub b_index: i32,
    /// The two tiers' number fields.
    pub a: Fields,
    /// The down tier's number fields.
    pub b: Fields,
}

impl SavedForm {
    /// The form with both combo entries moved to the tiers they stood for, among
    /// `choices`; `None` when one of them is gone. `dialog` still lists the old entries.
    #[must_use]
    pub fn follow(&self, dialog: &SweepDialog, choices: &[TierChoice]) -> Option<Self> {
        Some(Self {
            a_index: dialog.follow(choices, self.a_index)?,
            b_index: dialog.follow(choices, self.b_index)?,
            a: self.a.clone(),
            b: self.b.clone(),
        })
    }
}

/// The Two Tiers mode's state.
pub struct TwoTierDialog {
    /// The designs the shown or running sweep describes; "Use These Angles" refuses once
    /// the open design is none of them.
    pub basis: Option<ResultBasis>,
    /// The finished or stopped sweep being shown.
    pub outcome: Option<Sweep2dOutcome>,
    /// The figure on the map.
    pub figure: SweepMetric,
    /// Whether the plateau is outlined.
    pub contour: bool,
    /// The selected pair, `(column, row)`.
    pub selected: Option<(usize, usize)>,
    /// The pair under the pointer.
    pub hover: Option<(usize, usize)>,
    /// Whether the question about a long tilt sweep was answered with "Run Anyway" in this
    /// dialog session.
    pub tilt_confirmed: bool,
    /// The grid waiting for that answer, with the design it was planned from.
    pub pending: Option<(Sweep2dPlan, HistoryDesignId)>,
    /// The form as it was left when the dialog went back to One Tier; `None` before it has
    /// been filled in this dialog session.
    pub saved: Option<SavedForm>,
    /// How the sweep of this mode goes or ended; empty before one ran.
    pub status: String,
}

impl Default for TwoTierDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl TwoTierDialog {
    /// The dialog before a sweep has run or the form has been filled in.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            basis: None,
            outcome: None,
            figure: SweepMetric::Brilliance,
            contour: true,
            selected: None,
            hover: None,
            tilt_confirmed: false,
            pending: None,
            saved: None,
            status: String::new(),
        }
    }

    /// Everything a new dialog session starts without: the cells, the question and the form.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Forgets the cells being shown, and the selection and hover with them.
    pub fn clear_results(&mut self) {
        self.outcome = None;
        self.selected = None;
        self.hover = None;
    }

    /// The figures the map offers; none before a sweep has finished.
    #[must_use]
    pub fn figures(&self) -> Vec<SweepMetric> {
        self.outcome.as_ref().map_or_else(Vec::new, figures_of)
    }

    /// The position of the figure on the map among [`Self::figures`] (the first when the
    /// figure is not offered by this sweep).
    #[must_use]
    pub fn figure_position(&self) -> usize {
        self.figures()
            .iter()
            .position(|metric| *metric == self.figure)
            .unwrap_or(0)
    }

    /// The figure on the map, which is the first one offered when the held one is not.
    #[must_use]
    pub fn metric(&self) -> SweepMetric {
        self.figures()
            .get(self.figure_position())
            .copied()
            .unwrap_or(self.figure)
    }

    /// Puts the figure at `index` of [`Self::figures`] on the map; `false` for no such one.
    pub fn set_figure_index(&mut self, index: usize) -> bool {
        self.figures().get(index).copied().is_some_and(|metric| {
            self.figure = metric;
            true
        })
    }

    /// Whether the cell `(col, row)` finished.
    fn has_cell(&self, col: usize, row: usize) -> bool {
        self.outcome
            .as_ref()
            .is_some_and(|outcome| outcome.cell_at(col, row).is_some())
    }

    /// Selects the cell `(col, row)`; `false` (and nothing changes) when it did not finish.
    pub fn select(&mut self, col: usize, row: usize) -> bool {
        if self.has_cell(col, row) {
            self.selected = Some((col, row));
            true
        } else {
            false
        }
    }

    /// Points at a cell (`None` for a pointer that has left the map). Returns whether the
    /// hovered cell changed.
    pub fn hover_at(&mut self, cell: Option<(usize, usize)>) -> bool {
        let cell = cell.filter(|&(col, row)| self.has_cell(col, row));
        let changed = cell != self.hover;
        self.hover = cell;
        changed
    }

    /// Moves the selection by `(dcol, drow)` cells, starting from the selected cell, else
    /// from the design's own pair, and stopping at the edge of the grid. A pointer resting on
    /// the map gives way to the keys, so that the readout names the pair they chose. `false`
    /// when neither the selection nor the pointed pair changed.
    pub fn step_selection(&mut self, dcol: isize, drow: isize) -> bool {
        let Some(outcome) = &self.outcome else {
            return false;
        };
        let (columns, rows) = (outcome.plan.columns(), outcome.plan.rows());
        if columns == 0 || rows == 0 {
            return false;
        }
        let from = self
            .selected
            .or_else(|| outcome.current_cell().map(|cell| (cell.col, cell.row)))
            .unwrap_or((0, 0));
        let col = from.0.saturating_add_signed(dcol).min(columns - 1);
        let row = from.1.saturating_add_signed(drow).min(rows - 1);
        let pointed = self.hover.take().is_some();
        if Some((col, row)) == self.selected {
            return pointed;
        }
        self.select(col, row) || pointed
    }

    /// The pair "Use These Angles" sets: the selected cell, when it is a valid pair other
    /// than the one the design already has.
    #[must_use]
    pub fn pick(&self) -> Option<Pick2d> {
        let outcome = self.outcome.as_ref()?;
        let (col, row) = self.selected?;
        let cell = outcome.cell_at(col, row)?;
        // A cell's angles are real, finite angles off flat and below a vertical facet
        // before they are ever handed to an edit.
        let real = |angle: f64| angle.is_finite() && angle.abs() < 90.0;
        let usable = real(cell.angle_a) && real(cell.angle_b);
        (usable && cell.is_valid() && !cell.is_current).then_some(Pick2d {
            col,
            row,
            tier_a: outcome.plan.tier_a,
            angle_a: cell.angle_a,
            tier_b: outcome.plan.tier_b,
            angle_b: cell.angle_b,
        })
    }

    /// The names the across and the down tier had when the sweep ran.
    #[must_use]
    pub fn swept_pair_names(&self) -> Option<(&str, &str)> {
        self.outcome.as_ref().map(|outcome| {
            (
                outcome.plan.tier_a_name.as_str(),
                outcome.plan.tier_b_name.as_str(),
            )
        })
    }

    /// Whether there are cells and the design `now` is not one they describe.
    #[must_use]
    pub fn is_old(&self, now: &HistoryDesignId) -> bool {
        self.outcome.is_some() && basis_is_stale(self.basis.as_ref(), now)
    }

    /// Records that the cell `(col, row)` was made the design's pair: it is now the current
    /// cell, and `basis` is the design after that edit (the other cells stay true, because
    /// each is the design with only these two tiers' angles changed).
    pub fn mark_applied(&mut self, col: usize, row: usize, basis: ResultBasis) {
        if let Some(outcome) = &mut self.outcome {
            for cell in &mut outcome.cells {
                cell.is_current = cell.col == col && cell.row == row;
            }
            let angles = outcome
                .cell_at(col, row)
                .map(|cell| (cell.angle_a, cell.angle_b));
            if let Some((angle_a, angle_b)) = angles {
                outcome.plan.current_col = col;
                outcome.plan.current_row = row;
                outcome.plan.current_a_deg = angle_a;
                outcome.plan.current_b_deg = angle_b;
            }
        }
        self.basis = Some(basis);
    }
}
