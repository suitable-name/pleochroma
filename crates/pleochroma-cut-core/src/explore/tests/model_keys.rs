//! The figure model in the run key, and the grid each figure of a run is rated on.
//!
//! A screening score (the ranking of the candidates) is rated on the screening grid; the sensing
//! and the final figures, which are shown and stored, on the face-up grid. The expected figures
//! come from the pose figures under the standard sky and head, not from the screening entry
//! points.

use super::{
    brilliant, brilliant_base, diamond,
    search::{quick_config, quick_options},
};
use crate::{
    explore::{
        BaseAnalysis, EXPLORE_MODEL_VERSION,
        score::{ScreenKind, screen_design, small_tilt_pose},
        search::{run_cache_key_in_model, run_cache_key_on},
        sense::{SensedStone, measure_stone_observed},
        types::{ExploreConfig, ScoredOn, TableUpFigures},
    },
    optimize::canonical_environment,
};
use pleochroma::{
    color::metrics::{
        FACE_GRID, FIGURE_MODEL_VERSION, FinishedStone, Head, MetricsWanted, PROFILE_AZIMUTHS_DEG,
        SCREEN_GRID, STANDARD_HEAD_DEG, Sky, evaluate_pose_figures, small_tilt::small_tilt_camera,
    },
    optics::raytracer::LightingPreset,
};
use std::collections::BTreeSet;

/// The stone of the brilliant as the screening traces it.
fn sensed(base: &BaseAnalysis) -> SensedStone {
    SensedStone::of(&base.design, &base.solved, &base.planes)
}

/// The figures of one view under the standard on a grid of `grid` cells.
fn under_the_standard(
    stone: FinishedStone<'_>,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
) -> TableUpFigures {
    let observed = evaluate_pose_figures(
        stone,
        &diamond(),
        pose,
        grid,
        &Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
        wanted,
    );
    TableUpFigures::from(observed.into_display())
}

/// Brilliance, windowing and extinction of `figures`.
const fn triple(figures: &TableUpFigures) -> [f32; 3] {
    [
        figures.brilliance_pct,
        figures.windowing_pct,
        figures.extinction_pct,
    ]
}

/// The table-up camera of a screening score and of a measurement.
fn table_up() -> (f32, f32) {
    (0.0, 90.0_f32.to_radians())
}

/// The key of the brilliant's Quick run under the given models, scored at `place`.
fn key(models: (u32, u32), config: &ExploreConfig, place: &ScoredOn) -> u64 {
    run_cache_key_in_model(
        models,
        &brilliant(),
        &diamond(),
        None,
        config,
        &quick_options(),
        place,
    )
}

/// Fails when the run key does not name the figure model, so a run of the other model is
/// taken for this one, or when the lane count enters the key.
#[test]
fn a_run_of_another_figure_model_is_not_resumed() {
    let places = [
        ScoredOn::ThisComputer,
        ScoredOn::Worker("server".to_string()),
    ];
    let before = (1, EXPLORE_MODEL_VERSION);
    let current = (2, EXPLORE_MODEL_VERSION);
    for place in &places {
        let one_lane = key(current, &quick_config(1), place);
        assert_ne!(one_lane, key(before, &quick_config(1), place), "{place:?}");
        assert_eq!(one_lane, key(current, &quick_config(1), place), "{place:?}");
        assert_eq!(one_lane, key(current, &quick_config(4), place), "{place:?}");
    }
}

/// C14/02: a run rates under the standard and weighs no tone, so two runs that differ only in
/// the tone lighting are one result. Fails when the lighting is part of the key.
#[test]
fn the_tone_lighting_is_not_part_of_the_run_key() {
    let standard = quick_config(1);
    let lit = ExploreConfig {
        lighting: LightingPreset::Incandescent,
        ..standard
    };
    assert_ne!(lit.lighting, standard.lighting, "premise");
    for place in [
        ScoredOn::ThisComputer,
        ScoredOn::Worker("server".to_string()),
    ] {
        let models = (FIGURE_MODEL_VERSION, EXPLORE_MODEL_VERSION);
        assert_eq!(key(models, &lit, &place), key(models, &standard, &place), "{place:?}");
        // The control: a field that changes a result changes the key.
        let seeded = ExploreConfig {
            seed: standard.seed + 1,
            ..standard
        };
        assert_ne!(key(models, &seeded, &place), key(models, &standard, &place));
    }
}

