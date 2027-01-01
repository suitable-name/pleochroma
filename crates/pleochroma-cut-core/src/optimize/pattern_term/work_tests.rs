//! What a pattern term traces, what it charges and where a cancel stops it.

use super::*;
use crate::{
    design::Design,
    explore::sense::{
        FIRED_SEVERITY_FLOOR, S1_CENTER_OBSERVER_MIN_PCT, S1_FACE_RATIO_MIN, S1_SEVERITY_SCALE_PCT,
        S3_CENTER_MIN_PCT, S3_FACE_MIN_PCT, S3_SEVERITY_SCALE_PCT, S9_EDGE_BAND_MAX_PCT,
        S9_FLIP_BAND_MAX_PCT,
    },
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability},
    optimize::{
        CANONICAL_LIGHTING_PRESET, ObjectiveFidelity, OptimizeConfig, OptimizeOptions,
        OptimizeResult, ScoringSetup, SearchHooks,
        candidate::{
            BaselineWarningCounts, CandidateOutcome, Certified, ScoredStone, Scoring,
            evaluate_candidate_controlled, preform_volume,
        },
        materialize_candidate, optimize_design_with, score_finished_design,
        tests::fixtures::{brilliant, yield_only_weights},
    },
};
use pleochroma::{
    color::metrics::{PatternRequest, PatternStack, RegionFigures},
    geometry::{StoneGeometry, meet_solver::MeetConstraint},
};
use std::{borrow::Cow, cell::RefCell};

fn term(goal: PatternGoal, weight: f32) -> PatternTerm {
    PatternTerm {
        goal,
        weight,
        request: PatternRequest::screening(),
    }
}

/// The quartz brilliant windows at a small tilt: its pavilion is close to the critical angle.
fn quartz() -> GemMaterial {
    GemMaterial::by_name("Quartz").expect("Quartz resolves")
}

fn scored(design: &Design) -> ScoredStone {
    let solved = design.solve().expect("the design solves");
    let planes = design.planes_from_solved(&solved);
    ScoredStone::of(design, &solved, &planes)
}

/// The traces one call announced, and its penalty. `raise` sets the flag as that trace starts.
fn observe(
    pattern_term: Option<PatternTerm>,
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    raise: Option<PatternWork>,
) -> (Option<f32>, Vec<PatternWork>) {
    let flag = AtomicBool::new(false);
    let announced = RefCell::new(Vec::new());
    let penalty = observed_penalty(pattern_term, stone, material, Some(&flag), &|work| {
        announced.borrow_mut().push(work);
        if raise == Some(work) {
            flag.store(true, Ordering::Relaxed);
        }
    });
    (penalty, announced.into_inner())
}

/// The severity of a fired detector.
fn fired(excess: f32) -> f32 {
    excess.clamp(0.0, 1.0).max(FIRED_SEVERITY_FLOOR)
}

fn has_cells(region: &RegionFigures) -> bool {
    region.lit_pct + region.observer_pct + region.dark_pct > 0.0
}

/// The severity of an ordinary goal, from the detector rules written out again here.
fn severity_by_hand(goal: PatternGoal, stack: &PatternStack) -> f32 {
    let figures = pattern_figures(stack);
    let (center, face) = (&figures.center, &figures.face);
    match goal {
        PatternGoal::CenterObserver => {
            let (share, ratio) = (center.observer_pct, S1_FACE_RATIO_MIN * face.observer_pct);
            if !has_cells(center) || share < S1_CENTER_OBSERVER_MIN_PCT || share < ratio {
                return 0.0;
            }
            fired((share - S1_CENTER_OBSERVER_MIN_PCT).min(share - ratio) / S1_SEVERITY_SCALE_PCT)
        }
        PatternGoal::CenterStatic => [(center, S3_CENTER_MIN_PCT), (face, S3_FACE_MIN_PCT)]
            .into_iter()
            .filter(|(region, limit)| has_cells(region) && region.static_pct >= *limit)
            .map(|(region, limit)| (region.static_pct - limit) / S3_SEVERITY_SCALE_PCT)
            .reduce(f32::max)
            .map_or(0.0, fired),
        PatternGoal::FaceSparkle => {
            if !has_cells(face)
                || face.edge_pct >= S9_EDGE_BAND_MAX_PCT
                || face.flip_pct >= S9_FLIP_BAND_MAX_PCT
            {
                return 0.0;
            }
            let from_edge = (S9_EDGE_BAND_MAX_PCT - face.edge_pct) / S9_EDGE_BAND_MAX_PCT;
            let from_flip = (S9_FLIP_BAND_MAX_PCT - face.flip_pct) / S9_FLIP_BAND_MAX_PCT;
            fired(from_edge.min(from_flip))
        }
        _ => panic!("{goal:?} has no hand calculation here"),
    }
}

