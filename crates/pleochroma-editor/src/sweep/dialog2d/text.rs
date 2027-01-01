//! What the Angle Sweep dialog's Two Tiers mode shows, as plain values and strings.
//!
//! The heat map's legend texts, the readout of the pair under the pointer or the selected
//! pair, the axis labels, the status lines and the mode's sentences, built from the
//! engine's cells. A front end maps the plain views onto its own row types; the mode's
//! rules and words stay here.

use super::state::TwoTierDialog;
use crate::{
    live_deltas::{DeltaFigure, figure_deltas},
    sweep::{
        RowMetrics, Sweep2dOutcome, SweepMetric,
        heatmap::{self, CellFigure, Pixels},
    },
};
use std::fmt::Write as _;

/// The readout before the pointer or a click has picked a pair.
pub const READOUT_HINT_2D: &str = "Move the pointer over the map, or click a pair.";

/// A position that is not on the map (a front end's "not shown" value).
pub const NOT_SHOWN: f64 = -1.0;

/// How many times finer "Refine Around This" makes the grid's step around the chosen pair.
pub const REFINE_TIMES_FINER: f64 = 2.0;

/// What the sweep says when its worker stopped before it could report a result.
pub const SWEEP_STOPPED_UNEXPECTEDLY: &str = "The sweep stopped unexpectedly.";

/// The status line while a cancelled sweep finishes.
pub const STOPPING: &str = "Stopping...";

/// What "Use These Angles" says when both tiers already have the pair's angles.
pub const NO_CHANGE: &str = "No change.";

/// Why the selected pair cannot be used now; empty when it can.
#[must_use]
pub fn use_refusal(state: &TwoTierDialog) -> &'static str {
    let Some(outcome) = &state.outcome else {
        return "Run a sweep first.";
    };
    let Some(cell) = state
        .selected
        .and_then(|(col, row)| outcome.cell_at(col, row))
    else {
        return "Select an angle pair first, on the map.";
    };
    if cell.is_current {
        "The design already has this pair. Select another one."
    } else if state.pick().is_none() {
        "This pair gives no stone. Select another one."
    } else {
        ""
    }
}

/// The name of a figure in the combo.
#[must_use]
pub const fn figure_label(metric: SweepMetric) -> &'static str {
    match metric {
        SweepMetric::Brilliance => "Brilliance",
        SweepMetric::Windowing => "Windowing",
        SweepMetric::Extinction => "Extinction",
        SweepMetric::Fire => "Fire",
        SweepMetric::Scintillation => "Scintillation",
        SweepMetric::Yield => "Yield",
        SweepMetric::TiltBrilliance => "Tilt Brilliance",
        SweepMetric::TiltWindowing => "Tilt Windowing",
        SweepMetric::TiltExtinction => "Tilt Extinction",
        SweepMetric::Contrast => "Contrast",
    }
}

/// `1 angle pair`, `21 angle pairs`.
pub(super) fn pair_count(count: usize) -> String {
    format!("{count} angle pair{}", if count == 1 { "" } else { "s" })
}

/// `figure` of every cell of the grid, row-major: a block, hatched (no stone), or nothing
/// (the sweep never reached the cell, or the cell has no value for this figure).
#[must_use]
pub fn cell_figures(outcome: &Sweep2dOutcome, metric: SweepMetric) -> Vec<CellFigure> {
    let mut figures = vec![CellFigure::Pending; outcome.plan.len()];
    for cell in &outcome.cells {
        let index = outcome.plan.index_of(cell.col, cell.row);
        let Some(slot) = figures.get_mut(index) else {
            continue;
        };
        *slot = match (&cell.metrics, metric.value_of(cell.metrics.as_ref())) {
            (None, _) => CellFigure::Invalid,
            (Some(_), Some(value)) => CellFigure::Value(value),
            (Some(_), None) => CellFigure::Pending,
        };
    }
    figures
}

/// A figure as the legend shows it: one decimal and the unit.
fn value_text(metric: SweepMetric, value: f64) -> String {
    format!("{value:.1}{}", metric.unit())
}

/// The values at the dark and the bright end of the scale, in the figure's units; empty
/// texts when no cell has a value.
#[must_use]
pub fn legend_texts(metric: SweepMetric, range: Option<(f64, f64)>) -> (String, String) {
    let Some((low, high)) = range else {
        return (String::new(), String::new());
    };
    let (worst, best) = if metric.higher_is_better() {
        (low, high)
    } else {
        (high, low)
    };
    (value_text(metric, worst), value_text(metric, best))
}

