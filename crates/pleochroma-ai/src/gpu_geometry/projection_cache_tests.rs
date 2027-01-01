//! CPU-reference regressions for the accelerated path's host policy/caching.
//! These tests need no CUDA context; hardware parity coverage remains separate.
use super::{Design, GpuGeometry, PrepareParams, Projection, ProjectionMissReason, TrustRegion};
use pleochroma_cut_core::meet_preservation::{MeetPreservationBaseline, PreservationPolicy};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

fn prepared() -> (Design, Arc<Projection>, Arc<GpuGeometry>) {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    prepared_design(design, 2)
}

fn prepared_design(design: Design, free: usize) -> (Design, Arc<Projection>, Arc<GpuGeometry>) {
    let baseline = Arc::new(MeetPreservationBaseline::capture(&design).expect("valid fixture"));
    let backend = Arc::new(GpuGeometry {
        counters: super::super::Counters::default(),
        failure: Mutex::new(None),
        unsupported: Mutex::new(BTreeMap::new()),
        solid: None,
    });
    let solved = design.solve().expect("authored fixture");
    let projection = Projection::prepare(PrepareParams {
        original: &design,
        free: &[free],
        anchors: &BTreeSet::new(),
        vary_anchored: false,
        only_tiers: None,
        baseline,
        policy: PreservationPolicy::RETARGET,
        backend: backend.clone(),
        original_solved: Some(&solved),
    })
    .expect("supported fixture");
    (design, projection, backend)
}

#[test]
fn exact_failed_request_is_counted_but_not_recomputed_and_health_precedes_cache() {
    let (design, projection, backend) = prepared();
    let angle = design.tiers[2].angle_deg;
    let locked = BTreeMap::from([(2, (angle, angle))]);
    let mut outside = design;
    outside.tiers[2].angle_deg += 0.1;
    for _ in 0..2 {
        assert_eq!(
            projection.project_classified(&outside, &locked),
            Err(ProjectionMissReason::InvalidSeed)
        );
    }
    let counts = backend.diagnostics();
    assert_eq!(counts.projection_requests, 2);
    assert_eq!(counts.projection_miss_reasons["invalid_seed"], 2);
    assert_eq!(counts.projection_miss_cache_hits, 1);
    assert_eq!(counts.cpu_gate_calls, 0);
    backend.fail("injected infrastructure failure".into());
    assert_eq!(
        projection.project_classified(&outside, &locked),
        Err(ProjectionMissReason::ExecutionFailure)
    );
    let after = backend.diagnostics();
    assert_eq!(after.projection_miss_cache_hits, 1);
    assert_eq!(after.projection_miss_reasons["execution_failure"], 1);
}

#[test]
fn requested_limit_refusal_does_not_become_a_negative_original_gate_certificate() {
    for order in [[0, 1], [1, 0]] {
        let (design, projection, backend) = prepared();
        let (mut facts, solved) = projection
            .baseline
            .validate_and_solve_with(&design, projection.policy, None)
            .expect("original certificate");
        // A narrow requested allowance can reject an otherwise original-policy
        // certified fact. Inject only that measured distance to isolate cache scope.
        let mut candidate = design.clone();
        candidate.tiers[2].angle_deg += 0.1;
        let travel = projection
            .turn
            .as_ref()
            .unwrap()
            .travel(&design, &candidate);
        let tight = projection.effective_policy(&candidate, 0.0);
        let wide = projection.effective_policy(&candidate, travel);
        assert!(wide.max_junction_displacement > tight.max_junction_displacement);
        facts.shape_distance = f64::midpoint(
            tight.max_junction_displacement,
            wide.max_junction_displacement,
        );
        projection.certificates.insert(&candidate, facts, solved);
        let checks = [
            (0.0, Err(ProjectionMissReason::RequestedLimitsRejected)),
            (travel, Ok(())),
        ];
        for index in order {
            let (request, expected) = checks[index];
            assert_eq!(projection.valid(&candidate, request), expected);
            assert!(projection.certificates.rejection(&candidate).is_none());
        }
        let counts = backend.diagnostics();
        assert_eq!(counts.original_gate_refusals, 0);
        assert_eq!(counts.requested_limit_refusals, 1);
        assert_eq!(counts.cpu_gate_calls, 0);
    }
}

