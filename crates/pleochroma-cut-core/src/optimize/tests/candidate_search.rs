//! Tests for [`super::super::candidate`]'s per-candidate machinery:
//! `select_candidate_directions`, `evaluate_survivors`, and
//! `build_free_angle_candidate`.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveFidelity, ObjectiveWeights, OptimizeConfig,
        OptimizeOptions, ScoringSetup, SearchHooks, ShapeTarget, ToneGoal,
        apply_optimize_candidate, candidate, evaluate_objective, free_tier_indices, objective,
        optimize_design_with,
        options::{PatternGoal, PatternTerm},
        pattern_term::pattern_penalty,
        score_finished_design,
        space::SearchSpace,
    },
    anchored::anchored_options,
    fixtures::{brilliant, rbc_445, yield_only_weights},
    stand_ins::{meet_derived, on_each},
};
use crate::{design::Design, edit::History};
use pleochroma::{
    color::metrics::{
        FACE_GRID, FinishedStone, MetricsWanted, PatternRequest, SCREEN_GRID,
        evaluate_gem_optical_metrics_with_tone_finished_core, evaluate_pose_figures, metric_sky,
    },
    geometry::{StoneGeometry, stone_metrics::measure_solid},
    optics::materials::GemMaterial,
};

mod tone_lighting;

/// The equal-weights objective every search test here scores with.
const EQUAL_WEIGHTS: ObjectiveWeights = ObjectiveWeights {
    windowing: 1.0,
    extinction: 1.0,
    tilt_brilliance: 1.0,
    yield_weight: 0.0,
    tone_weight: 0.0,
    tone_goal: crate::optimize::ToneGoal::Lighter,
};

// --- select_candidate_directions / evaluate_survivors ---

#[test]
fn select_candidate_directions_keeps_both_when_both_are_safe() {
    // +/-1 degree stays on the same side and well clear of the vertical bound, so both
    // directions survive.
    on_each(
        shallow_stand_in(),
        shallow_library(),
        |(design, tier, angle)| {
            let mut degs: Vec<f64> = stepped(design, *tier, *angle, 1.0)
                .iter()
                .map(|(deg, _)| *deg)
                .collect();
            degs.sort_by(f64::total_cmp);
            assert_eq!(degs, vec![angle - 1.0, angle + 1.0]);
        },
    );
}

/// A design, one of its free tiers and that tier's angle.
type Stepped = (Design, usize, f64);

/// The stand-in's star.
fn shallow_stand_in() -> Stepped {
    (meet_derived(), 1, 15.0)
}

/// RBC-445's tier 7 ("A").
fn shallow_library() -> Option<Stepped> {
    rbc_445().map(|design| (design, 7, 31.0))
}

/// A pavilion tier at -50.4 degrees: the stand-in's lower girdle set there (picking the
/// directions needs no solve), RBC-445's tier 0.
fn steep_stand_in() -> Stepped {
    let mut design = meet_derived();
    design.tiers[6].angle_deg = -50.4;
    (design, 6, -50.4)
}

fn steep_library() -> Option<Stepped> {
    rbc_445().map(|design| (design, 0, -50.4))
}

/// The directions a step either way from the tier's angle proposes.
fn stepped(design: &Design, tier: usize, angle: f64, step: f64) -> Vec<(f64, Design)> {
    assert_eq!(design.tiers[tier].angle_deg, angle);
    candidate::select_candidate_directions(design, tier, angle, step, &SearchSpace::default())
}

#[test]
fn select_candidate_directions_keeps_only_the_safe_direction() {
    // At -50.4, "+45" (-5.4) stays clear of both bounds, "-45" (-95.4) passes the vertical
    // bound, so only the plus direction survives.
    on_each(
        steep_stand_in(),
        steep_library(),
        |(design, tier, angle)| {
            let survivors = stepped(design, *tier, *angle, 45.0);
            assert_eq!(survivors.len(), 1);
            assert!((survivors[0].0 - (-5.4)).abs() < 1e-9);
        },
    );
}

