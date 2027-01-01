//! The rows of the Trials table: figures, change against the Baseline, and best marks among
//! the trials of the current material, compared as the table shows them.

use super::{Trial, TrialList, TrialSort, trial_material_part};
use crate::{
    best_marks::best_in_column,
    figure_change::signed,
    live_deltas::{DeltaFigure, DeltaTone, figure_deltas},
    sweep::RowMetrics,
};

/// In which figures one trial is the best of the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BestMarks([bool; DeltaFigure::ALL.len()]);

impl BestMarks {
    /// Whether the trial is the best in `figure`.
    #[must_use]
    pub const fn get(self, figure: DeltaFigure) -> bool {
        self.0[figure.index()]
    }
}

/// For every entry, in which figures it is the best of the list.
///
/// Only entries with the figure compete. An entry is best when its figure reads the same
/// as the best at the figure's shown decimals ([`DeltaFigure::cell_text`]: one decimal,
/// the warning count whole), and a figure whose shown values are all equal marks none:
/// nothing stands out in it (the rule of the sweep table's best marks).
#[must_use]
pub fn best_marks(metrics: &[Option<RowMetrics>]) -> Vec<BestMarks> {
    let mut marks = vec![BestMarks::default(); metrics.len()];
    for figure in DeltaFigure::ALL {
        let values: Vec<Option<f64>> = metrics
            .iter()
            .map(|entry| entry.as_ref().and_then(|m| figure.value(m)))
            .collect();
        let best = best_in_column(&values, figure.higher_is_better(), figure.decimals());
        for (mark, best) in marks.iter_mut().zip(best) {
            if best {
                mark.0[figure.index()] = true;
            }
        }
    }
    marks
}

/// One figure of one trial, as a table cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrialCell {
    /// The figure.
    pub figure: DeltaFigure,
    /// The trial's value: one decimal, the warning count whole.
    pub text: String,
    /// The signed change against the Baseline (`+1.8`, `−3.0`); empty without a
    /// Baseline or where the Baseline lacks the figure.
    pub change_text: String,
    /// Better, worse or about the same as the Baseline; `Same` where there is nothing to
    /// compare.
    pub tone: DeltaTone,
    /// Whether the trial is the best of the list in this figure.
    pub best: bool,
    /// The tooltip of the change; empty where there is no change to explain.
    pub tooltip: String,
}

/// One row of the Trials table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrialRowView {
    /// The trial's number.
    pub number: u32,
    /// The automatic label.
    pub label: String,
    /// The cutter's note.
    pub note: String,
    /// The origin's name.
    pub origin: &'static str,
    /// Whether the trial is starred.
    pub starred: bool,
    /// The material the figures were scored in.
    pub material_key: String,
    /// Scored in the current material; a row that is not shows its figures grey, with no
    /// change and no best mark.
    pub comparable: bool,
    /// Whether the trial has scored figures at all.
    pub has_metrics: bool,
    /// The figure cells, in the order of [`DeltaFigure::ALL`]; the figures the trial lacks
    /// (a tilt average that was not measured, Contrast of a stone that was not traced for
    /// it) have no cell. The desktop table shows a fixed list of columns and ignores the
    /// other cells.
    pub cells: Vec<TrialCell>,
}

/// The table rows in trial-number order; see [`trial_rows_sorted`].
#[must_use]
pub fn trial_rows(
    list: &TrialList,
    baseline: Option<&RowMetrics>,
    current_key: &str,
) -> Vec<TrialRowView> {
    trial_rows_sorted(list, baseline, TrialSort::Number, current_key)
}

/// The table rows in the order of `sort`.
///
/// Each figure is judged against `baseline` by [`figure_deltas`] (so the thresholds are the
/// Live Deltas'), with the best of every column marked. Only the trials scored in the
/// material of `current_key` ([`trial_material_part`]) compete for the best marks and the
/// figure order; a trial of another material has no change, no best mark and its
/// [`TrialRowView::comparable`] is `false`.
#[must_use]
pub fn trial_rows_sorted(
    list: &TrialList,
    baseline: Option<&RowMetrics>,
    sort: TrialSort,
    current_key: &str,
) -> Vec<TrialRowView> {
    let material = trial_material_part(current_key);
    let same_material = |trial: &Trial| trial_material_part(&trial.material_key) == material;
    let metrics: Vec<Option<RowMetrics>> = list
        .iter()
        .map(|trial| {
            if same_material(trial) {
                trial.metrics
            } else {
                None
            }
        })
        .collect();
    let marks: Vec<(u32, BestMarks)> = list
        .iter()
        .map(|trial| trial.number)
        .zip(best_marks(&metrics))
        .collect();
    list.sort_by(sort, current_key)
        .into_iter()
        .map(|trial| {
            let comparable = same_material(trial);
            let best = marks
                .iter()
                .find(|(number, _)| *number == trial.number)
                .map_or_default(|&(_, marks)| marks);
            let deltas = if comparable {
                trial
                    .metrics
                    .as_ref()
                    .zip(baseline)
                    .map_or_default(|(now, was)| figure_deltas(was, now))
            } else {
                Vec::new()
            };
            let cells = trial.metrics.as_ref().map_or_else(Vec::new, |m| {
                DeltaFigure::ALL
                    .iter()
                    .filter_map(|&figure| {
                        let value = figure.value(m)?;
                        let delta = deltas.iter().find(|delta| delta.figure == figure);
                        Some(TrialCell {
                            figure,
                            text: figure.cell_text(value),
                            change_text: delta.map_or_else(String::new, |delta| {
                                signed(delta.change, usize::from(figure != DeltaFigure::Warnings))
                            }),
                            tone: delta.map_or(DeltaTone::Same, |delta| delta.tone),
                            best: best.get(figure),
                            tooltip: delta.map_or_else(String::new, |delta| delta.tooltip.clone()),
                        })
                    })
                    .collect()
            });
            TrialRowView {
                number: trial.number,
                label: trial.label.clone(),
                note: trial.note.clone(),
                origin: trial.origin.label(),
                starred: trial.starred,
                material_key: trial.material_key.clone(),
                comparable,
                has_metrics: trial.metrics.is_some(),
                cells,
            }
        })
        .collect()
}