#[test]
fn deterministic_original_gate_refusal_is_cached_without_counting_a_second_gate() {
    let (mut design, projection, backend) = prepared();
    design.tiers.pop();
    assert_eq!(
        projection.original_facts(&design).unwrap_err().0,
        ProjectionMissReason::OriginalGateRejected
    );
    assert_eq!(
        projection.original_facts(&design).unwrap_err().0,
        ProjectionMissReason::OriginalGateRejected
    );
    let counts = backend.diagnostics();
    assert_eq!(counts.cpu_gate_calls, 1);
    assert_eq!(counts.original_gate_refusals, 1);
    assert_eq!(counts.negative_gate_cache_hits, 1);
    assert_eq!(counts.requested_limit_refusals, 0);
}

#[test]
fn narrower_than_nominal_angle_room_keeps_a_useful_finite_difference() {
    let (design, projection, _) = prepared();
    let angle = design.tiers[2].angle_deg;
    let x = [angle];
    let bounds = BTreeMap::from([(2, (angle, angle + 0.0001))]);
    let legal = projection.parameter_bounds(&x, &[5.0], &bounds);
    let residual = projection
        .batch(std::slice::from_ref(&design), None)
        .unwrap()
        .pop()
        .unwrap()
        .rows
        .unwrap();
    let columns = projection
        .jacobian_columns(&design, &x, &residual, &bounds, &legal)
        .unwrap();
    assert!(
        columns[0].iter().any(|value| *value != 0.0),
        "legal production-plane change must not become a locked column"
    );
    assert!(columns[0].iter().all(|value| value.is_finite()));
}

#[test]
fn line_search_can_materialize_bounded_steps_below_one_eighth() {
    let (design, projection, _) = prepared();
    let angle = design.tiers[2].angle_deg;
    let x = [angle];
    let legal = [(angle, angle + 0.1)];
    let bounds = BTreeMap::from([(2, legal[0])]);
    let trust = || TrustRegion {
        bounds: &bounds,
        legal: &legal,
    };
    assert_eq!(
        projection
            .line_candidates(&design, &x, &[1.0], trust(), 0)
            .0,
        [] as [Design; 0]
    );
    let (probes, values) = projection.line_candidates(&design, &x, &[1.0], trust(), 4);
    assert_ne!(probes, [] as [Design; 0]);
    assert_eq!(values[0][0], angle + 0.0625);
    assert!(
        probes
            .iter()
            .all(|candidate| (angle..=angle + 0.1).contains(&candidate.tiers[2].angle_deg))
    );
}

#[test]
fn terminal_reuses_current_rejection_even_after_negative_cache_eviction() {
    let (design, projection, backend) = prepared();
    let probe = projection
        .batch(std::slice::from_ref(&design), Some(0.0))
        .unwrap()
        .pop()
        .unwrap();
    let mut rejected = design;
    rejected.tiers.pop();
    let reason = projection.valid(&rejected, 0.0).unwrap_err();
    assert_eq!(reason, ProjectionMissReason::OriginalGateRejected);
    for i in 0..16 {
        let mut other = rejected.clone();
        let delta = f64::from(i + 1) * 0.01;
        other.tiers[0].angle_deg += delta;
        projection
            .certificates
            .insert_rejection(&other, "eviction".into());
    }
    assert!(projection.certificates.rejection(&rejected).is_none());
    let before = backend.diagnostics().cpu_gate_calls;
    assert_eq!(
        projection.certify_terminal(
            &rejected,
            &probe,
            Some(reason),
            0.0,
            ProjectionMissReason::StationaryLinearization
        ),
        Err(ProjectionMissReason::StationaryLinearization)
    );
    assert_eq!(backend.diagnostics().cpu_gate_calls, before);
    backend.fail("injected infrastructure failure".into());
    assert_eq!(
        projection.certify_terminal(
            &rejected,
            &probe,
            Some(reason),
            0.0,
            ProjectionMissReason::StationaryLinearization
        ),
        Err(ProjectionMissReason::ExecutionFailure)
    );
}