#[test]
fn select_candidate_directions_is_empty_when_both_directions_are_unsafe() {
    // At -50.4, "+200" (149.6) crosses the zero boundary AND passes the vertical bound;
    // "-200" (-250.4) passes the vertical bound too. Neither survives.
    on_each(
        steep_stand_in(),
        steep_library(),
        |(design, tier, angle)| {
            assert_eq!(stepped(design, *tier, *angle, 200.0).len(), 0);
        },
    );
}

/// With no surviving direction (see
/// `select_candidate_directions_is_empty_when_both_directions_are_unsafe`) the evaluation
/// is empty and never enters `std::thread::scope`, since there is nothing to evaluate.
#[test]
fn evaluate_survivors_with_no_survivors_needs_no_thread_scope_and_matches_the_old_result() {
    let material = GemMaterial::diamond();
    let baseline = candidate::BaselineWarningCounts::default();
    let space = SearchSpace::default();
    let ctx = candidate::SearchContext {
        cancel: None,
        material: &material,
        weights: &EQUAL_WEIGHTS,
        baseline_warnings: &baseline,
        lighting: CANONICAL_LIGHTING_PRESET,
        space: &space,
        guard: None,
        shape_target: None,
        pattern_term: None,
        preform_volume: None,
        look_gate: None,
        look_badges: None,
    };
    let result = candidate::evaluate_survivors(Vec::new(), &ctx, f32::MAX);
    assert_eq!(result.best, None);
    assert_eq!(result.evaluations, 0);
    assert_eq!(result.accepted.len(), 0);
}

/// A single surviving direction must be solved (evaluations == 1) without needing a
/// second candidate to pair with -- exercises the inline, no-`thread::scope` path.
#[test]
fn evaluate_survivors_with_one_survivor_evaluates_it_inline() {
    on_each(steep_stand_in(), steep_library(), check_one_survivor);
}

fn check_one_survivor((design, tier, angle): &Stepped) {
    let space = SearchSpace::default();
    let survivors = stepped(design, *tier, *angle, 45.0);
    assert_eq!(
        survivors.len(),
        1,
        "fixture must exercise the one-survivor case"
    );

    let material = GemMaterial::diamond();
    let baseline = candidate::BaselineWarningCounts::default();
    let ctx = candidate::SearchContext {
        cancel: None,
        material: &material,
        weights: &EQUAL_WEIGHTS,
        baseline_warnings: &baseline,
        lighting: CANONICAL_LIGHTING_PRESET,
        space: &space,
        guard: None,
        shape_target: None,
        pattern_term: None,
        preform_volume: candidate::preform_volume(design),
        look_gate: None,
        look_badges: None,
    };
    let result = candidate::evaluate_survivors(survivors, &ctx, f32::MAX);
    assert_eq!(result.evaluations, 1);
}

/// Two surviving directions are both solved (evaluations == 2) on the
/// `std::thread::scope` path. Every accepted direction is reported in `accepted` (what a
/// multi-candidate run feeds its pool), the winner or not.
#[test]
fn evaluate_survivors_with_two_survivors_evaluates_both() {
    on_each(shallow_stand_in(), shallow_library(), |stepped| {
        check_two_survivors(stepped);
    });
}

/// The second direction is solved on the calling thread when its thread is refused.
#[test]
fn both_directions_are_scored_without_a_helper() {
    on_each(shallow_stand_in(), shallow_library(), |stepped| {
        let figures = |found: &candidate::SurvivorEvaluation| {
            let scores: Vec<u32> = found
                .accepted
                .iter()
                .map(|(_, score)| score.to_bits())
                .collect();
            (found.evaluations, found.best, scores)
        };
        let expected = check_two_survivors(stepped);
        let refused = pleochroma::share_out::refuse_helpers(0);
        let alone = check_two_survivors(stepped);
        assert_eq!(refused.refused(), 1);
        assert_eq!(figures(&alone), figures(&expected));
    });
}

