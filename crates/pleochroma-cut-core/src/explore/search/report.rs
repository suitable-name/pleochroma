//! Stages 7 and 8: the final score, the selection, the result and the tried summary.

use super::super::{
    EXPLORE_MODEL_VERSION,
    observations::{ExploreObservations, FinalistObservationBatch},
    score::{LocalScorer, candidate_inputs, final_figures},
    select::{Contender, SelectionRules, descriptor, figure_deltas, select_paths},
    sense::MeasuredFigures,
    types::{
        BaseSummary, ExploreResult, ExploreStage, FamilyTried, GatedStone, MAX_PATHS, MoveFamily,
        Path, PathFigures, PathId, ScoredOn, TriedSummary, WeaknessKind,
    },
    utility::{Utility, new_facets_too_small, path_utility},
};
use super::{Collected, Finalist, Search, dedupe_by_hash, extend_chain, facet_sign, touched_blocks};
use pleochroma::observation::ObservationStatus;
use std::collections::BTreeSet;

/// A finalist with its full figures, utility and selection entry.
struct Scored {
    finalist: usize,
    figures: PathFigures,
    utility: Utility,
    contender: Contender,
}

impl Search<'_> {
    // -----------------------------------------------------------------------------------------
    // Stage 7: the final score
    // -----------------------------------------------------------------------------------------

    /// The full figures of every finalist, and where they were measured (the one-place rule).
    pub(super) fn score_stage(
        &self,
        finalists: &[Finalist],
        batches: &mut Vec<FinalistObservationBatch>,
    ) -> (Vec<Option<MeasuredFigures>>, ScoredOn) {
        let all: Vec<usize> = (0..finalists.len()).collect();
        let (unique, alias) = dedupe_by_hash(&all, |at| finalists[at].stone.gated.planes_hash);
        let stones: Vec<&GatedStone> = unique.iter().map(|&at| &finalists[at].stone).collect();
        let scorer = self.run.scorer;
        let (mut figures, unavailable) = self.final_stage(scorer, &stones, self.step, batches);
        let mut place = scorer.place();
        if unavailable {
            scorer.gave_up();
            place = ScoredOn::ThisComputer;
            figures = if self.cancelled() {
                vec![None; stones.len()]
            } else {
                self.final_stage(&LocalScorer, &stones, self.step, batches)
                    .0
            };
        }
        let per_finalist = alias
            .iter()
            .map(|&at| figures.get(at).cloned().flatten())
            .collect();
        (per_finalist, place)
    }

    // -----------------------------------------------------------------------------------------
    // Stage 8: selection and the result
    // -----------------------------------------------------------------------------------------

    /// The utility, guards and selection entry of one finalist; `None` when guard 8 drops it.
    fn evaluate(
        &self,
        state: &Collected,
        at: usize,
        finalist: &Finalist,
        measured: MeasuredFigures,
    ) -> Option<Scored> {
        let (figures, region_lightness) = final_figures(measured, &finalist.facts).ok()?;
        if new_facets_too_small(self.base.tier_count(), &figures.shape) {
            return None;
        }
        let inputs = candidate_inputs(
            &self.sense.inputs,
            &finalist.stone.gated.meets,
            &finalist.facts,
            figures.clone(),
            region_lightness,
        );
        let family = state.jobs[finalist.job].family;
        let target = state.plan.family(family).target;
        let utility = path_utility(&self.sense.inputs, &inputs, target, &self.others_of(target));
        let facet_change = facet_sign(
            self.sense.inputs.figures.shape.facet_count,
            figures.shape.facet_count,
        );
        let families = BTreeSet::from([family]);
        let vector = descriptor(
            &families,
            touched_blocks(&self.base, &finalist.stone.design),
            facet_change,
            figure_deltas(&self.sense.inputs.figures, &figures),
        );
        let contender = Contender {
            family,
            lead_family: family,
            chain_families: families,
            steps: 1,
            prefixes: Vec::new(),
            target,
            utility: utility.utility,
            gain: utility.gain,
            guards: utility.guards.clone(),
            descriptor: vector,
            planes_hash: finalist.stone.gated.planes_hash,
        };
        Some(Scored {
            finalist: at,
            figures,
            utility,
            contender,
        })
    }

    /// The path of a selected finalist.
    fn make_path(&self, state: &Collected, finalist: &Finalist, item: &Scored, id: PathId) -> Path {
        let job = &state.jobs[finalist.job];
        let step = super::realized::single_step(
            &self.base,
            job.family,
            &job.seed.params,
            (&finalist.stone.design, &finalist.facts.shape),
            item.utility.utility,
            &item.figures,
        );
        Path {
            id,
            parent: self.parent,
            family: job.family,
            params: step.params.clone(),
            chain: extend_chain(&self.prefix, &step.params),
            steps: vec![step],
            design: finalist.stone.design.clone(),
            addresses: item.contender.target,
            figures: item.figures.clone(),
            base_figures: self.sense.inputs.figures.clone(),
            gated: super::realized::path_gate(&finalist.stone, finalist.facts.shape),
            utility: item.utility.utility,
            costs: item.utility.costs.clone(),
        }
    }

    /// Scores every finalist that has full figures, runs the selection and builds the paths.
    pub(super) fn choose(
        &self,
        state: &Collected,
        finalists: &[Finalist],
        scores: &[Option<MeasuredFigures>],
    ) -> Vec<Path> {
        self.progress(ExploreStage::Choosing, None, 0, 1);
        let mut evaluated: Vec<Scored> = Vec::new();
        for (at, finalist) in finalists.iter().enumerate() {
            let Some(measured) = scores.get(at).and_then(Option::as_ref) else {
                continue;
            };
            evaluated.extend(self.evaluate(state, at, finalist, measured.clone()));
        }
        let contenders: Vec<Contender> = evaluated
            .iter()
            .map(|item| item.contender.clone())
            .collect();
        let order: Vec<WeaknessKind> = self
            .sense
            .weaknesses
            .iter()
            .map(|weakness| weakness.kind)
            .collect();
        let rules = SelectionRules {
            max_paths: self.run.config.max_paths.clamp(1, MAX_PATHS),
            nothing_fired: state.plan.nothing_fired,
            weakness_order: &order,
        };
        let paths = select_paths(&contenders, &rules)
            .into_iter()
            .enumerate()
            .map(|(place, picked)| {
                let item = &evaluated[picked];
                let id = PathId(u32::try_from(place).unwrap_or(u32::MAX));
                self.make_path(state, &finalists[item.finalist], item, id)
            })
            .collect();
        self.progress(ExploreStage::Choosing, None, 1, 1);
        paths
    }

    /// The result of a run of one step.
    pub(super) fn finish(
        &self,
        state: Collected,
        paths: Vec<Path>,
        stopped_early: bool,
        batches: Vec<FinalistObservationBatch>,
    ) -> ExploreResult {
        let tried = tried_summary(&state, &paths);
        let place = state.scored_on;
        self.result(tried, paths, stopped_early, place, batches)
    }

    /// The result of a run with this search's design as its base.
    pub(in crate::explore) fn result(
        &self,
        tried: TriedSummary,
        paths: Vec<Path>,
        stopped_early: bool,
        scored_on: ScoredOn,
        finalist_batches: Vec<FinalistObservationBatch>,
    ) -> ExploreResult {
        ExploreResult {
            base: BaseSummary {
                figures: self.sense.inputs.figures.clone(),
                floating: self.base.floating.clone(),
                girdle: self.base.girdle_state(),
                tier_count: self.base.tier_count(),
                facet_count: self.base.shape.facet_count,
            },
            weaknesses: self.sense.weaknesses.clone(),
            paths,
            tried,
            stopped_early,
            model_version: EXPLORE_MODEL_VERSION,
            tilt_rating_range_deg: self.range,
            scored_on,
            observations: ExploreObservations {
                base: ObservationStatus::Measured,
                finalist_batches,
            },
        }
    }
}

