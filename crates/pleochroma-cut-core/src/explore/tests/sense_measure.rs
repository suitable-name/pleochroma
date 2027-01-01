//! Tests of the one measurement and the sensing, traced on the standard round brilliant. The
//! detectors on hand-made figures are in `sense.rs`.

use super::{brilliant, diamond, utility::healthy_inputs};
use crate::explore::{
    sense::{
        MeasuredFigures, SensedStone, detect, measure_stone, path_figures, reference_fire_index,
        sense_design,
    },
    types::{Region, WeaknessKind},
};
use pleochroma::{
    color::metrics::tilt_window_means,
    observation::{ObservationReason, ObservationStatus},
};

/// The brilliant solved and ready to measure.
fn brilliant_stone() -> SensedStone {
    let design = brilliant();
    let solved = design.solve().expect("the pinned brilliant solves");
    let planes = design.planes_from_solved(&solved);
    SensedStone::of(&design, &solved, &planes)
}

/// A sound stone does not have a mostly mirroring face.
#[test]
fn the_brilliant_in_diamond_has_no_face_wide_reflection() {
    let sensed = sense_design(&brilliant(), &diamond(), None, 30, None, &|| false)
        .expect("the brilliant senses");
    assert!(
        !sensed.weaknesses.iter().any(|weakness| {
            weakness.kind == WeaknessKind::ViewerReflection && weakness.region == Region::Face
        }),
        "{:?}",
        sensed.weaknesses
    );
}

#[test]
fn measuring_a_stone_gives_every_figure_and_is_repeatable() {
    let stone = brilliant_stone();
    let material = diamond();
    let measure = || measure_stone(stone.finished(), &material, 30, None, &|| false);
    let measured: MeasuredFigures = measure().expect("not cancelled");
    assert_eq!(measured.tilt.max_tilt_deg, 30);
    assert_eq!(measured.tilt.axes.len(), 4);
    assert!(measured.table_up.brilliance_pct > 0.0);
    assert!(
        measured.table_up.fire_and_scintillation_measured,
        "a full pass"
    );
    assert!(measured.pattern.face.lit_pct > 0.0);
    assert!(measured.pattern_second_grid.face.lit_pct > 0.0);
    assert!((0.0..=100.0).contains(&measured.dark_pocket_pct));
    assert_eq!(measure().expect("not cancelled"), measured);
}

#[test]
fn a_cancelled_measurement_gives_nothing() {
    let stone = brilliant_stone();
    assert!(measure_stone(stone.finished(), &diamond(), 30, None, &|| true).is_none());
}

#[test]
fn path_figures_add_the_derived_figures_and_keep_the_rest() {
    let stone = brilliant_stone();
    let material = diamond();
    let measured =
        measure_stone(stone.finished(), &material, 30, None, &|| false).expect("not cancelled");
    let shape = healthy_inputs().figures.shape;
    let figures = path_figures(measured.clone(), shape).expect("a complete measurement");
    assert_eq!(figures.table_up, measured.table_up);
    assert_eq!(figures.pattern, measured.pattern);
    assert_eq!(figures.pattern_second_grid, measured.pattern_second_grid);
    assert_eq!(
        figures.dark_pocket_pct.to_bits(),
        measured.dark_pocket_pct.to_bits()
    );
    assert_eq!(figures.tilt_rating_range_deg, 30);
    assert_eq!(figures.tilt_means, tilt_window_means(&measured.tilt));
    assert!(
        figures.small_tilt_windowing_pct.is_some(),
        "a 30 degree window holds 5 to 20"
    );
    assert_eq!(figures.shape, shape);
    assert_eq!(figures.tilt, measured.tilt);
}

