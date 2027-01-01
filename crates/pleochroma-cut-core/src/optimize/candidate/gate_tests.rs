//! Which gate refuses a candidate, and that it does so before any optical scoring.
//!
//! The witness for optics is the run's own `FastOptics` phase counter.

use super::*;
use crate::{
    manufacturability::check_manufacturability,
    meet_preservation::{
        MeetPreservationBaseline,
        telemetry::{PhaseSlot, Telemetry},
    },
    optimize::{
        constrained::{FeasibleSpace, movable_masts},
        look::ShareView,
        objective::ToneGoal,
        tests::{fixtures::brilliant, open_carve::open_carve_design},
    },
};
use pleochroma::geometry::stone_metrics::arrangement_walk_count;
use std::{collections::BTreeMap, sync::Arc};

/// The crown main tier of the brilliant.
const CROWN_MAIN: usize = 2;

fn warnings_of(design: &Design) -> BaselineWarningCounts {
    let solved = design.solve().expect("the fixture solves");
    BaselineWarningCounts::count(&check_manufacturability(
        design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ))
}

fn optics_calls(telemetry: &Telemetry) -> u64 {
    telemetry.snapshot().phase_calls[PhaseSlot::FastOptics as usize]
}

/// The gates of one evaluation; the rest is the same for every case.
#[derive(Default, Clone, Copy)]
struct Gates<'a> {
    guard: Option<&'a ShapeGuard>,
    look: Option<LookGate<'a>>,
}

/// The outcome of `design` (with `presolved`) and how often it reached the optics.
fn evaluate(
    design: &Design,
    presolved: Option<Certified>,
    warnings: &BaselineWarningCounts,
    gates: Gates<'_>,
) -> (CandidateOutcome, u64) {
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let telemetry = Telemetry::default();
    let scoring = Scoring {
        material: &material,
        weights: &weights,
        baseline_warnings: warnings,
        lighting: LightingPreset::IsoHemisphere,
        guard: gates.guard,
        look: gates.look,
        shape_target: None,
        pattern_term: None,
        preform_volume: preform_volume(design),
        cancel: None,
        telemetry: Some(&telemetry),
    };
    let outcome = evaluate_candidate_controlled(Cow::Borrowed(design), presolved, &scoring);
    (outcome, optics_calls(&telemetry))
}

/// The score of an accepted outcome that reached the optics once and carries `design`.
fn accepted(found: (CandidateOutcome, u64), design: &Design) -> u32 {
    let (
        CandidateOutcome::Accepted {
            score,
            design: kept,
        },
        optics,
    ) = found
    else {
        panic!("the control is accepted");
    };
    assert_eq!(optics, 1, "the control reaches the optics once");
    assert_eq!(&*kept, design);
    score.to_bits()
}

fn refused_before_optics(found: &(CandidateOutcome, u64)) {
    assert!(matches!(found.0, CandidateOutcome::Rejected));
    assert_eq!(found.1, 0, "refused before any optical scoring");
}

const fn pre_solved(solved: Vec<SolvedTier>) -> Certified {
    Certified {
        solved,
        geometry: None,
    }
}

/// A state whose quick tone moved against the run's tone goal is not accepted, so no stage
/// walks into it. Fails when the acceptance holds no tone: the floor above any chroma would
/// then pass.
#[test]
fn a_candidate_paler_than_the_start_is_refused_by_the_acceptance() {
    let design = brilliant();
    let material = GemMaterial::sapphire();
    let weights = ObjectiveWeights {
        tone_weight: 3.0,
        tone_goal: ToneGoal::Deeper,
        ..ObjectiveWeights::default()
    };
    let outcome_with_floor = |chroma: f32| {
        let floor = FaceUpTone {
            chroma,
            ..FaceUpTone::NONE
        };
        let warnings = warnings_of(&design).with_tone_floor(&weights, Some(floor));
        evaluate_candidate(
            &design,
            &Scoring::for_test(
                &material,
                &weights,
                &warnings,
                LightingPreset::IsoHemisphere,
                None,
                None,
                preform_volume(&design),
            ),
        )
    };
    assert!(matches!(
        outcome_with_floor(0.0),
        CandidateOutcome::Accepted { .. }
    ));
    assert!(matches!(
        outcome_with_floor(1000.0),
        CandidateOutcome::Rejected
    ));
}

