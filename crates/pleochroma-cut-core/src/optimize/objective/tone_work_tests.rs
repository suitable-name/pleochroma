//! Which scorings trace the face-up tone and the tilt sweep, how each goal reads a tone, and
//! that a stopped scoring is not a measured zero.

use super::*;
use crate::optimize::candidate::measure_with_tone_cancellable;
use std::{cell::Cell, sync::atomic::AtomicBool};

/// A closed ten-facet-plus-girdle stone: a table, four crown facets at 34.5 degrees, a square
/// girdle and four pavilion facets at 41 degrees.
fn small_stone() -> Vec<GpuFacetPlane> {
    let (crown_sin, crown_cos) = 34.5_f64.to_radians().sin_cos();
    let (pavilion_sin, pavilion_cos) = 41.0_f64.to_radians().sin_cos();
    let mut planes = vec![(DVec3::Y, 0.32)];
    for side in [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z] {
        planes.push((side * crown_sin + DVec3::Y * crown_cos, 0.59));
        planes.push((side, 1.0));
        planes.push((side * pavilion_sin - DVec3::Y * pavilion_cos, 0.67));
    }
    let gpu = to_gpu_planes(&planes);
    assert_eq!(gpu.len(), 13, "every plane of the fixture converts");
    gpu
}

fn weights(tone_weight: f32, tone_goal: ToneGoal) -> ObjectiveWeights {
    ObjectiveWeights {
        tone_weight,
        tone_goal,
        ..ObjectiveWeights::default()
    }
}

fn zero() -> ObjectiveComponents {
    ObjectiveComponents {
        windowing_pct: 0.0,
        extinction_pct: 0.0,
        tilt_brilliance_pct: 0.0,
    }
}

/// The tone traces and `Full` sweeps this thread has run.
fn work() -> (usize, usize) {
    (tone_traces::count(), full_sweep_runs::count())
}

/// `Lighter` reads `L*` and `Deeper` reads chroma, clamped to `0..=100`,
/// with NaN the worst. It fails when a goal always reads `L*`.
#[test]
fn each_goal_reads_its_own_figure_as_lightness_and_chroma_move_apart() {
    let tone = |l_star: f32, chroma: f32| FaceUpTone {
        l_star,
        chroma,
        ..FaceUpTone::NONE
    };
    // (L*, chroma, loss for Lighter, loss for Deeper)
    for (l_star, chroma, lighter, deeper) in [
        (80.0, 20.0, 20.0, 80.0),
        (60.0, 50.0, 40.0, 50.0),
        (120.0, -5.0, 0.0, 100.0),
        (-5.0, 120.0, 100.0, 0.0),
        (f32::NAN, 30.0, 100.0, 70.0),
        (30.0, f32::NAN, 70.0, 100.0),
    ] {
        let measured = tone(l_star, chroma);
        let got = (
            ToneGoal::Lighter.loss_pct(&measured),
            ToneGoal::Deeper.loss_pct(&measured),
        );
        assert!(
            (got.0 - lighter).abs() < 1e-6 && (got.1 - deeper).abs() < 1e-6,
            "L* {l_star}, C* {chroma}: {got:?}"
        );
    }
}

