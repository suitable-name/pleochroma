//! What the Tune view shows: the tier rows, the title, the mini sweep's chart marks and the
//! sentences, built from plain data.
//!
//! The builders take plain data and return plain structs (no window needed), so they are
//! tested directly; each front end maps these views onto its own row types.

use super::{
    mini_sweep::{ANGLE_EPSILON_DEG, FIGURES, best_row, plateau_rows},
    order::{Side, TierInfo},
};
use crate::sweep::{
    SweepMetric, SweepRow, chart_path, chart_x_percent, format_angle_input, hover_text,
    nearest_row, series_range_text,
};
use pleochroma_cut_core::TierId;
use std::collections::BTreeSet;

/// The chart's left and right margins in percent of the viewbox: the numbers
/// `crate::sweep::chart_path` uses, so a mark lands on the line.
pub const MARGIN_X: f64 = 2.0;
/// The chart's top and bottom margins in percent of the viewbox.
pub const MARGIN_Y: f64 = 6.0;
// Both margins are exact constants, so subtracting them one at a time gives the same value
// as the plain `100.0 - 2.0 * MARGIN_*` arithmetic and needs no fused multiply-add.
/// The width of the chart's plot in percent of the viewbox.
pub const PLOT_WIDTH: f64 = 100.0 - MARGIN_X - MARGIN_X;
/// The height of the chart's plot in percent of the viewbox.
pub const PLOT_HEIGHT: f64 = 100.0 - MARGIN_Y - MARGIN_Y;

/// Two chart values this close are the same height.
pub const FLAT_SPAN: f64 = 1e-9;

/// `41.25°`: an angle as a person reads it (a magnitude, two decimals).
#[must_use]
pub fn format_angle(angle_deg: f64) -> String {
    format!("{:.2}\u{b0}", angle_deg.abs())
}

/// "40.75 → 41.25" when `now_deg` differs from the Baseline's angle `start_deg`, else empty.
#[must_use]
pub fn change_text(start_deg: Option<f64>, now_deg: f64) -> String {
    match start_deg {
        Some(start) if (start.abs() - now_deg.abs()).abs() >= 0.005 => {
            format!("{:.2} \u{2192} {:.2}", start.abs(), now_deg.abs())
        }
        _ => String::new(),
    }
}

/// The title over the picked tier: `PAVILION MAIN (P1) 41.25°`, or `P1 41.25°` for a tier whose
/// name is its code.
#[must_use]
pub fn title_text(info: &TierInfo) -> String {
    let angle = format_angle(info.angle_deg);
    if info.name == info.code || info.code.is_empty() {
        format!("{} {angle}", info.name.to_uppercase())
    } else {
        format!("{} ({}) {angle}", info.name.to_uppercase(), info.code)
    }
}

/// The note of a row that cannot be picked: what its angle follows, or why a girdle tier is
/// left alone.
#[must_use]
pub fn note_of(info: &TierInfo) -> String {
    info.relation.as_ref().map_or_else(
        || {
            if info.side == Side::Girdle {
                "no angle to tune".to_owned()
            } else {
                String::new()
            }
        },
        |relation| format!("follows {relation}"),
    )
}

/// What the tier list needs besides the tiers.
pub struct ListInput<'a> {
    /// The tiers, in design order.
    pub infos: &'a [TierInfo],
    /// Their design positions in the order to list them.
    pub order: &'a [usize],
    /// The Baseline's angle of every design tier (see `order::baseline_angles`).
    pub baseline: &'a [Option<f64>],
    /// The design positions of the accepted tiers.
    pub accepted: &'a BTreeSet<usize>,
    /// The picked tier's design position.
    pub selected: Option<usize>,
}

/// Whether a tier can move up or down the tuning order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TierMoves {
    /// Whether the tier can move up.
    pub up: bool,
    /// Whether the tier can move down.
    pub down: bool,
}