#[test]
fn improving_nonzero_residual_trial_still_uses_authoritative_gate() {
    let (design, projection, backend) = prepared();
    let angle = design.tiers[2].angle_deg;
    let x = [angle];
    let bounds = BTreeMap::from([(2, (angle - 0.1, angle + 0.1))]);
    let legal = [(angle - 0.1, angle + 0.1)];
    let trust = TrustRegion {
        bounds: &bounds,
        legal: &legal,
    };
    let (candidates, _) = projection.line_candidates(&design, &x, &[0.000_001], trust, 0);
    let candidate = &candidates[0];
    let travel = projection.turn.as_ref().unwrap().travel(&design, candidate);
    let rows = projection
        .batch(std::slice::from_ref(candidate), Some(travel))
        .unwrap()
        .pop()
        .unwrap();
    assert!(rows.rows.as_ref().unwrap().iter().any(|r| *r != 0.0));
    assert!(
        projection
            .baseline
            .validate_and_solve_with(candidate, projection.policy, None)
            .is_ok()
    );
    let trust = TrustRegion {
        bounds: &bounds,
        legal: &legal,
    };
    let mut unchecked = design.clone();
    unchecked.tiers.pop();
    let mut deferred = vec![(unchecked, 0.0)];
    let result = projection
        .search_line(
            super::search::LineSearchQuery {
                seed: &design,
                x: &x,
                correction: &[0.000_001],
                before: f64::INFINITY,
                requested_travel: travel,
            },
            trust,
            &mut deferred,
        )
        .unwrap();
    assert!(matches!(result, super::search::LineSearch::Certified(_)));
    assert_eq!(
        deferred.len(),
        1,
        "success avoids gates for earlier deferred trials"
    );
    assert_eq!(backend.diagnostics().cpu_gate_calls, 1);
    assert_eq!(backend.diagnostics().original_gate_refusals, 0);
}

#[test]
fn residual_plateau_trial_is_certified_before_reporting_no_progress() {
    let (design, projection, backend) = prepared();
    let angle = design.tiers[2].angle_deg;
    let correction = angle.next_up() - angle;
    let x = [angle];
    let legal = [(angle, angle + 0.1)];
    let bounds = BTreeMap::from([(2, legal[0])]);
    let trust = TrustRegion {
        bounds: &bounds,
        legal: &legal,
    };
    let original_rows = projection
        .batch(std::slice::from_ref(&design), None)
        .unwrap()
        .pop()
        .unwrap()
        .rows
        .unwrap();
    let (trials, _) = projection.line_candidates(&design, &x, &[correction], trust, 0);
    let first = trials.first().expect("a represented f64 angle step");
    assert_ne!(first.tiers[2].angle_deg.to_bits(), angle.to_bits());
    let trial_rows = projection
        .batch(std::slice::from_ref(first), None)
        .unwrap()
        .pop()
        .unwrap()
        .rows
        .unwrap();
    assert_eq!(original_rows, trial_rows, "the f32 planes did not change");
    let before = original_rows.iter().map(|r| r * r).sum();
    let mut deferred = Vec::new();
    let result = projection
        .search_line(
            super::search::LineSearchQuery {
                seed: &design,
                x: &x,
                correction: &[correction],
                before,
                requested_travel: 0.0,
            },
            trust,
            &mut deferred,
        )
        .expect("flat residuals do not prove an invalid move");
    let super::search::LineSearch::Certified(candidate) = result else {
        panic!("a plateau trial must be checked before no-progress failure");
    };
    assert!(super::super::certificate::same_state(&candidate, first));
    assert_eq!(deferred, [] as [(Design, f64); 0]);
    let counts = backend.diagnostics();
    assert!(counts.line_trial_gates_deferred > 0);
    assert_eq!(counts.cpu_gate_calls, 1);
}