/// The tone is traced for `Full` and for a weighted `Fast`, the sweep for
/// `Full` alone; a raised flag stops `Full` before either and leaves `Fast` alone. It fails
/// when the unweighted `Fast` shortcut traces a tone, or a cancelled `Full` scores zeros.
#[test]
fn the_tone_and_the_sweep_are_traced_only_where_fidelity_and_weight_ask_for_them() {
    let planes = small_stone();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let material = GemMaterial::diamond();
    let down = AtomicBool::new(false);
    let raised = AtomicBool::new(true);
    let run = |fidelity, tone_weight, cancel: Option<&AtomicBool>| {
        let before = work();
        let scored = measure_with_tone_cancellable(
            stone,
            &material,
            &weights(tone_weight, ToneGoal::Lighter),
            fidelity,
            LightingPreset::Daylight,
            cancel,
        )
        .expect("the workers start");
        let after = work();
        (scored, (after.0 - before.0, after.1 - before.1))
    };

    // (fidelity, tone weight, tone traces, sweeps)
    let cases = [
        (ObjectiveFidelity::Fast, 0.0, 0, 0),
        (ObjectiveFidelity::Fast, 1.0, 1, 0),
        (ObjectiveFidelity::Full, 0.0, 1, 1),
        (ObjectiveFidelity::Full, 1.0, 1, 1),
    ];
    assert_eq!(cases.len(), 4);
    for (fidelity, tone_weight, traces, sweeps) in cases {
        let (plain, plain_work) = run(fidelity, tone_weight, None);
        let (flagged, flagged_work) = run(fidelity, tone_weight, Some(&down));
        let case = format!("{fidelity:?}, tone weight {tone_weight}");
        assert_eq!(plain_work, (traces, sweeps), "{case}");
        assert_eq!(flagged_work, (traces, sweeps), "{case}");
        assert_eq!(
            plain, flagged,
            "{case}: a flag that stays down changes nothing"
        );
        let (_, tone, loss) = plain.expect("nothing cancelled");
        assert_eq!(tone.is_some(), traces == 1, "{case}");
        let expected_loss = match tone {
            Some(tone) if tone_weight > 0.0 => 100.0 - tone.l_star.clamp(0.0, 100.0),
            _ => 0.0,
        };
        assert!((loss - expected_loss).abs() < 1e-6, "{case}: {loss}");

        let (stopped, stopped_work) = run(fidelity, tone_weight, Some(&raised));
        if fidelity == ObjectiveFidelity::Full {
            assert_eq!(stopped, None, "{case}: stopped is not a measured zero");
            assert_eq!(stopped_work, (0, 0), "{case}");
        } else {
            assert!(stopped.is_some(), "{case}: one pose is not cancellable");
            assert_eq!(stopped_work, (traces, 0), "{case}");
        }
    }
}

/// A cancel that rises inside the scoring, after the tone pose, gives no
/// figures although both traces had started. It fails when the interrupted sweep returns
/// components.
#[test]
fn a_cancel_inside_the_full_tone_scoring_scores_nothing() {
    let planes = small_stone();
    let looks = Cell::new(0_usize);
    let cancel_after_the_first_look = || {
        looks.set(looks.get() + 1);
        looks.get() > 1
    };
    let before = work();
    let scored = evaluate_objective_with_tone_finished_cancellable(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &GemMaterial::diamond(),
        ObjectiveFidelity::Full,
        LightingPreset::Daylight,
        None,
        &cancel_after_the_first_look,
    )
    .expect("the workers start");
    assert_eq!(scored, None);
    assert!(looks.get() > 1, "the sweep asked after the tone pose");
    let after = work();
    assert_eq!((after.0 - before.0, after.1 - before.1), (1, 1));
}

/// A stone with no geometry has no reading on the tone paths either: zero
/// components, no tone and, when weighted, the worst tone loss. It fails on the code that
/// passed the tracer's placeholder figures through the tone paths at `Fast`.
#[test]
fn a_stone_with_no_geometry_scores_no_placeholder_figures_with_a_tone() {
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&[]));
    let material = GemMaterial::diamond();
    let (plain, tone) = evaluate_objective_with_observed_tone_finished_threaded(
        stone,
        &material,
        ObjectiveFidelity::Fast,
        LightingPreset::Daylight,
        None,
    );
    assert_eq!(plain, zero());
    assert_eq!(tone.value, None);
    let down = AtomicBool::new(false);
    let (components, shown, loss) = measure_with_tone_cancellable(
        stone,
        &material,
        &weights(1.0, ToneGoal::Deeper),
        ObjectiveFidelity::Fast,
        LightingPreset::Daylight,
        Some(&down),
    )
    .expect("the workers start")
    .expect("one pose is not cancellable");
    assert_eq!(components, zero());
    assert_eq!(shown, None);
    assert_eq!(loss.to_bits(), 100.0_f32.to_bits());
}
