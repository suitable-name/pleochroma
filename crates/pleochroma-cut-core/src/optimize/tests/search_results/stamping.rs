//! What stamping a result validates, reuses, shares and counts.

use super::*;

#[test]
fn a_candidate_that_no_longer_validates_is_dropped_not_fatal() {
    on_anchored_runs(check_stale_candidates_are_dropped);
}

fn check_stale_candidates_are_dropped(run: &AnchoredRun) {
    assert!(
        !run.result.candidates.is_empty(),
        "the fixture run must keep candidates"
    );
    let baseline =
        crate::meet_preservation::MeetPreservationBaseline::capture(&run.design).unwrap();
    // No junction may travel at all: every changed candidate fails its re-validation,
    // while the unchanged design still validates.
    let mut options = run.options.clone();
    options.preservation_policy = crate::meet_preservation::PreservationPolicy {
        max_junction_displacement: 0.0,
        ..crate::meet_preservation::PreservationPolicy::OPTIMIZE
    };
    let mut result = run.result.clone();
    // Nothing is known about the candidates (an empty `scored`), so each is validated here.
    let basis = crate::optimize::provenance::StampBasis {
        diagnostics_start: crate::meet_preservation::SearchDiagnostics::default(),
        original_facts: baseline
            .validate(&run.design, options.preservation_policy)
            .expect("the unchanged design validates under the strict policy"),
        scored: Vec::new(),
    };
    crate::optimize::provenance::stamp_result_since(
        &run.design,
        &GemMaterial::diamond(),
        &run.config,
        &options,
        &baseline,
        &basis,
        &mut result,
    )
    .expect("a failing rival must not become a solver error");
    assert_eq!(result.candidates.len(), 0);
    assert_eq!(result.outcome.changes.len(), 0);
    assert_eq!(result.mast_changes.len(), 0);
    assert_eq!(
        result.outcome.after_score.to_bits(),
        result.outcome.before_score.to_bits()
    );
    assert!(
        result.outcome.provenance.is_some(),
        "the unchanged design is still stamped"
    );
}

/// The facts of the validation that scored a candidate are carried into its stamp. When
/// the rebuilt state is the scored state, stamping solves and validates nothing again; a state
/// that is not known is validated here (one solve per candidate). Both ways give one result.
#[test]
fn stamping_reuses_the_facts_the_scoring_validated() {
    on_anchored_runs(check_stamping_reuses_facts);
}

fn check_stamping_reuses_facts(run: &AnchoredRun) {
    use crate::meet_preservation::{MeetPreservationBaseline, telemetry::PhaseSlot};
    let kept = run.result.candidates.len();
    assert!(kept > 0, "the fixture run must keep candidates");
    let baseline = MeetPreservationBaseline::capture(&run.design).expect("the design captures");
    let policy = run.options.preservation_policy;
    let original_facts = baseline
        .validate(&run.design, policy)
        .expect("the unchanged design validates");
    let mut scored = Vec::new();
    for candidate in &run.result.candidates {
        let mut state = run.design.clone();
        for change in &candidate.changes {
            state.tiers[change.index].angle_deg = change.to_deg;
        }
        for change in &candidate.mast_changes {
            state.tiers[change.index].constraint = MeetConstraint::ScaleReference(change.to_mast);
        }
        assert!(crate::optimize::space::settle_relations(&mut state));
        let facts = baseline
            .validate(&state, policy)
            .expect("a returned candidate validates");
        scored.push((state, facts, 0));
    }
    let stamp = |scored: Vec<_>| {
        let before = baseline.diagnostics();
        let mut result = run.result.clone();
        let basis = crate::optimize::provenance::StampBasis {
            diagnostics_start: before.clone(),
            original_facts,
            scored,
        };
        crate::optimize::provenance::stamp_result_since(
            &run.design,
            &GemMaterial::diamond(),
            &run.config,
            &run.options,
            &baseline,
            &basis,
            &mut result,
        )
        .expect("the result stamps");
        let solves = baseline.diagnostics().since(&before).phase_calls[PhaseSlot::Solve as usize];
        (solves, result)
    };
    let (solves_known, known) = stamp(scored);
    assert_eq!(solves_known, 0, "known facts are not validated again");
    let (solves_unknown, unknown) = stamp(Vec::new());
    assert!(
        solves_unknown >= u64::try_from(kept).expect("a small count"),
        "an unknown state is validated here: {solves_unknown} solves for {kept} candidates"
    );
    assert_eq!(known, unknown);
    assert_eq!(known, run.result);
}

/// The source and scoring texts of a result are shared, not copied per candidate (every
/// candidate and the outcome hold the same two allocations), and the diagnostics of a stamp are
/// what the baseline measured since the run began, not its cumulative telemetry.
#[test]
fn a_result_shares_its_source_and_scoring_texts_and_counts_only_its_own_work() {
    on_anchored_runs(check_shared_texts_and_own_work);
}

fn check_shared_texts_and_own_work(run: &AnchoredRun) {
    use crate::meet_preservation::{MeetPreservationBaseline, telemetry::PhaseSlot};
    let outcome = run
        .result
        .outcome
        .provenance
        .as_ref()
        .expect("the outcome is stamped");
    assert!(
        !run.result.candidates.is_empty(),
        "the run keeps candidates"
    );
    for candidate in &run.result.candidates {
        let stamp = candidate
            .provenance
            .as_ref()
            .expect("a candidate is stamped");
        assert!(std::sync::Arc::ptr_eq(&stamp.source, &outcome.source));
        assert!(std::sync::Arc::ptr_eq(&stamp.scoring, &outcome.scoring));
    }

    let baseline = MeetPreservationBaseline::capture(&run.design).expect("the design captures");
    let policy = run.options.preservation_policy;
    // Work an earlier operation did on the shared baseline: not this run's.
    let original_facts = baseline
        .validate(&run.design, policy)
        .expect("the unchanged design validates");
    let solves = |baseline: &MeetPreservationBaseline| {
        baseline.diagnostics().phase_calls[PhaseSlot::Solve as usize]
    };
    let earlier = solves(&baseline);
    assert!(earlier > 0, "the earlier operation solved");
    let basis = crate::optimize::provenance::StampBasis {
        diagnostics_start: baseline.diagnostics(),
        original_facts,
        scored: Vec::new(),
    };
    let mut result = run.result.clone();
    crate::optimize::provenance::stamp_result_since(
        &run.design,
        &GemMaterial::diamond(),
        &run.config,
        &run.options,
        &baseline,
        &basis,
        &mut result,
    )
    .expect("the result stamps");
    let last = result
        .candidates
        .last()
        .and_then(|candidate| candidate.provenance.as_ref())
        .expect("the last candidate is stamped");
    assert_eq!(
        last.diagnostics.phase_calls[PhaseSlot::Solve as usize],
        solves(&baseline) - earlier,
        "a stamp counts the work since the run began, not the baseline's whole history"
    );
}
