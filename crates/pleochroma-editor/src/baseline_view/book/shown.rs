//! What the strip says now: its figure cells and the one sentence under them.
//!
//! The cells are the design's own figures; their changes join them while the Baseline can be
//! compared with.
//! Three kinds of sentence reach the view, the first that applies:
//!
//! 1. why "Measure Tilt" was refused, for [`NOTE_HOLD_MS`];
//! 2. what holds now (figures being scored, or why there are none), for as long as it holds;
//! 3. that the Baseline was re-scored for another material, for [`NOTE_HOLD_MS`] from the
//!    moment both sides are compared under it.

use super::{BaselineBook, DesignFigures, NOTE_HOLD_MS, Side, displayed_figures, present};
use crate::{
    live_deltas::figure_deltas,
    rating::{FigureReadout, MeasuredView, figure_readout},
    sweep::RowMetrics,
};
use pleochroma::color::metrics::{AxisProfile, STANDARD_HEAD_DEG};

/// A sentence, and whether it talks about the Baseline: the Simple interface shows no
/// Baseline and draws no such sentence.
pub(super) type Sentence = (String, bool);

const fn about_baseline(sentence: String) -> Sentence {
    (sentence, true)
}

const fn about_design(sentence: String) -> Sentence {
    (sentence, false)
}

/// The Baseline's figures and tilt profiles, when the design can be compared with them.
type Compared<'a> = Option<(&'a RowMetrics, Option<&'a [AxisProfile]>)>;

impl BaselineBook {
    /// Refuses a tilt measurement that cannot start and answers why, once: the material does
    /// not resolve, or the design (`stale`) has no solve to measure.
    pub(super) fn refuse_tilt(&mut self, now_ms: u64, stale: bool) -> Option<String> {
        if !self.tilt_requested || self.run.is_some() {
            return None;
        }
        let why = match &self.material {
            Some(Err(problem)) if self.fed.is_some() => problem.sentence(),
            _ if stale && self.offer(now_ms).is_none() => present::SOLVE_FIRST_FOR_TILT.to_owned(),
            _ => return None,
        };
        self.tilt_requested = false;
        self.refusal = Some((why.clone(), now_ms));
        Some(why)
    }

    /// The sentence shown at `now_ms`, given what holds now (`state`) and whether the view's
    /// cells carry changes (`compared`).
    pub(super) fn sentence_at(&mut self, now_ms: u64, compared: bool, state: Sentence) -> Sentence {
        let current = compared
            && self.design.as_ref().is_some_and(|design| {
                self.baseline
                    .scored
                    .as_ref()
                    .is_some_and(|(under, _)| *under == design.under)
            });
        if current && let Some(material) = self.baseline.rescored_for.take() {
            self.rescored = Some((present::rescored_for(&material), now_ms));
        }
        let held = |said: &Option<(String, u64)>| {
            said.as_ref()
                .filter(|(_, at)| now_ms < at.saturating_add(NOTE_HOLD_MS))
                .map(|(sentence, _)| sentence.clone())
        };
        if let Some(refused) = held(&self.refusal) {
            return about_design(refused);
        }
        if !state.0.is_empty() {
            return state;
        }
        held(&self.rescored).map_or(state, about_baseline)
    }

    /// The figure cells, what holds now as a sentence (empty while there is nothing to say)
    /// and what the card says beside its rows.
    pub(super) fn cells_and_note(
        &self,
        tilt_window_deg: u8,
    ) -> (Vec<present::CellView>, Sentence, FigureReadout) {
        let none = |note: Sentence| (Vec::new(), note, FigureReadout::default());
        let silent = || about_design(String::new());
        // A material that does not resolve: nothing is scored, and the card says why.
        if let (Some(Err(problem)), Some(_)) = (&self.material, &self.fed) {
            return none(about_design(problem.sentence()));
        }
        let failed = self
            .has_failed(Side::Design, false)
            .then(|| about_design(present::DESIGN_NOT_SCORED.to_owned()));
        let Some(design) = &self.design else {
            return none(failed.unwrap_or_else(silent));
        };
        // The design first: a design just opened is its own Baseline, and the Simple
        // interface, which shows no Baseline, must still say why there are no figures.
        let Some(now) = &design.metrics else {
            let no_stone = || about_design(present::DESIGN_NO_STONE.to_owned());
            return none(failed.unwrap_or_else(no_stone));
        };
        let now = displayed_figures(now, design.tilt_profiles.as_deref(), tilt_window_deg);
        let (baseline, sentence) = self.compared_with(design);
        let cells = baseline.map_or_else(
            || present::cells_alone(&now),
            |(was, profiles)| {
                let was = displayed_figures(was, profiles, tilt_window_deg);
                present::cells_of(&figure_deltas(&was, &now))
            },
        );
        // The design is rated under the standard, whose head is one of the rungs.
        let readout = figure_readout(&MeasuredView {
            active: now.active_energy.as_ref(),
            budget: now.budget.as_ref(),
            appearance: now.appearance.as_ref(),
            ladder: now.ladder.as_ref(),
            head_deg: Some(STANDARD_HEAD_DEG),
            fire_unpaired_pct: now.fire_unpaired_pct,
            fire_spread_deg: now.fire_spread_deg,
            rock_difference: now.rock_difference,
        });
        (cells, failed.unwrap_or(sentence), readout)
    }

    /// What `design` is compared with, or the sentence that says why with nothing.
    fn compared_with(&self, design: &DesignFigures) -> (Compared<'_>, Sentence) {
        let silent = || about_design(String::new());
        if !self.baseline.present {
            return (None, silent());
        }
        // A Baseline whose scoring died is not being scored.
        let waiting = |scoring: String| {
            let sentence = if self.has_failed(Side::Baseline, false) {
                present::BASELINE_NOT_SCORED.to_owned()
            } else {
                scoring
            };
            (None, about_baseline(sentence))
        };
        let Some((baseline_under, baseline_metrics)) = &self.baseline.scored else {
            return waiting(present::SCORING_BASELINE.to_owned());
        };
        // Figures scored under other optics are not compared with. While the design waits for
        // its own re-score, the Baseline figures of its optics still are.
        let (metrics, profiles) = if *baseline_under == design.under {
            (baseline_metrics, self.baseline.scored_profiles.as_deref())
        } else if let Some(replaced) = self
            .baseline
            .replaced
            .as_ref()
            .filter(|replaced| replaced.under == design.under)
        {
            (&replaced.metrics, replaced.profiles.as_deref())
        } else {
            let material = self
                .fed
                .as_ref()
                .map_or(&design.key, |fed| &fed.design.material);
            return waiting(present::scoring_baseline_for(&present::material_label(
                material,
            )));
        };
        metrics.as_ref().map_or_else(
            || {
                let sentence = present::BASELINE_NO_STONE.to_owned();
                (None, about_baseline(sentence))
            },
            |was| (Some((was, profiles)), silent()),
        )
    }
}
