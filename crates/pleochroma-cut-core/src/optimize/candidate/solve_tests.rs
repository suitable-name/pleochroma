//! A candidate the projection certified is solved once and scores exactly as a fresh solve.
//!
//! Its mesh and measures come from one arrangement and equal the separate calls' figures bit
//! for bit.

use super::*;
use crate::{
    ConstraintTier, PreformSpec, ScheduleMeta,
    design::tier_hinge_points,
    manufacturability::check_manufacturability,
    meet_preservation::MeetPreservationBaseline,
    optimize::{
        constrained::{FeasibleSpace, movable_masts},
        options::PatternGoal,
        tests::fixtures::brilliant,
    },
};
use pleochroma::{color::metrics::PatternRequest, geometry::meet_solver::MeetConstraint};
use std::{collections::BTreeMap, sync::Arc};

/// Everything one evaluation borrows: a feasible space captured on the brilliant, and the fixed
/// settings of a default run.
struct Fixture {
    design: Design,
    material: GemMaterial,
    weights: ObjectiveWeights,
    warnings: BaselineWarningCounts,
    preform_volume: Option<f64>,
    space: SearchSpace,
}

impl Fixture {
    fn new() -> Self {
        Self::with_options(brilliant(), &OptimizeOptions::default())
    }

    /// A fixture over `design` whose feasible space is the projection of `options`: its free
    /// tiers, its movable depths and its preservation policy.
    fn with_options(design: Design, options: &OptimizeOptions) -> Self {
        let baseline =
            Arc::new(MeetPreservationBaseline::capture(&design).expect("the fixture captures"));
        let solved = design.solve().expect("the fixture solves");
        let warnings = BaselineWarningCounts::count(&check_manufacturability(
            &design,
            &solved,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ));
        let mut space = SearchSpace::new(options, BTreeMap::new());
        space.feasible = Some(FeasibleSpace {
            baseline,
            free: free_tier_indices_with(&design, options),
            masts: movable_masts(&design, options),
            policy: options.preservation_policy,
            turn_request: None,
        });
        Self {
            // The search measures the rough once, outside every candidate's walk count.
            preform_volume: preform_volume(&design),
            design,
            material: GemMaterial::diamond(),
            weights: ObjectiveWeights::default(),
            warnings,
            space,
        }
    }

    fn context(&self) -> SearchContext<'_> {
        SearchContext {
            cancel: None,
            material: &self.material,
            weights: &self.weights,
            baseline_warnings: &self.warnings,
            lighting: LightingPreset::IsoHemisphere,
            space: &self.space,
            guard: None,
            shape_target: None,
            pattern_term: None,
            preform_volume: self.preform_volume,
            look_gate: None,
            look_badges: None,
        }
    }

    fn feasible(&self) -> &FeasibleSpace {
        self.space.feasible.as_ref().expect("a feasible space")
    }

    /// [`evaluate_candidate_controlled`] of `design` with the pre-solve `presolved`.
    fn evaluate(&self, design: &Design, presolved: Option<Certified>) -> CandidateOutcome {
        let scoring = Scoring::for_test(
            &self.material,
            &self.weights,
            &self.warnings,
            LightingPreset::IsoHemisphere,
            None,
            None,
            self.preform_volume,
        );
        evaluate_candidate_controlled(Cow::Borrowed(design), presolved, &scoring)
    }
}

fn accepted_score(outcome: &CandidateOutcome) -> f32 {
    match outcome {
        CandidateOutcome::Accepted { score, .. } => *score,
        CandidateOutcome::Rejected => panic!("the brilliant's own candidate must be accepted"),
    }
}

/// The octahedron cut from a block of four (`meet_preservation::tests::octahedron`): six
/// four-plane apexes, every tier pinned to 0.5.
fn octahedron() -> Design {
    let tier = |name: String, angle_deg, indices| ConstraintTier {
        name,
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut tiers: Vec<_> = [0.0, 24.0, 48.0, 72.0]
        .into_iter()
        .enumerate()
        .map(|(i, index)| tier(format!("C{i}"), 45.0, vec![index]))
        .collect();
    tiers.push(tier("P".into(), -45.0, vec![0.0, 24.0, 48.0, 72.0]));
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers)
}

/// An octahedron proposal that is not feasible at its seed: an affine stretch of the stone,
/// which keeps every meet (`a_moving_four_facet_apex_preserves_the_network`), with one crown
/// facet turned 0.2 degrees off the apex without moving its pin. The gate refuses the seed, so
/// the projection takes at least one correction.
fn coupled_proposal(design: &Design) -> Design {
    let mut proposed = design.clone();
    for tier in &mut proposed.tiers {
        let theta = tier.angle_deg.abs().to_radians();
        let length = theta.sin().hypot(theta.cos() / 1.04);
        tier.angle_deg = (theta.tan() * 1.04)
            .atan()
            .to_degrees()
            .copysign(tier.angle_deg);
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast /= length;
        }
    }
    proposed.tiers[0].angle_deg += 0.2;
    proposed
}

