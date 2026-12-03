//! What the Trials view shows: the rows with their figures, and the push into `TrialsModel`.
//! Everything but [`push`] and [`push_static`] is Slint-free.

use super::record::{axis_part, material_part};
use crate::{MainWindow, TrialCellItem, TrialFigureGroup, TrialFigureRow, TrialRow, TrialsModel};
use pleochroma::color::metrics::PatternFigures;
use pleochroma_cut_core::explore::PathFigures;
use pleochroma_editor::{
    explore_view::{
        Direction, FigureSpec,
        figures::{NOISE_PATTERN_POINTS, NOISE_SCINTILLATION_POINTS, NOISE_TILT_POINTS},
        text::rated_tilt_caption,
    },
    live_deltas::DeltaFigure,
    sweep::RowMetrics,
    trials::{RunFigures, Trial, TrialCell, TrialPattern, TrialRowView, TrialSort},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// The figure columns of the table, in order.
pub(super) const COLUMNS: [DeltaFigure; 5] = [
    DeltaFigure::Brilliance,
    DeltaFigure::Windowing,
    DeltaFigure::Extinction,
    DeltaFigure::Fire,
    DeltaFigure::Yield,
];

/// The orders the table can take, as the drop-down names them.
pub(super) const SORTS: [(&str, TrialSort); 6] = [
    ("Number", TrialSort::Number),
    ("Brilliance", TrialSort::Figure(DeltaFigure::Brilliance)),
    ("Windowing", TrialSort::Figure(DeltaFigure::Windowing)),
    ("Extinction", TrialSort::Figure(DeltaFigure::Extinction)),
    ("Fire", TrialSort::Figure(DeltaFigure::Fire)),
    ("Yield", TrialSort::Figure(DeltaFigure::Yield)),
];

/// The tooltip of a figure that was scored in another material than the design now has.
pub(super) const OTHER_MATERIAL: &str =
    "Scored in another material \u{2014} press Re-score Trials.";

/// The tooltip note of a figure scored in the same material under another Crystal Axis than the
/// design has now: the figure is real (a trial is scored in its own orientation), so it keeps
/// its tone and is not greyed.
pub(super) const OTHER_AXIS: &str = "Other Crystal Axis \u{2014} scored in its own orientation.";

/// The tooltip of a figure that has not been scored yet.
pub(super) const NOT_SCORED: &str = "Not scored yet.";

/// The caption of the table-up group of the detail's figures block.
pub(super) const TABLE_UP_CAPTION: &str = "Table up";

/// The caption of an optimizer trial's tilt group: its tilt figures are the scoring tools',
/// over every tilt to 90 degrees, whatever the Tilt Average Range preference says.
pub(super) const SCORED_TILT_CAPTION: &str = "Tilt average, all tilts to \u{b1}90\u{b0}";

/// The caption of the pattern group.
pub(super) const PATTERN_CAPTION: &str = "Pattern, center (grading tray)";

/// What a figure shows where there is none.
const DASH: &str = "\u{2014}";

/// The sentence that replaces the table while there are no trials.
pub(super) const EMPTY_TEXT: &str = "No trials yet. Press Keep as Trial (Ctrl+Shift+K) to keep the design as it is. Every sweep angle you use, every Optimize candidate you apply and every Retarget you apply is kept here too.";

/// The order for the drop-down's entry `index`; the first for one that does not exist.
#[must_use]
pub(super) fn sort_for(index: i32) -> TrialSort {
    usize::try_from(index)
        .ok()
        .and_then(|index| SORTS.get(index))
        .map_or(TrialSort::Number, |&(_, sort)| sort)
}

/// One figure of a row, as `TrialsModel` takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CellView {
    pub text: String,
    pub change_text: String,
    /// 0 about the same, 1 better, 2 worse.
    pub tone: i32,
    pub best: bool,
    pub tooltip: String,
}

/// One row of the table (or the Baseline's).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct RowView {
    pub number: i32,
    pub label: String,
    pub note: String,
    pub origin: String,
    pub starred: bool,
    pub has_metrics: bool,
    /// One cell per entry of [`COLUMNS`].
    pub cells: Vec<CellView>,
}

