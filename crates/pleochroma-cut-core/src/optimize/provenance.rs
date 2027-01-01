//! Portable operation identity: worker messages retain source, score inputs and full depths.
#[cfg(test)]
use super::tests::trace;
use super::{
    MastChange, OptimizeConfig, OptimizeOptions, OptimizeOutcome, materialize::MaterializeError,
};
use crate::{
    Design,
    meet_preservation::{PreservationPolicy, PreservationViolation, SearchDiagnostics},
};
use pleochroma::{color::metrics::FIGURE_MODEL_VERSION, optics::materials::GemMaterial};
use std::sync::Arc;

/// An `Arc<str>` that is a plain JSON string on the wire, without serde's `rc` feature.
mod shared_text {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub(super) fn serialize<S: Serializer>(
        text: &Arc<str>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(text)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<str>, D::Error> {
        String::deserialize(deserializer).map(Arc::from)
    }
}

/// Exact native authoring snapshots, not a lossy hash of the design.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OptimizationProvenance {
    /// Canonical native source state and stable identities. Shared by every candidate of one
    /// result, so it is one allocation.
    #[serde(with = "shared_text")]
    pub source: Arc<str>,
    /// Exact accepted authored state; detects mutation or truncation of proposed changes.
    pub candidate: String,
    /// Material, objective, lighting, search settings, locks and bounds used to score,
    /// without the execution knobs (`starts`, `max_lanes`) and an inactive shape target.
    /// Shared by every candidate of one result, so it is one allocation.
    #[serde(with = "shared_text")]
    pub scoring: Arc<str>,
    /// Hard shape policy used during the operation.
    pub policy: PreservationPolicy,
    /// Full depth changes, which the plain outcome interface carries too.
    pub masts: Vec<(usize, f64, f64)>,
    /// Observational measurements, excluded from logical equality and from the wire:
    /// timings differ between two identical runs, so serialising them would make
    /// identical results differ byte for byte. A deserialised value reads as zeros.
    #[serde(skip)]
    pub diagnostics: SearchDiagnostics,
    /// Geometry and physical accuracy facts for the actual accepted state.
    pub preservation: crate::meet_preservation::PreservationFacts,
}
impl PartialEq for OptimizationProvenance {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.candidate == other.candidate
            && self.scoring == other.scoring
            && self.policy == other.policy
            && self.masts == other.masts
    }
}
/// Canonical JSON, with the raw tier ids appended so that equal files with different tier
/// ids stay distinct.
///
/// # Errors
/// [`PreservationViolation::InvalidBaseline`] when the design cannot be serialised.
pub fn authoring_identity(design: &Design) -> Result<String, PreservationViolation> {
    // The legacy color triple is left out: the variant and host it follows from are in the file.
    let file = crate::native::design_to_identity_file(design);
    let value = serde_json::to_value(file)
        .map_err(|e| PreservationViolation::InvalidBaseline(e.to_string()))?;
    Ok(format!("{}|{:?}", value, design.tier_ids))
}
/// What a result was scored under. Two runs that are the same search read the same.
///
/// Only the search itself takes part. `max_lanes` is a pure execution knob (the result never
/// depends on it), and `starts` is a request the budget may cut back (see
/// [`super::effective_starts`]); what ran is reported by the result's own `starts_run` and
/// `best_start`, so a run that asked for more starts than it could afford reads like the
/// single search it was. A shape target that cannot change a score counts as none. The figure
/// model is named for every run, so a result rated under one model never reads as one
/// rated under the other. The tone lighting is named with the rest of the configuration: it
/// changes the tones a result reports and, with a tone weight, its scores.
pub(super) fn scoring_identity(
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
) -> String {
    scoring_identity_in_model(FIGURE_MODEL_VERSION, material, config, options)
}

