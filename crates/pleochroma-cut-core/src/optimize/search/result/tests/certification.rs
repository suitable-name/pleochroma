//! What certifies one state at `Full`, and how a refusal, a cancellation and a
//! propagated error differ. The reopened carve is held by
//! `the_final_scoring_refuses_a_state_whose_carve_stops_closing`.

use super::{
    super::record::{Fault, arm_fault},
    stepped::{C4, Rig, loss, run, score_of, stepped, table_percent, turned},
    *,
};
use crate::{
    design::Design,
    manufacturability::{ManufacturabilityWarning, check_concave_tools},
    optimize::{
        candidate::LookGate,
        guard::ShapeGuard,
        look::{LookBaseline, LookGuard},
        objective::{evaluate_objective, to_gpu_planes},
        options::{PatternGoal, PatternTerm, ShapeTarget},
        pattern_term::pattern_penalty,
        scored_stone::ScoredStone,
    },
};
use pleochroma::{
    color::metrics::{PatternRequest, WorkerSpawnError},
    geometry::stone_metrics::{SolidStatus, build_solid_mesh_and_measure},
};

/// The state every case changes one thing of: the last crown step half a degree flatter.
fn measured_state() -> Design {
    turned(&stepped(), &[(C4, -0.5)])
}

fn scored(state: &Design, ctx: &SearchContext<'_>) -> Option<ScoredState> {
    score_state(state, ctx, &SearchHooks::default(), 0).expect("the workers start")
}

/// How many `Full` sweeps scoring `state` ran, and its result.
fn swept(state: &Design, ctx: &SearchContext<'_>) -> (usize, Option<ScoredState>) {
    let before = full_sweep_runs::count();
    let result = scored(state, ctx);
    (full_sweep_runs::count() - before, result)
}

/// The valid state is measured by one `Full` sweep and its score is the hand-worked yield
/// loss. Fails when a `Fast` measurement certifies it (no sweep, other components) or the yield
/// is not the carved volume's.
#[test]
fn a_valid_state_is_certified_by_one_full_sweep_and_scores_its_hand_worked_yield() {
    let mut rig = Rig::new();
    let state = measured_state();
    let (sweeps, result) = swept(&state, &rig.context());
    let result = result.expect("nothing refuses the state");
    assert_eq!(sweeps, 1);
    assert!((f64::from(result.yield_loss_pct) - loss(&state)).abs() < 1e-3);
    assert!((f64::from(result.score) - loss(&state)).abs() < 1e-3);

    rig.weights = ObjectiveWeights::default();
    let components = scored(&state, &rig.context()).expect("certified").after;
    let solved = state.solve().expect("pinned");
    let planes = to_gpu_planes(&state.planes_from_solved(&solved));
    let at = |fidelity| {
        evaluate_objective(&planes, &rig.material, fidelity).expect("a stone has planes")
    };
    assert_ne!(at(ObjectiveFidelity::Full), at(ObjectiveFidelity::Fast));
    assert_eq!(components, at(ObjectiveFidelity::Full));
}

/// A pattern term of a goal `state` is weak in (its penalty at weight 10 is above 0.1), at
/// `weight`, and what it costs the state.
fn weak_term(rig: &Rig, state: &Design, weight: f32) -> (PatternTerm, f32) {
    let solved = state.solve().expect("pinned");
    let planes = state.planes_from_solved(&solved);
    let stone = ScoredStone::of(state, &solved, &planes);
    let term = |goal, weight| PatternTerm {
        goal,
        weight,
        request: PatternRequest::screening(),
    };
    let worth = |term| {
        pattern_penalty(Some(term), stone.finished(), &rig.material, None).expect("not cancelled")
    };
    let goal = [
        PatternGoal::CenterObserver,
        PatternGoal::CenterEvenness,
        PatternGoal::CenterStatic,
        PatternGoal::FaceSparkle,
        PatternGoal::DarkPocket,
    ]
    .into_iter()
    .find(|&goal| worth(term(goal, 10.0)) > 0.1)
    .expect("the stone has a weakness");
    (term(goal, weight), worth(term(goal, weight)))
}

/// With no weight set, the final rating of a state of a run with a pattern term is that term
/// alone.
#[test]
fn a_final_rating_of_a_pattern_only_run_is_the_pattern_penalty() {
    let mut rig = Rig::new();
    rig.weights = ObjectiveWeights {
        windowing: 0.0,
        extinction: 0.0,
        tilt_brilliance: 0.0,
        ..ObjectiveWeights::default()
    };
    let state = measured_state();
    let (term, penalty) = weak_term(&rig, &state, 10.0);
    let ctx = SearchContext {
        pattern_term: Some(term),
        ..rig.context()
    };
    let result = scored(&state, &ctx).expect("certified");
    let equal = ObjectiveWeights::default().score_with_tone(
        &result.after,
        result.yield_loss_pct,
        0.0,
    );
    assert!(equal > 1.0, "premise: the equal-weight score counts, {equal}");
    assert!(
        (result.score - penalty).abs() < 1e-3,
        "{} against {penalty}",
        result.score
    );
}