/// Everything the view shows at one moment; pushed only where it differs from the last push.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per property of `TrialsModel` that is pushed only where it changed"
)]
pub(super) struct View {
    pub rows: Vec<RowView>,
    pub baseline: RowView,
    /// The selected trial's number, or -1.
    pub selected: i32,
    pub selected_label: String,
    pub selected_note: String,
    pub empty_text: String,
    pub design_open: bool,
    pub rescore_needed: bool,
    pub rescoring: bool,
    /// The figures block of the selected trial's detail; empty without a selection.
    pub figures: Vec<FigureGroup>,
    /// The selected trial has no pattern figures: "Pattern not measured." and the link.
    pub pattern_missing: bool,
    /// The pattern of the selected trial is being measured.
    pub pattern_measuring: bool,
}

/// One row of the figures block: a value and its change against the Baseline (or the run's base).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FigureLine {
    pub label: String,
    pub value: String,
    /// The signed change, "same" inside the noise band, empty when there is nothing to read it
    /// against.
    pub change: String,
    /// 0 about the same, 1 better, 2 worse.
    pub tone: i32,
    pub tooltip: String,
}

/// A captioned group of rows of the figures block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FigureGroup {
    pub title: String,
    pub rows: Vec<FigureLine>,
}

/// The figures block of one trial.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct FiguresBlock {
    pub groups: Vec<FigureGroup>,
    /// The trial carries no pattern figures.
    pub pattern_missing: bool,
}

/// The row of `spec`; the change is left empty when `compared` is false (nothing to read the
/// trial against).
fn line_of(spec: &FigureSpec, compared: bool) -> FigureLine {
    FigureLine {
        label: spec.label.clone(),
        value: spec.value_text(spec.path),
        change: if compared {
            spec.change_text()
        } else {
            String::new()
        },
        tone: if compared { spec.tone().code() } else { 0 },
        tooltip: if compared {
            spec.tooltip()
        } else {
            "No Baseline to read this against.".to_owned()
        },
    }
}

/// A pattern percentage of the center: whole numbers with a percent sign, lower is better when
/// `lower_better`.
fn percent_spec(label: &str, base: f32, now: f32, lower_better: bool) -> FigureSpec {
    let direction = if lower_better {
        Direction::LowerBetter
    } else {
        Direction::HigherBetter
    };
    FigureSpec::new(
        label,
        f64::from(base),
        f64::from(now),
        direction,
        NOISE_PATTERN_POINTS,
    )
    .with_decimals(0)
    .with_suffix(" %")
}

/// The rows of the pattern group: the center's viewer's reflection, static area and light mix,
/// and the face's Contrast when both stones carry one. `base` is what they are read against.
fn pattern_rows(
    now: &PatternFigures,
    base: Option<&PatternFigures>,
    contrast: (Option<f32>, Option<f32>),
) -> Vec<FigureLine> {
    let reference = base.unwrap_or(now);
    let compared = base.is_some();
    let (was, is) = (&reference.center, &now.center);
    let mut rows = vec![
        line_of(
            &percent_spec(
                "Viewer's reflection",
                was.observer_pct,
                is.observer_pct,
                true,
            ),
            compared,
        ),
        line_of(
            &percent_spec("Static area", was.static_pct, is.static_pct, true),
            compared,
        ),
        line_of(
            &FigureSpec::new(
                "Light mix",
                f64::from(was.zone_evenness * 100.0),
                f64::from(is.zone_evenness * 100.0),
                Direction::HigherBetter,
                NOISE_PATTERN_POINTS,
            )
            .with_decimals(0),
            compared,
        ),
    ];
    let (before, after) = contrast;
    if let Some(after) = after {
        rows.push(line_of(
            &FigureSpec::new(
                "Contrast (face)",
                f64::from(before.unwrap_or(after)),
                f64::from(after),
                Direction::HigherBetter,
                NOISE_PATTERN_POINTS,
            )
            .with_decimals(0),
            before.is_some() && compared,
        ));
    }
    rows
}