#[test]
fn imported_slack_trial_does_not_need_lower_numeric_residuals_to_be_accepted() {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    // Give one of the four crown-apex facets an imported-style rounded depth.
    // The resulting miss exceeds reproduction accuracy but stays inside the
    // original identification radius, so its own slack must remain acceptable.
    let mut rounded_facet = design.tiers[4].clone();
    rounded_facet.indices = vec![design.tiers[4].indices.pop().unwrap()];
    let pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(mast) =
        &mut rounded_facet.constraint
    else {
        panic!("pinned fixture")
    };
    *mast += 0.00002;
    design.tiers.push(rounded_facet);
    let next_id = design.tier_ids.iter().map(|id| id.0).max().unwrap() + 1;
    design.tier_ids.push(pleochroma_cut_core::TierId(next_id));
    let free = 2;
    let (design, projection, backend) = prepared_design(design, free);
    assert!(
        projection
            .network
            .junctions
            .iter()
            .any(|junction| { junction.targets.iter().any(|target| *target != 0.0) }),
        "the imported fixture must retain incidence slack targets"
    );
    let angle = design.tiers[free].angle_deg;
    let x = [angle];
    let legal = [(angle, angle + 0.1)];
    let bounds = BTreeMap::from([(free, legal[0])]);
    let trust = TrustRegion {
        bounds: &bounds,
        legal: &legal,
    };
    // A zero comparison objective forces every trial down the deferred path;
    // only the original gate may decide whether imported slack is acceptable.
    let mut deferred = Vec::new();
    let result = projection
        .search_line(
            super::search::LineSearchQuery {
                seed: &design,
                x: &x,
                correction: &[angle.next_up() - angle],
                before: 0.0,
                requested_travel: 0.0,
            },
            trust,
            &mut deferred,
        )
        .expect("imported slack can remain feasible");
    let super::search::LineSearch::Certified(candidate) = result else {
        panic!("the original preservation gate must decide imported slack");
    };
    assert!(
        projection
            .baseline
            .validate(&candidate, projection.policy)
            .is_ok()
    );
    assert_eq!(backend.diagnostics().cpu_gate_calls, 1);
}

#[test]
fn terminal_numerical_failures_check_earlier_deferred_trials_but_fatal_errors_propagate() {
    let (design, projection, backend) = prepared();
    let probe = projection
        .batch(std::slice::from_ref(&design), Some(0.0))
        .unwrap()
        .pop()
        .unwrap();
    let mut rejected = design.clone();
    rejected.tiers.pop();
    let rejection = projection.valid(&rejected, 0.0).unwrap_err();
    for reason in [
        ProjectionMissReason::InvalidLinearization,
        ProjectionMissReason::InvalidCorrection,
        ProjectionMissReason::StationaryLinearization,
        ProjectionMissReason::NoResidualProgress,
        ProjectionMissReason::OriginalGateRejected,
    ] {
        let mut deferred = vec![(design.clone(), 0.0)];
        let recovered = projection
            .certify_terminal_or_deferred(
                &rejected,
                &probe,
                Some(rejection),
                0.0,
                reason,
                &mut deferred,
            )
            .expect("recover earlier feasible trial");
        assert!(super::super::certificate::same_state(&recovered, &design));
        assert_eq!(deferred, [] as [(Design, f64); 0]);
    }
    let before = backend.diagnostics().cpu_gate_calls;
    for reason in [
        ProjectionMissReason::ExecutionFailure,
        ProjectionMissReason::Cancelled,
        ProjectionMissReason::UnclassifiedGateFailure,
    ] {
        let mut deferred = vec![(design.clone(), 0.0)];
        assert_eq!(
            projection.certify_terminal_or_deferred(
                &rejected,
                &probe,
                Some(rejection),
                0.0,
                reason,
                &mut deferred
            ),
            Err(reason)
        );
        assert_eq!(deferred.len(), 1);
    }
    assert_eq!(backend.diagnostics().cpu_gate_calls, before);
    backend.fail("injected infrastructure failure".into());
    let mut deferred = vec![(design, 0.0)];
    assert_eq!(
        projection.certify_terminal_or_deferred(
            &rejected,
            &probe,
            Some(rejection),
            0.0,
            ProjectionMissReason::StationaryLinearization,
            &mut deferred
        ),
        Err(ProjectionMissReason::ExecutionFailure)
    );
    assert_eq!(deferred.len(), 1);
}