/// A failed solve ends the candidate with no arrangement walk and no optics.
#[test]
fn a_failed_solve_is_refused_before_geometry_and_optics() {
    let design = brilliant();
    let warnings = warnings_of(&design);
    accepted(
        evaluate(&design, None, &warnings, Gates::default()),
        &design,
    );

    let mut broken = design;
    broken.tiers[CROWN_MAIN].angle_deg = f64::NAN;
    // The helper measures the rough itself: that walk is not the candidate's.
    let before = arrangement_walk_count();
    let _ = preform_volume(&broken);
    let rough = arrangement_walk_count() - before;
    let before = arrangement_walk_count();
    refused_before_optics(&evaluate(&broken, None, &warnings, Gates::default()));
    assert_eq!(
        arrangement_walk_count() - before,
        rough,
        "the stone was not arranged"
    );
}

/// Unusable geometry: a mast list that does not fit the design, and a solve whose planes
/// bound no solid (the rough moved wholly above the table). Fails when either reaches the
/// optics.
#[test]
fn unusable_geometry_is_refused_before_optics() {
    let design = brilliant();
    let warnings = warnings_of(&design);
    let solved = design.solve().expect("the brilliant solves");
    accepted(
        evaluate(
            &design,
            Some(pre_solved(solved.clone())),
            &warnings,
            Gates::default(),
        ),
        &design,
    );

    let mut short = solved.clone();
    short.pop();
    refused_before_optics(&evaluate(
        &design,
        Some(pre_solved(short)),
        &warnings,
        Gates::default(),
    ));

    let mut empty = design;
    empty.preform_y_offset = 10.0;
    refused_before_optics(&evaluate(
        &empty,
        Some(pre_solved(solved)),
        &warnings,
        Gates::default(),
    ));
}

/// The shape guard alone refuses: the same stone passes with a floor of half the
/// starting girdle and fails with a floor of ten times it.
#[test]
fn a_shape_only_failure_is_refused_before_optics() {
    let design = brilliant();
    let warnings = warnings_of(&design);
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(&planes) else {
        panic!("the brilliant closes");
    };
    assert!(
        metrics
            .as_ref()
            .and_then(|m| m.girdle_thickness)
            .is_some_and(|thickness| thickness > 0.0),
        "premise: there is a girdle to keep"
    );
    let guard = |fraction| {
        ShapeGuard::measure(&design, &solved, &planes, &mesh, metrics.as_ref(), fraction)
    };
    let (easy, hard) = (guard(0.5), guard(10.0));
    let gates = |guard| Gates {
        guard: Some(guard),
        look: None,
    };
    accepted(evaluate(&design, None, &warnings, gates(&easy)), &design);
    refused_before_optics(&evaluate(&design, None, &warnings, gates(&hard)));
}

/// The look gate alone refuses: the brilliant keeps its own look and not the look of a
/// stone with a steeper crown main, and without the gate it is accepted.
#[test]
fn a_look_only_failure_is_refused_before_optics() {
    let design = brilliant();
    let warnings = warnings_of(&design);
    let mut steeper = design.clone();
    steeper.tiers[CROWN_MAIN].angle_deg = 36.0;
    let own = LookBaseline::measure_design(&design).expect("the brilliant has a look");
    let other = LookBaseline::measure_design(&steeper).expect("the variant has a look");
    let guard = LookGuard {
        share_tolerance: 1e-6,
        share_floor: 1e-9,
        keep_row_order: false,
        share_view: ShareView::TopView,
    };
    let gates = |baseline| Gates {
        guard: None,
        look: Some(LookGate {
            guard: &guard,
            baseline,
        }),
    };
    accepted(
        evaluate(&design, None, &warnings, Gates::default()),
        &design,
    );
    accepted(evaluate(&design, None, &warnings, gates(&own)), &design);
    refused_before_optics(&evaluate(&design, None, &warnings, gates(&other)));
}