/// The three rows of a tilt group: brilliance, windowing and extinction as `[b, w, e]`.
fn tilt_rows(base: Option<[f32; 3]>, now: [f32; 3]) -> Vec<FigureLine> {
    let reference = base.unwrap_or(now);
    [
        ("Brilliance", Direction::HigherBetter),
        ("Windowing", Direction::LowerBetter),
        ("Extinction", Direction::LowerBetter),
    ]
    .iter()
    .enumerate()
    .map(|(index, &(label, direction))| {
        let spec = FigureSpec::new(
            label,
            f64::from(reference[index]),
            f64::from(now[index]),
            direction,
            NOISE_TILT_POINTS,
        )
        .with_suffix(" %");
        line_of(&spec, base.is_some())
    })
    .collect()
}

/// The table-up group: the trial's Scintillation against `base`'s.
fn scintillation_group(now: f32, base: Option<f32>) -> FigureGroup {
    let spec = FigureSpec::new(
        "Scintillation",
        f64::from(base.unwrap_or(now)),
        f64::from(now),
        Direction::HigherBetter,
        NOISE_SCINTILLATION_POINTS,
    )
    .with_suffix(" %");
    FigureGroup {
        title: TABLE_UP_CAPTION.to_owned(),
        rows: vec![line_of(&spec, base.is_some())],
    }
}

fn group(title: &str, rows: Vec<FigureLine>) -> FigureGroup {
    FigureGroup {
        title: title.to_owned(),
        rows,
    }
}

/// The figures a trial scored by the optimizer or the sweep carries: Scintillation and, when it
/// has them, the tilt averages over every tilt to 90 degrees, read against the Baseline's.
fn scored_groups(metrics: &RowMetrics, baseline: Option<&RowMetrics>) -> Vec<FigureGroup> {
    let mut groups = vec![scintillation_group(
        metrics.scintillation_pct,
        baseline.map(|base| base.scintillation_pct),
    )];
    if let Some(tilt) = &metrics.tilt {
        let base = baseline
            .and_then(|base| base.tilt.as_ref())
            .map(|base| [base.brilliance_pct, base.windowing_pct, base.extinction_pct]);
        groups.push(group(
            SCORED_TILT_CAPTION,
            tilt_rows(
                base,
                [tilt.brilliance_pct, tilt.windowing_pct, tilt.extinction_pct],
            ),
        ));
    }
    groups
}

/// The groups of a trial that comes from a Paths run: its figures against the run's base design,
/// the tilt group captioned with the run's own rating range.
fn run_groups(run: &RunFigures) -> Vec<FigureGroup> {
    let (path, base) = (&run.path, &run.base);
    let mut groups = Vec::new();
    if path.table_up.fire_and_scintillation_measured {
        let was = base
            .table_up
            .fire_and_scintillation_measured
            .then_some(base.table_up.scintillation_pct);
        groups.push(scintillation_group(path.table_up.scintillation_pct, was));
    }
    let means = |figures: &PathFigures| {
        [
            figures.tilt_means.brilliance,
            figures.tilt_means.windowing,
            figures.tilt_means.extinction,
        ]
    };
    groups.push(group(
        &rated_tilt_caption(path.tilt_rating_range_deg),
        tilt_rows(Some(means(base)), means(path)),
    ));
    groups.push(group(
        PATTERN_CAPTION,
        pattern_rows(
            &path.pattern,
            Some(&base.pattern),
            (base.table_up.contrast(), path.table_up.contrast()),
        ),
    ));
    groups
}

