//! CPU-only controls for the same fallback reached after native preparation declines a network.

use super::*;
use crate::gpu_geometry::{GpuGeometry, ProjectionFallbackDiagnostics, same_design_state};
use pleochroma_cut_core::native::{DesignExtras, design_to_string};

const STEP: f64 = 0.1;
const TIER: usize = 2;

fn fixture() -> (Design, MoveSpace, Arc<GpuGeometry>) {
    let design = Design::concave_fixture();
    let mut space = MoveSpace::measure(&design, true).expect("fixture has movable tiers");
    let backend = GpuGeometry::cpu_test_service();
    space.set_gpu_geometry(backend.clone());
    assert!(
        space.gpu_projection.is_none(),
        "must be an unsupported prepared network"
    );
    let diagnostics = backend.diagnostics();
    assert_eq!(diagnostics.unsupported_networks, 1);
    assert_eq!(diagnostics.prepared_networks, 0);
    (design, space, backend)
}

fn proposal(space: &MoveSpace, design: &Design) -> Design {
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[TIER] = 0.05;
    let action = ContinuousTierAction::new(deltas);
    propose(space, design, &action, STEP, MoveContract::Current).expect("nonzero valid action")
}

fn counts(backend: &GpuGeometry) -> ProjectionFallbackDiagnostics {
    backend.diagnostics().cpu_fallback_by_reason["unsupported_network"].clone()
}

fn run(
    space: &MoveSpace,
    parent: &Design,
    candidate: &Design,
) -> Result<Design, ProjectionRefusal> {
    project(space, parent, candidate, STEP, MoveContract::Current)
}

fn exact_pair(
    space: &MoveSpace,
    reference: &MoveSpace,
    with_cache: Result<Design, ProjectionRefusal>,
    uncached: Result<Design, ProjectionRefusal>,
) {
    match (with_cache, uncached) {
        (Ok(cached), Ok(control)) => {
            assert!(same_design_state(&cached, &control));
            assert_eq!(
                space
                    .certify(&cached)
                    .expect("independent terminal certificate"),
                reference
                    .certify(&control)
                    .expect("uncached terminal certificate"),
            );
        }
        (Err(cached), Err(control)) => assert_eq!(cached.to_string(), control.to_string()),
        (cached, control) => panic!("cached route {cached:?} differs from control {control:?}"),
    }
}

#[test]
fn unsupported_cpu_projection_reuses_one_certified_evaluation_and_invalidates() {
    let (design, mut space, backend) = fixture();
    let reference = MoveSpace::measure(&design, true).unwrap();
    let candidate = proposal(&space, &design);
    let first = run(&space, &design, &candidate).expect("first CPU evaluation");
    assert_ne!(first, design, "projection must demonstrate useful motion");
    let first_counts = counts(&backend);
    assert_eq!(first_counts.calls, 1);
    assert_eq!(first_counts.cache_misses, 1);
    assert_eq!(first_counts.cache_eligible_results, 1);
    assert_eq!(first_counts.cached_successes, 0);
    let hit = run(&space, &design, &candidate).expect("exact repeated projection");
    assert!(same_design_state(&first, &hit));
    let reused = counts(&backend);
    assert_eq!(reused.calls, 1);
    assert_eq!(reused.cache_lookups, 2);
    assert_eq!(reused.cached_successes, 1);
    assert_eq!(
        backend.diagnostics().gate_phases["fallback_cache_certification"].cpu_calls,
        1
    );
    exact_pair(
        &space,
        &reference,
        Ok(hit),
        run(&reference, &design, &candidate),
    );
    assert_eq!(
        backend.diagnostics().gate_phases["explicit_certification"].cpu_calls,
        1
    );

    space.set_gpu_geometry(backend.clone());
    let rerun =
        run(&space, &design, &candidate).expect("reattached service requires a fresh solve");
    assert!(same_design_state(&first, &rerun));
    let invalidated = counts(&backend);
    assert_eq!(invalidated.cache_invalidations, 1);
    assert_eq!(invalidated.cache_lookups, 3);
    assert_eq!(invalidated.calls, 2);
    assert_eq!(invalidated.cache_misses, 2);
    assert_eq!(invalidated.cached_successes, 1);
    assert_eq!(invalidated.cache_eligible_results, 2);
    exact_pair(
        &space,
        &reference,
        Ok(rerun),
        run(&reference, &design, &candidate),
    );
}

