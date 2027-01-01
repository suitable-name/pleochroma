//! What the Angle Sweep dialog shows: the table rows, the chart lines, the readout, the
//! status lines and the dialog's sentences, as plain view structs and strings built from
//! the engine's rows.
//!
//! A front end maps the plain view structs onto its own row types; the dialog's rules stay
//! here.

use super::state::SweepDialog;
use crate::sweep::{
    SweepMetric, SweepOutcome, SweepRow, best_flags, chart_path, chart_x_percent, hover_text,
    series_range_text,
};
use std::fmt::Write as _;

/// The readout before the pointer or a row has picked an angle.
pub const READOUT_HINT: &str = "Move the pointer over the chart, or pick a row in the table.";

/// The label of "Use this angle" when no angle is picked.
pub const USE_LABEL: &str = "Use This Angle";

/// What the dialog says when the design has no tier a sweep can vary.
pub const NOTHING_TO_SWEEP: &str = "No tier of this design has an angle a sweep can vary. A table, \
    a culet, a girdle and a tier whose angle follows a relation cannot be swept.";

/// What "Use this angle" says once the design has moved on.
pub const DESIGN_MOVED_ON: &str = "The design has changed since this sweep ran, so its rows no \
    longer describe it. Run the sweep again.";

/// What the dialog says when the tier it was set to is no longer in the design.
pub const TIER_GONE: &str =
    "The tier chosen here is no longer in the design, so the form shows another one.";

/// The hint under the form: `left_out`, with [`TIER_GONE`] in front when a chosen tier was
/// gone.
#[must_use]
pub fn form_notice(gone: bool, left_out: &str) -> String {
    match (gone, left_out.is_empty()) {
        (false, _) => left_out.to_owned(),
        (true, true) => TIER_GONE.to_owned(),
        (true, false) => format!("{TIER_GONE} {left_out}"),
    }
}

/// What the copy toast says once the sweep table is on the clipboard.
pub const CSV_COPIED: &str = "Copied the sweep as CSV.";

/// The save dialog's title when saving the sweep table as CSV.
pub const SAVE_CSV_TITLE: &str = "Save the Angle Sweep as CSV";

/// What "Use this angle" says once it has made an angle the tier's: the tier's name, the
/// new angle as a magnitude and how to undo it.
#[must_use]
pub fn angle_used_text(tier_name: &str, angle_deg: f64) -> String {
    format!(
        "{tier_name} is now {:.2}\u{b0}. Undo (Ctrl+Z) puts it back.",
        angle_deg.abs()
    )
}

/// The length of one dash of a dashed line, in screen pixels.
pub const DASH_PX: f64 = 6.0;

/// The length of the gap between two dashes of a dashed line, in screen pixels.
pub const GAP_PX: f64 = 4.0;

/// The plot's size in pixels when the dialog has not told it yet; only the dash length
/// depends on it.
pub const DEFAULT_PLOT_PX: (f64, f64) = (900.0, 150.0);

/// The status column of a row.
#[must_use]
pub const fn status_label(row: &SweepRow) -> &'static str {
    match (row.is_current, row.is_valid()) {
        (true, true) => "Current",
        (true, false) => "Current (not valid)",
        (false, false) => "Not valid",
        (false, true) => "",
    }
}

/// One table cell: the figure as the table shows it and whether it is the best of its column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepCellView {
    /// The figure with two decimals, or `-` when the row has none.
    pub text: String,
    /// Whether this is the best value of the column.
    pub best: bool,
}

/// One row of the table: the angle, its status, one cell per column and the notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepRowView {
    /// The angle as a magnitude with two decimals.
    pub angle: String,
    /// The status column ([`status_label`]).
    pub status: &'static str,
    /// Whether this is the design's own angle.
    pub is_current: bool,
    /// Whether the angle gives a stone that was scored.
    pub is_valid: bool,
    /// One cell per column, in `columns` order.
    pub cells: Vec<SweepCellView>,
    /// The row's remarks as one line.
    pub notes: String,
}

/// The table: a row per angle, a cell per column, the best figure of each column marked.
#[must_use]
pub fn table_views(outcome: &SweepOutcome, columns: &[SweepMetric]) -> Vec<SweepRowView> {
    let flags = best_flags(&outcome.rows);
    outcome
        .rows
        .iter()
        .zip(flags)
        .map(|(row, flags)| SweepRowView {
            angle: format!("{:.2}", row.angle_deg.abs()),
            status: status_label(row),
            is_current: row.is_current,
            is_valid: row.is_valid(),
            cells: columns
                .iter()
                .map(|&metric| SweepCellView {
                    text: metric.cell_text(row),
                    best: flags.get(metric),
                })
                .collect(),
            notes: row.notes_text(),
        })
        .collect()
}