/// What one expansion tried, per family, without the paths: seeds, gate failures, too sensitive and
/// same as earlier. `shown` and `worse` stay 0 until [`settle_tried`].
#[must_use]
pub(in crate::explore) fn tried_counts(state: &Collected) -> TriedSummary {
    let families = MoveFamily::ALL
        .iter()
        .map(|&family| {
            let entry = state.plan.family(family);
            if let Some(reason) = entry.skipped {
                return FamilyTried::skipped(family, reason);
            }
            let mut tried = FamilyTried::tried(family);
            for (at, _) in state
                .jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.family == family)
            {
                tried.seeds += 1;
                if let Some(Some(Err(failure))) = state.gates.get(at) {
                    *tried.gate_failures.entry(failure.kind).or_insert(0) += 1;
                }
            }
            tried.too_sensitive = state
                .fragile
                .iter()
                .filter(|&&job| state.jobs[job].family == family)
                .count();
            tried.same_as_earlier = state
                .same
                .iter()
                .filter(|&&job| state.jobs[job].family == family)
                .count();
            tried
        })
        .collect();
    TriedSummary { families }
}

/// Fills `shown` (the paths whose last move is of the family) and `worse` of every tried family.
///
/// The summary then adds up: every seed of a tried family is a gate failure, too sensitive, the
/// same as an earlier stone, a path shown, or counted under `worse` (every other way a seed ends
/// without a path: not screened, not kept, not carried on, dropped by a guard or by the selection).
pub(in crate::explore) fn settle_tried(summary: &mut TriedSummary, paths: &[Path]) {
    for tried in summary
        .families
        .iter_mut()
        .filter(|tried| tried.not_tried.is_none())
    {
        tried.shown = paths
            .iter()
            .filter(|path| path.family == tried.family)
            .count();
        tried.worse = tried.seeds.saturating_sub(
            tried.gate_failure_count() + tried.too_sensitive + tried.same_as_earlier + tried.shown,
        );
    }
}

/// What a run of one step tried, per family; it adds up as [`settle_tried`] says.
fn tried_summary(state: &Collected, paths: &[Path]) -> TriedSummary {
    let mut summary = tried_counts(state);
    settle_tried(&mut summary, paths);
    summary
}