fn angle_box(space: &MoveSpace, parent: &Design) -> BTreeMap<usize, (f64, f64)> {
    space
        .free
        .iter()
        .map(|&i| {
            let angle = parent.tiers[i].angle_deg;
            (i, (angle - STEP, angle + STEP))
        })
        .collect()
}

#[test]
fn unsupported_cpu_projection_misses_on_each_exact_request_input() {
    let (design, space, backend) = fixture();
    let reference = MoveSpace::measure(&design, true).unwrap();
    let candidate = proposal(&space, &design);
    let bounds = angle_box(&space, &design);
    let check = |proposal, angle_bounds, max_step_deg, contract| {
        let request = ProjectionRequest {
            parent: &design,
            angle_bounds,
            max_step_deg,
            contract,
        };
        let before = backend.diagnostics().cpu_projection_fallbacks;
        exact_pair(
            &space,
            &reference,
            cpu_projection::project_cpu(&space, proposal, &request),
            cpu_projection::project_cpu(&reference, proposal, &request),
        );
        assert_eq!(backend.diagnostics().cpu_projection_fallbacks, before + 1);
    };

    check(&candidate, bounds.clone(), STEP, MoveContract::Current);

    let mut changed_angle = candidate.clone();
    changed_angle.tiers[TIER].angle_deg = changed_angle.tiers[TIER].angle_deg.next_up();
    check(&changed_angle, bounds.clone(), STEP, MoveContract::Current);

    let mut changed_constraint = candidate.clone();
    let MeetConstraint::ScaleReference(mast) = &mut changed_constraint.tiers[TIER].constraint
    else {
        panic!("fixture has a pinned mast");
    };
    *mast = mast.next_up();
    check(
        &changed_constraint,
        bounds.clone(),
        STEP,
        MoveContract::Current,
    );

    let mut changed_order = candidate.clone();
    let indices = &mut changed_order
        .tiers
        .iter_mut()
        .find(|tier| tier.indices.len() >= 2 && tier.indices[0] != tier.indices[1])
        .expect("fixture has ordered orbit placements")
        .indices;
    indices.swap(0, 1);
    check(&changed_order, bounds.clone(), STEP, MoveContract::Current);

    let mut changed_bounds = bounds.clone();
    let limit = &mut changed_bounds.get_mut(&TIER).unwrap().1;
    *limit = limit.next_up();
    check(&candidate, changed_bounds, STEP, MoveContract::Current);

    check(
        &candidate,
        bounds.clone(),
        STEP.next_up(),
        MoveContract::Current,
    );
    check(&candidate, bounds, STEP, MoveContract::Historical);
    let observed = counts(&backend);
    assert_eq!(observed.cache_misses, 7);
    assert_eq!(observed.cache_lookups, 7);
    assert_eq!(observed.cached_successes, 0);
}

