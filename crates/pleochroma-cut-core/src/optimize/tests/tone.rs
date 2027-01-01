//! Tests for the face-up tone objective: [`super::super::ToneGoal`], the two tone presets,
//! and the tone every `Full` scoring reports.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, FaceUpTone, ObjectiveFidelity, ObjectivePreset,
        ObjectiveWeights, OptimizeCandidate, OptimizeConfig, OptimizeOptions, OptimizeResult,
        ScoringSetup, SearchHooks, ToneGoal, materialize_candidate, optimize_design_with,
        score_finished_design,
    },
    fixtures::{rbc_445, tone_bits},
    stand_ins::{meet_derived, on_each},
    trace,
};
use crate::design::Design;
use pleochroma::optics::{
    materials::{GemMaterial, body_color::BODY_COLOR_PRESETS},
    raytracer::LightingPreset,
};

fn tone(l_star: f32, chroma: f32) -> FaceUpTone {
    FaceUpTone {
        l_star,
        chroma,
        ..FaceUpTone::NONE
    }
}

/// A tone that could not be taken reaches the optimizer's result as `None` (the editor
/// and the CLI print it as unavailable), never as a black swatch, and a weighted run scores it
/// the worst tone loss; an unweighted run is not affected.
#[test]
fn an_unavailable_tone_is_none_and_scores_the_worst_loss() {
    use super::super::candidate::tone_and_loss;
    use pleochroma::observation::{Observation, ObservationReason, ObservationStatus};
    let unavailable = Observation::<FaceUpTone>::unavailable(ObservationReason::NonFinite, 1);
    let weighted = ObjectiveWeights {
        tone_weight: 1.0,
        ..ObjectiveWeights::default()
    };
    let (shown, loss) = tone_and_loss(&weighted, unavailable);
    assert_eq!(shown, None);
    assert_eq!(loss.to_bits(), 100.0f32.to_bits());
    let (shown, loss) = tone_and_loss(&ObjectiveWeights::default(), unavailable);
    assert_eq!((shown, loss.to_bits()), (None, 0.0f32.to_bits()));
    let measured = Observation {
        value: Some(tone(80.0, 5.0)),
        coverage: pleochroma::observation::ObservationCoverage::new(
            ObservationStatus::Measured,
            1,
            1,
        ),
    };
    let (shown, loss) = tone_and_loss(&weighted, measured);
    assert_eq!(shown, Some(tone(80.0, 5.0)));
    assert!((loss - weighted.tone_goal.loss_pct(&tone(80.0, 5.0))).abs() < 1e-6);
}

fn blue_quartz() -> GemMaterial {
    GemMaterial::by_name("Quartz")
        .expect("Quartz resolves")
        .with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb)
}

fn config(weights: ObjectiveWeights, max_evaluations: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights,
        seed: 0,
        max_evaluations,
        ..OptimizeConfig::default()
    }
}

fn run(design: &Design, material: &GemMaterial, config: &OptimizeConfig) -> OptimizeResult {
    optimize_design_with(
        design,
        material,
        config,
        &OptimizeOptions::default(),
        &SearchHooks::default(),
    )
    .expect("the design must solve")
}

/// The face-up tone of `candidate` applied to `design`, measured afresh at `Full` under the
/// run's canonical lighting: a figure the gate that kept the candidate did not produce.
fn applied_tone(
    design: &Design,
    candidate: &OptimizeCandidate,
    material: &GemMaterial,
    weights: &ObjectiveWeights,
) -> FaceUpTone {
    let (applied, _, _) = materialize_candidate(design, candidate)
        .expect("a candidate applies to the design it was computed from");
    let solved = applied.solve().expect("the applied design solves");
    let planes = applied.planes_from_solved(&solved);
    score_finished_design(
        &applied,
        &solved,
        &planes,
        material,
        ScoringSetup {
            weights,
            fidelity: ObjectiveFidelity::Full,
            lighting: CANONICAL_LIGHTING_PRESET,
        },
        None,
    )
    .tone
    .expect("a Full scoring reports the tone")
}

#[test]
fn a_tone_weight_of_zero_changes_nothing() {
    on_each(meet_derived(), rbc_445(), check_zero_tone_weight);
}

