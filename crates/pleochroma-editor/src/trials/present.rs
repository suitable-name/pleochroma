//! What the Trials view shows: the rows with their figures, the detail's figures block and the
//! view's plain data. Everything here is toolkit-free; each front end maps the view to its
//! own row types.

use super::{
    RunFigures, Trial, TrialCell, TrialPattern, TrialRowView, TrialSort,
    keys::{Mismatch, mismatch},
    texts::{VS_BASELINE, VS_START},
};
use crate::{
    explore_view::{Direction, FigureSpec, text::rated_tilt_caption},
    figure_change::{PATTERN_NOISE_POINTS, SCINTILLATION_NOISE_POINTS, TILT_NOISE_POINTS},
    live_deltas::DeltaFigure,
    sweep::RowMetrics,
};
use pleochroma::color::metrics::PatternFigures;
use pleochroma_cut_core::explore::PathFigures;

/// The figure columns of the table, in order.
pub const COLUMNS: [DeltaFigure; 5] = [
    DeltaFigure::Brilliance,
    DeltaFigure::Windowing,
    DeltaFigure::Extinction,
    DeltaFigure::Fire,
    DeltaFigure::Yield,
];

/// The orders the table can take, as the drop-down names them.
pub const SORTS: [(&str, TrialSort); 6] = [
    ("Number", TrialSort::Number),
    ("Brilliance", TrialSort::Figure(DeltaFigure::Brilliance)),
    ("Windowing", TrialSort::Figure(DeltaFigure::Windowing)),
    ("Extinction", TrialSort::Figure(DeltaFigure::Extinction)),
    ("Fire", TrialSort::Figure(DeltaFigure::Fire)),
    ("Yield", TrialSort::Figure(DeltaFigure::Yield)),
];

/// The tooltip of a figure that was scored in another material than the design now has.
pub const OTHER_MATERIAL: &str = "Scored in another material \u{2014} press Re-score Trials.";

/// The tooltip of a figure scored with other inclusion, play-of-color or abraded-edge choices
/// than the design now has: not comparable, so grey, with the reason named.
pub const OTHER_EFFECTS: &str =
    "Scored with other effects than the design has now \u{2014} not comparable.";

/// The tooltip of a figure scored with other optics than the design has now (a custom material
/// edited since, or another refractive index of a design that names no material).
pub const OTHER_OPTICS: &str =
    "Scored with other optics than the design has now \u{2014} press Re-score Trials.";

/// The tooltip of a figure scored under another Crystal Axis than the design has now: grey
/// until "Re-score Trials" scores it under the axis of the design now.
pub const OTHER_AXIS: &str = "Scored under another Crystal Axis \u{2014} press Re-score Trials.";

/// The tooltip of a grey figure: why it is not comparable with the design now.
const fn mismatch_tooltip(reason: Mismatch) -> &'static str {
    match reason {
        Mismatch::Material => OTHER_MATERIAL,
        Mismatch::Effects => OTHER_EFFECTS,
        Mismatch::Optics => OTHER_OPTICS,
        Mismatch::Axis => OTHER_AXIS,
    }
}

/// The tooltip of a figure that has not been scored yet.
pub const NOT_SCORED: &str = "Not scored yet.";

/// The caption of the table-up group of the detail's figures block.
pub const TABLE_UP_CAPTION: &str = "Table up";

/// The caption of an optimizer trial's tilt group: its tilt figures are the scoring tools',
/// over every tilt to 90 degrees, whatever the Tilt Average Range preference says.
pub const SCORED_TILT_CAPTION: &str = "Tilt average, all tilts to \u{b1}90\u{b0}";

/// The caption of the pattern group.
pub const PATTERN_CAPTION: &str = "Pattern, center (grading tray)";

/// What a figure shows where there is none.
const DASH: &str = "\u{2014}";

/// The sentence that replaces the table while there are no trials.
pub const EMPTY_TEXT: &str = "No trials yet. Press Keep as Trial (Ctrl+Shift+K) to keep the design as it is. Every sweep angle you use, every Optimize candidate you apply and every Retarget you apply is kept here too.";

/// The order for the drop-down's entry `index`; the first for one that does not exist.
#[must_use]
pub fn sort_for(index: i32) -> TrialSort {
    usize::try_from(index)
        .ok()
        .and_then(|index| SORTS.get(index))
        .map_or(TrialSort::Number, |&(_, sort)| sort)
}

/// One figure of a row, as the view takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellView {
    /// The trial's value.
    pub text: String,
    /// The signed change against the Baseline; empty when there is none to show.
    pub change_text: String,
    /// 0 about the same, 1 better, 2 worse.
    pub tone: i32,
    /// Whether the trial is the best of the list in this figure.
    pub best: bool,
    /// The figure's tooltip.
    pub tooltip: String,
}