/// One row of the tier list, as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneTierRowView {
    /// The tier's position in the design; -1 when it does not fit an `i32`.
    pub tier: i32,
    /// The tier's stable ID; `None` only for a design whose IDs are not in step with its tiers.
    pub id: Option<TierId>,
    /// "P1", "C2": the tier's code.
    pub code: String,
    /// The name a person reads; the code again when the tier has no name.
    pub name: String,
    /// The angle as a positive number with two decimals and a degree sign ("41.25°").
    pub angle: String,
    /// "40.75 → 41.25" when the angle differs from the Baseline's, else empty.
    pub change: String,
    /// "follows P1 - 2" for a tier whose angle follows a relation, a sentence for a girdle
    /// tier, else empty. A tier with a note cannot be picked.
    pub note: String,
    /// The cutter accepted the tier in this session.
    pub accepted: bool,
    /// Whether the tier can be picked and tuned.
    pub selectable: bool,
    /// Whether the tier is the picked one.
    pub selected: bool,
    /// Whether the tier can move up or down the tuning order.
    pub moves: TierMoves,
}

/// The tier list: one view per tier in `input.order`.
#[must_use]
pub fn tier_row_views(input: &ListInput<'_>) -> Vec<TuneTierRowView> {
    let shown: Vec<&TierInfo> = input
        .order
        .iter()
        .filter_map(|&tier| input.infos.iter().find(|info| info.index == tier))
        .collect();
    let last = shown.len().saturating_sub(1);
    shown
        .iter()
        .enumerate()
        .map(|(position, info)| {
            let selectable = info.tunable();
            let start = input.baseline.get(info.index).copied().flatten();
            TuneTierRowView {
                tier: i32::try_from(info.index).unwrap_or(-1),
                id: info.id,
                code: info.code.clone(),
                name: info.name.clone(),
                angle: format_angle(info.angle_deg),
                change: if selectable {
                    change_text(start, info.angle_deg)
                } else {
                    String::new()
                },
                note: note_of(info),
                accepted: input.accepted.contains(&info.index),
                selectable,
                selected: input.selected == Some(info.index),
                moves: TierMoves {
                    up: position > 0,
                    down: position < last,
                },
            }
        })
        .collect()
}

/// The marks of the mini sweep's chart, in percent of the plot (the 0..100 viewbox).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartMarks {
    /// The line of the chosen figure.
    pub commands: String,
    /// Left edge and width of every stretch as good as the best.
    pub plateau: Vec<(f64, f64)>,
    /// The tier's own angle, on the line.
    pub current: Option<(f64, f64)>,
    /// The best angle of the figure.
    pub best: Option<(f64, f64)>,
    /// The flattest angle of the sweep, as text.
    pub axis_low: String,
    /// The steepest angle of the sweep, as text.
    pub axis_high: String,
    /// What the line's height means.
    pub range_text: String,
}

/// The lowest and the highest magnitude among the rows' angles.
#[must_use]
pub fn angle_extent(rows: &[SweepRow]) -> Option<(f64, f64)> {
    let low = rows
        .iter()
        .map(|row| row.angle_deg.abs())
        .reduce(f64::min)?;
    let high = rows
        .iter()
        .map(|row| row.angle_deg.abs())
        .reduce(f64::max)?;
    Some((low, high))
}

/// Where `angle_deg` sits on the x axis of the chart, or `None` outside the swept range.
#[must_use]
pub fn angle_x(rows: &[SweepRow], angle_deg: f64) -> Option<f64> {
    let (low, high) = angle_extent(rows)?;
    let magnitude = angle_deg.abs();
    if magnitude < low - 1e-9 || magnitude > high + 1e-9 {
        return None;
    }
    if high - low < FLAT_SPAN {
        return Some(50.0);
    }
    Some(((magnitude - low) / (high - low)).mul_add(PLOT_WIDTH, MARGIN_X))
}

/// The lowest and the highest value of `figure` over the valid rows.
#[must_use]
pub fn value_extent(rows: &[SweepRow], figure: usize) -> Option<(f64, f64)> {
    let (metric, _) = FIGURES.get(figure)?;
    let mut values = rows.iter().filter_map(|row| metric.value(row));
    let first = values.next()?;
    Some(values.fold((first, first), |(low, high), value| {
        (low.min(value), high.max(value))
    }))
}

/// Where `value` sits on the chart's y axis (a larger value is higher up, so a smaller y).
#[must_use]
pub fn value_y(value: f64, (low, high): (f64, f64)) -> f64 {
    if high - low < FLAT_SPAN {
        50.0
    } else {
        ((value - low) / (high - low)).mul_add(-PLOT_HEIGHT, 100.0 - MARGIN_Y)
    }
}