#[test]
fn unsupported_cpu_projection_filters_a_warm_result_against_the_current_parent() {
    let (design, space, backend) = fixture();
    let reference = MoveSpace::measure(&design, true).unwrap();
    let candidate = proposal(&space, &design);
    let mut request = ProjectionRequest {
        parent: &design,
        angle_bounds: angle_box(&space, &design),
        max_step_deg: STEP,
        contract: MoveContract::Current,
    };
    cpu_projection::project_cpu(&space, &candidate, &request).expect("warm exact request");

    // Hold the repair box fixed to isolate the parent-dependent validity check.
    let mut different_parent = design.clone();
    different_parent.tiers[TIER].angle_deg += 1.0;
    request.parent = &different_parent;
    for _ in 0..2 {
        let with_cache = cpu_projection::project_cpu(&space, &candidate, &request);
        assert!(matches!(with_cache, Err(ProjectionRefusal::ExceedsStep)));
        exact_pair(
            &space,
            &reference,
            with_cache,
            cpu_projection::project_cpu(&reference, &candidate, &request),
        );
    }
    let postchecked = counts(&backend);
    assert_eq!(postchecked.calls, 3);
    assert_eq!(postchecked.cache_misses, 3);
    assert_eq!(postchecked.cached_successes, 0);
    assert_eq!(postchecked.cache_eligible_results, 1);
    assert_eq!(postchecked.cache_bypasses_by_reason["request_limits"], 2);

    request.parent = &design;
    cpu_projection::project_cpu(&space, &candidate, &request)
        .expect("original request still valid");
    assert_eq!(counts(&backend).cached_successes, 1);
    backend.latch_test_failure("test geometry service failure".into());
    let failure = cpu_projection::project_cpu(&space, &candidate, &request);
    assert!(
        matches!(failure, Err(ProjectionRefusal::GpuFailure(ref reason)) if reason == "test geometry service failure")
    );
    let unhealthy = counts(&backend);
    assert_eq!(unhealthy.calls, postchecked.calls);
    assert_eq!(unhealthy.cached_successes, 1);
    assert_eq!(unhealthy.cache_lookups, postchecked.cache_lookups + 1);
    assert_eq!(unhealthy.cache_bypasses_by_reason["service_failure"], 1);
}

#[test]
fn unsupported_cpu_projection_cannot_cross_episode_baseline_scope_or_policy() {
    let (design, space, backend) = fixture();
    let candidate = proposal(&space, &design);
    let request = ProjectionRequest {
        parent: &design,
        angle_bounds: angle_box(&space, &design),
        max_step_deg: STEP,
        contract: MoveContract::Current,
    };
    let projected =
        cpu_projection::project_cpu(&space, &candidate, &request).expect("warm original episode");
    let scope = BTreeSet::from([TIER]);
    let policy = PreservationPolicy {
        max_aspect_change: PreservationPolicy::OPTIMIZE.max_aspect_change.next_up(),
        ..PreservationPolicy::OPTIMIZE
    };
    let configured_bounds = BTreeMap::from([(TIER, request.angle_bounds[&TIER])]);
    let empty = BTreeMap::new();
    let variants = [
        (&design, None, PreservationPolicy::OPTIMIZE, &empty),
        (&projected, None, PreservationPolicy::OPTIMIZE, &empty),
        (&design, Some(&scope), PreservationPolicy::OPTIMIZE, &empty),
        (&design, None, policy, &empty),
        (
            &design,
            None,
            PreservationPolicy::OPTIMIZE,
            &configured_bounds,
        ),
    ];
    for (original, only_tiers, policy, bounds) in variants {
        let reference = MoveSpace::measure_with(original, true, only_tiers, policy, bounds, 1.0)
            .expect("valid independent episode");
        let mut next = reference.clone();
        next.set_gpu_geometry(backend.clone());
        assert!(
            next.gpu_projection.is_none(),
            "test must stay on the original CPU route"
        );
        let before = counts(&backend);
        exact_pair(
            &next,
            &reference,
            cpu_projection::project_cpu(&next, &candidate, &request),
            cpu_projection::project_cpu(&reference, &candidate, &request),
        );
        let after = counts(&backend);
        assert_eq!(after.calls, before.calls + 1);
        assert_eq!(after.cache_misses, before.cache_misses + 1);
        assert_eq!(after.cached_successes, before.cached_successes);
    }
}

#[test]
fn unsupported_cpu_projection_does_not_cache_original_refusals() {
    let (design, space, backend) = fixture();
    let reference = MoveSpace::measure(&design, true).unwrap();
    let mut broken = design.clone();
    broken.tiers.pop();
    for _ in 0..2 {
        let refused = run(&space, &design, &broken);
        assert!(matches!(refused, Err(ProjectionRefusal::Gate(_))));
        exact_pair(
            &space,
            &reference,
            refused,
            run(&reference, &design, &broken),
        );
    }
    let rejected = counts(&backend);
    assert_eq!(rejected.calls, 2);
    assert_eq!(rejected.refused, 2);
    assert_eq!(rejected.cached_refusals, 0);
    assert_eq!(rejected.cache_eligible_results, 0);
    assert_eq!(rejected.cache_bypasses_by_reason["uncertified_refusal"], 2);
}