/// [`scoring_identity`] with the number of the figure model as a value.
pub(super) fn scoring_identity_in_model(
    model: u32,
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
) -> String {
    let config = OptimizeConfig {
        starts: 1,
        max_lanes: 0,
        ..*config
    };
    // Every request field that changes what a run accepts or returns is named here: the
    // girdle floors, the number of candidates kept and their separation as well.
    let mut identity = format!(
        "{material:?}|{config:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|girdle:{:?}/{:?}|keep:{}/{:?}|\
         model:{model}",
        options.only_tiers,
        options.angle_bounds,
        options.anchor_hinges,
        options.active_shape_target(),
        options.preservation_policy,
        options.vary_anchored,
        options.min_girdle_fraction,
        options.min_girdle_thinnest_fraction,
        options.candidate_capacity(),
        options.candidate_separation_deg,
    );
    if options.look_guard.is_some() {
        identity = format!(
            "{identity}|look:{:?}|rows:{:?}",
            options.look_guard, options.row_search
        );
        // A look the request brought itself gives other results than the start's own.
        if let Some(given) = &options.look_baseline {
            identity = format!("{identity}|lookbase:{given:?}");
        }
    }
    // Last, and only for an active term.
    if let Some(term) = options.active_pattern_term() {
        identity = format!("{identity}|pattern:{}", term.identity());
    }
    identity
}
impl OptimizationProvenance {
    /// The stamp of `candidate` under the shared `source` and `scoring` texts of one result.
    pub(super) fn capture(
        source: &Arc<str>,
        scoring: &Arc<str>,
        candidate: &Design,
        options: &OptimizeOptions,
        masts: &[MastChange],
        diagnostics: SearchDiagnostics,
        preservation: crate::meet_preservation::PreservationFacts,
    ) -> Result<Self, PreservationViolation> {
        Ok(Self {
            source: Arc::clone(source),
            candidate: authoring_identity(candidate)?,
            scoring: Arc::clone(scoring),
            policy: options.preservation_policy,
            masts: masts
                .iter()
                .map(|m| (m.index, m.from_mast, m.to_mast))
                .collect(),
            diagnostics,
            preservation,
        })
    }
    /// No original input, including an untouched tier or material, may silently drift.
    ///
    /// # Errors
    /// [`PreservationViolation::StaleCandidate`] when `design` no longer matches the
    /// captured source, or an invalid-baseline violation when it cannot be serialised.
    pub fn check_source(&self, design: &Design) -> Result<(), PreservationViolation> {
        if authoring_identity(design)?.as_str() != &*self.source {
            return Err(PreservationViolation::StaleCandidate);
        }
        Ok(())
    }
}
/// Materialization of a plain [`OptimizeOutcome`]; missing operation identity fails closed.
///
/// # Errors
/// [`MaterializeError`] when the outcome carries no provenance, the design or the
/// materialized state no longer matches it, or the geometry gate refuses.
pub fn materialize_outcome(
    design: &Design,
    outcome: &OptimizeOutcome,
) -> Result<(Design, crate::Edit, usize), MaterializeError> {
    super::materialize::preflight(design, &outcome.changes, &[])?;
    let provenance = outcome
        .provenance
        .as_ref()
        .ok_or(MaterializeError::Preservation(
            PreservationViolation::StaleCandidate,
        ))?;
    provenance
        .check_source(design)
        .map_err(MaterializeError::Preservation)?;
    let masts: Vec<_> = provenance
        .masts
        .iter()
        .map(|&(index, from_mast, to_mast)| MastChange {
            index,
            from_mast,
            to_mast,
        })
        .collect();
    let result = super::materialize::materialize_preserved_changes(
        design,
        &outcome.changes,
        &masts,
        None,
        provenance.policy,
    )?;
    if authoring_identity(&result.0).map_err(MaterializeError::Preservation)?
        != provenance.candidate
    {
        return Err(MaterializeError::Preservation(
            PreservationViolation::StaleCandidate,
        ));
    }
    Ok(result)
}

/// What a run already knows when its result is stamped.
pub(super) struct StampBasis {
    /// The baseline's counters when the run began: each stamp's diagnostics are what the
    /// baseline measured since, so a baseline shared with earlier operations does not report
    /// their work as this run's.
    pub(super) diagnostics_start: SearchDiagnostics,
    /// The facts of the unchanged original under the run's policy, as the baseline's gate
    /// measured them when the run began.
    pub(super) original_facts: crate::meet_preservation::PreservationFacts,
    /// For each candidate of the result in rank order, the state the final scoring validated
    /// the facts of that validation and the start it was seen on. Empty when nothing is known:
    /// every candidate is then validated here.
    pub(super) scored: Vec<(Design, crate::meet_preservation::PreservationFacts, usize)>,
}