#[test]
fn unknown_numeric_rows_still_receive_the_original_gate_before_failure() {
    let (design, projection, backend) = prepared();
    let probe = super::Probe {
        rows: None,
        possible: true,
    };
    let result = projection.gate_probe(&design, 0.0, &probe, super::GatePhase::Seed);
    assert!(matches!(result, Ok(super::GateProbe::Accepted)));
    assert_eq!(backend.diagnostics().cpu_gate_calls, 1);
}

#[test]
fn deferred_exact_duplicates_do_not_repeat_gates_after_negative_cache_eviction() {
    let (design, projection, backend) = prepared();
    let probe = projection
        .batch(std::slice::from_ref(&design), Some(0.0))
        .unwrap()
        .pop()
        .unwrap();
    let mut rejected = Vec::new();
    for index in 0..12 {
        let mut candidate = design.clone();
        candidate.tiers.pop();
        let delta = f64::from(index) * 0.01;
        candidate.tiers[0].angle_deg += delta;
        rejected.push(candidate);
    }
    let mut deferred = Vec::new();
    // Revisit the whole sequence, rather than adjacent duplicates: without the
    // request-local exact set, the second pass exceeds the eight-entry negative
    // cache and repeats every original gate during terminal recovery.
    for _ in 0..2 {
        for candidate in &rejected {
            projection.defer_line_trial(&mut deferred, candidate.clone(), 1.0);
        }
    }
    let mut other_identity = rejected[0].clone();
    other_identity.tier_ids[0].0 += 10_000;
    assert_eq!(
        other_identity, rejected[0],
        "Design equality omits tier identities"
    );
    projection.defer_line_trial(&mut deferred, other_identity, 1.0);
    projection.defer_line_trial(&mut deferred, design.clone(), 0.5);
    assert_eq!(
        deferred.len(),
        14,
        "identity changes remain distinct trials"
    );
    assert_eq!(backend.diagnostics().line_trial_gates_deferred, 14);
    let result = projection
        .certify_terminal_or_deferred(
            &design,
            &probe,
            None,
            0.0,
            ProjectionMissReason::NoResidualProgress,
            &mut deferred,
        )
        .expect("final feasible trial");
    assert!(super::super::certificate::same_state(&result, &design));
    let counts = backend.diagnostics();
    assert_eq!(
        counts.cpu_gate_calls, 1,
        "the smallest residual is certified first"
    );
    assert_eq!(counts.original_gate_refusals, 0);
    assert_eq!(deferred, [] as [(Design, f64); 0]);
}

#[test]
fn a_stalled_request_certifies_at_most_the_capped_number_of_deferred_trials() {
    use super::search::MAX_DEFERRED_CERTIFICATIONS;
    let (design, projection, backend) = prepared();
    let probe = projection
        .batch(std::slice::from_ref(&design), Some(0.0))
        .unwrap()
        .pop()
        .unwrap();
    let mut deferred = Vec::new();
    for index in 0..4 {
        let mut candidate = design.clone();
        candidate.tiers.pop();
        let delta = f64::from(index) * 0.01;
        candidate.tiers[0].angle_deg += delta;
        // Encounter order is the reverse of residual order.
        projection.defer_line_trial(&mut deferred, candidate, f64::from(4 - index));
    }
    // The only feasible trial has the largest residual: past the cap, never certified.
    projection.defer_line_trial(&mut deferred, design.clone(), 100.0);
    let mut exhaustive = deferred.clone();
    assert_eq!(
        projection.certify_terminal_or_deferred(
            &design,
            &probe,
            Some(ProjectionMissReason::OriginalGateRejected),
            0.0,
            ProjectionMissReason::NoResidualProgress,
            &mut deferred
        ),
        Err(ProjectionMissReason::DeferredBudgetExhausted)
    );
    let counts = backend.diagnostics();
    assert_eq!(counts.cpu_gate_calls, MAX_DEFERRED_CERTIFICATIONS as u64);
    assert_eq!(
        counts.original_gate_refusals,
        MAX_DEFERRED_CERTIFICATIONS as u64
    );
    assert_eq!(counts.deferred_trials_uncertified, 1);
    assert_eq!(counts.gpu_prefilter_refusals, 0);
    assert_eq!(counts.arrangement_refusals, 0);
    assert_eq!(
        counts.gate_phases["deferred_trial"].cpu_calls,
        MAX_DEFERRED_CERTIFICATIONS as u64
    );
    assert!(!counts.gate_phases.contains_key("final_iterate"));
    assert_eq!(deferred, [] as [(Design, f64); 0]);
    assert!(!ProjectionMissReason::DeferredBudgetExhausted.cacheable());
    let control = projection
        .certify_deferred_with_limit(&mut exhaustive, 0.0, usize::MAX)
        .unwrap();
    let super::search::DeferredOutcome::Accepted(candidate) = control else {
        panic!("the exhaustive control must expose the fifth trial");
    };
    assert!(super::super::certificate::same_state(&candidate, &design));
}