/// The `SmallTiltWindow` severity of `stone`, from a window traced here.
fn window_severity_by_hand(stone: FinishedStone<'_>, material: &GemMaterial) -> f32 {
    let window =
        evaluate_tilt_window_finished_threaded(stone, material, None, 20, &AtomicBool::new(false))
            .expect("nothing cancels");
    let [at_five, at_ten, at_fifteen, _] =
        small_tilt_windowing(&window).expect("every pose measured");
    let worst = at_five.max(at_ten).max(at_fifteen);
    if worst < 16.0 {
        return 0.0;
    }
    ((worst - 16.0) / 15.0).clamp(0.0, 1.0).max(0.05)
}

/// `SmallTiltWindow` charges the weight times the severity read from the
/// window, and traces the stack and then the window. It fails when the window trace is left
/// out (the penalty is then not this figure).
#[test]
fn the_small_tilt_goal_charges_the_severity_of_its_window() {
    let held = scored(&brilliant());
    let material = quartz();
    let expected = 10.0 * window_severity_by_hand(held.finished(), &material);
    assert!(expected > 0.0, "the fixture windows at a small tilt");
    let (penalty, announced) = observe(
        Some(term(PatternGoal::SmallTiltWindow, 10.0)),
        held.finished(),
        &material,
        None,
    );
    assert_eq!(announced, [PatternWork::Stack, PatternWork::TiltWindow]);
    let penalty = penalty.expect("nothing cancels");
    assert!((penalty - expected).abs() < 1e-4, "{penalty} vs {expected}");
}

/// An ordinary goal charges the severity its stack shows and traces no
/// window; an absent or inactive term traces nothing. It fails when another goal's figure is
/// read or a term without weight does work.
#[test]
fn an_ordinary_goal_traces_the_stack_alone_and_no_term_traces_nothing() {
    let held = scored(&brilliant());
    let goals = [
        PatternGoal::CenterObserver,
        PatternGoal::CenterStatic,
        PatternGoal::FaceSparkle,
    ];
    let mut cases = 0;
    let mut firing = 0;
    for material in [quartz(), GemMaterial::diamond()] {
        let stack = evaluate_pattern_stack_finished(
            held.finished(),
            &material,
            &PatternRequest::screening(),
            None,
            &|| false,
        )
        .expect("nothing cancels");
        for goal in goals {
            let expected = 10.0 * severity_by_hand(goal, &stack);
            let (penalty, announced) =
                observe(Some(term(goal, 10.0)), held.finished(), &material, None);
            assert_eq!(announced, [PatternWork::Stack], "{goal:?}");
            let penalty = penalty.expect("nothing cancels");
            assert!(
                (penalty - expected).abs() < 1e-4,
                "{goal:?}: {penalty} vs {expected}"
            );
            cases += 1;
            firing += usize::from(expected > 0.0);
        }
    }
    assert_eq!(cases, 6);
    assert!(firing > 0, "at least one detector fires on the fixtures");

    let inactive = OptimizeOptions {
        pattern_term: Some(term(PatternGoal::SmallTiltWindow, 0.0)),
        ..OptimizeOptions::default()
    };
    for absent in [None, inactive.active_pattern_term()] {
        let (penalty, announced) = observe(absent, held.finished(), &quartz(), None);
        assert_eq!(penalty.map(f32::to_bits), Some(0.0_f32.to_bits()));
        assert_eq!(announced, [] as [PatternWork; 0]);
    }
}

/// A cancel during the stack or during the window leaves no score at all.
/// It fails when an interrupted trace returns zero or a partial severity.
#[test]
fn a_cancel_during_either_trace_scores_nothing() {
    let held = scored(&brilliant());
    let material = quartz();
    let tilt = Some(term(PatternGoal::SmallTiltWindow, 10.0));
    let (penalty, announced) = observe(tilt, held.finished(), &material, Some(PatternWork::Stack));
    assert_eq!(penalty, None);
    assert_eq!(announced, [PatternWork::Stack]);
    let (penalty, announced) = observe(
        tilt,
        held.finished(),
        &material,
        Some(PatternWork::TiltWindow),
    );
    assert_eq!(penalty, None);
    assert_eq!(announced, [PatternWork::Stack, PatternWork::TiltWindow]);
}

/// The severity is clamped to `0..=1`, and one that is missing or not finite
/// costs the whole weight. It fails when either reads as zero.
#[test]
fn a_severity_outside_the_range_is_clamped_and_a_missing_one_is_the_worst() {
    for (severity, expected) in [
        (Some(0.25), 2.0_f32),
        (Some(1.5), 8.0),
        (Some(-0.5), 0.0),
        (Some(f32::NAN), 8.0),
        (Some(f32::INFINITY), 8.0),
        (Some(f32::NEG_INFINITY), 8.0),
        (None, 8.0),
    ] {
        let got = severity_points(8.0, severity);
        assert_eq!(got.to_bits(), expected.to_bits(), "{severity:?}");
    }
}