fn check_zero_tone_weight(design: &Design) {
    let weights = ObjectiveWeights::default();
    assert_eq!(weights.tone_weight, 0.0);
    let material = GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    let result = run(design, &material, &config(weights, 40));
    let outcome = &result.outcome;
    assert!(outcome.evaluations > 0, "the run searched");
    assert!(
        !result.candidates.is_empty(),
        "the run keeps a candidate, so the loop below checks something"
    );
    assert_eq!(
        outcome.before_score.to_bits(),
        weights
            .score_with_yield(&outcome.before, outcome.before_yield_loss_pct)
            .to_bits()
    );
    for candidate in &result.candidates {
        assert_eq!(
            candidate.score.to_bits(),
            weights
                .score_with_yield(&candidate.after, candidate.yield_loss_pct)
                .to_bits(),
            "an unweighted tone must not touch a candidate's score"
        );
        assert!(candidate.tone.is_some(), "the tone is always reported");
    }
    assert_eq!(result.tone_goal, None);
    assert!(result.tone_before.is_some(), "the tone is always reported");
}

#[test]
fn the_losses_have_the_right_polarity() {
    let lighter = |l_star: f32| ToneGoal::Lighter.loss_pct(&tone(l_star, 10.0));
    assert!(lighter(80.0) < lighter(60.0));
    assert!(lighter(60.0) < lighter(20.0));
    let deeper = |chroma: f32| ToneGoal::Deeper.loss_pct(&tone(50.0, chroma));
    assert!(deeper(60.0) < deeper(30.0));
    assert!(deeper(30.0) < deeper(5.0));
    assert_eq!(deeper(100.0).to_bits(), deeper(140.0).to_bits());
    assert_eq!(deeper(140.0), 0.0);
    assert_eq!(ToneGoal::default(), ToneGoal::Lighter);
    assert_eq!(ToneGoal::Lighter.label(), "lighter");
    assert_eq!(ToneGoal::Deeper.label(), "deeper");
}

#[test]
fn the_tone_gate_rejects_a_move_against_the_goal() {
    let start = tone(50.0, 40.0);
    // Deeper: chroma must not drop; lightness is irrelevant.
    assert!(ToneGoal::Deeper.not_worse(&start, &tone(20.0, 40.0)));
    assert!(ToneGoal::Deeper.not_worse(&start, &tone(50.0, 45.0)));
    assert!(!ToneGoal::Deeper.not_worse(&start, &tone(50.0, 39.0)));
    // Lighter: L* must not drop; chroma is irrelevant.
    assert!(ToneGoal::Lighter.not_worse(&start, &tone(50.0, 5.0)));
    assert!(ToneGoal::Lighter.not_worse(&start, &tone(60.0, 40.0)));
    assert!(!ToneGoal::Lighter.not_worse(&start, &tone(49.0, 40.0)));
    // NaN never passes.
    assert!(!ToneGoal::Deeper.not_worse(&start, &tone(50.0, f32::NAN)));
}

#[test]
fn score_with_tone_blends_the_fifth_term() {
    let components = super::super::ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 20.0,
        tilt_brilliance_pct: 70.0,
    };
    let off = ObjectiveWeights::default();
    assert_eq!(
        off.score_with_tone(&components, 15.0, 80.0).to_bits(),
        off.score_with_yield(&components, 15.0).to_bits()
    );
    let on = ObjectiveWeights {
        tone_weight: 3.0,
        ..off
    };
    let low = on.score_with_tone(&components, 15.0, 10.0);
    let high = on.score_with_tone(&components, 15.0, 90.0);
    assert!(low < high);
}

#[test]
fn lighten_dark_rough_ends_no_darker_than_it_starts() {
    on_each(meet_derived(), rbc_445(), check_lighten_dark);
}

fn check_lighten_dark(design: &Design) {
    let dark = blue_quartz().with_absorption_path_scale(3.0);
    let weights = ObjectivePreset::LightenDark.weights();
    let result = run(design, &dark, &config(weights, 80));
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert_eq!(result.tone_goal, Some(ToneGoal::Lighter));
    let before = result.tone_before.expect("the start is toned");
    assert!(
        before.l_star < 99.0,
        "the start has lightness to gain: {}",
        before.l_star
    );
    assert!(
        !result.candidates.is_empty(),
        "the run keeps a candidate, so the loop below checks something"
    );
    // Every candidate, measured afresh on the applied design, ends no darker than the start.
    for kept in &result.candidates {
        let after = applied_tone(design, kept, &dark, &weights);
        assert!(
            after.l_star >= before.l_star - 1e-3,
            "L* went from {} to {}",
            before.l_star,
            after.l_star
        );
    }
}

#[test]
fn intensify_pale_rough_ends_no_paler_than_it_starts() {
    on_each(meet_derived(), rbc_445(), check_intensify_pale);
}