/// P1-11: one bit of plane distance, plane count or proof metadata disables the
/// interval comparison; the original CPU gate stays mandatory.
#[test]
fn one_bit_of_plane_distance_or_missing_provenance_disables_the_interval_comparison() {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    let solved = super::super::network::production_surfaces(&design).expect("solved planes");
    let direct = super::Network::surfaces_for_probe(&design).expect("direct planes");
    assert!(super::batches::same_plane_bits(&solved, &direct));
    let mut mismatch = direct;
    mismatch[0].1 = mismatch[0].1.next_up();
    assert!(!super::batches::same_plane_bits(&solved, &mismatch));
    assert!(!super::batches::same_plane_bits(&solved, &mismatch[1..]));
    let network = super::Network::capture(&design).expect("captured network");
    let mut altered = network.clone();
    assert!(network.same_proof_metadata(&altered));
    altered.reaches[0] = Some(altered.reaches[0].unwrap_or(0.0) + 1.0);
    assert!(
        network.same_proof_metadata(&altered),
        "proof parity does not cover reach metadata"
    );
    altered.junctions[0].bound = f64::from_bits(altered.junctions[0].bound.to_bits() + 1);
    assert!(
        !network.same_proof_metadata(&altered),
        "one bit of slack disables the interval comparison"
    );
}

/// P1-11: a stalled certification reuses the recorded rejection and records no
/// final-iterate gate phase. Every iterate is gated when it becomes current.
#[test]
fn stalled_terminal_certification_records_only_deferred_gate_phases() {
    let (design, projection, backend) = prepared();
    let probe = projection
        .batch(std::slice::from_ref(&design), Some(0.0))
        .unwrap()
        .pop()
        .unwrap();
    let mut deferred = Vec::new();
    for index in 0..2 {
        let mut candidate = design.clone();
        candidate.tiers.pop();
        let delta = f64::from(index) * 0.01;
        candidate.tiers[0].angle_deg += delta;
        projection.defer_line_trial(&mut deferred, candidate, 1.0);
    }
    assert_eq!(
        projection.certify_terminal_or_deferred(
            &design,
            &probe,
            Some(ProjectionMissReason::OriginalGateRejected),
            0.0,
            ProjectionMissReason::NoResidualProgress,
            &mut deferred,
        ),
        Err(ProjectionMissReason::NoResidualProgress)
    );
    let phases = backend.diagnostics().gate_phases;
    assert_eq!(phases["deferred_trial"].cpu_calls, 2);
    assert!(!phases.contains_key("final_iterate"));
}