/// A stone no ray meets has no reading for any goal, so each costs the whole
/// weight. It fails on the code that scored the missing figures as severity zero.
#[test]
fn a_stone_that_cannot_be_read_pays_the_whole_weight() {
    let empty = FinishedStone::polished(StoneGeometry::planes_only(&[]));
    let goals = [
        PatternGoal::CenterObserver,
        PatternGoal::SmallTiltWindow,
        PatternGoal::DarkPocket,
        PatternGoal::Lively,
    ];
    for goal in goals {
        let (penalty, _) = observe(Some(term(goal, 7.0)), empty, &quartz(), None);
        assert_eq!(
            penalty.map(f32::to_bits),
            Some(7.0_f32.to_bits()),
            "{goal:?}"
        );
    }
}

/// A candidate pays the term once on top of its score, and a cancelled term
/// rejects it. It fails when the term is left out, added twice, or a stopped trace is scored.
#[test]
fn a_candidate_pays_the_term_once_and_a_stopped_term_rejects_it() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let material = quartz();
    let weights = yield_only_weights();
    let baseline = BaselineWarningCounts::count(&check_manufacturability(
        &design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let evaluate = |pattern_term: Option<PatternTerm>, cancel: &AtomicBool| {
        let mut scoring = Scoring::for_test(
            &material,
            &weights,
            &baseline,
            CANONICAL_LIGHTING_PRESET,
            None,
            None,
            preform_volume(&design),
        );
        scoring.pattern_term = pattern_term;
        scoring.cancel = Some(cancel);
        // The solve is handed over, so the raised flag reaches the pattern term alone.
        let presolved = Certified {
            solved: solved.clone(),
            geometry: None,
        };
        match evaluate_candidate_controlled(Cow::Borrowed(&design), Some(presolved), &scoring) {
            CandidateOutcome::Accepted { score, .. } => Some(score),
            CandidateOutcome::Rejected => None,
        }
    };
    let tilt = term(PatternGoal::SmallTiltWindow, 10.0);
    let down = AtomicBool::new(false);
    let plain = evaluate(None, &down).expect("accepted without the term");
    let paying = evaluate(Some(tilt), &down).expect("accepted with the term");
    let penalty = 10.0 * window_severity_by_hand(scored(&design).finished(), &material);
    assert!(penalty > 0.0);
    assert!(
        (paying - plain - penalty).abs() < 1e-4,
        "paid {} for a term worth {penalty}",
        paying - plain
    );

    let raised = AtomicBool::new(true);
    assert_eq!(evaluate(Some(tilt), &raised), None);
    assert!(evaluate(None, &raised).is_some(), "the term alone rejects");
}

/// The brilliant with its star, upper girdle and lower girdle left to the meet solver.
fn brilliant_with_free_tiers() -> Design {
    let mut design = brilliant();
    for tier in [1, 3, 6] {
        design.tiers[tier].constraint = MeetConstraint::MeetExisting;
    }
    design.ensure_tier_ids();
    design
}

fn run(design: &Design, pattern_term: Option<PatternTerm>) -> OptimizeResult {
    let config = OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        starts: 1,
        max_evaluations: 12,
        polish_start_step_deg: None,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let options = OptimizeOptions {
        pattern_term,
        ..OptimizeOptions::default()
    };
    optimize_design_with(
        design,
        &quartz(),
        &config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the design solves")
}

/// The starting design and every returned result pay the same term once on
/// top of the score without it. It fails when either end skips it or pays it twice.
#[test]
fn the_start_and_the_results_of_a_run_pay_the_term_once() {
    let design = brilliant_with_free_tiers();
    let material = quartz();
    let tilt = term(PatternGoal::SmallTiltWindow, 0.1);
    let worth = |held: &Design| 0.1 * window_severity_by_hand(scored(held).finished(), &material);
    let plain = run(&design, None);
    let with = run(&design, Some(tilt));
    let paid = with.outcome.before_score - plain.outcome.before_score;
    let expected = worth(&design);
    assert!(expected >= 0.005, "the start windows: {expected}");
    assert!((paid - expected).abs() < 1e-3, "{paid} vs {expected}");

    assert!(!with.candidates.is_empty(), "a move gains yield");
    for candidate in &with.candidates {
        let (applied, _, _) = materialize_candidate(&design, candidate)
            .expect("a candidate applies to its own source");
        let solved = applied.solve().expect("the result solves");
        let planes = applied.planes_from_solved(&solved);
        let without = score_finished_design(
            &applied,
            &solved,
            &planes,
            &material,
            ScoringSetup {
                weights: &yield_only_weights(),
                fidelity: ObjectiveFidelity::Full,
                lighting: CANONICAL_LIGHTING_PRESET,
            },
            None,
        )
        .score;
        let expected = worth(&applied);
        assert!(expected >= 0.005, "the result windows: {expected}");
        assert!(
            (candidate.score - without - expected).abs() < 1e-3,
            "scored {}, {without} without the term worth {expected}",
            candidate.score
        );
    }
}
