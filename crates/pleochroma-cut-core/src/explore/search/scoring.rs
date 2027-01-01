//! Measurement eligibility and observation reporting for the final scoring pass.

use super::{Search, run_indexed};
use crate::explore::{
    observations::{CANCELLED, FinalistObservationBatch, INVALID_INPUT},
    score::{FinalScorer, ScoreFailure},
    sense::MeasuredFigures,
    sense_measurement::validate_measurement,
    types::{ExploreStage, GatedStone, ScoredOn},
};
use pleochroma::observation::{ObservationReason, ObservationStatus};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

impl Search<'_> {
    /// Measures unique stones, recording every outcome before any fallback or ranking.
    pub(in crate::explore) fn final_stage(
        &self,
        scorer: &dyn FinalScorer,
        stones: &[&GatedStone],
        step: usize,
        batches: &mut Vec<FinalistObservationBatch>,
    ) -> (Vec<Option<MeasuredFigures>>, bool) {
        let total = stones.len();
        self.progress_at(step, ExploreStage::Scoring, None, 0, total);
        let fallback = AtomicBool::new(false);
        let done = AtomicUsize::new(0);
        let place = scorer.place();
        let remote = matches!(&place, ScoredOn::Worker(_));
        let halted = || self.cancelled() || fallback.load(Ordering::Relaxed);
        let results = run_indexed(total, self.lanes, &halted, &|at| {
            let measured = scorer.measure_with_threads(
                stones[at],
                self.material,
                self.range,
                self.threads,
                self.run.hooks.cancel,
            );
            let figures = match measured {
                Ok(figures) => {
                    let eligible =
                        validate_measurement(&figures, self.range, self.material.absorbs());
                    if remote && eligible.is_err() {
                        fallback.store(true, Ordering::Relaxed);
                    }
                    eligible.map(|_| figures)
                }
                Err(
                    ScoreFailure::Unavailable
                    | ScoreFailure::Observation(ObservationStatus::Unavailable(
                        ObservationReason::ScorerUnavailable,
                    )),
                ) => {
                    fallback.store(true, Ordering::Relaxed);
                    Err(ObservationStatus::Unavailable(
                        ObservationReason::ScorerUnavailable,
                    ))
                }
                Err(ScoreFailure::InvalidStone) => Err(INVALID_INPUT),
                Err(ScoreFailure::Cancelled) => Err(CANCELLED),
                Err(ScoreFailure::Observation(ObservationStatus::Measured)) => {
                    if remote {
                        fallback.store(true, Ordering::Relaxed);
                    }
                    Err(INVALID_INPUT)
                }
                Err(ScoreFailure::Observation(status)) => {
                    if remote
                        && matches!(
                            status,
                            ObservationStatus::Failed(
                                ObservationReason::InvalidInput | ObservationReason::NonFinite
                            )
                        )
                    {
                        fallback.store(true, Ordering::Relaxed);
                    }
                    Err(status)
                }
            };
            if figures.is_ok() {
                let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                self.progress_at(step, ExploreStage::Scoring, None, count, total);
            }
            figures
        });
        let unstarted = if self.cancelled() {
            CANCELLED
        } else {
            ObservationStatus::Unavailable(ObservationReason::NotRequested)
        };
        let (figures, statuses) = results
            .into_iter()
            .map(|entry| match entry {
                Some(Ok(figures)) => (Some(figures), ObservationStatus::Measured),
                Some(Err(status)) => (None, status),
                None => (None, unstarted),
            })
            .unzip();
        batches.push(FinalistObservationBatch {
            step,
            scored_on: place,
            statuses,
        });
        (figures, fallback.load(Ordering::Relaxed))
    }
}