fn check_two_survivors((design, tier, angle): &Stepped) -> candidate::SurvivorEvaluation {
    let space = SearchSpace::default();
    let survivors = stepped(design, *tier, *angle, 1.0);
    assert_eq!(
        survivors.len(),
        2,
        "fixture must exercise the two-survivor case"
    );

    let material = GemMaterial::diamond();
    // The design's own warnings, as a search counts them: the brilliant's culet is a facet
    // under the size floor (0.00026 against 0.0004 at a width of 2), which a count of zero
    // would hold against every candidate.
    let solved = design.solve().expect("the design solves");
    let baseline = candidate::BaselineWarningCounts::count(
        &crate::manufacturability::check_manufacturability(
            design,
            &solved,
            crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
    );
    let ctx = candidate::SearchContext {
        cancel: None,
        material: &material,
        weights: &EQUAL_WEIGHTS,
        baseline_warnings: &baseline,
        lighting: CANONICAL_LIGHTING_PRESET,
        space: &space,
        guard: None,
        shape_target: None,
        pattern_term: None,
        preform_volume: candidate::preform_volume(design),
        look_gate: None,
        look_badges: None,
    };
    let result = candidate::evaluate_survivors(survivors, &ctx, f32::MAX);
    assert_eq!(result.evaluations, 2);
    assert!(
        !result.accepted.is_empty(),
        "premise: a direction is accepted, so there is a lowest score to pick"
    );
    // With the comparison score at `f32::MAX` every accepted direction beats it, so
    // `accepted` lists them all and `best` is the lowest of them.
    let lowest = result
        .accepted
        .iter()
        .map(|(_, score)| *score)
        .min_by(f32::total_cmp);
    assert_eq!(result.best.map(|index| result.accepted[index].1), lowest);
    result
}

/// The pose figures of `design`'s table-up view under the grading light on a grid of `grid`
/// cells, as windowing, extinction and brilliance.
fn table_up_on_grid(design: &Design, grid: u16) -> [u32; 3] {
    let solved = design.solve().expect("the design solves");
    let planes = objective::to_gpu_planes(&design.planes_from_solved(&solved));
    let environment = CANONICAL_LIGHTING_PRESET.studio(
        1.0,
        objective::CANONICAL_LIGHT_YAW,
        objective::CANONICAL_LIGHT_PITCH,
    );
    let (sky, head) = metric_sky(&environment).expect("the grading light has a sky");
    let figures = evaluate_pose_figures(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &GemMaterial::diamond(),
        (0.0, 90.0_f32.to_radians()),
        grid,
        &sky,
        head,
        MetricsWanted::CONSUMED_ONLY,
    )
    .into_display();
    [
        figures.windowing_pct,
        figures.extinction_pct,
        figures.brilliance_pct,
    ]
    .map(f32::to_bits)
}

/// The screening fidelity rates the table-up view on the screening grid, not on the face-up
/// grid. Fails when the search screens with the grid of the final figures.
#[test]
fn the_screening_fidelity_rates_on_the_screen_grid() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let planes = objective::to_gpu_planes(&design.planes_from_solved(&solved));
    let screened = evaluate_objective(&planes, &GemMaterial::diamond(), ObjectiveFidelity::Fast)
        .map(|got| {
            [
                got.windowing_pct,
                got.extinction_pct,
                got.tilt_brilliance_pct,
            ]
            .map(f32::to_bits)
        })
        .expect("the stone has planes");
    let coarse = table_up_on_grid(&design, SCREEN_GRID);
    assert_ne!(coarse, table_up_on_grid(&design, FACE_GRID), "premise");
    assert_eq!(screened, coarse);
}