#[test]
fn unsupported_cpu_projection_cancellation_bypasses_a_warm_entry() {
    let (design, space, backend) = fixture();
    let candidate = proposal(&space, &design);
    run(&space, &design, &candidate).expect("certified evaluation");
    run(&space, &design, &candidate).expect("warm cache hit");
    let warm = counts(&backend);

    backend.cancel_cpu_test_service();
    assert!(matches!(
        run(&space, &design, &candidate),
        Err(ProjectionRefusal::GpuFailure(reason)) if reason == crate::gpu_solid::ENUMERATION_CANCELLED
    ));
    let cancelled = counts(&backend);
    assert_eq!(cancelled.calls, warm.calls);
    assert_eq!(cancelled.cache_lookups, warm.cache_lookups);
    assert_eq!(cancelled.cached_successes, warm.cached_successes);
    assert_eq!(
        cancelled.cache_eligible_results,
        warm.cache_eligible_results
    );
    assert_eq!(cancelled.cache_bypasses_by_reason["cancelled"], 1);
    assert!(
        !cancelled
            .cache_bypasses_by_reason
            .contains_key("service_failure")
    );
}

#[derive(Clone, Copy, Debug)]
enum TimingMode {
    ColdMiss,
    WarmHit,
    Uncached,
}

#[test]
#[ignore = "opt-in CPU throughput measurement"]
fn unsupported_cpu_projection_paired_throughput() {
    use std::time::{Duration, Instant};

    const REPETITIONS: usize = 7;
    const OPERATIONS: u64 = 32;

    let (design, mut space, backend) = fixture();
    let reference = MoveSpace::measure(&design, true).unwrap();
    let candidate = proposal(&space, &design);
    let expected = run(&reference, &design, &candidate).expect("uncached control");
    exact_pair(
        &space,
        &reference,
        run(&space, &design, &candidate),
        Ok(expected.clone()),
    );
    let modes = [
        TimingMode::ColdMiss,
        TimingMode::WarmHit,
        TimingMode::Uncached,
    ];
    let mut rates = [const { Vec::new() }; 3];
    for repetition in 0..REPETITIONS {
        // Rotate ordering to reduce bias from CPU warmup or drift. A warm-hit
        // seed and service reattachment both run outside the timed interval.
        for offset in 0..modes.len() {
            let index = (repetition + offset) % modes.len();
            let mode = modes[index];
            if matches!(mode, TimingMode::WarmHit) {
                run(&space, &design, &candidate).expect("seed warm sample");
            }
            let before = counts(&backend);
            let mut elapsed = Duration::ZERO;
            for _ in 0..OPERATIONS {
                if matches!(mode, TimingMode::ColdMiss) {
                    space.set_gpu_geometry(backend.clone());
                }
                let active = if matches!(mode, TimingMode::Uncached) {
                    &reference
                } else {
                    &space
                };
                let started = Instant::now();
                let result = run(active, &design, &candidate);
                elapsed += started.elapsed();
                assert!(same_design_state(
                    &result.expect("projected fixture"),
                    &expected
                ));
            }
            let after = counts(&backend);
            let calls = after.calls - before.calls;
            let hits = after.cached_successes - before.cached_successes;
            let misses = after.cache_misses - before.cache_misses;
            let eligible = after.cache_eligible_results - before.cache_eligible_results;
            let resets = after.cache_invalidations - before.cache_invalidations;
            let expected_counts = match mode {
                TimingMode::ColdMiss => (OPERATIONS, 0, OPERATIONS, OPERATIONS, OPERATIONS),
                TimingMode::WarmHit => (0, OPERATIONS, 0, 0, 0),
                TimingMode::Uncached => (0, 0, 0, 0, 0),
            };
            assert_eq!((calls, hits, misses, eligible, resets), expected_counts);
            let rate = OPERATIONS as f64 / elapsed.as_secs_f64();
            rates[index].push(rate);
            eprintln!(
                "{mode:?} sample {}: {rate:.2} operations/s, operations={OPERATIONS}, tracked_calls={calls}, hits={hits}, misses={misses}, eligible={eligible}, resets={resets}",
                repetition + 1,
            );
        }
    }
    for (mode, mut samples) in modes.into_iter().zip(rates) {
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "{mode:?}, {REPETITIONS} samples of {OPERATIONS} operations: {:.2} median operations/s (min {:.2}, max {:.2})",
            samples[REPETITIONS / 2],
            samples[0],
            samples[REPETITIONS - 1],
        );
    }
}