#[test]
fn final_conversion_rejects_non_finite_and_invalid_pattern_figures_but_accepts_measured_zero() {
    let stone = brilliant_stone();
    let mut measured = measure_stone(stone.finished(), &diamond(), 30, Some(1), &|| false)
        .expect("the brilliant measures");
    let shape = healthy_inputs().figures.shape;
    let valid_face = measured.pattern.face;
    measured.pattern.face.dark_pct = f32::NAN;
    assert_eq!(
        path_figures(measured.clone(), shape),
        Err(ObservationStatus::Failed(ObservationReason::NonFinite))
    );
    measured.pattern.face.dark_pct = if valid_face.dark_pct > 50.0 {
        0.0
    } else {
        100.0
    };
    assert_eq!(
        path_figures(measured.clone(), shape),
        Err(ObservationStatus::Failed(ObservationReason::InvalidInput))
    );

    measured.pattern.face = valid_face;
    measured.table_up.windowing_pct = 0.0;
    for axis in &mut measured.tilt.axes {
        axis.windowing.fill(0.0);
    }
    let figures = path_figures(measured, shape).expect("a complete observation can be zero");
    assert_eq!(figures.table_up.windowing_pct.to_bits(), 0.0_f32.to_bits());
    assert_eq!(figures.tilt_means.windowing.to_bits(), 0.0_f32.to_bits());
    assert_eq!(figures.small_tilt_windowing_pct, Some([0.0; 4]));
}

#[test]
fn sensing_the_brilliant_is_the_measurement_plus_the_detectors() {
    let design = brilliant();
    let material = diamond();
    let sensed =
        sense_design(&design, &material, None, 30, None, &|| false).expect("the brilliant senses");
    assert_eq!(sensed.weaknesses, detect(&sensed.inputs));
    assert_eq!(sensed.inputs.figures.tilt_rating_range_deg, 30);
    assert_eq!(sensed.inputs.material.name, material.name);
    assert!(
        sensed.inputs.region_lightness.is_none(),
        "diamond does not absorb"
    );
    // The brilliant is its own reference stone, so its fire is never weak.
    assert_eq!(
        sensed.inputs.reference_fire_index,
        Some(sensed.inputs.figures.table_up.fire_index)
    );
    assert_eq!(
        sensed.inputs.reference_fire_index,
        reference_fire_index(&material)
    );
    assert!(
        !sensed
            .weaknesses
            .iter()
            .any(|weakness| weakness.kind == WeaknessKind::WeakFire)
    );
    // The rock stack and the full pass are the same ones `measure_stone` gives.
    let stone = brilliant_stone();
    let measured =
        measure_stone(stone.finished(), &material, 30, None, &|| false).expect("not cancelled");
    assert_eq!(sensed.inputs.figures.pattern, measured.pattern);
    assert_eq!(sensed.inputs.figures.table_up, measured.table_up);
    assert_eq!(sensed.inputs.figures.tilt, measured.tilt);
}

#[test]
fn a_cancelled_sensing_gives_nothing() {
    assert!(sense_design(&brilliant(), &diamond(), None, 30, None, &|| true).is_none());
}

#[test]
fn an_absorbing_stone_is_measured_with_its_region_lightness() {
    let material = diamond().with_body_color(
        pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb,
    );
    let stone = brilliant_stone();
    let measured =
        measure_stone(stone.finished(), &material, 30, None, &|| false).expect("not cancelled");
    let [center, mid, rim] = measured
        .region_lightness
        .expect("an absorbing stone is traced");
    assert!(
        [center, mid, rim]
            .iter()
            .all(|value| (0.0..=100.5).contains(value))
    );
    assert!(center <= rim + 1.0, "center {center}, rim {rim}");
    // The sensing carries the same numbers into the detectors' inputs.
    let sensed = sense_design(&brilliant(), &material, None, 30, None, &|| false).expect("senses");
    assert_eq!(sensed.inputs.region_lightness, measured.region_lightness);
}

#[test]
fn a_colorless_stone_has_no_region_lightness() {
    let stone = brilliant_stone();
    let measured =
        measure_stone(stone.finished(), &diamond(), 30, None, &|| false).expect("not cancelled");
    assert!(measured.region_lightness.is_none());
}