/// What a listed candidate shows is the final rating of the design it becomes: the
/// components are the tilt sweep's, the tone is the table-up tone on the face-up grid, and the
/// outcome carries the same result. Fails when a screening figure or a second rating is listed.
#[test]
fn a_listed_candidate_shows_face_grid_figures() {
    let design = brilliant();
    let config = OptimizeConfig {
        weights: yield_only_weights(),
        seed: 42,
        max_evaluations: 8,
        initial_step_deg: 0.5,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let material = GemMaterial::diamond();
    let result = optimize_design_with(
        &design,
        &material,
        &config,
        &anchored_options(&design),
        &SearchHooks::default(),
    )
    .expect("the brilliant optimizes");
    let candidate = result.candidates.first().expect("the run finds a gain");
    let mut listed = design;
    apply_optimize_candidate(&mut History::new(), &mut listed, candidate)
        .expect("a certified candidate applies");
    let solved = listed.solve().expect("the candidate solves");
    let planes = objective::to_gpu_planes(&listed.planes_from_solved(&solved));

    let direct = evaluate_objective(&planes, &material, ObjectiveFidelity::Full)
        .expect("the stone has planes");
    assert_eq!(candidate.after, direct);
    let screened = evaluate_objective(&planes, &material, ObjectiveFidelity::Fast)
        .expect("the stone has planes");
    assert_ne!(
        candidate.after, screened,
        "premise: screening reads otherwise"
    );
    let (_, tone) = evaluate_gem_optical_metrics_with_tone_finished_core(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        0.0,
        90.0_f32.to_radians(),
        CANONICAL_LIGHTING_PRESET.studio(
            1.0,
            objective::CANONICAL_LIGHT_YAW,
            objective::CANONICAL_LIGHT_PITCH,
        ),
    );
    assert_eq!(candidate.tone, tone.value);
    let weights = yield_only_weights();
    let setup = ScoringSetup {
        weights: &weights,
        fidelity: ObjectiveFidelity::Full,
        lighting: CANONICAL_LIGHTING_PRESET,
    };
    let listed_planes = listed.planes_from_solved(&solved);
    let rated = score_finished_design(&listed, &solved, &listed_planes, &material, setup, None);
    assert_eq!(candidate.score.to_bits(), rated.score.to_bits());
    assert_eq!(result.outcome.after, candidate.after);
    assert_eq!(
        result.outcome.after_score.to_bits(),
        candidate.score.to_bits()
    );
}

/// The options of the run with every term on: a pattern goal and a shape target beside the
/// anchored tiers.
fn options_with_every_term(design: &Design) -> OptimizeOptions {
    OptimizeOptions {
        pattern_term: Some(PatternTerm {
            goal: PatternGoal::Lively,
            weight: 0.01,
            request: PatternRequest::screening(),
        }),
        shape_target: Some(ShapeTarget {
            table_percent: Some(40.0),
            crown_to_pavilion: None,
            weight: 1e-3,
        }),
        ..anchored_options(design)
    }
}

/// The score of `listed` put together apart from any run: the direct face-up ratings, the yield
/// loss of its solid, and the shape and pattern penalties of `options`.
fn assembled_score(listed: &Design, weights: &ObjectiveWeights, options: &OptimizeOptions) -> f32 {
    let solved = listed.solve().expect("the candidate solves");
    let planes = listed.planes_from_solved(&solved);
    let gpu = objective::to_gpu_planes(&planes);
    let material = GemMaterial::diamond();
    let components =
        evaluate_objective(&gpu, &material, ObjectiveFidelity::Full).expect("the stone has planes");
    let (_, tone) = evaluate_gem_optical_metrics_with_tone_finished_core(
        FinishedStone::polished(StoneGeometry::planes_only(&gpu)),
        &material,
        0.0,
        90.0_f32.to_radians(),
        CANONICAL_LIGHTING_PRESET.studio(
            1.0,
            objective::CANONICAL_LIGHT_YAW,
            objective::CANONICAL_LIGHT_PITCH,
        ),
    );
    let tone_loss = weights
        .tone_goal
        .loss_pct(&tone.value.expect("the tone is measured"));
    let stone = candidate::ScoredStone::of(listed, &solved, &planes);
    let metrics = measure_solid(&planes);
    let loss = candidate::yield_loss_pct(
        listed,
        stone.yield_metrics(&planes, metrics.as_ref()).as_ref(),
    );
    let shape =
        candidate::shape_penalty_for_planes(options.shape_target, metrics.as_ref(), &planes);
    let pattern = pattern_penalty(options.pattern_term, stone.finished(), &material, None)
        .expect("not cancelled");
    assert!(shape > 0.0 && pattern > 0.0, "premise: {shape} {pattern}");
    let mut score = weights.score_with_tone(&components, loss, tone_loss);
    score += shape;
    score += pattern;
    score
}

/// C6/04: with a pattern term, a shape target and a tone weight on, the listed score is the
/// direct face-up rating of the design it becomes plus both penalties. A tone run lists a state
/// only if its tone did not move against the goal, so both goals are run and at least one of
/// them lists a state. Fails when a term is left out of the listed score or a screening figure
/// is in it.
#[test]
fn a_listed_candidate_shows_face_grid_figures_with_every_term() {
    let design = brilliant();
    let options = options_with_every_term(&design);
    let mut listed_runs = 0;
    for tone_goal in [ToneGoal::Lighter, ToneGoal::Deeper] {
        let config = OptimizeConfig {
            weights: ObjectiveWeights {
                tone_weight: 1e-6,
                tone_goal,
                ..yield_only_weights()
            },
            seed: 42,
            max_evaluations: 16,
            initial_step_deg: 0.5,
            polish_start_step_deg: None,
            ..OptimizeConfig::default()
        };
        let result = optimize_design_with(
            &design,
            &GemMaterial::diamond(),
            &config,
            &options,
            &SearchHooks::default(),
        )
        .expect("the brilliant optimizes");
        let Some(best) = result.candidates.first() else {
            continue;
        };
        let mut listed = design.clone();
        apply_optimize_candidate(&mut History::new(), &mut listed, best)
            .expect("a certified candidate applies");
        let expected = assembled_score(&listed, &config.weights, &options);
        assert_eq!(best.score.to_bits(), expected.to_bits(), "{tone_goal:?}");
        assert_eq!(
            result.outcome.after_score.to_bits(),
            expected.to_bits(),
            "{tone_goal:?}"
        );
        listed_runs += 1;
    }
    assert!(listed_runs > 0, "one of the tone goals finds a gain");
}

/// [`candidate::build_free_angle_candidate`], the bridge [`run_polish_stage`] uses to turn
/// one simplex vertex into a candidate, must only write `free`'s own tier indices, like
/// every other angle-only edit in this module.
#[test]
fn build_free_angle_candidate_never_touches_a_tier_outside_free() {
    on_each(meet_derived(), rbc_445(), check_outside_free_untouched);
}

fn check_outside_free_untouched(design: &Design) {
    let free = free_tier_indices(design);
    assert!(
        !free.is_empty() && free.len() < design.tiers.len(),
        "tiers on both sides of the free set"
    );
    let reference: Vec<f64> = free.iter().map(|&i| design.tiers[i].angle_deg).collect();
    let angles: Vec<f64> = reference.iter().map(|&a| a + 0.1).collect();
    let candidate = candidate::build_free_angle_candidate(
        design,
        &free,
        &reference,
        &angles,
        &SearchSpace::default(),
    )
    .expect("a small +0.1 degree nudge must stay within bounds for every free tier");
    for (i, tier) in design.tiers.iter().enumerate() {
        if !free.contains(&i) {
            assert_eq!(
                candidate.tiers[i].angle_deg, tier.angle_deg,
                "tier {i} is not free and must be untouched"
            );
        }
    }
}

/// [`candidate::build_free_angle_candidate`] rejects a candidate outright (returns
/// `None`, rather than clamping it back in bounds) the moment any single free
/// tier's proposed angle is unsafe relative to its own index offset -- the same
/// zero-crossing/vertical-bound gate [`candidate::candidate_angle_is_safe`] applies
/// to the coordinate stage's own candidates.
#[test]
fn build_free_angle_candidate_rejects_an_out_of_bounds_angle_in_any_position() {
    on_each(meet_derived(), rbc_445(), check_out_of_bounds_rejected);
}

fn check_out_of_bounds_rejected(design: &Design) {
    let free = free_tier_indices(design);
    let reference: Vec<f64> = free.iter().map(|&i| design.tiers[i].angle_deg).collect();
    assert_ne!(
        reference[0], 0.0,
        "fixture must exercise a real zero-crossing, not the always-safe authored-at-zero case"
    );
    // Cross zero on the first free tier only -- every other position keeps its own
    // index offset unchanged (a safe, zero-delta "move").
    let mut angles = reference.clone();
    angles[0] = -reference[0].signum() * 0.5;
    assert!(
        candidate::build_free_angle_candidate(
            design,
            &free,
            &reference,
            &angles,
            &SearchSpace::default()
        )
        .is_none(),
        "a single unsafe axis must reject the whole candidate point"
    );
}