fn feasible_space(design: &Design) -> SearchSpace {
    let options = OptimizeOptions::default();
    let mut space = SearchSpace::new(&options, BTreeMap::new());
    space.feasible = Some(FeasibleSpace {
        baseline: Arc::new(MeetPreservationBaseline::capture(design).expect("captures")),
        free: free_tier_indices_with(design, &options),
        masts: movable_masts(design, &options),
        policy: options.preservation_policy,
        turn_request: None,
    });
    space
}

/// A fresh solve, a certified solve without and with the gate's geometry and a real
/// projection through the context give the same geometry, score and design; a proposal the
/// projection refuses reaches no optics.
#[test]
fn every_accepted_route_gives_the_same_geometry_and_score() {
    let design = brilliant();
    let warnings = warnings_of(&design);
    let space = feasible_space(&design);
    let feasible = space.feasible.as_ref().expect("a feasible space");
    let (projected, certified) = feasible
        .project_certified(&design, &space, None)
        .expect("the start is feasible");
    assert_eq!(projected, design);
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let geometry = certified.geometry.as_ref().expect("the gate's arrangement");
    assert_eq!(geometry.planes, planes);
    assert_eq!(Some(&geometry.metrics), measure_solid(&planes).as_ref());

    let none = Gates::default();
    let fresh = accepted(evaluate(&design, None, &warnings, none), &design);
    let without = accepted(
        evaluate(&design, Some(pre_solved(solved)), &warnings, none),
        &design,
    );
    let with = accepted(evaluate(&design, Some(certified), &warnings, none), &design);
    assert_eq!((without, with), (fresh, fresh));

    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let ctx = SearchContext {
        cancel: None,
        material: &material,
        weights: &weights,
        baseline_warnings: &warnings,
        lighting: LightingPreset::IsoHemisphere,
        space: &space,
        guard: None,
        shape_target: None,
        pattern_term: None,
        preform_volume: preform_volume(&design),
        look_gate: None,
        look_badges: None,
    };
    let telemetry = &feasible.baseline.telemetry;
    let before = optics_calls(telemetry);
    let CandidateOutcome::Accepted {
        score,
        design: kept,
    } = evaluate_in_context(&design, &ctx)
    else {
        panic!("the projection accepts the start");
    };
    assert_eq!(score.to_bits(), fresh);
    assert_eq!(*kept, design);
    assert_eq!(optics_calls(telemetry) - before, 1);

    let mut stale = design;
    stale.tiers[CROWN_MAIN].indices.pop();
    let before = optics_calls(telemetry);
    assert!(matches!(
        evaluate_in_context(&stale, &ctx),
        CandidateOutcome::Rejected
    ));
    assert_eq!(optics_calls(telemetry), before);
}

/// All four pairs of carve closure at the start and in the candidate, through the
/// candidate path on real carved stones. Only a carve that closed and no longer does is
/// refused, before the optics. The open carve's yield figures are the flat stone's, so they
/// prove nothing about closure.
#[test]
fn only_a_newly_opened_carve_is_refused() {
    let closed = Design::concave_fixture();
    let open = open_carve_design();

    let solved = open.solve().expect("the open-carve fixture solves");
    let planes = open.planes_from_solved(&solved);
    let flat = measure_solid(&planes);
    let (metrics, carve_shut) =
        ScoredStone::of(&open, &solved, &planes).yield_metrics_checked(&planes, flat.as_ref());
    assert!(!carve_shut);
    assert_eq!(
        metrics, flat,
        "the flat figures stand in for the open carve"
    );

    let start = warnings_of(&closed);
    let cases = [
        (false, &closed, true),
        (false, &open, true),
        (true, &closed, true),
        (true, &open, false),
    ];
    let mut ran = 0;
    for (closed_at_start, design, kept) in cases {
        let counts = start.with_carve_closed(closed_at_start);
        let found = evaluate(design, None, &counts, Gates::default());
        if kept {
            accepted(found, design);
        } else {
            refused_before_optics(&found);
        }
        ran += 1;
    }
    assert_eq!(ran, 4);
}