/// One table column: its title, the figure's number and whether its chart line is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepColumnView {
    /// The column title in the table.
    pub title: String,
    /// The number the front end knows the figure by ([`SweepMetric::index`]).
    pub series: usize,
    /// Whether the figure's line is on the chart.
    pub shown: bool,
}

/// The column titles, each telling whether the figure's line is on the chart.
#[must_use]
pub fn column_views(columns: &[SweepMetric], shown: &[SweepMetric]) -> Vec<SweepColumnView> {
    columns
        .iter()
        .map(|&metric| SweepColumnView {
            title: metric.column_title().to_owned(),
            series: metric.index(),
            shown: shown.contains(&metric),
        })
        .collect()
}

/// Whether a figure's line is drawn dashed.
///
/// Contrast is: its line would otherwise sit among ten thin solid lines, and as a lone cool
/// blue it was too close to Fire's purple, so it takes the neutral light color and a dash
/// that survives color-blindness.
#[must_use]
pub const fn is_dashed(metric: SweepMetric) -> bool {
    matches!(metric, SweepMetric::Contrast)
}

/// Cuts a chart path (SVG `M x y L x y ...` in the 0..100 viewbox) into dashes of `dash_px`
/// with gaps of `gap_px` screen pixels, for a plot of `width_px` by `height_px`.
///
/// Each dash is its own `M ... L ...` sub-path. Lengths are measured in pixels (the viewbox
/// is stretched unevenly), the dash phase carries across the data points of a sub-path so a
/// corner does not restart the pattern, and a new `M` starts the pattern afresh. A sub-path
/// of fewer than two points has no length and draws nothing. A size, dash or gap that is not
/// positive returns `commands` unchanged.
#[must_use]
pub fn dash_path(
    commands: &str,
    (width_px, height_px): (f64, f64),
    dash_px: f64,
    gap_px: f64,
) -> String {
    if !(width_px > 0.0 && height_px > 0.0 && dash_px > 0.0 && gap_px > 0.0) {
        return commands.to_owned();
    }
    let mut subpaths: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut tokens = commands.split_whitespace();
    while let Some(token) = tokens.next() {
        let mut number = || tokens.next().and_then(|text| text.parse::<f64>().ok());
        let (Some(x), Some(y)) = (number(), number()) else {
            break;
        };
        match token {
            "M" => subpaths.push(vec![(x, y)]),
            _ => {
                if let Some(points) = subpaths.last_mut() {
                    points.push((x, y));
                }
            }
        }
    }
    let (kx, ky) = (width_px / 100.0, height_px / 100.0);
    let cycle = dash_px + gap_px;
    let mut out = String::new();
    let mut put = |command: char, x: f64, y: f64| {
        if !out.is_empty() {
            out.push(' ');
        }
        let _ = write!(out, "{command} {x:.2} {y:.2}");
    };
    for points in &subpaths {
        // `phase` is the distance into the dash-and-gap cycle; the pattern starts on a dash.
        let mut phase = 0.0_f64;
        let mut open = false;
        for pair in points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let length = ((bx - ax) * kx).hypot((by - ay) * ky);
            let mut done = 0.0_f64;
            loop {
                if done >= length {
                    break;
                }
                let on = phase < dash_px;
                let edge = if on { dash_px } else { cycle };
                let remaining = edge - phase;
                let step = remaining.min(length - done);
                if on && !open {
                    let t = done / length;
                    put('M', (bx - ax).mul_add(t, ax), (by - ay).mul_add(t, ay));
                    open = true;
                }
                done += step;
                if on {
                    let t = done / length;
                    put('L', (bx - ax).mul_add(t, ax), (by - ay).mul_add(t, ay));
                }
                if step >= remaining {
                    // The step ended exactly on a dash or a cycle edge.
                    phase = if on { dash_px } else { 0.0 };
                    if on {
                        open = false;
                    }
                } else {
                    phase += step;
                }
            }
        }
    }
    out
}

/// One drawn chart line: its path commands and the figure's number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepPathView {
    /// The SVG path data (`M x y L x y ...`), already cut into dashes for a dashed figure.
    pub commands: String,
    /// The number the front end knows the figure by ([`SweepMetric::index`]).
    pub series: usize,
}

/// The chart lines for `lines`; a figure with no value anywhere draws nothing. Dashed
/// figures come as dash segments for a plot of `plot_px` (width, height) pixels.
#[must_use]
pub fn path_views(
    rows: &[SweepRow],
    lines: &[SweepMetric],
    plot_px: (f64, f64),
) -> Vec<SweepPathView> {
    lines
        .iter()
        .filter_map(|&metric| {
            let mut commands = chart_path(rows, metric);
            if is_dashed(metric) {
                commands = dash_path(&commands, plot_px, DASH_PX, GAP_PX);
            }
            (!commands.is_empty()).then(|| SweepPathView {
                commands,
                series: metric.index(),
            })
        })
        .collect()
}