/// The figures block of `trial`'s detail, read against `baseline` (or the run's base for a trial
/// of a Paths run).
///
/// A trial without pattern figures has no pattern group and `pattern_missing` set: the detail
/// says "Pattern not measured." and offers "Measure the Pattern".
#[must_use]
pub(super) fn figures_block(trial: &Trial, baseline: Option<&RowMetrics>) -> FiguresBlock {
    match &trial.pattern {
        Some(TrialPattern::Run(run)) => FiguresBlock {
            groups: run_groups(run),
            pattern_missing: false,
        },
        other => {
            let mut groups = trial
                .metrics
                .as_ref()
                .map_or_default(|metrics| scored_groups(metrics, baseline));
            if let Some(TrialPattern::Measured(measured)) = other {
                let contrast = |metrics: Option<&RowMetrics>| {
                    metrics
                        .and_then(|metrics| metrics.aset.as_ref())
                        .map(|aset| aset.contrast)
                };
                groups.push(group(
                    PATTERN_CAPTION,
                    pattern_rows(
                        &measured.trial,
                        measured.baseline.as_ref(),
                        (contrast(baseline), contrast(trial.metrics.as_ref())),
                    ),
                ));
            }
            FiguresBlock {
                groups,
                pattern_missing: other.is_none(),
            }
        }
    }
}

/// A figure that is not there: a dash, with the reason as its tooltip.
fn missing_cell(tooltip: &str) -> CellView {
    CellView {
        text: DASH.to_owned(),
        change_text: String::new(),
        tone: 0,
        best: false,
        tooltip: tooltip.to_owned(),
    }
}

/// The cell for a figure the trial has. A figure scored in another material shows grey, with no
/// change and no best mark, until it is re-scored.
fn cell_of(cell: &TrialCell, elsewhere: bool, other_axis: bool) -> CellView {
    if elsewhere {
        return CellView {
            text: cell.text.clone(),
            change_text: String::new(),
            tone: 0,
            best: false,
            tooltip: OTHER_MATERIAL.to_owned(),
        };
    }
    let mut tooltip = match (cell.tooltip.is_empty(), cell.best) {
        (true, true) => "Best of the list.".to_owned(),
        (false, true) => format!("{} Best of the list.", cell.tooltip),
        _ => cell.tooltip.clone(),
    };
    if other_axis {
        tooltip = if tooltip.is_empty() {
            OTHER_AXIS.to_owned()
        } else {
            format!("{OTHER_AXIS} {tooltip}")
        };
    }
    CellView {
        text: cell.text.clone(),
        change_text: cell.change_text.clone(),
        tone: cell.tone.code(),
        best: cell.best,
        tooltip,
    }
}

/// The row for `row`, judged for the design whose trial key is `current_key`: a figure of
/// another material greys; one of the same material under another Crystal Axis says so.
#[must_use]
pub(super) fn row_of(row: &TrialRowView, current_key: &str) -> RowView {
    let judged = row.has_metrics && !current_key.is_empty();
    let elsewhere = judged && material_part(&row.material_key) != material_part(current_key);
    let other_axis = judged && !elsewhere && axis_part(&row.material_key) != axis_part(current_key);
    let cells = COLUMNS
        .iter()
        .map(
            |&figure| match row.cells.iter().find(|cell| cell.figure == figure) {
                Some(cell) => cell_of(cell, elsewhere, other_axis),
                None if row.has_metrics => missing_cell("This figure was not measured."),
                None => missing_cell(NOT_SCORED),
            },
        )
        .collect();
    RowView {
        number: i32::try_from(row.number).unwrap_or(i32::MAX),
        label: row.label.clone(),
        note: row.note.clone(),
        origin: row.origin.to_owned(),
        starred: row.starred,
        has_metrics: row.has_metrics,
        cells,
    }
}

/// The Baseline as the table's first line: its own figures, no change.
#[must_use]
pub(super) fn baseline_row_of(label: &str, metrics: Option<&RowMetrics>) -> RowView {
    let cells = COLUMNS
        .iter()
        .map(|&figure| {
            metrics
                .and_then(|metrics| figure.value(metrics))
                .map_or_else(
                    || missing_cell(NOT_SCORED),
                    |value| CellView {
                        text: figure.cell_text(value),
                        change_text: String::new(),
                        tone: 0,
                        best: false,
                        tooltip: "The Baseline's value.".to_owned(),
                    },
                )
        })
        .collect();
    RowView {
        number: 0,
        label: label.to_owned(),
        note: String::new(),
        origin: DASH.to_owned(),
        starred: false,
        has_metrics: metrics.is_some(),
        cells,
    }
}