#[test]
fn unsupported_cpu_projection_counts_evictions_before_recomputing() {
    let (design, space, backend) = fixture();
    let candidate = proposal(&space, &design);
    let mut request = ProjectionRequest {
        parent: &design,
        angle_bounds: angle_box(&space, &design),
        max_step_deg: STEP,
        contract: MoveContract::Current,
    };
    let capacity = crate::gpu_geometry::REQUEST_CACHE_CAPACITY;
    for _ in 0..=capacity {
        cpu_projection::project_cpu(&space, &candidate, &request).expect("eligible CPU evaluation");
        request.max_step_deg = request.max_step_deg.next_up();
    }
    assert_eq!(counts(&backend).cache_evictions, 1);
    assert_eq!(counts(&backend).cached_successes, 0);
    request.max_step_deg = STEP;
    cpu_projection::project_cpu(&space, &candidate, &request).expect("evicted request recomputes");
    let after = counts(&backend);
    assert_eq!(after.calls, capacity as u64 + 2);
    assert_eq!(after.cache_misses, after.calls);
    assert_eq!(after.cache_eligible_results, after.calls);
    assert_eq!(after.cache_evictions, 2);
}

/// DOC-06: an unencodable proposal key bypasses the fallback cache and returns the certified result.
#[test]
fn unsupported_cpu_projection_unencodable_key_bypasses_cache() {
    let (design, space, backend) = fixture();
    let reference = MoveSpace::measure(&design, true).unwrap();
    let mut candidate = proposal(&space, &design);
    candidate.material.refractive_index_override = Some(0.5);
    assert!(design_to_string(&candidate, None, &DesignExtras::default()).is_err());
    let request = ProjectionRequest {
        parent: &design,
        angle_bounds: angle_box(&space, &design),
        max_step_deg: STEP,
        contract: MoveContract::Current,
    };
    let first = cpu_projection::project_cpu(&space, &candidate, &request)
        .expect("an unencodable proposal still projects on the CPU path");
    let second = cpu_projection::project_cpu(&space, &candidate, &request)
        .expect("the second request repeats the CPU evaluation");
    assert!(same_design_state(&first, &second));
    let control = cpu_projection::project_cpu(&reference, &candidate, &request)
        .expect("uncached control projection");
    assert!(same_design_state(&first, &control));
    assert_eq!(
        space.certify(&first).expect("independent certificate"),
        reference.certify(&control).expect("uncached certificate"),
    );
    let observed = counts(&backend);
    assert_eq!(observed.calls, 2);
    assert_eq!(observed.refused, 0);
    assert_eq!(observed.cache_lookups, 0);
    assert_eq!(observed.cache_misses, 0);
    assert_eq!(observed.cache_eligible_results, 0);
    assert_eq!(observed.cached_successes, 0);
    assert_eq!(observed.cache_bypasses_by_reason.len(), 1);
    assert_eq!(observed.cache_bypasses_by_reason["unencodable_proposal"], 2);
}