/// The shape and pattern terms are added to the yield loss. Fails when either term is
/// left out of the `Full` score, or a score that is not finite certifies the state.
#[test]
fn the_shape_and_pattern_terms_add_to_the_score_and_an_infinite_score_is_refused() {
    let rig = Rig::new();
    let state = measured_state();
    let target = |weight| ShapeTarget {
        table_percent: Some(40.0),
        crown_to_pavilion: None,
        weight,
    };
    let ctx = SearchContext {
        shape_target: Some(target(1.0)),
        ..rig.context()
    };
    let penalty = 100.0 * (table_percent(&state) - 40.0).abs() / 40.0;
    let with_shape = scored(&state, &ctx).expect("certified").score;
    assert!(
        (f64::from(with_shape) - loss(&state) - penalty).abs() < 1e-2,
        "score {with_shape}, loss {}, penalty {penalty}",
        loss(&state)
    );

    let paid = [10.0, 20.0].map(|weight| {
        let (term, worth) = weak_term(&rig, &state, weight);
        let ctx = SearchContext {
            pattern_term: Some(term),
            ..rig.context()
        };
        let score = scored(&state, &ctx).expect("certified").score;
        let paid = f64::from(score) - loss(&state);
        assert!((paid - f64::from(worth)).abs() < 1e-3);
        paid
    });
    assert!(2.0_f64.mul_add(-paid[0], paid[1]).abs() < 3e-3, "{paid:?}");

    // An infinite weight is no target at all ([`ShapeTarget::is_active`]); the largest finite
    // one makes the penalty of a table more than 1 % off its target overflow to infinity.
    assert!(
        penalty > 1.0,
        "premise: the table is off its target, {penalty}"
    );
    let ctx = SearchContext {
        shape_target: Some(target(f32::MAX)),
        ..rig.context()
    };
    let (sweeps, result) = swept(&state, &ctx);
    assert_eq!(sweeps, 1, "the sweep ran and the score is what refuses");
    assert!(result.is_none());
}

/// A broken meet network, a lost girdle band and a changed look each refuse the state
/// before any sweep, and the same gate passes the control. Fails when a gate of
/// `certified_geometry` is skipped.
#[test]
fn preservation_shape_and_look_failures_refuse_before_the_sweep() {
    let rig = Rig::new();
    let state = measured_state();

    // The step next to the girdle carries the girdle's edge with it.
    let girdle_moved = turned(&rig.design, &[(1, 0.5)]);
    assert!(
        rig.preservation
            .validate(
                &girdle_moved,
                crate::meet_preservation::PreservationPolicy::OPTIMIZE
            )
            .is_err()
    );
    let (sweeps, result) = swept(&girdle_moved, &rig.context());
    assert!(result.is_none() && sweeps == 0);

    let solved = rig.design.solve().expect("pinned");
    let planes = rig.design.planes_from_solved(&solved);
    let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(&planes) else {
        panic!("the fixture closes");
    };
    let guard = |fraction| {
        ShapeGuard::measure(
            &rig.design,
            &solved,
            &planes,
            &mesh,
            metrics.as_ref(),
            fraction,
        )
    };
    let (strict, lenient) = (guard(2.0), guard(0.5));
    let ctx = SearchContext {
        guard: Some(&strict),
        ..rig.context()
    };
    let (sweeps, result) = swept(&state, &ctx);
    assert!(result.is_none() && sweeps == 0, "the girdle floor refuses");
    let ctx = SearchContext {
        guard: Some(&lenient),
        ..rig.context()
    };
    assert!(scored(&state, &ctx).is_some());

    let look = LookBaseline::measure_design(&rig.design).expect("the fixture measures");
    let exact = LookGuard {
        share_tolerance: 0.0,
        share_floor: 1e-12,
        keep_row_order: false,
        ..LookGuard::DEFAULT
    };
    let ctx = SearchContext {
        look_gate: Some(LookGate {
            guard: &exact,
            baseline: &look,
        }),
        ..rig.context()
    };
    let (sweeps, result) = swept(&state, &ctx);
    assert!(result.is_none() && sweeps == 0, "the shares moved");
    assert!(
        scored(&rig.design, &ctx).is_some(),
        "the start keeps its look"
    );
}