/// Fails when the public key, this computer's or a server's, leaves out either model in use.
#[test]
fn model_keys_cover_both_screen_paths() {
    let config = quick_config(1);
    for place in [
        ScoredOn::ThisComputer,
        ScoredOn::Worker("server".to_string()),
    ] {
        let public = run_cache_key_on(
            &brilliant(),
            &diamond(),
            None,
            &config,
            &quick_options(),
            &place,
        );
        let current = (FIGURE_MODEL_VERSION, EXPLORE_MODEL_VERSION);
        let old_paths = (FIGURE_MODEL_VERSION, 3);
        let other_figures = (FIGURE_MODEL_VERSION + 1, EXPLORE_MODEL_VERSION);
        assert_eq!(public, key(current, &config, &place), "{place:?}");
        assert_ne!(public, key(old_paths, &config, &place), "{place:?}");
        assert_ne!(public, key(other_figures, &config, &place), "{place:?}");
    }
}

/// Each of the eight small-tilt poses is the pose figure of its own camera on the screening
/// grid under the standard. Fails when a pose is traced on the face-up grid, under another sky
/// or head, or from another camera.
#[test]
fn the_small_tilt_poses_are_screening_ratings_under_the_standard() {
    let base = brilliant_base();
    let held = sensed(&base);
    let mut cameras = BTreeSet::new();
    let mut grids_differ = false;
    for tilt in [10.0_f32, 20.0] {
        for azimuth in PROFILE_AZIMUTHS_DEG {
            let camera = small_tilt_camera(azimuth, tilt);
            cameras.insert((camera.0.to_bits(), camera.1.to_bits()));
            let core = MetricsWanted::CONSUMED_ONLY;
            let coarse = under_the_standard(held.finished(), camera, SCREEN_GRID, core);
            let fine = under_the_standard(held.finished(), camera, FACE_GRID, core);
            grids_differ |= triple(&coarse) != triple(&fine);
            let pose = small_tilt_pose(
                held.finished(),
                &diamond(),
                canonical_environment(),
                azimuth,
                tilt,
            )
            .expect("a measured pose");
            assert_eq!(
                pose.map(f32::to_bits),
                triple(&coarse).map(f32::to_bits),
                "{azimuth} {tilt}"
            );
        }
    }
    assert_eq!(cameras.len(), 8, "eight distinct poses");
    assert!(
        grids_differ,
        "premise: the two grids give different figures"
    );
}

/// Both table-up branches screen on the screening grid, and the tilt means are the mean of
/// that pose and the eight small-tilt poses. Fails when either branch or a pose is traced on the
/// face-up grid.
#[test]
fn both_table_up_branches_screen_on_the_screening_grid() {
    let base = brilliant_base();
    let held = sensed(&base);
    for (full_table_up, wanted) in [
        (false, MetricsWanted::CONSUMED_ONLY),
        (true, MetricsWanted::ALL),
    ] {
        let kind = ScreenKind {
            full_table_up,
            region_lightness: false,
        };
        let screen = screen_design(
            &base.design,
            &base.solved,
            &diamond(),
            kind,
            Some(1),
            &|| false,
        )
        .expect("not cancelled");
        let coarse = under_the_standard(held.finished(), table_up(), SCREEN_GRID, wanted);
        let fine = under_the_standard(held.finished(), table_up(), FACE_GRID, wanted);
        assert_ne!(coarse, fine, "premise: the grids differ");
        assert_eq!(screen.table_up, coarse, "full: {full_table_up}");

        // Table-up and the eight poses, nine views, each with the same weight.
        let mut sum = triple(&coarse);
        for tilt in [10.0_f32, 20.0] {
            for azimuth in PROFILE_AZIMUTHS_DEG {
                let camera = small_tilt_camera(azimuth, tilt);
                let core = MetricsWanted::CONSUMED_ONLY;
                let pose = under_the_standard(held.finished(), camera, SCREEN_GRID, core);
                for (total, value) in sum.iter_mut().zip(triple(&pose)) {
                    *total += value;
                }
            }
        }
        let means = [
            screen.tilt_means.brilliance,
            screen.tilt_means.windowing,
            screen.tilt_means.extinction,
        ];
        for (mean, total) in means.into_iter().zip(sum) {
            assert!((mean - total / 9.0).abs() < 1e-3, "{mean} {total}");
        }
    }
}

/// The sensing, which is shown, stored and compared with, is on the face-up grid. Fails when
/// the final measurement takes the screening grid.
#[test]
fn the_final_sense_values_are_on_the_face_up_grid() {
    let base = brilliant_base();
    let held = sensed(&base);
    let measured = measure_stone_observed(held.finished(), &diamond(), 20, None, &|| false)
        .expect("a complete measurement");
    let all = MetricsWanted::ALL;
    let fine = under_the_standard(held.finished(), table_up(), FACE_GRID, all);
    let coarse = under_the_standard(held.finished(), table_up(), SCREEN_GRID, all);
    assert_ne!(fine, coarse, "premise: the grids differ");
    assert_eq!(measured.table_up, fine);
}
