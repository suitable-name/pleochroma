//! The configured lighting lights the face-up tone and nothing else.

use crate::{
    design::{Design, TierFrosting},
    edit::Edit,
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability},
    optimize::{
        CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, CANONICAL_LIGHTING_PRESET, ObjectiveFidelity,
        ObjectiveWeights, OptimizeConfig, OptimizeOptions, ScoringSetup, SearchHooks, ToneGoal,
        candidate::{self, ScoredStone},
        canonical_environment, optimize_design_with,
        options::{PatternGoal, PatternTerm},
        pattern_term::pattern_penalty,
        score_finished_design,
        tests::fixtures::{brilliant, component_bits},
    },
};
use pleochroma::{
    color::metrics::{
        FaceUpTone, FinishedStone, MetricsWanted, PatternRequest, SCREEN_GRID,
        evaluate_gem_optical_metrics_with_tone_finished_core, evaluate_pose_figures,
        evaluate_screening_metrics_with_tone_finished, metric_sky,
    },
    optics::{
        materials::{GemMaterial, body_color::BODY_COLOR_PRESETS},
        raytracer::{LightingPreset, camera::FACE_UP_PITCH},
    },
};
use std::sync::atomic::AtomicBool;

/// The other lighting of every comparison: an illuminant and a rig that are not the standard's.
const OTHER: LightingPreset = LightingPreset::Incandescent;

fn blue_quartz() -> GemMaterial {
    GemMaterial::by_name("Quartz")
        .expect("Quartz resolves")
        .with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb)
}