/// The sentence under the color scale.
fn legend_note(contour: bool) -> String {
    let mut note = "Bright cells are the best. Hatched cells give no stone. A ring marks the \
        design's own pair and a star the best pair."
        .to_owned();
    if contour {
        note.push_str(
            " The outline marks the pairs that are as good as the best one, within the noise \
             of the figure.",
        );
    }
    note
}

/// Everything the map and its scale show for one figure.
pub struct HeatView {
    /// The heat map: one block per pair, row-major.
    pub heat: Pixels,
    /// The color scale beside the map.
    pub legend: Pixels,
    /// The value at the dark end of the scale.
    pub legend_low: String,
    /// The value at the bright end of the scale.
    pub legend_high: String,
    /// The sentence under the color scale.
    pub legend_note: String,
    /// The best pair, `(column, row)`.
    pub best: Option<(usize, usize)>,
}

/// The map of `metric` over the cells of `outcome`, with the plateau outlined when `contour`.
#[must_use]
pub fn heat_view(outcome: &Sweep2dOutcome, metric: SweepMetric, contour: bool) -> HeatView {
    let (columns, rows) = (outcome.plan.columns(), outcome.plan.rows());
    let figures = cell_figures(outcome, metric);
    let higher_is_better = metric.higher_is_better();
    let plateau = if contour {
        heatmap::plateau(metric, &figures)
    } else {
        vec![false; figures.len()]
    };
    let (legend_low, legend_high) = legend_texts(metric, heatmap::value_range(&figures));
    HeatView {
        heat: heatmap::render((columns, rows), &figures, higher_is_better, &plateau),
        legend: heatmap::legend_pixels(),
        legend_low,
        legend_high,
        legend_note: legend_note(contour),
        best: heatmap::best_index(&figures, higher_is_better)
            .map(|index| (index % columns.max(1), index / columns.max(1))),
    }
}

/// `Crown Main, 32.50° to 36.50°`: a tier's name and the range of its angles (magnitudes,
/// flattest first).
#[must_use]
pub fn axis_label(name: &str, angles: &[f64]) -> String {
    match (angles.first(), angles.last()) {
        (Some(first), Some(last)) => format!(
            "{name}, {:.2}\u{b0} to {:.2}\u{b0}",
            first.abs(),
            last.abs()
        ),
        _ => name.to_owned(),
    }
}

/// The title over the results: the two tiers and how many pairs came back.
#[must_use]
pub fn result_title(outcome: &Sweep2dOutcome) -> String {
    let mut title = format!(
        "{} and {}: {}, {} valid",
        outcome.plan.tier_a_name,
        outcome.plan.tier_b_name,
        pair_count(outcome.cells.len()),
        outcome.valid_count()
    );
    if outcome.cancelled {
        let _ = write!(title, " (stopped, {} were planned)", outcome.requested);
    }
    title
}

/// The status line when a sweep is over.
#[must_use]
pub fn finished_status(outcome: &Sweep2dOutcome) -> String {
    let done = outcome.cells.len();
    if outcome.cancelled {
        format!("Stopped: {done} of {} done.", pair_count(outcome.requested))
    } else if outcome.valid_count() == 0 {
        format!(
            "Done: {}, but none gives a stone. Hover over a hatched pair to see why.",
            pair_count(done)
        )
    } else {
        format!(
            "Done: {}, {} valid.",
            pair_count(done),
            outcome.valid_count()
        )
    }
}

/// The status line while a sweep runs.
#[must_use]
pub fn running_status(done: usize, total: usize) -> String {
    format!("{done} of {} done", pair_count(total))
}

/// The readout of one pair: its angles, its figures with the change against the design's
/// own pair, and notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readout {
    /// `Crown Main 34.75°, Pavilion Main 41.25°`.
    pub head: String,
    /// Each figure with its change, and its tone: 0 about the same, 1 better, 2 worse.
    pub items: Vec<(String, i32)>,
    /// Why the pair gives no stone, or what to watch at it; empty for none.
    pub notes: String,
}

/// The figures of a pair when there is no pair of the design to compare with.
fn plain_items(figures: &RowMetrics) -> Vec<(String, i32)> {
    DeltaFigure::ALL
        .into_iter()
        .filter_map(|figure| {
            let value = figure.value(figures)?;
            // The warning count is a whole number; none is not worth a word.
            if figure == DeltaFigure::Warnings && value < 0.5 {
                return None;
            }
            Some((
                format!(
                    "{} {}{}",
                    figure.short_label(),
                    figure.cell_text(value),
                    figure.unit()
                ),
                0,
            ))
        })
        .collect()
}