/// The figure at `angle_deg`, read off the line between its two neighbouring valid rows (or the
/// nearest valid row at an end).
#[must_use]
pub fn value_at(rows: &[SweepRow], figure: usize, angle_deg: f64) -> Option<f64> {
    let (metric, _) = FIGURES.get(figure)?;
    let magnitude = angle_deg.abs();
    let valid: Vec<(f64, f64)> = rows
        .iter()
        .filter_map(|row| Some((row.angle_deg.abs(), metric.value(row)?)))
        .collect();
    let before = valid
        .iter()
        .rev()
        .find(|(angle, _)| *angle <= magnitude + 1e-9);
    let after = valid.iter().find(|(angle, _)| *angle >= magnitude - 1e-9);
    match (before, after) {
        (Some(&(a0, v0)), Some(&(a1, v1))) if (a1 - a0).abs() > 1e-9 => {
            Some(v0 + (v1 - v0) * (magnitude - a0) / (a1 - a0))
        }
        (Some(&(_, value)), _) | (None, Some(&(_, value))) => Some(value),
        (None, None) => None,
    }
}

/// The stretches of the x axis the plateau rows cover: a stretch per run of neighbouring rows,
/// reaching half a step beyond its first and last row, as `(left, width)`.
#[must_use]
pub fn plateau_bands(rows: &[SweepRow], plateau: &[usize]) -> Vec<(f64, f64)> {
    let half = if rows.len() > 1 {
        PLOT_WIDTH / (rows.len() - 1) as f64 / 2.0
    } else {
        PLOT_WIDTH / 2.0
    };
    let mut bands = Vec::new();
    let mut run: Option<(usize, usize)> = None;
    let mut close = |run: (usize, usize)| {
        let left = (chart_x_percent(rows, run.0) - half).max(0.0);
        let right = (chart_x_percent(rows, run.1) + half).min(100.0);
        bands.push((left, right - left));
    };
    for &index in plateau {
        run = match run {
            Some((first, last)) if index == last + 1 => Some((first, index)),
            Some(finished) => {
                close(finished);
                Some((index, index))
            }
            None => Some((index, index)),
        };
    }
    if let Some(finished) = run {
        close(finished);
    }
    bands
}

/// The chart of `rows` for `figure`, with the tier's angle now `current_deg`.
#[must_use]
pub fn chart_marks(rows: &[SweepRow], figure: usize, current_deg: f64) -> ChartMarks {
    let Some(&(metric, _)) = FIGURES.get(figure) else {
        return ChartMarks::default();
    };
    let extent = value_extent(rows, figure);
    let best = best_row(rows, figure);
    let (axis_low, axis_high) = angle_extent(rows).map_or_else(
        || (String::new(), String::new()),
        |(low, high)| (format!("{low:.2}\u{b0}"), format!("{high:.2}\u{b0}")),
    );
    ChartMarks {
        commands: chart_path(rows, metric),
        plateau: plateau_bands(rows, &plateau_rows(rows, figure)),
        current: extent.and_then(|extent| {
            let x = angle_x(rows, current_deg)?;
            let value = value_at(rows, figure, current_deg)?;
            Some((x, value_y(value, extent)))
        }),
        best: extent.and_then(|extent| {
            let row = rows.get(best?)?;
            let value = metric.value(row)?;
            Some((chart_x_percent(rows, best?), value_y(value, extent)))
        }),
        axis_low,
        axis_high,
        range_text: series_range_text(rows, metric),
    }
}

/// Which figures the legend shows, independent of the objective used for the best angle and
/// plateau calculations. Changing visibility never starts, cancels or invalidates a sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visibility([bool; FIGURES.len()]);

impl Default for Visibility {
    fn default() -> Self {
        Self([true; FIGURES.len()])
    }
}

impl Visibility {
    /// Whether figure `index` is shown; an index with no figure is not shown.
    #[must_use]
    pub fn shown(self, index: usize) -> bool {
        self.0.get(index).copied().unwrap_or(false)
    }