/// Stamp only after final scoring; preserve the source the public changes are relative to.
///
/// Every candidate already passed the gate once (`score_state`); the rebuild from its
/// `changes` and `mast_changes` here must reproduce that state. When the rebuilt state is
/// the state that was scored (`basis.scored`), the facts of that validation stand: the same
/// design under the same baseline and policy validates to the same facts. A rebuilt state that
/// differs is validated here, and a candidate that no longer validates is dropped on its own;
/// the result's best entry (`outcome`, `mast_changes`) is rebuilt from the first survivor, so
/// one failing rival never discards a valid winner or turns a finished search into a solver
/// error.
///
/// The diagnostics of each stamp are what the baseline measured since
/// `basis.diagnostics_start`.
pub(super) fn stamp_result_since(
    original: &Design,
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    baseline: &crate::meet_preservation::MeetPreservationBaseline,
    basis: &StampBasis,
    result: &mut super::OptimizeResult,
) -> Result<(), crate::DesignSolveError> {
    let diagnostics_start = &basis.diagnostics_start;
    // The source and the scoring identity are the same for every candidate: built once and
    // shared.
    let source: Arc<str> = authoring_identity(original)
        .map_err(crate::DesignSolveError::Preservation)?
        .into();
    let scoring: Arc<str> = scoring_identity(material, config, options).into();
    let mut stamped = Vec::with_capacity(result.candidates.len());
    for (position, candidate) in result.candidates.iter().enumerate() {
        // Changes refer to the search start; preservation refers to the immutable
        // operation original, which can precede a Retarget Shift seed.
        let mut state = original.clone();
        for change in &candidate.changes {
            state.tiers[change.index].angle_deg = change.to_deg;
        }
        for change in &candidate.mast_changes {
            state.tiers[change.index].constraint =
                pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(change.to_mast);
        }
        if !super::space::settle_relations(&mut state) {
            #[cfg(test)]
            trace::note(&format!(
                "stamp: candidate {position} dropped: its tier relations do not settle"
            ));
            stamped.push(None);
            continue;
        }
        let known = basis
            .scored
            .get(position)
            .filter(|(scored, _, _)| *scored == state && scored.tier_ids_eq(&state));
        let facts = if let Some(&(_, facts, _)) = known {
            facts
        } else {
            let validated = baseline.validate(&state, options.preservation_policy);
            #[cfg(test)]
            if let Err(error) = &validated {
                trace::note(&format!(
                    "stamp: candidate {position} dropped: the rebuilt state no longer validates \
                     under {:?}: {error} / {error:?}",
                    options.preservation_policy
                ));
            }
            let Ok(facts) = validated else {
                stamped.push(None);
                continue;
            };
            facts
        };
        stamped.push(Some(
            OptimizationProvenance::capture(
                &source,
                &scoring,
                &state,
                options,
                &candidate.mast_changes,
                baseline.diagnostics().since(diagnostics_start),
                facts,
            )
            .map_err(crate::DesignSolveError::Preservation)?,
        ));
    }
    let dropped = stamped.iter().any(Option::is_none);
    #[cfg(test)]
    trace::note(&format!(
        "stamp: {} candidate(s) came in, {} were stamped, dropped any: {dropped}",
        result.candidates.len(),
        stamped.iter().flatten().count()
    ));
    let best_start = first_kept_start(&stamped, &basis.scored);
    let mut stamped = stamped.into_iter();
    result
        .candidates
        .retain_mut(|candidate| match stamped.next().flatten() {
            Some(provenance) => {
                candidate.provenance = Some(provenance);
                true
            }
            None => false,
        });
    if dropped {
        rebuild_best(result, best_start);
    }
    result.outcome.provenance = match result.candidates.first() {
        Some(candidate) => candidate.provenance.clone(),
        None => Some(
            OptimizationProvenance::capture(
                &source,
                &scoring,
                original,
                options,
                &[],
                baseline.diagnostics().since(diagnostics_start),
                basis.original_facts,
            )
            .map_err(crate::DesignSolveError::Preservation)?,
        ),
    };
    Ok(())
}

/// The start the first candidate that was stamped was seen on (`scored` holds one entry per
/// candidate in rank order, or none at all), `None` when no candidate was stamped or the
/// starts are not known.
fn first_kept_start<T>(
    stamped: &[Option<T>],
    scored: &[(Design, crate::meet_preservation::PreservationFacts, usize)],
) -> Option<usize> {
    stamped
        .iter()
        .zip(scored)
        .find_map(|(kept, (_, _, start))| kept.is_some().then_some(*start))
}

/// Make `outcome`, `mast_changes` and `best_start` describe the first remaining candidate
/// again (`best_start` is the start it was seen on), or report no change when none remains.
/// A candidate whose start is not known, and a result with no candidate, name `0`, the
/// design's own descent, never the start of a candidate that was dropped.
fn rebuild_best(result: &mut super::OptimizeResult, best_start: Option<usize>) {
    result.best_start = best_start.unwrap_or(0);
    if let Some(best) = result.candidates.first() {
        result.outcome.after = best.after;
        result.outcome.after_score = best.score;
        result.outcome.after_yield_loss_pct = best.yield_loss_pct;
        result.outcome.changes.clone_from(&best.changes);
        result.outcome.polish_improvement = 0.0;
        result.mast_changes.clone_from(&best.mast_changes);
    } else {
        result.outcome.after = result.outcome.before;
        result.outcome.after_score = result.outcome.before_score;
        result.outcome.after_yield_loss_pct = result.outcome.before_yield_loss_pct;
        result.outcome.changes.clear();
        result.outcome.polish_improvement = 0.0;
        result.mast_changes.clear();
    }
}

/// Gate for one ranked candidate: its source, policy and exact accepted state.
///
/// # Errors
/// As [`materialize_outcome`], for a candidate's own provenance.
pub fn materialize_candidate(
    design: &Design,
    candidate: &super::OptimizeCandidate,
) -> Result<(Design, crate::Edit, usize), MaterializeError> {
    super::materialize::preflight(design, &candidate.changes, &candidate.mast_changes)?;
    let p = candidate
        .provenance
        .as_ref()
        .ok_or(MaterializeError::Preservation(
            PreservationViolation::StaleCandidate,
        ))?;
    p.check_source(design)
        .map_err(MaterializeError::Preservation)?;
    // `preflight` above already judged these changes against `design`.
    let result = super::materialize::materialize_preflighted(
        design,
        &candidate.changes,
        &candidate.mast_changes,
        candidate.preservation_baseline.as_deref(),
        p.policy,
    )?;
    if authoring_identity(&result.0).map_err(MaterializeError::Preservation)? != p.candidate {
        return Err(MaterializeError::Preservation(
            PreservationViolation::StaleCandidate,
        ));
    }
    Ok(result)
}