/// How many figures the readout of a pair of this sweep can show at most: every figure that at
/// least one of its pairs has. It is the same for every pair, so the room for them is fixed.
#[must_use]
pub fn readout_figures(outcome: &Sweep2dOutcome) -> usize {
    DeltaFigure::ALL
        .into_iter()
        .filter(|figure| {
            outcome
                .cells
                .iter()
                .filter_map(|cell| cell.metrics.as_ref())
                .any(|metrics| figure.value(metrics).is_some())
        })
        .count()
}

/// The readout of the cell `(column, row)` (`hovering` for the pair under the pointer, else
/// it is the selected one), or the hint for none.
#[must_use]
pub fn readout(outcome: &Sweep2dOutcome, cell: Option<(usize, usize)>, hovering: bool) -> Readout {
    let Some(found) = cell.and_then(|(col, row)| outcome.cell_at(col, row)) else {
        return Readout {
            head: READOUT_HINT_2D.to_owned(),
            items: Vec::new(),
            notes: String::new(),
        };
    };
    let plan = &outcome.plan;
    let mut head = format!(
        "{}{} {:.2}\u{b0}, {} {:.2}\u{b0}",
        if hovering { "" } else { "Selected: " },
        plan.tier_a_name,
        found.angle_a.abs(),
        plan.tier_b_name,
        found.angle_b.abs()
    );
    if found.is_current {
        head.push_str(" (the design's own pair)");
    }
    let current = outcome.current_cell().and_then(|own| own.metrics);
    let items = match (found.metrics, current) {
        (Some(now), Some(was)) => figure_deltas(&was, &now)
            .into_iter()
            .filter(|delta| {
                // No warnings before and after is not worth a word.
                delta.figure != DeltaFigure::Warnings
                    || delta.after >= 0.5
                    || delta.change.abs() >= 0.5
            })
            .map(|delta| {
                // `delta.text` is "<value> <signed change>": the change goes in brackets so
                // it reads as the change against the design's own pair, not a second figure.
                let text = delta.text.rsplit_once(' ').map_or_else(
                    || delta.text.clone(),
                    |(value, change)| format!("{value} ({change})"),
                );
                (
                    format!("{} {text}", delta.figure.short_label()),
                    delta.tone.code(),
                )
            })
            .collect(),
        (Some(now), None) => plain_items(&now),
        (None, _) => Vec::new(),
    };
    let notes = match (found.metrics.is_some(), found.notes.is_empty()) {
        (true, true) => String::new(),
        (true, false) => found.notes_text(),
        (false, true) => "This pair gives no stone.".to_owned(),
        (false, false) => format!("This pair gives no stone: {}.", found.notes_text()),
    };
    Readout { head, items, notes }
}

/// The file name the CSV is offered under: `<design> <tier> and <tier> angle sweep.csv`, with
/// the design title and tier names passed through the editor's file-name rule.
#[must_use]
pub fn csv_file_name_2d(design_title: &str, tier_a: &str, tier_b: &str) -> String {
    let stem = format!("{design_title} {tier_a} and {tier_b} angle sweep");
    format!("{}.csv", crate::files::sanitize_file_name(&stem))
}

/// The center of the cell `(column, row)` as fractions of the image, or "not shown"
/// ([`NOT_SHOWN`]).
#[must_use]
pub fn center_of(cell: Option<(usize, usize)>, columns: usize, rows: usize) -> (f64, f64) {
    match cell {
        Some((col, row)) if col < columns && row < rows => (
            (col as f64 + 0.5) / columns as f64,
            (row as f64 + 0.5) / rows as f64,
        ),
        _ => (NOT_SHOWN, NOT_SHOWN),
    }
}

/// What "Use These Angles" says once it has set the pair: each tier's name, its new angle
/// as a magnitude, and how to undo it.
#[must_use]
pub fn pair_used_text(tier_a: &str, angle_a: f64, tier_b: &str, angle_b: f64) -> String {
    format!(
        "{tier_a} is now {:.2}\u{b0} and {tier_b} is now {:.2}\u{b0}. Undo (Ctrl+Z) puts them \
         back.",
        angle_a.abs(),
        angle_b.abs()
    )
}

/// What the toast says once the sweep's cells were written to the file at `path`.
#[must_use]
pub fn csv_saved_text(path: &str) -> String {
    format!("Saved the sweep to {path}.")
}