/// A fixture over the octahedron whose every anchored tier and pinned depth may move.
fn octahedron_fixture() -> Fixture {
    let design = octahedron();
    let solved = design.solve().expect("the octahedron solves");
    let options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(&design, &solved),
        ..OptimizeOptions::default()
    };
    Fixture::with_options(design, &options)
}

#[test]
fn a_projected_candidate_is_not_solved_again() {
    let fixture = Fixture::new();
    let ctx = fixture.context();

    let before = Design::solve_call_count();
    let (projected, tiers) = fixture
        .feasible()
        .project_solved(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");
    let projection = Design::solve_call_count() - before;
    assert_eq!(projection, 1, "the accepting assessment solves once");
    assert_eq!(tiers.len(), projected.tiers.len());

    let before = Design::solve_call_count();
    let outcome = evaluate_in_context(&fixture.design, &ctx);
    let evaluation = Design::solve_call_count() - before;
    assert!(matches!(outcome, CandidateOutcome::Accepted { .. }));
    assert_eq!(
        evaluation, 1,
        "a certified candidate is solved by the projection alone (two solves before the reuse)"
    );
}

#[test]
fn the_reused_solve_scores_the_bits_a_fresh_solve_scored() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let (projected, tiers) = fixture
        .feasible()
        .project_solved(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");

    let fresh = accepted_score(&fixture.evaluate(&projected, None));
    let reused = accepted_score(&fixture.evaluate(
        &projected,
        Some(Certified {
            solved: tiers,
            geometry: None,
        }),
    ));
    let (_, certified) = fixture
        .feasible()
        .project_certified(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");
    assert!(
        certified.geometry.is_some(),
        "the gate hands its arrangement over"
    );
    let shared = accepted_score(&fixture.evaluate(&projected, Some(certified)));
    assert_eq!(shared.to_bits(), fresh.to_bits());
    let in_context = accepted_score(&evaluate_in_context(&fixture.design, &ctx));
    assert_eq!(reused.to_bits(), fresh.to_bits());
    assert_eq!(in_context.to_bits(), fresh.to_bits());
}

/// The gate's arrangement of a certified candidate reaches the evaluation, which does not
/// walk the stone again. Counted on the arrangement-walk counter (thread-local, and the seed is
/// accepted at once, so everything runs on this thread): the same design evaluated with the
/// gate's geometry makes one walk fewer than without it, and evaluating in context costs the
/// projection's walks plus the shared evaluation's, nothing more.
#[test]
fn a_certified_candidate_is_arranged_by_the_gate_alone() {
    use pleochroma::geometry::stone_metrics::arrangement_walk_count;
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let (projected, _) = fixture
        .feasible()
        .project_solved(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");

    let before = arrangement_walk_count();
    let fresh_outcome = fixture.evaluate(&projected, None);
    let fresh = arrangement_walk_count() - before;
    assert!(matches!(fresh_outcome, CandidateOutcome::Accepted { .. }));

    let before = arrangement_walk_count();
    let (_, certified) = fixture
        .feasible()
        .project_certified(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");
    let projecting = arrangement_walk_count() - before;
    assert!(
        certified.geometry.is_some(),
        "the gate hands its arrangement over"
    );
    let before = arrangement_walk_count();
    let shared_outcome = fixture.evaluate(&projected, Some(certified));
    let shared = arrangement_walk_count() - before;
    assert!(matches!(shared_outcome, CandidateOutcome::Accepted { .. }));
    assert_eq!(
        fresh,
        shared + 1,
        "the evaluation repeated one walk of the stone the gate had arranged"
    );

    let before = arrangement_walk_count();
    let in_context = evaluate_in_context(&fixture.design, &ctx);
    let whole = arrangement_walk_count() - before;
    assert!(matches!(in_context, CandidateOutcome::Accepted { .. }));
    assert_eq!(
        whole,
        projecting + shared,
        "no walk beyond the gate's and the evaluation's"
    );
}

/// A projection checks the authoring of its proposal once (two checks per projection
/// before), also when the gate refuses its seed and it takes correction steps: every
/// line-search probe is paid by that one check as well (no probe checks on its own).
///
/// Why the seed cannot fail `same_authoring` where the proposal passes: `same_authoring`
/// compares every authored field of the two designs (preform, schedule meta but the refractive
/// index, tier names, indices, imported meets, notes, detached, concave tiers and frame, girdle
/// width, effects, crystal axis plan, cheater offsets, tier maps and ids) and skips only
/// each tier's angle and, when both sides are pinned, its mast. The seed is the proposal with
/// the editable parameters (angles and pinned masts) reset or moved, so it differs from the
/// proposal in exactly the fields the check skips, and the check's answer for the seed is the
/// answer it gave for the proposal. Probes are `materialize`d the same way.
/// The same-schedule counts of the checks themselves are in
/// `manufacturability::tests::schedule_builds` and
/// `meet_preservation::network::tests::a_candidates_surfaces_are_read_from_one_schedule`.
#[test]
fn a_projection_checks_the_authoring_once() {
    let fixture = Fixture::new();
    let telemetry = &fixture.feasible().baseline.telemetry;
    let before = telemetry.authoring_checks();
    let (_, certified) = fixture
        .feasible()
        .project_certified(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");
    assert!(certified.geometry.is_some());
    assert_eq!(telemetry.authoring_checks() - before, 1);

    let fixture = octahedron_fixture();
    let telemetry = &fixture.feasible().baseline.telemetry;
    let proposal = coupled_proposal(&fixture.design);
    let iterations = telemetry.snapshot().iterations;
    let before = telemetry.authoring_checks();
    let (_, certified) = fixture
        .feasible()
        .project_certified(&proposal, &fixture.space, None)
        .expect("the stretched octahedron with one turned facet projects back");
    assert!(certified.geometry.is_some());
    assert!(
        telemetry.snapshot().iterations > iterations,
        "premise: the seed is infeasible, so the projection took correction steps"
    );
    assert_eq!(
        telemetry.authoring_checks() - before,
        1,
        "one authoring check for the projection, whatever corrections it took"
    );
}

/// An accepted candidate builds one geometry schedule from the gate that certified it to
/// the evaluation that checks and scores it (two before: the gate's and the evaluation's).
#[test]
fn an_accepted_candidate_builds_one_schedule_from_gate_to_evaluation() {
    let fixture = Fixture::new();
    let before = Design::full_schedule_build_count();
    let (projected, certified) = fixture
        .feasible()
        .project_certified(&fixture.design, &fixture.space, None)
        .expect("the brilliant's own seed is feasible");
    assert!(
        certified.geometry.is_some(),
        "the gate hands its arrangement over"
    );
    let outcome = fixture.evaluate(&projected, Some(certified));
    assert!(matches!(outcome, CandidateOutcome::Accepted { .. }));
    assert_eq!(
        Design::full_schedule_build_count() - before,
        1,
        "one schedule for the gate's arrangement and the evaluation's flat checks"
    );
}

/// With no weight set, a candidate of a run with a pattern term scores that term alone.
#[test]
fn a_candidate_of_a_pattern_only_run_scores_its_pattern_penalty() {
    let mut fixture = Fixture::new();
    fixture.weights = ObjectiveWeights {
        windowing: 0.0,
        extinction: 0.0,
        tilt_brilliance: 0.0,
        ..ObjectiveWeights::default()
    };
    let term = PatternTerm {
        goal: PatternGoal::Lively,
        weight: 0.01,
        request: PatternRequest::screening(),
    };
    let scoring = Scoring {
        pattern_term: Some(term),
        ..Scoring::for_test(
            &fixture.material,
            &fixture.weights,
            &fixture.warnings,
            LightingPreset::IsoHemisphere,
            None,
            None,
            fixture.preform_volume,
        )
    };
    let outcome =
        evaluate_candidate_controlled(Cow::Borrowed(&fixture.design), None, &scoring);

    let design = &fixture.design;
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let metrics = measure_solid(&planes);
    let stone = ScoredStone::of(design, &solved, &planes);
    let penalty = pattern_penalty(Some(term), stone.finished(), &fixture.material, None)
        .expect("not cancelled");
    let (components, _, _) = measure_with_tone(
        stone.finished(),
        &fixture.material,
        &ObjectiveWeights::default(),
        ObjectiveFidelity::Fast,
        LightingPreset::IsoHemisphere,
    );
    let equal = ObjectiveWeights::default().score_with_tone(
        &components,
        yield_loss_pct_with_preform(
            preform_volume(design),
            stone.yield_metrics(&planes, metrics.as_ref()).as_ref(),
        ),
        0.0,
    );
    assert!(equal > 1.0, "premise: the equal-weight score counts, {equal}");
    let got = accepted_score(&outcome);
    assert!((got - penalty).abs() < 1e-3, "{got} against {penalty}");
}

#[test]
fn the_shared_arrangement_scores_what_the_separate_calls_scored() {
    let fixture = Fixture::new();
    let design = &fixture.design;
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(_) = build_solid_mesh(&planes) else {
        panic!("the brilliant closes");
    };
    let metrics = measure_solid(&planes);
    let stone = ScoredStone::of(design, &solved, &planes);
    let (components, _, tone_loss) = measure_with_tone(
        stone.finished(),
        &fixture.material,
        &fixture.weights,
        ObjectiveFidelity::Fast,
        LightingPreset::IsoHemisphere,
    );
    let expected = fixture.weights.score_with_tone(
        &components,
        yield_loss_pct_with_preform(
            preform_volume(design),
            stone.yield_metrics(&planes, metrics.as_ref()).as_ref(),
        ),
        tone_loss,
    );
    let got = accepted_score(&fixture.evaluate(design, None));
    assert_eq!(got.to_bits(), expected.to_bits());
}