/// DOC-10: the projection guide's deferred-trial contract matches the production cap,
/// worked example and diagnostic field names.
#[test]
fn projection_guide_maps_the_deferred_contract_to_counters() {
    const GUIDE: &str = include_str!("../../../../apps/pleochroma-trainer/PROJECTION.md");
    const NUMBER_WORDS: [&str; 9] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight",
    ];
    let cap = super::search::MAX_DEFERRED_CERTIFICATIONS;
    assert_eq!(cap, 4, "the guide's worked example assumes a cap of four");
    let word = NUMBER_WORDS[cap];
    assert!(
        GUIDE.contains(&format!(
            "visits up to {word} and stops at the first successful certificate"
        )),
        "the guide must name the deferred-certification cap"
    );
    for sentence in [
        "Five exact trials remain deferred",
        "The fifth is unexamined, so the uncertified count is one",
        "a_stalled_request_certifies_at_most_the_capped_number_of_deferred_trials",
    ] {
        assert!(
            GUIDE.contains(sentence),
            "missing guide statement: {sentence}"
        );
    }
    let json = serde_json::to_value(super::super::GeometryDiagnostics::default())
        .expect("diagnostics serialize");
    for name in [
        "line_trial_gates_deferred",
        "line_trial_gates_avoided",
        "gpu_prefilter_refusals",
        "cpu_gate_calls",
        "original_gate_refusals",
        "requested_limit_refusals",
        "deferred_trials_uncertified",
        "residual_screened_gates",
        "arrangement_refusals",
        "arrangement_witnessed",
        "arrangement_uncertain",
        "arrangement_capacity_bypasses",
        "arrangement_unproductive_bypasses",
    ] {
        assert!(json.get(name).is_some(), "diagnostics lack {name}");
        assert!(GUIDE.contains(name), "the guide does not map {name}");
    }
    assert_eq!(json["residual_screened_gates"], serde_json::json!(0));
    assert!(GUIDE.contains("deferred_trial"));
    assert!(GUIDE.contains("deferred_budget_exhausted"));
    assert!(!ProjectionMissReason::DeferredBudgetExhausted.cacheable());
}

#[test]
fn retarget_uses_immutable_cpu_reaches_scale_and_missing_reach_fallback() {
    let (design, mut projection, _) = prepared();
    let projection = Arc::get_mut(&mut projection).expect("one owner");
    projection.policy = PreservationPolicy::RETARGET;
    let mut candidate = design.clone();
    let moved = 2;
    candidate.tiers[moved].angle_deg += 1.0;
    let authoritative = projection.turn.clone().unwrap();
    assert_eq!(authoritative.travel(&design, &design), 0.0);
    let request = authoritative.travel(&design, &candidate);
    let expected = projection.effective_policy(&candidate, request);
    projection.network.reaches.fill(Some(1e6));
    projection.network.scale *= 2.0;
    let actual = projection.effective_policy(&candidate, request);
    assert_eq!(
        actual.max_junction_displacement.to_bits(),
        expected.max_junction_displacement.to_bits()
    );
    assert_eq!(
        actual.max_aspect_change.to_bits(),
        expected.max_aspect_change.to_bits()
    );

    let mut missing = authoritative.clone();
    missing.reaches[moved] = None;
    let mut explicit = missing.clone();
    explicit.reaches[moved] = Some(explicit.half_length);
    assert_eq!(
        missing.travel(&design, &candidate).to_bits(),
        explicit.travel(&design, &candidate).to_bits(),
    );

    let mut small_repair = design.clone();
    small_repair.tiers[moved].angle_deg += 0.5;
    let small = authoritative.travel(&design, &small_repair);
    for seed in [small, request, request, small] {
        let effective = projection.effective_policy(&candidate, seed);
        let allowance = seed.min(request);
        let expected = PreservationPolicy::RETARGET.for_turn(
            allowance / authoritative.width,
            allowance / authoritative.scale,
        );
        assert_eq!(
            effective.max_junction_displacement.to_bits(),
            expected.max_junction_displacement.to_bits()
        );
        let repaired = projection.effective_policy(&small_repair, seed);
        let expected = PreservationPolicy::RETARGET.for_turn(
            seed.min(small) / authoritative.width,
            seed.min(small) / authoritative.scale,
        );
        assert_eq!(
            repaired.max_junction_displacement.to_bits(),
            expected.max_junction_displacement.to_bits()
        );
    }
}