fn check_intensify_pale(design: &Design) {
    let [r, g, b] = BODY_COLOR_PRESETS[1].absorption_rgb;
    let pale = GemMaterial::by_name("Quartz")
        .expect("Quartz resolves")
        .with_body_color([r * 0.15, g * 0.15, b * 0.15]);
    let weights = ObjectivePreset::IntensifyPale.weights();
    trace::clear();
    let result = run(design, &pale, &config(weights, 80));
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert_eq!(result.tone_goal, Some(ToneGoal::Deeper));
    let before = result.tone_before.expect("the start is toned");
    assert!(before.chroma > 0.0, "the pale rough has a color to deepen");
    assert!(
        !result.candidates.is_empty(),
        "the run keeps a candidate, so the loop below checks something: {} evaluations, start \
         score {}, figures {:?}, tone {before:?}, end score {}, diagnostics {:?}\n{}",
        result.outcome.evaluations,
        result.outcome.before_score,
        result.outcome.before,
        result.outcome.after_score,
        result.outcome.provenance.as_ref().map(|p| &p.diagnostics),
        trace::render()
    );
    // Every candidate, measured afresh on the applied design, ends no paler than the start.
    for kept in &result.candidates {
        let after = applied_tone(design, kept, &pale, &weights);
        assert!(
            after.chroma >= before.chroma - 1e-3,
            "C* went from {} to {}",
            before.chroma,
            after.chroma
        );
    }
}

#[test]
fn presets_round_trip_and_match() {
    assert_eq!(ObjectivePreset::ALL.len(), 7);
    assert_eq!(ObjectivePreset::from_index(5), ObjectivePreset::LightenDark);
    assert_eq!(
        ObjectivePreset::from_index(6),
        ObjectivePreset::IntensifyPale
    );
    assert_eq!(ObjectivePreset::LightenDark.index(), 5);
    assert_eq!(ObjectivePreset::IntensifyPale.index(), 6);
    assert_eq!(
        ObjectivePreset::matching(&ObjectivePreset::LightenDark.weights()),
        Some(ObjectivePreset::LightenDark)
    );
    assert_eq!(
        ObjectivePreset::matching(&ObjectivePreset::IntensifyPale.weights()),
        Some(ObjectivePreset::IntensifyPale)
    );
    assert_ne!(
        ObjectivePreset::LightenDark.label(),
        ObjectivePreset::IntensifyPale.label()
    );
    assert_ne!(
        ObjectivePreset::LightenDark.description(),
        ObjectivePreset::IntensifyPale.description()
    );
    let lighten = ObjectivePreset::LightenDark.weights();
    assert_eq!(
        (lighten.tone_weight, lighten.tone_goal),
        (3.0, ToneGoal::Lighter)
    );
    let intensify = ObjectivePreset::IntensifyPale.weights();
    assert_eq!(
        (intensify.tone_weight, intensify.tone_goal),
        (3.0, ToneGoal::Deeper)
    );
}

#[test]
fn the_tone_follows_the_runs_lighting_preset() {
    on_each(meet_derived(), rbc_445(), check_tone_lighting);
}

fn check_tone_lighting(design: &Design) {
    let material = blue_quartz();
    let measure = |material: &GemMaterial, lighting: LightingPreset| {
        let config = OptimizeConfig {
            lighting,
            polish_start_step_deg: None,
            ..config(ObjectiveWeights::default(), 0)
        };
        run(design, material, &config)
    };
    let daylight = measure(&material, LightingPreset::Daylight);
    let incandescent = measure(&material, LightingPreset::Incandescent);
    assert_eq!(daylight.lighting, LightingPreset::Daylight);
    assert_eq!(incandescent.lighting, LightingPreset::Incandescent);
    let (d, i) = (
        daylight.tone_before.expect("toned"),
        incandescent.tone_before.expect("toned"),
    );
    assert_ne!(
        (d.l_star.to_bits(), d.chroma.to_bits()),
        (i.l_star.to_bits(), i.chroma.to_bits()),
        "a coloured stone is toned under the preset's own light"
    );
    let again = measure(&material, LightingPreset::Daylight);
    assert_eq!(tone_bits(&again.tone_before.expect("toned")), tone_bits(&d));

    for lighting in [LightingPreset::Daylight, LightingPreset::Incandescent] {
        let clear = measure(&GemMaterial::diamond(), lighting)
            .tone_before
            .expect("toned");
        assert!(clear.l_star > 99.5, "{lighting:?}: L* {}", clear.l_star);
        assert!(clear.chroma < 0.5, "{lighting:?}: C* {}", clear.chroma);
    }
}