/// DOC-06: a CPU result the original gate cannot certify bypasses the cache and admits nothing.
#[test]
fn unsupported_cpu_projection_uncertified_result_bypasses_cache() {
    let (design, space, backend) = fixture();
    let candidate = proposal(&space, &design);
    let request = ProjectionRequest {
        parent: &design,
        angle_bounds: angle_box(&space, &design),
        max_step_deg: STEP,
        contract: MoveContract::Current,
    };
    for attempt in 1..=2 {
        let refused =
            cpu_projection::project_cpu_returning_uncertified_result(&space, &candidate, &request);
        assert!(matches!(refused, Err(ProjectionRefusal::Gate(_))));
        let observed = counts(&backend);
        assert_eq!(observed.calls, attempt);
        assert_eq!(observed.cache_lookups, attempt);
        assert_eq!(observed.cache_misses, attempt);
        assert_eq!(observed.cache_eligible_results, 0);
        assert_eq!(observed.cached_successes, 0);
        assert_eq!(
            observed.cache_bypasses_by_reason["uncertified_result"],
            attempt
        );
        let gates = backend.diagnostics().gate_phases;
        assert_eq!(gates["fallback_cache_certification"].cpu_calls, attempt);
        assert_eq!(gates["fallback_cache_certification"].refused, attempt);
    }
    let certified = cpu_projection::project_cpu(&space, &candidate, &request)
        .expect("the certified CPU result is still available");
    assert!(space.certify(&certified).is_ok());
    let hit = cpu_projection::project_cpu(&space, &candidate, &request)
        .expect("the admitted certified result is reused");
    assert!(same_design_state(&certified, &hit));
    let observed = counts(&backend);
    assert_eq!(observed.calls, 3);
    assert_eq!(observed.cache_eligible_results, 1);
    assert_eq!(observed.cached_successes, 1);
    assert_eq!(observed.cache_bypasses_by_reason["uncertified_result"], 2);
}

/// DOC-06: `PROJECTION.md` pins the fallback cache capacity, bypass labels and diagnostic names.
#[test]
fn projection_guide_matches_the_fallback_cache_contract() {
    const GUIDE: &str = include_str!("../../../../apps/pleochroma-trainer/PROJECTION.md");
    let guide = GUIDE.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(crate::gpu_geometry::REQUEST_CACHE_CAPACITY, 16);
    let capacity = guide
        .split_once("The CPU fallback cache owns at most ")
        .expect("guide states the fallback cache capacity")
        .1
        .split_once(" independently certified successes per move space")
        .expect("guide capacity terminator")
        .0;
    assert_eq!(
        capacity
            .parse::<usize>()
            .expect("documented cache capacity"),
        crate::gpu_geometry::REQUEST_CACHE_CAPACITY,
    );
    for label in [
        "`unencodable_proposal`",
        "`uncertified_refusal`",
        "`uncertified_result`",
        "`request_limits`",
    ] {
        assert!(
            guide.contains(label),
            "PROJECTION.md does not document {label}"
        );
    }
    assert!(guide.contains(
        "Bypass with `uncertified_refusal` or `uncertified_result`. A CPU search's last error proves no stable negative"
    ));
    assert!(
        guide.contains("Accounting records `unencodable_proposal` when the key cannot be encoded")
    );
    assert!(guide.contains("Refuse that use and account for `request_limits`"));

    let (design, space, backend) = fixture();
    let candidate = proposal(&space, &design);
    let request = ProjectionRequest {
        parent: &design,
        angle_bounds: angle_box(&space, &design),
        max_step_deg: STEP,
        contract: MoveContract::Current,
    };
    cpu_projection::project_cpu(&space, &candidate, &request).expect("certified CPU fallback");
    let diagnostics =
        serde_json::to_value(backend.diagnostics()).expect("geometry diagnostics json");
    let fallback = &diagnostics["cpu_fallback_by_reason"]["unsupported_network"];
    for field in [
        "calls",
        "cache_lookups",
        "cache_misses",
        "cache_eligible_results",
        "cached_successes",
        "cache_evictions",
        "cache_invalidations",
        "cache_bypasses_by_reason",
        "cached_refusals",
    ] {
        assert!(
            fallback.get(field).is_some(),
            "missing diagnostic field {field}"
        );
    }
    assert_eq!(fallback["cache_eligible_results"], 1);
    assert_eq!(fallback["cached_refusals"], 0);
    assert!(diagnostics["gate_phases"]["fallback_cache_certification"].is_object());
    for phrase in [
        "Inspect `cpu_fallback_by_reason.unsupported_network` for real `calls`, successful/refused CPU completions, `cache_lookups`, `cache_misses`, `cache_eligible_results`, `cached_successes`, evictions, invalidations and bypass reasons.",
        "`cached_refusals` stays zero for CPU fallback.",
        "`fallback_cache_certification` records the independent original-gate phase for a CPU fallback success before it can be reused.",
    ] {
        assert!(
            guide.contains(phrase),
            "PROJECTION.md is missing the diagnostic contract: {phrase}"
        );
    }
}