/// One row of the table (or the Baseline's).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RowView {
    /// The trial's number (0 for the Baseline).
    pub number: i32,
    /// The automatic label (the Baseline's label for the Baseline row).
    pub label: String,
    /// The cutter's note.
    pub note: String,
    /// The origin's name (a dash for the Baseline row).
    pub origin: String,
    /// Whether the trial is starred.
    pub starred: bool,
    /// Whether the trial has scored figures at all.
    pub has_metrics: bool,
    /// One cell per entry of [`COLUMNS`].
    pub cells: Vec<CellView>,
}

/// The rescore state of the Trials list: the stored trials are scored under another axis or
/// settings, and a rescoring run is under way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RescoreState {
    /// The stored trials were scored under another axis or settings.
    pub rescore_needed: bool,
    /// A rescoring run is under way.
    pub rescoring: bool,
}

/// The selected trial's pattern block: no pattern figures, or a measurement under way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PatternState {
    /// The selected trial has no pattern figures: "Pattern not measured." and the link.
    pub pattern_missing: bool,
    /// The pattern of the selected trial is being measured.
    pub pattern_measuring: bool,
}

/// Everything the view shows at one moment; pushed only where it differs from the last push.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrialsView {
    /// The table rows in the chosen order.
    pub rows: Vec<RowView>,
    /// The Baseline as the table's first line.
    pub baseline: RowView,
    /// The selected trial's number, or -1.
    pub selected: i32,
    /// The selected trial's heading.
    pub selected_label: String,
    /// The selected trial's note.
    pub selected_note: String,
    /// The sentence shown while there are no trials; empty otherwise.
    pub empty_text: String,
    /// Whether a design is open.
    pub design_open: bool,
    /// Whether the stored trials need rescoring and whether one is under way.
    pub rescore: RescoreState,
    /// The figures block of the selected trial's detail; empty without a selection.
    pub figures: Vec<FigureGroup>,
    /// The selected trial's pattern block: missing figures and a measurement under way.
    pub pattern: PatternState,
    /// The heading of the changes: what the selected trial's figures are read against.
    pub against: &'static str,
}

/// One row of the figures block: a value and its change against the Baseline (or the run's base).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureLine {
    /// The figure's name.
    pub label: String,
    /// The value as shown.
    pub value: String,
    /// The signed change, "same" inside the noise band, empty when there is nothing to read it
    /// against.
    pub change: String,
    /// 0 about the same, 1 better, 2 worse.
    pub tone: i32,
    /// The figure's tooltip.
    pub tooltip: String,
}

/// A captioned group of rows of the figures block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureGroup {
    /// The group's caption.
    pub title: String,
    /// The group's rows.
    pub rows: Vec<FigureLine>,
}

/// The figures block of one trial.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FiguresBlock {
    /// The captioned groups, top to bottom.
    pub groups: Vec<FigureGroup>,
    /// The trial carries no pattern figures.
    pub pattern_missing: bool,
    /// The heading of the changes: what the selected trial's figures are read against.
    pub against: &'static str,
}

/// The row of `spec`; the change is left empty when `compared` is false (nothing to read the
/// trial against).
#[must_use]
pub fn line_of(spec: &FigureSpec, compared: bool) -> FigureLine {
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
#[must_use]
pub fn percent_spec(label: &str, base: f32, now: f32, lower_better: bool) -> FigureSpec {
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
        PATTERN_NOISE_POINTS,
    )
    .with_decimals(0)
    .with_suffix(" %")
}

/// The rows of the pattern group: the center's viewer's reflection, static area and light mix,
/// and the face's Contrast when both stones carry one. `base` is what they are read against.
#[must_use]
pub fn pattern_rows(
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
                PATTERN_NOISE_POINTS,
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
                PATTERN_NOISE_POINTS,
            )
            .with_decimals(0),
            before.is_some() && compared,
        ));
    }
    rows
}

/// The three rows of a tilt group: brilliance, windowing and extinction as `[b, w, e]`.
#[must_use]
pub fn tilt_rows(base: Option<[f32; 3]>, now: [f32; 3]) -> Vec<FigureLine> {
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
            TILT_NOISE_POINTS,
        )
        .with_suffix(" %");
        line_of(&spec, base.is_some())
    })
    .collect()
}

/// The table-up group: the trial's Scintillation against `base`'s.
#[must_use]
pub fn scintillation_group(now: f32, base: Option<f32>) -> FigureGroup {
    let spec = FigureSpec::new(
        "Scintillation",
        f64::from(base.unwrap_or(now)),
        f64::from(now),
        Direction::HigherBetter,
        SCINTILLATION_NOISE_POINTS,
    )
    .with_suffix(" %");
    FigureGroup {
        title: TABLE_UP_CAPTION.to_owned(),
        rows: vec![line_of(&spec, base.is_some())],
    }
}