/// A polished, a frosted and a concave design.
fn designs() -> [(&'static str, Design); 3] {
    let mut frosted = brilliant();
    let frosting = Some(TierFrosting::Tier);
    frosted
        .apply_edit(Edit::SetTierFrosting { index: 5, frosting })
        .expect("the pavilion main exists");
    [
        ("polished", brilliant()),
        ("frosted", frosted),
        ("concave", Design::concave_fixture()),
    ]
}

/// Weights with the three optical terms at 1 and the tone term at `tone_weight`.
fn weights(tone_weight: f32) -> ObjectiveWeights {
    ObjectiveWeights {
        windowing: 1.0,
        extinction: 1.0,
        tilt_brilliance: 1.0,
        yield_weight: 0.0,
        tone_weight,
        tone_goal: ToneGoal::Lighter,
    }
}

fn term() -> PatternTerm {
    PatternTerm {
        goal: PatternGoal::SmallTiltWindow,
        weight: 10.0,
        request: PatternRequest::screening(),
    }
}

/// The `Fast` score the search gives the unchanged `design`.
fn candidate_score(
    design: &Design,
    weights: &ObjectiveWeights,
    pattern_term: Option<PatternTerm>,
    lighting: LightingPreset,
) -> f32 {
    let solved = design.solve().expect("the design solves");
    let baseline = candidate::BaselineWarningCounts::count(&check_manufacturability(
        design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let material = blue_quartz();
    let scoring = candidate::Scoring {
        pattern_term,
        ..candidate::Scoring::for_test(
            &material,
            weights,
            &baseline,
            lighting,
            None,
            None,
            candidate::preform_volume(design),
        )
    };
    match candidate::evaluate_candidate(design, &scoring) {
        candidate::CandidateOutcome::Accepted { score, .. } => score,
        candidate::CandidateOutcome::Rejected => {
            panic!("the unchanged design is accepted under {lighting:?}")
        }
    }
}

/// C14/01: the components of a stone are the same bits under every configured lighting, on the
/// plain and the cancellable path, with and without a tone weight; the tone moves. Fails when
/// the configured preset reaches the rating.
#[test]
fn the_configured_lighting_preset_moves_only_the_tone_term() {
    assert_eq!(
        OptimizeConfig::default().lighting,
        CANONICAL_LIGHTING_PRESET
    );
    let material = blue_quartz();
    let down = AtomicBool::new(false);
    let mut cases = 0;
    for (name, design) in designs() {
        let solved = design.solve().expect("the design solves");
        let planes = design.planes_from_solved(&solved);
        let stone = ScoredStone::of(&design, &solved, &planes);
        let full = [(weights(0.0), ObjectiveFidelity::Full)];
        let fast = [0.0, 3.0].map(|tone| (weights(tone), ObjectiveFidelity::Fast));
        // The sweep of the polished stone only: it is the slow one.
        let extra = full.into_iter().filter(|_| name == "polished");
        for (weights, fidelity) in fast.into_iter().chain(extra) {
            let plain = |lighting| {
                candidate::measure_with_tone(
                    stone.finished(),
                    &material,
                    &weights,
                    fidelity,
                    lighting,
                )
            };
            let gated = |lighting| {
                candidate::measure_with_tone_cancellable(
                    stone.finished(),
                    &material,
                    &weights,
                    fidelity,
                    lighting,
                    Some(&down),
                )
                .expect("the workers start")
                .expect("nothing cancels")
            };
            let case = format!("{name} {fidelity:?} tone {}", weights.tone_weight);
            let (standard, other) = (plain(CANONICAL_LIGHTING_PRESET), plain(OTHER));
            assert_eq!(
                component_bits(&standard.0),
                component_bits(&other.0),
                "{case}"
            );
            assert_eq!(gated(CANONICAL_LIGHTING_PRESET), standard, "{case}");
            assert_eq!(gated(OTHER), other, "{case}");
            if fidelity == ObjectiveFidelity::Full || weights.tone_weight > 0.0 {
                assert!(standard.1.is_some() && other.1.is_some(), "{case}");
                assert_ne!(standard.1, other.1, "{case}: the tone is lit");
            } else {
                assert_eq!((standard.1, other.1), (None, None), "{case}");
            }
            cases += 1;
        }
    }
    assert_eq!(cases, 7);
}

/// C14/02: with a tone weight of zero every score is the same bits under every configured
/// lighting, with the pattern term off and on. Fails when the preset reaches the rating or the
/// small-tilt window of the pattern term.
#[test]
fn a_tone_weight_of_zero_gives_one_score_under_every_lighting() {
    let weights = weights(0.0);
    let mut paid = 0;
    for (name, design) in designs() {
        let scores = [None, Some(term())].map(|pattern| {
            let under = |lighting| candidate_score(&design, &weights, pattern, lighting).to_bits();
            let standard = under(CANONICAL_LIGHTING_PRESET);
            for lighting in [OTHER, LightingPreset::RingLights] {
                assert_eq!(under(lighting), standard, "{name} {lighting:?} {pattern:?}");
            }
            standard
        });
        paid += usize::from(scores[0] != scores[1]);
    }
    assert!(
        paid > 0,
        "premise: the pattern term costs a stone something"
    );

    // `Full`, on the cancellable path of a run, with the pattern term.
    let down = AtomicBool::new(false);
    let options = OptimizeOptions {
        pattern_term: Some(term()),
        ..OptimizeOptions::default()
    };
    let started = |lighting| {
        let config = OptimizeConfig {
            weights,
            lighting,
            max_evaluations: 0,
            polish_start_step_deg: None,
            ..OptimizeConfig::default()
        };
        let hooks = SearchHooks {
            cancel: Some(&down),
            ..SearchHooks::default()
        };
        optimize_design_with(&brilliant(), &blue_quartz(), &config, &options, &hooks)
            .expect("the brilliant optimizes")
            .outcome
            .before_score
            .to_bits()
    };
    assert_eq!(started(OTHER), started(CANONICAL_LIGHTING_PRESET));
}

/// The score of equal unit weights and a tone weight of 3, written out: the loss of windowing
/// and extinction as they are, of brilliance from 100 and of the tone as `100 - L*`.
fn by_hand(components: [f32; 3], tone: &FaceUpTone) -> f64 {
    let [windowing, extinction, brilliance] = components.map(f64::from);
    let tone_loss = 100.0 - f64::from(tone.l_star).clamp(0.0, 100.0);
    3.0_f64.mul_add(tone_loss, windowing + extinction + (100.0 - brilliance)) / 6.0
}

/// The table-up figures of `stone` under the standard on the screening grid, traced as pose
/// figures: windowing, extinction and brilliance.
fn standard_pose(stone: FinishedStone<'_>) -> [f32; 3] {
    let (sky, head) = metric_sky(&canonical_environment()).expect("the standard has a sky");
    let figures = evaluate_pose_figures(
        stone,
        &blue_quartz(),
        (0.0, FACE_UP_PITCH),
        SCREEN_GRID,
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
}

/// C14/03: with a positive tone weight the total under each lighting is the standard's optical
/// components plus the tone loss of that lighting, written out by hand, with the pattern term
/// off and on. Fails when the components or the pattern term follow the lighting, or the tone
/// does not.
#[test]
fn tone_weight_controls_score_change() {
    let material = blue_quartz();
    let weights = weights(3.0);
    let down = AtomicBool::new(false);
    for (name, design) in designs() {
        let solved = design.solve().expect("the design solves");
        let planes = design.planes_from_solved(&solved);
        let stone = ScoredStone::of(&design, &solved, &planes);
        let components = standard_pose(stone.finished());
        let pattern = pattern_penalty(Some(term()), stone.finished(), &material, None)
            .expect("not cancelled");
        let totals = [CANONICAL_LIGHTING_PRESET, OTHER].map(|lighting| {
            let tone = evaluate_screening_metrics_with_tone_finished(
                stone.finished(),
                &material,
                0.0,
                FACE_UP_PITCH,
                lighting.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH),
            )
            .1
            .value
            .expect("the tone is measured");
            let expected = by_hand(components, &tone);
            let case = format!("{name} {lighting:?}");
            let close = |score: f32, expected: f64| (f64::from(score) - expected).abs() < 1e-3;

            let setup = ScoringSetup {
                weights: &weights,
                fidelity: ObjectiveFidelity::Fast,
                lighting,
            };
            let plain =
                score_finished_design(&design, &solved, &planes, &material, setup, None).score;
            assert!(close(plain, expected), "{case}: {plain} {expected}");

            let (gated, _, loss) = candidate::measure_with_tone_cancellable(
                stone.finished(),
                &material,
                &weights,
                ObjectiveFidelity::Fast,
                lighting,
                Some(&down),
            )
            .expect("the workers start")
            .expect("Fast is not cancellable");
            let read = [
                gated.windowing_pct,
                gated.extinction_pct,
                gated.tilt_brilliance_pct,
            ];
            assert_eq!(
                read.map(f32::to_bits),
                components.map(f32::to_bits),
                "{case}"
            );
            assert!((loss - (100.0 - tone.l_star.clamp(0.0, 100.0))).abs() < 1e-4);

            let with_term = candidate_score(&design, &weights, Some(term()), lighting);
            let total = expected + f64::from(pattern);
            assert!(close(with_term, total), "{case}: {with_term} {total}");
            expected
        });
        assert!(
            (totals[0] - totals[1]).abs() > 0.05,
            "premise: {name}: the two tones differ: {totals:?}"
        );
    }
}

/// C14/03: the same total at `Full`, on the cancellable path of a run: the components of the
/// start do not move with the lighting and its score is the formula with that lighting's tone.
/// Fails as above.
#[test]
fn the_full_start_score_is_the_formula_with_the_lit_tone() {
    let material = blue_quartz();
    let weights = weights(3.0);
    let down = AtomicBool::new(false);
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let stone = ScoredStone::of(&design, &solved, &planes);
    let starts = [CANONICAL_LIGHTING_PRESET, OTHER].map(|lighting| {
        let config = OptimizeConfig {
            weights,
            lighting,
            max_evaluations: 0,
            polish_start_step_deg: None,
            ..OptimizeConfig::default()
        };
        let hooks = SearchHooks {
            cancel: Some(&down),
            ..SearchHooks::default()
        };
        let outcome = optimize_design_with(
            &design,
            &material,
            &config,
            &OptimizeOptions::default(),
            &hooks,
        )
        .expect("the brilliant optimizes")
        .outcome;
        let tone = evaluate_gem_optical_metrics_with_tone_finished_core(
            stone.finished(),
            &material,
            0.0,
            FACE_UP_PITCH,
            lighting.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH),
        )
        .1
        .value
        .expect("the tone is measured");
        let start = outcome.before;
        let expected = by_hand(
            [
                start.windowing_pct,
                start.extinction_pct,
                start.tilt_brilliance_pct,
            ],
            &tone,
        );
        let got = f64::from(outcome.before_score);
        assert!(
            (got - expected).abs() < 1e-3,
            "{lighting:?}: {got} {expected}"
        );
        component_bits(&start)
    });
    assert_eq!(starts[0], starts[1]);
}