fn to_slint(row: &RowView) -> TrialRow {
    let cells: Vec<TrialCellItem> = row
        .cells
        .iter()
        .map(|cell| TrialCellItem {
            text: cell.text.as_str().into(),
            change_text: cell.change_text.as_str().into(),
            tone: cell.tone,
            best: cell.best,
            tooltip: cell.tooltip.as_str().into(),
        })
        .collect();
    TrialRow {
        number: row.number,
        label: row.label.as_str().into(),
        note: row.note.as_str().into(),
        origin: row.origin.as_str().into(),
        starred: row.starred,
        has_metrics: row.has_metrics,
        cells: ModelRc::new(VecModel::from(cells)),
    }
}

fn group_to_slint(group: &FigureGroup) -> TrialFigureGroup {
    let rows: Vec<TrialFigureRow> = group
        .rows
        .iter()
        .map(|row| TrialFigureRow {
            label: row.label.as_str().into(),
            value: row.value.as_str().into(),
            change: row.change.as_str().into(),
            tone: row.tone,
            tooltip: row.tooltip.as_str().into(),
        })
        .collect();
    TrialFigureGroup {
        title: group.title.as_str().into(),
        rows: ModelRc::new(VecModel::from(rows)),
    }
}

fn strings(items: impl IntoIterator<Item = &'static str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The parts of `TrialsModel` that never change: the column names and the sort entries.
pub(super) fn push_static(ui: &MainWindow) {
    let model = ui.global::<TrialsModel>();
    model.set_columns(strings(COLUMNS.iter().map(|figure| figure.short_label())));
    model.set_sort_options(strings(SORTS.iter().map(|&(name, _)| name)));
}

/// Puts `view` into `TrialsModel`, setting only what differs from `last` (replacing the rows
/// would send the list back to the top).
pub(super) fn push(ui: &MainWindow, view: &View, last: Option<&View>) {
    let model = ui.global::<TrialsModel>();
    if last.is_none_or(|last| last.rows != view.rows) {
        let rows: Vec<TrialRow> = view.rows.iter().map(to_slint).collect();
        model.set_rows(ModelRc::new(VecModel::from(rows)));
    }
    if last.is_none_or(|last| last.baseline != view.baseline) {
        model.set_baseline_row(to_slint(&view.baseline));
    }
    if last.is_none_or(|last| last.selected != view.selected) {
        model.set_selected(view.selected);
    }
    if last.is_none_or(|last| last.selected_label != view.selected_label) {
        model.set_selected_label(view.selected_label.as_str().into());
    }
    if last.is_none_or(|last| last.selected_note != view.selected_note) {
        model.set_selected_note(view.selected_note.as_str().into());
    }
    if last.is_none_or(|last| last.empty_text != view.empty_text) {
        model.set_empty_text(view.empty_text.as_str().into());
    }
    if last.is_none_or(|last| last.design_open != view.design_open) {
        model.set_design_open(view.design_open);
    }
    if last.is_none_or(|last| last.rescore_needed != view.rescore_needed) {
        model.set_rescore_needed(view.rescore_needed);
    }
    if last.is_none_or(|last| last.rescoring != view.rescoring) {
        model.set_rescoring(view.rescoring);
    }
    if last.is_none_or(|last| last.figures != view.figures) {
        model.set_selected_figures(ModelRc::new(VecModel::from(
            view.figures.iter().map(group_to_slint).collect::<Vec<_>>(),
        )));
    }
    if last.is_none_or(|last| last.pattern_missing != view.pattern_missing) {
        model.set_pattern_missing(view.pattern_missing);
    }
    if last.is_none_or(|last| last.pattern_measuring != view.pattern_measuring) {
        model.set_pattern_measuring(view.pattern_measuring);
    }
}