/// A captioned group of the given rows.
#[must_use]
pub fn group(title: &str, rows: Vec<FigureLine>) -> FigureGroup {
    FigureGroup {
        title: title.to_owned(),
        rows,
    }
}

/// The figures a trial scored by the optimizer or the sweep carries: Scintillation and, when it
/// has them, the tilt averages over every tilt to 90 degrees, read against the Baseline's.
#[must_use]
pub fn scored_groups(metrics: &RowMetrics, baseline: Option<&RowMetrics>) -> Vec<FigureGroup> {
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

/// The groups of a trial that comes from a Paths run: its figures against the design that was open,
/// the tilt group captioned with the run's own rating range.
#[must_use]
pub fn run_groups(run: &RunFigures) -> Vec<FigureGroup> {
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
    // The tilt means of a stone with no geometry are placeholders: no tilt group for a path
    // that was not measured, and no change against a base that was not. Two averages over
    // different tilt ranges are not compared either.
    if path.table_up.measured {
        let comparable = base.table_up.measured
            && base.tilt_rating_range_deg == path.tilt_rating_range_deg;
        let was = comparable.then(|| means(base));
        groups.push(group(
            &rated_tilt_caption(path.tilt_rating_range_deg),
            tilt_rows(was, means(path)),
        ));
    }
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
/// `elsewhere` says why the trial's figures were scored under other conditions than the design
/// has now: like the grey cells of the table, its scored figures then show no change against
/// the Baseline, and each line's tooltip names the reason.
///
/// `pattern` is the one to show, not the one the trial holds: the caller passes `None` for one
/// that is out of date. Without pattern figures there is no pattern group and `pattern_missing`
/// is set: the detail says "Pattern not measured." and offers "Measure the Pattern".
#[must_use]
pub fn figures_block(
    trial: &Trial,
    baseline: Option<&RowMetrics>,
    elsewhere: Option<Mismatch>,
    pattern: Option<&TrialPattern>,
) -> FiguresBlock {
    match pattern {
        Some(TrialPattern::Run(run)) => FiguresBlock {
            groups: run_groups(run),
            pattern_missing: false,
            against: VS_START,
        },
        other => {
            let compared = baseline.filter(|_| elsewhere.is_none());
            let mut groups = trial
                .metrics
                .as_ref()
                .map_or_default(|metrics| scored_groups(metrics, compared));
            if let Some(reason) = elsewhere {
                for line in groups.iter_mut().flat_map(|group| group.rows.iter_mut()) {
                    mismatch_tooltip(reason).clone_into(&mut line.tooltip);
                }
            }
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
                        // The face's Contrast is a scored figure: not shown next to a
                        // pattern of other conditions.
                        (
                            contrast(compared),
                            contrast(trial.metrics.as_ref().filter(|_| elsewhere.is_none())),
                        ),
                    ),
                ));
            }
            FiguresBlock {
                groups,
                pattern_missing: other.is_none(),
                against: VS_BASELINE,
            }
        }
    }
}

/// A figure that is not there: a dash, with the reason as its tooltip.
#[must_use]
pub fn missing_cell(tooltip: &str) -> CellView {
    CellView {
        text: DASH.to_owned(),
        change_text: String::new(),
        tone: 0,
        best: false,
        tooltip: tooltip.to_owned(),
    }
}

/// The cell for a figure the trial has. A figure scored under other conditions (material,
/// optics, effects or axis) shows grey, with no change and no best mark, and the reason as its
/// tooltip.
#[must_use]
pub fn cell_of(cell: &TrialCell, elsewhere: Option<Mismatch>) -> CellView {
    if let Some(reason) = elsewhere {
        return CellView {
            text: cell.text.clone(),
            change_text: String::new(),
            tone: 0,
            best: false,
            tooltip: mismatch_tooltip(reason).to_owned(),
        };
    }
    let tooltip = match (cell.tooltip.is_empty(), cell.best) {
        (true, true) => "Best of the list.".to_owned(),
        (false, true) => format!("{} Best of the list.", cell.tooltip),
        _ => cell.tooltip.clone(),
    };
    CellView {
        text: cell.text.clone(),
        change_text: cell.change_text.clone(),
        tone: cell.tone.code(),
        best: cell.best,
        tooltip,
    }
}

/// The row for `row`, judged for the design whose trial key is `current_key`: a figure scored
/// under other conditions greys, with the reason (see [`mismatch`]).
#[must_use]
pub fn row_of(row: &TrialRowView, current_key: &str) -> RowView {
    let judged = row.has_metrics && !current_key.is_empty();
    let elsewhere = if judged {
        mismatch(&row.material_key, current_key)
    } else {
        None
    };
    let cells = COLUMNS
        .iter()
        .map(
            |&figure| match row.cells.iter().find(|cell| cell.figure == figure) {
                Some(cell) => cell_of(cell, elsewhere),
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
pub fn baseline_row_of(label: &str, metrics: Option<&RowMetrics>) -> RowView {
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
