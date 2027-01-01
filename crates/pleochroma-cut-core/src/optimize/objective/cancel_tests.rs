//! The cancellable `Full` scoring is the ungated one when nothing cancels, and stops early
//! (with nothing scored) when something does.

use super::*;
use crate::optimize::{
    scored_stone::ScoredStone,
    tests::fixtures::{brilliant, component_bits as bits},
};
use pleochroma::{color::metrics::total_evaluations, geometry::meet_solver::SolvedTier};
use std::cell::Cell;

/// The brilliant's solved tiers and planes: the stone every test here scores (as diamond).
fn solved_planes() -> (Vec<SolvedTier>, Vec<(DVec3, f64)>) {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    (solved, planes)
}

/// A stone with no planes has no reading, so neither fidelity scores its placeholder figures
/// (85 % brilliance, 5 % windowing) as if they were a measurement: the components are zero.
#[test]
fn a_stone_with_no_planes_scores_no_placeholder_figures() {
    let stone =
        FinishedStone::polished(pleochroma::geometry::tool::StoneGeometry::planes_only(&[]));
    for fidelity in [ObjectiveFidelity::Fast, ObjectiveFidelity::Full] {
        let scored = evaluate_objective_finished(stone, &GemMaterial::diamond(), fidelity);
        assert_eq!(
            bits(&scored),
            bits(&ObjectiveComponents {
                windowing_pct: 0.0,
                extinction_pct: 0.0,
                tilt_brilliance_pct: 0.0,
            }),
            "{fidelity:?}"
        );
    }
}

#[test]
fn a_cancellable_full_scoring_that_never_cancels_is_the_ungated_scoring_bit_for_bit() {
    let design = brilliant();
    let (solved, planes) = solved_planes();
    let stone = ScoredStone::of(&design, &solved, &planes);
    let material = GemMaterial::diamond();

    let ungated = evaluate_objective_finished(
        FinishedStone::polished(stone.geometry()),
        &material,
        ObjectiveFidelity::Full,
    );
    let gated = evaluate_objective_finished_cancellable(
        stone.finished(),
        &material,
        ObjectiveFidelity::Full,
        None,
        &|| false,
    )
    .expect("the workers start")
    .expect("nothing cancelled");
    assert_eq!(bits(&gated), bits(&ungated));
}

#[test]
fn the_cancellable_fast_scoring_ignores_the_flag_and_equals_the_plain_one() {
    let design = brilliant();
    let (solved, planes) = solved_planes();
    let stone = ScoredStone::of(&design, &solved, &planes);
    let material = GemMaterial::diamond();

    let plain = evaluate_objective_with_observed_tone_finished_threaded(
        FinishedStone::polished(stone.geometry()),
        &material,
        ObjectiveFidelity::Fast,
        LightingPreset::Daylight,
        None,
    );
    let cancellable = evaluate_objective_with_tone_finished_cancellable(
        stone.finished(),
        &material,
        ObjectiveFidelity::Fast,
        LightingPreset::Daylight,
        None,
        &|| true,
    )
    .expect("the workers start")
    .expect("Fast is one pose and is not cancellable");
    assert_eq!(bits(&cancellable.0), bits(&plain.0));
    assert_eq!(cancellable.1, plain.1);
}

#[test]
fn a_cancel_that_rises_after_the_first_look_stops_the_sweep_early() {
    let design = brilliant();
    let (solved, planes) = solved_planes();
    let stone = ScoredStone::of(&design, &solved, &planes);
    let material = GemMaterial::diamond();

    let looks = Cell::new(0_usize);
    let cancel_from_the_second_look = || {
        looks.set(looks.get() + 1);
        looks.get() > 1
    };
    let scored = evaluate_objective_finished_cancellable(
        stone.finished(),
        &material,
        ObjectiveFidelity::Full,
        None,
        &cancel_from_the_second_look,
    )
    .expect("the workers start");
    assert!(scored.is_none(), "a stopped sweep scores nothing");
    assert!(
        looks.get() < total_evaluations(),
        "the sweep asked {} times of {} poses: it ran on after the stop",
        looks.get(),
        total_evaluations()
    );
}

#[test]
fn a_full_tone_scoring_that_is_already_cancelled_runs_no_sweep() {
    let design = brilliant();
    let (solved, planes) = solved_planes();
    let stone = ScoredStone::of(&design, &solved, &planes);
    let material = GemMaterial::diamond();

    let before = full_sweep_runs::count();
    let scored = evaluate_objective_with_tone_finished_cancellable(
        stone.finished(),
        &material,
        ObjectiveFidelity::Full,
        LightingPreset::Daylight,
        None,
        &|| true,
    )
    .expect("the workers start");
    assert!(scored.is_none());
    assert_eq!(full_sweep_runs::count(), before);
}
