//! The Trials view built from one [`TrialBook`]: the rows against the Baseline, the selected
//! trial's details and figures, and the re-score and pattern state.

use super::{
    super::{
        Trial,
        keys::{material_part, mismatch},
        present::{self, FiguresBlock, PatternState, RescoreState, TrialsView},
        texts, trial_rows_sorted,
    },
    PatternStamp, TrialBook,
};
use crate::sweep::RowMetrics;

/// What the caller contributes to [`TrialBook::view`]: the design's key and state, the
/// Baseline's label and figures, and what the front end's own runs are doing.
#[derive(Debug, Clone)]
pub struct ViewInputs<'a> {
    /// The material key of the design now.
    pub current_key: &'a str,
    /// Whether a design is open.
    pub design_open: bool,
    /// The Baseline's label; empty when there is no Baseline.
    pub baseline_label: &'a str,
    /// The Baseline's figures, filtered to the material part of `current_key`.
    pub baseline_metrics: Option<&'a RowMetrics>,
    /// What a pattern measurement started now is made against.
    pub stamp_now: PatternStamp,
    /// Whether a re-scoring run is under way.
    pub rescoring: bool,
    /// Whether a pattern measurement is under way.
    pub pattern_measuring: bool,
}

impl TrialBook {
    /// The view: the rows against the Baseline, and the selected trial's details.
    #[must_use]
    pub fn view(&self, inputs: ViewInputs<'_>) -> TrialsView {
        let ViewInputs {
            current_key: key,
            design_open,
            baseline_label,
            baseline_metrics,
            stamp_now,
            rescoring,
            pattern_measuring,
        } = inputs;
        let rows = trial_rows_sorted(
            &self.list,
            baseline_metrics,
            present::sort_for(self.sort_index),
            key,
        )
        .iter()
        .map(|row| present::row_of(row, key))
        .collect();
        let selected = self.selected.and_then(|number| self.list.get(number));
        let (figures, pattern_missing, against) =
            selected.map_or((Vec::new(), false, texts::VS_BASELINE), |trial| {
                let block = self.figures_of(trial, baseline_metrics, key, &stamp_now);
                (block.groups, block.pattern_missing, block.against)
            });
        TrialsView {
            rows,
            baseline: present::baseline_row_of(baseline_label, baseline_metrics),
            selected: selected.map_or(-1, |trial| i32::try_from(trial.number).unwrap_or(-1)),
            selected_label: selected.map_or_else(String::new, |trial| {
                texts::selected_label(trial.number, &trial.label)
            }),
            selected_note: selected.map_or_else(String::new, |trial| trial.note.clone()),
            empty_text: if self.list.is_empty() {
                present::EMPTY_TEXT.to_owned()
            } else {
                String::new()
            },
            design_open,
            rescore: RescoreState {
                rescore_needed: self.needs_rescore(key),
                rescoring,
            },
            figures,
            pattern: PatternState {
                pattern_missing,
                pattern_measuring,
            },
            against,
        }
    }

    /// The figures block of `trial` for a design keyed `current_key`: a measured pattern made
    /// against another material or Baseline than the ones now, or before the trial was scored
    /// again, is not shown; scored figures of other conditions show no change and name why.
    #[must_use]
    pub fn figures_of(
        &self,
        trial: &Trial,
        baseline: Option<&RowMetrics>,
        current_key: &str,
        stamp_now: &PatternStamp,
    ) -> FiguresBlock {
        let stale = self
            .measured
            .get(&trial.number)
            .is_some_and(|(made, filed)| made != stamp_now || *filed != trial.material_key);
        // As the table's cells: no key yet judges nothing.
        let elsewhere = (!current_key.is_empty())
            .then(|| mismatch(&trial.material_key, current_key))
            .flatten();
        let pattern = trial.pattern.as_ref().filter(|_| !stale);
        present::figures_block(trial, baseline, elsewhere, pattern)
    }
}

/// The Baseline's figures as the Trials view may read them: only when they were scored under the
/// material, effects and optics of `current_key`.
///
/// They are scored in the Baseline's own orientation, so the material part of the key decides,
/// not the axis. `figures` is the strip's key and score of the Baseline.
#[must_use]
pub fn comparable_baseline(
    figures: Option<(String, Option<RowMetrics>)>,
    current_key: &str,
) -> Option<RowMetrics> {
    figures
        .filter(|(key, _)| material_part(key) == material_part(current_key))
        .and_then(|(_, metrics)| metrics)
}