/// One drawn line's legend: what its height means and the figure's number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepLegendView {
    /// The line's lowest and highest value, with the figure's name and unit.
    pub text: String,
    /// The number the front end knows the figure by ([`SweepMetric::index`]).
    pub series: usize,
}

/// What each drawn line's height means (its lowest and highest value).
#[must_use]
pub fn legend_views(rows: &[SweepRow], lines: &[SweepMetric]) -> Vec<SweepLegendView> {
    lines
        .iter()
        .map(|&metric| SweepLegendView {
            text: series_range_text(rows, metric),
            series: metric.index(),
        })
        .collect()
}

/// The ends of the angle axis (flattest on the left, magnitudes), or empty texts for no
/// rows.
#[must_use]
pub fn axis_labels(rows: &[SweepRow]) -> (String, String) {
    let low = rows.iter().map(|row| row.angle_deg.abs()).reduce(f64::min);
    let high = rows.iter().map(|row| row.angle_deg.abs()).reduce(f64::max);
    match (low, high) {
        (Some(low), Some(high)) => (format!("{low:.2}\u{b0}"), format!("{high:.2}\u{b0}")),
        _ => (String::new(), String::new()),
    }
}

/// A row's x position on the chart, in 0..100 percent, or `None` when it is not shown
/// (no row is picked, or the index is past the last row).
#[must_use]
pub fn chart_x(rows: &[SweepRow], row: Option<usize>) -> Option<f64> {
    row.filter(|&index| index < rows.len())
        .map(|index| chart_x_percent(rows, index))
}

/// `1 angle`, `21 angles`.
fn angle_count(count: usize) -> String {
    format!("{count} angle{}", if count == 1 { "" } else { "s" })
}

/// The title over the results: the tier and how many angles came back.
#[must_use]
pub fn result_title(outcome: &SweepOutcome) -> String {
    let mut title = format!(
        "{}: {}, {} valid",
        outcome.tier_name,
        angle_count(outcome.rows.len()),
        outcome.valid_count()
    );
    if outcome.cancelled {
        let _ = write!(title, " (stopped, {} were planned)", outcome.requested);
    }
    title
}

/// The status line when a sweep is over.
#[must_use]
pub fn finished_status(outcome: &SweepOutcome) -> String {
    let done = outcome.rows.len();
    if outcome.cancelled {
        format!(
            "Stopped: {done} of {} done.",
            angle_count(outcome.requested)
        )
    } else if outcome.valid_count() == 0 {
        format!(
            "Done: {}, but none gives a stone. See the notes column.",
            angle_count(done)
        )
    } else {
        format!(
            "Done: {}, {} valid.",
            angle_count(done),
            outcome.valid_count()
        )
    }
}

/// The status line while a sweep runs.
#[must_use]
pub fn running_status(done: usize, total: usize) -> String {
    format!("{done} of {} done", angle_count(total))
}

/// The sentence under the chart: the angle under the pointer, else the selected angle, else
/// a hint.
#[must_use]
pub fn readout(dialog: &SweepDialog) -> String {
    let rows = dialog.rows();
    let (index, prefix) = match (dialog.hover, dialog.selected) {
        (Some(index), _) => (index, ""),
        (None, Some(index)) => (index, "Selected: "),
        (None, None) => return READOUT_HINT.to_owned(),
    };
    let Some(row) = rows.get(index) else {
        return READOUT_HINT.to_owned();
    };
    let mut text = format!("{prefix}{}", hover_text(rows, index, &dialog.lines()));
    if row.is_valid() && !row.notes.is_empty() {
        let _ = write!(text, " ({})", row.notes_text());
    }
    text
}

/// The label of "Use this angle": it names the angle once one is picked.
#[must_use]
pub fn use_label(dialog: &SweepDialog) -> String {
    dialog.pick().map_or_else(
        || USE_LABEL.to_owned(),
        |pick| format!("Use {:.2}\u{b0}", pick.angle_deg.abs()),
    )
}

/// Why the selected row cannot be used now; empty when it can.
#[must_use]
pub fn use_refusal(dialog: &SweepDialog) -> &'static str {
    let rows = dialog.rows();
    if rows.is_empty() {
        return "Run a sweep first.";
    }
    let Some(row) = dialog.selected.and_then(|at| rows.get(at)) else {
        return "Select an angle first, in the table or on the chart.";
    };
    if row.is_current {
        "The design already has this angle. Select another one."
    } else if dialog.pick().is_none() {
        "This angle gives no stone. Select another one."
    } else {
        ""
    }
}

/// The file name the CSV is offered under: `<design> <tier> angle sweep.csv`, with the
/// design title and tier name passed through the editor's file-name rule.
#[must_use]
pub fn csv_file_name(design_title: &str, tier_name: &str) -> String {
    let stem = format!("{design_title} {tier_name} angle sweep");
    format!("{}.csv", crate::files::sanitize_file_name(&stem))
}
