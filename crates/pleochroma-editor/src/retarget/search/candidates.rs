//! The options a search offers: the optimizer's results as candidates the gate has accepted,
//! the stone of a start as an option, and the numbers of the stone that is delivered.

use super::{
    CandidateKind, CandidateNumbers, Removed, SearchCandidate, SearchError, SearchInputs,
    StartPoint,
    run::search_baseline,
    selection::{self, Scores},
    start::{Start, shift_verdict},
};
use crate::{
    rating::PreparedStone,
    retarget::{
        anchors::{angle_differences, mast_differences},
        metrics::{
            MetricColumn, RetargetMetrics, measure_column_finished, measure_material_column,
        },
        validity::{
            AnalysisStop, InvalidReason, RetargetStrategy, RetargetValidity, StoneAnalysis,
            analyze_controlled, judge_with_facts,
        },
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, OptimizeCandidate,
    meet_preservation::{PreservationPolicy, PreservationViolation},
    optimize::{
        MaterializeError, ObjectiveFidelity, ScoringSetup, materialize_candidate,
        score_finished_design,
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

/// The same checked stone supplies both the fast columns and the full score.
pub(super) struct RatedStone<'a> {
    pub(super) design: &'a Design,
    pub(super) target: GemMaterial,
    pub(super) analysis: &'a StoneAnalysis,
    prepared: PreparedStone,
}

impl<'a> RatedStone<'a> {
    pub(super) fn new(
        design: &'a Design,
        analysis: &'a StoneAnalysis,
        inputs: &SearchInputs<'_>,
    ) -> Result<Self, InvalidReason> {
        let material = inputs.target_material()?;
        let prepared = analysis.prepare_rating(design)?;
        let target = material.rated(design, prepared.finished().geometry().planes);
        Ok(Self {
            design,
            target,
            analysis,
            prepared,
        })
    }

    fn target_column(&self) -> Option<MetricColumn> {
        measure_column_finished(self.prepared.finished(), &self.target)
    }
}

/// The two optical columns that do not depend on the candidate.
pub(super) struct Columns {
    pub(super) current_in_current: Option<MetricColumn>,
    pub(super) current_in_target: Option<MetricColumn>,
}

impl Columns {
    pub(super) fn measure(inputs: &SearchInputs<'_>, original: &RatedStone<'_>) -> Self {
        let finished = original.prepared.finished();
        Self {
            current_in_current: inputs
                .current_gem
                .and_then(|material| measure_material_column(finished, original.design, material)),
            current_in_target: original.target_column(),
        }
    }

    fn metrics(&self, candidate: &RatedStone<'_>) -> RetargetMetrics {
        RetargetMetrics {
            current_in_current: self.current_in_current,
            current_in_target: self.current_in_target,
            retargeted_in_target: candidate.target_column(),
        }
    }
}

/// What a search computes once from its inputs: the two optical columns of the live design
/// and its score in the target material (the design as it is). Every run ranks its candidates
/// by these ([`ranked_candidates`]).
pub(super) struct Ranking {
    pub(super) columns: Columns,
    pub(super) design_score: f32,
}

/// What every run of one search shares besides its inputs: the ranking it computed from
/// them ([`Ranking`]) and the flag that cancels it.
#[derive(Clone, Copy)]
pub(super) struct RunContext<'a> {
    /// The columns and the design score of the search.
    pub(super) ranking: &'a Ranking,
    /// The cancel flag of the search.
    pub(super) cancel: &'a AtomicBool,
}

/// The numbers of the delivered `stone`, scored the way the optimizer reports
/// its results (full tilt scan, yield blended in, the shape penalty of "Keep the design's
/// look" when it is on), under the settings the search ran with.
pub(super) fn delivered_numbers(
    inputs: &SearchInputs<'_>,
    original: &RatedStone<'_>,
    stone: &RatedStone<'_>,
) -> CandidateNumbers {
    let config = inputs.settings.config();
    let scored = score_finished_design(
        stone.design,
        &stone.analysis.solved,
        stone.prepared.planes(),
        &stone.target,
        ScoringSetup {
            weights: &config.weights,
            fidelity: ObjectiveFidelity::Full,
            lighting: config.lighting,
        },
        super::bounds::shape_target(inputs.settings, original.analysis),
    );
    CandidateNumbers::new(scored.after, scored.score, scored.yield_loss_pct)
}

/// Why [`finish_candidate`] returned no candidate: the gate refused it with these reasons, or
/// the search was cancelled while it was solved or judged.
#[derive(Debug)]
pub(super) enum Refusal {
    /// The result is not a valid option, for these reasons.
    Invalid(Vec<InvalidReason>),
    /// `cancel` was raised: the search ends as `Cancelled`, not with a dropped result.
    Cancelled,
}

/// The gate can refuse the geometry itself or an edit relative to the run's seed.
/// Only the latter needs the seed's tier labels and parameter values.
fn delivery_refusal(start: &Design, found: &OptimizeCandidate, error: MaterializeError) -> Refusal {
    let reason = match error {
        MaterializeError::Preservation(PreservationViolation::Cancelled) => {
            return Refusal::Cancelled;
        }
        MaterializeError::Preservation(violation) => InvalidReason::Preservation(violation),
        MaterializeError::Edit(edit) => {
            let masts = found.mast_changes.iter().map(|m| (m.index, m.from_mast));
            let message = crate::session::stale_parameter(start, &edit, &found.changes, masts)
                .unwrap_or_else(|| crate::edit_error_text::edit_error_text(start, &edit));
            InvalidReason::DeliveryFailed {
                tier: Some(edit.index),
                tier_id: start.tier_ids.get(edit.index).copied(),
                message,
            }
        }
        other => InvalidReason::DeliveryFailed {
            tier: other.index(),
            tier_id: other.index().and_then(|i| start.tier_ids.get(i).copied()),
            message: other.to_string(),
        },
    };
    Refusal::Invalid(vec![reason])
}

/// One result of the optimizer as a candidate, or why it is refused or the search cancelled.
///
/// The candidate carries the preservation facts of the meet validation the gate made
/// ([`judge_with_facts`]), so [`selection::select`] does not validate it again. `cancel` is
/// read inside the candidate's solve.
pub(super) fn finish_candidate(
    inputs: &SearchInputs<'_>,
    original: &RatedStone<'_>,
    start: &Design,
    found: &OptimizeCandidate,
    columns: &Columns,
    girdle_step: Option<f64>,
    cancel: &AtomicBool,
) -> Result<SearchCandidate, Refusal> {
    // The changes are relative to the run's seed, while the meet network belongs
    // to the live design. Check both before exposing or measuring the result.
    if found
        .provenance
        .as_ref()
        .is_none_or(|proof| proof.policy != PreservationPolicy::RETARGET)
    {
        return Err(Refusal::Invalid(vec![InvalidReason::MissingValidation]));
    }
    let (design, _, _) = materialize_candidate(start, found)
        .map_err(|error| delivery_refusal(start, found, error))?;
    crate::session::check_delivered_relations(&design).map_err(|error| {
        Refusal::Invalid(vec![InvalidReason::RelationFails(
            crate::edit_error_text::materialize_error_text(&design, &error),
        )])
    })?;
    let analysis = match analyze_controlled(
        &design,
        false,
        &pleochroma::geometry::meet_solver::SolveControl::with_cancel(cancel),
    ) {
        Ok(analysis) => Ok(analysis),
        Err(AnalysisStop::Cancelled) => return Err(Refusal::Cancelled),
        Err(AnalysisStop::Invalid(reason)) => Err(reason),
    };
    let (reasons, facts) = judge_with_facts(inputs.design, original.analysis, &analysis);
    if !reasons.is_empty() {
        return Err(Refusal::Invalid(reasons));
    }
    let stone = RatedStone::new(
        &design,
        analysis
            .as_ref()
            .map_err(|reason| Refusal::Invalid(vec![reason.clone()]))?,
        inputs,
    )
    .map_err(|reason| Refusal::Invalid(vec![reason]))?;
    let numbers = delivered_numbers(inputs, original, &stone);
    Ok(SearchCandidate {
        preservation: facts,
        kind: CandidateKind::Optimized,
        role: None,
        angles: angle_differences(inputs.design, &design),
        anchors: mast_differences(inputs.design, &design),
        validity: RetargetValidity::judged(
            original.analysis,
            &analysis,
            Vec::new(),
            RetargetStrategy::Optimized,
        )
        .with_girdle_thickened(girdle_step),
        metrics: columns.metrics(&stone),
        numbers,
        design,
    })
}

/// The candidate that stands for a start stone (Shift, a partial Shift or the whole change),
/// or `None` for the unchanged design. `numbers` are the stone's own.
pub(super) fn start_candidate(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Start,
    columns: &Columns,
    numbers: CandidateNumbers,
    stone: &RatedStone<'_>,
) -> Option<SearchCandidate> {
    let kind = match start.point {
        StartPoint::Shift => CandidateKind::Shift,
        StartPoint::Partial { percent } => CandidateKind::Partial { percent },
        StartPoint::Whole => CandidateKind::Whole,
        StartPoint::Unchanged => return None,
    };
    let start = &start.attempt;
    Some(SearchCandidate {
        preservation: None,
        kind,
        role: None,
        angles: angle_differences(inputs.design, &start.design),
        anchors: mast_differences(inputs.design, &start.design),
        validity: shift_verdict(original, start),
        metrics: columns.metrics(stone),
        numbers,
        design: start.design.clone(),
    })
}

pub(super) struct Ranked {
    pub(super) candidates: Vec<SearchCandidate>,
    pub(super) dropped: Vec<Vec<InvalidReason>>,
    pub(super) removed: Removed,
}

fn check_cancelled(cancel: &AtomicBool) -> Result<(), SearchError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(SearchError::Cancelled);
    }
    Ok(())
}