    /// Flips figure `index`; `false` for an index no figure has, which changes nothing.
    #[must_use]
    pub fn toggle(&mut self, index: i32) -> bool {
        let Some(shown) = usize::try_from(index)
            .ok()
            .and_then(|index| self.0.get_mut(index))
        else {
            return false;
        };
        *shown = !*shown;
        true
    }

    /// The figures shown, in the figure combo's order.
    #[must_use]
    pub fn selected(self) -> Vec<SweepMetric> {
        FIGURES
            .iter()
            .enumerate()
            .filter_map(|(index, &(metric, _))| self.shown(index).then_some(metric))
            .collect()
    }
}

/// One row of the figure legend: a figure's own range, its curve and whether it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricRowView {
    /// The figure's position in [`FIGURES`]; -1 when it does not fit an `i32`.
    pub index: i32,
    /// The figure's name.
    pub label: String,
    /// The lowest and the highest value with the unit.
    pub range_text: String,
    /// The curve, scaled on the figure's own range; invalid rows break it and a constant
    /// figure is drawn at mid-height.
    pub commands: String,
    /// Whether the cutter has the figure shown.
    pub shown: bool,
}

/// The figure legend of `rows`, one row per figure of [`FIGURES`].
#[must_use]
pub fn metric_row_views(rows: &[SweepRow], visible: Visibility) -> Vec<MetricRowView> {
    FIGURES
        .iter()
        .enumerate()
        .map(|(index, &(metric, _))| MetricRowView {
            index: i32::try_from(index).unwrap_or(-1),
            label: metric.label().to_owned(),
            range_text: series_range_text(rows, metric),
            commands: chart_path(rows, metric),
            shown: visible.shown(index),
        })
        .collect()
}

/// The sentence under the chart: the angle under the pointer, else the best angle.
#[must_use]
pub fn readout(
    rows: &[SweepRow],
    figure: usize,
    hover: Option<usize>,
    visible: Visibility,
) -> String {
    let Some(&(metric, _)) = FIGURES.get(figure) else {
        return String::new();
    };
    let selected = visible.selected();
    if let Some(index) = hover.filter(|&index| index < rows.len()) {
        return hover_text(rows, index, &selected);
    }
    best_row(rows, figure).map_or_else(String::new, |best| {
        format!(
            "Best ({}): {}",
            metric.label(),
            hover_text(rows, best, &selected)
        )
    })
}

/// The row under the pointer at `fraction` across the plot.
#[must_use]
pub fn row_at(rows: &[SweepRow], fraction: f32) -> Option<usize> {
    nearest_row(rows, f64::from(fraction))
}

/// The figure combo's entries: the labels of [`FIGURES`], in its order.
#[must_use]
pub fn figure_names() -> Vec<String> {
    FIGURES
        .iter()
        .map(|(metric, _)| metric.label().to_owned())
        .collect()
}

/// The angle text a nudge or Jump to Best hands to the tier: the magnitude at full precision, no
/// float noise.
#[must_use]
pub fn angle_field(angle_deg: f64) -> String {
    format_angle_input(angle_deg)
}

/// What the angle box SHOWS for `angle_deg`: two decimals, like the tier table and the title
/// ("40.10", not "40.100000001").
///
/// A tier whose angle really has more digits ("41.2367") keeps them, so pressing Enter in the
/// box never moves the angle.
#[must_use]
pub fn angle_display(angle_deg: f64) -> String {
    let magnitude = angle_deg.abs();
    let two_decimals = format!("{magnitude:.2}");
    let rounded = two_decimals.parse::<f64>().unwrap_or(magnitude);
    if (rounded - magnitude).abs() <= ANGLE_EPSILON_DEG {
        two_decimals
    } else {
        format_angle_input(angle_deg)
    }
}

/// A listed design tier, even if its driven or vertical angle cannot be tuned.
///
/// The disabled row still follows a picked facet, while its tuning controls stay hidden.
/// Flat table and culet tiers and concave tiers are not in this list and clear its selection.
#[must_use]
pub fn listed_tier(infos: &[TierInfo], index: i32) -> Option<usize> {
    let tier = usize::try_from(index).ok()?;
    infos.iter().any(|info| info.index == tier).then_some(tier)
}