/// The concave fixture with its tools enlarged or pushed in until the tool checks warn.
fn tool_warning_design() -> Design {
    for diameter in [0.25, 2.0, 10.0] {
        for depth in [0.03, 0.5, 2.0, 10.0] {
            let mut design = Design::concave_fixture();
            for tool in &mut design.concave_tiers {
                tool.diameter_ratio = diameter;
                tool.displacement[2] = depth;
            }
            let Ok(solved) = design.solve() else {
                continue;
            };
            let warnings =
                check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
            let incomplete = warnings
                .iter()
                .any(|w| matches!(w, ManufacturabilityWarning::GeometryIncomplete { .. }));
            if !warnings.is_empty() && !incomplete {
                return design;
            }
        }
    }
    panic!("no grid point makes the fixture's tools warn");
}

/// A concave tool warning the start did not have refuses the state. Fails when the final
/// gate drops the concave checks; the control with the state's own counts passes.
#[test]
fn a_new_concave_tool_warning_refuses_the_state() {
    let design = tool_warning_design();
    let scene = Scene::of(design.clone());
    assert!(
        scored(&design, &scene.context()).is_some(),
        "its own counts pass"
    );
    let none = BaselineWarningCounts::default();
    let ctx = SearchContext {
        baseline_warnings: &none,
        ..scene.context()
    };
    let (sweeps, result) = swept(&design, &ctx);
    assert!(result.is_none() && sweeps == 0);
}

/// A cancellation inside a `Full` measurement drops the partial work and publishes
/// no candidate, also not one that had passed before. Fails when the cancel is read as a refusal,
/// a score survives it or a partial list is returned.
#[test]
fn a_cancel_inside_the_full_measurement_publishes_nothing_of_that_state() {
    let rig = Rig::new();
    let current = measured_state();
    let rivals = [Rival {
        design: turned(&rig.design, &[(C4, -0.4)]),
        start: 1,
        screen_score: f32::NEG_INFINITY,
    }];
    let baseline = rig.baseline(score_of(&rig.design));
    let cancel = AtomicBool::new(false);
    let term = PatternTerm {
        goal: PatternGoal::CenterObserver,
        weight: 1e-3,
        request: PatternRequest::screening(),
    };
    let ctx = SearchContext {
        cancel: Some(&cancel),
        pattern_term: Some(term),
        ..rig.context()
    };
    // The scored measurement that is hit, the fault, the sweeps and the candidates left.
    let cases = [
        (0, Fault::CancelBeforeSweep, 0, 0),
        (0, Fault::CancelAfterSweep, 1, 0),
        // The end point had passed: a cancel during the rival's rating publishes it neither.
        (1, Fault::CancelAfterSweep, 2, 0),
    ];
    for (scoring, fault, sweeps, kept) in cases {
        cancel.store(false, Ordering::Relaxed);
        arm_fault(scoring, fault);
        let before = full_sweep_runs::count();
        // The pattern term costs under 1e-3 points, far less than the state gains.
        let (result, evidence) = run(
            &ctx,
            &rig.baseline(baseline.before_score + 1e-3),
            &rig.design,
            &current,
            &rivals,
            2,
            &quiet_summary(),
        )
        .expect("the workers start");
        assert_eq!(full_sweep_runs::count() - before, sweeps, "{fault:?}");
        assert!(result.outcome.cancelled, "{fault:?} at {scoring}");
        assert_eq!(result.candidates.len(), kept, "{fault:?} at {scoring}");
        assert_eq!(evidence.len(), kept);
    }
}

/// A sweep that cannot start its workers is an error of the run, not a refusal or a
/// cancellation, and no part of the result is published. Fails when `score_state` swallows it.
#[test]
fn a_worker_start_failure_propagates_and_publishes_nothing() {
    let rig = Rig::new();
    let current = measured_state();
    let rivals = [Rival {
        design: turned(&rig.design, &[(C4, -0.4)]),
        start: 1,
        screen_score: f32::NEG_INFINITY,
    }];
    let baseline = rig.baseline(score_of(&rig.design));
    let ctx = rig.context();
    let expected = WorkerSpawnError {
        kind: std::io::ErrorKind::WouldBlock,
        message: "injected pose worker startup failure".to_owned(),
    };
    for scoring in [0, 1] {
        arm_fault(scoring, Fault::Spawn);
        let result = run(
            &ctx,
            &baseline,
            &rig.design,
            &current,
            &rivals,
            2,
            &quiet_summary(),
        );
        assert_eq!(result.err(), Some(expected.clone()), "scoring {scoring}");
    }
    let (result, _) = run(
        &ctx,
        &baseline,
        &rig.design,
        &current,
        &rivals,
        2,
        &quiet_summary(),
    )
    .expect("without a fault the run succeeds");
    assert_eq!(result.candidates.len(), 2);
}