/// The search's candidates after [`selection::select`], and the reasons for every result of
/// the search that is not offered: the gate's refusals and the candidates whose meet network
/// failed the preservation check.
///
/// The candidates are the start stone's own (when the search did not start from the unchanged
/// design), every optimizer result in `results` that passes the gate, and the stone of `also`
/// when there is one: the start the search left for one that keeps the design's look
/// (`start::look_keeping_start`) or for the whole change (`start::whole_start`). It is a valid
/// stone and is offered as it is, with the figures of its own design. The ranking in
/// `context` holds the columns and the design score, which the search computed once from its
/// inputs.
///
/// `cancel` is read before each step that solves, validates or scores: a cancelled step ends
/// the search as `Cancelled` instead of dropping a result. The start stone is offered as it
/// is, so its meet network is validated here (`select`) unless it is the unchanged design,
/// which needs no option.
///
/// # Errors
///
/// [`SearchError::Cancelled`] when `cancel` was raised before the options were ranked,
/// [`SearchError::Unusable`] when the original lacks a meet baseline.
pub(super) fn ranked_candidates(
    inputs: &SearchInputs<'_>,
    original_stone: &RatedStone<'_>,
    start: &Start,
    start_stone: &RatedStone<'_>,
    also: Option<&Start>,
    results: &[OptimizeCandidate],
    context: RunContext<'_>,
) -> Result<Ranked, SearchError> {
    let RunContext { ranking, cancel } = context;
    check_cancelled(cancel)?;
    let original = original_stone.analysis;
    let baseline = search_baseline(original)?;
    let start_numbers = delivered_numbers(inputs, original_stone, start_stone);
    check_cancelled(cancel)?;
    let columns = &ranking.columns;
    let mut candidates = Vec::new();
    candidates.extend(start_candidate(
        inputs,
        original,
        start,
        columns,
        start_numbers,
        start_stone,
    ));
    let mut dropped = Vec::new();
    if let Some(also) = also
        && let Ok(stone) = &also.attempt.analysis
    {
        check_cancelled(cancel)?;
        match RatedStone::new(&also.attempt.design, stone, inputs) {
            Ok(other) => {
                let numbers = delivered_numbers(inputs, original_stone, &other);
                candidates.extend(start_candidate(
                    inputs, original, also, columns, numbers, &other,
                ));
            }
            Err(reason) => dropped.push(vec![reason]),
        }
    }
    for found in results {
        check_cancelled(cancel)?;
        match finish_candidate(
            inputs,
            original_stone,
            &start.attempt.design,
            found,
            columns,
            start.attempt.girdle_step,
            cancel,
        ) {
            Ok(candidate) => candidates.push(candidate),
            Err(Refusal::Invalid(reasons)) => dropped.push(reasons),
            Err(Refusal::Cancelled) => return Err(SearchError::Cancelled),
        }
    }
    check_cancelled(cancel)?;
    let selection = selection::select(
        candidates,
        baseline,
        Scores {
            design: ranking.design_score,
            start: start_numbers.score,
        },
        inputs.settings.keep,
        inputs.settings.keep_look,
        cancel,
    )?;
    dropped.extend(selection.refused);
    check_cancelled(cancel)?;
    Ok(Ranked {
        candidates: selection.offered,
        dropped,
        removed: Removed {
            not_better: selection.not_better,
            not_scored: selection.not_scored,
        },
    })
}
