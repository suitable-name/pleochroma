//! The grading standard the pattern score measures under, and the wiring the three analysis
//! handlers share that no reply can show.

use super::{SCORE_THREADS, measure_request};
use crate::test_support::tiny_scene;
use pleochroma::{
    color::metrics::{
        FIGURE_MODEL_VERSION, FinishedStone, PATTERN_MODEL_VERSION, PatternRequest, StoneOutline,
        canonical_environment, evaluate_gem_optical_metrics_finished,
    },
    geometry::StoneGeometry,
    optics::raytracer::LightingPreset,
};
use pleochroma_net::messages::{PatternScoreRequest, TableUpMetrics};
use std::sync::atomic::AtomicBool;

const TILT: &str = include_str!("../tilt.rs");
const RI_RANGE: &str = include_str!("../ri_range.rs");
const PATTERN: &str = include_str!("../pattern_score.rs");
const ANALYSIS: &str = include_str!("../analysis.rs");

fn request() -> PatternScoreRequest {
    PatternScoreRequest {
        request_id: 1,
        scene: tiny_scene(),
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 3,
        rock: PatternRequest {
            grid: 16,
            ..PatternRequest::rock()
        },
        second: PatternRequest {
            grid: 16,
            ..PatternRequest::second_grid()
        },
        dark_pocket_min_poses: 10,
    }
}

/// The table-up figures are the ones of the grading standard, and the scene's own lighting
/// preset, light pose and exposure change nothing. Fails when the score is measured under the
/// scene's lighting.
#[test]
fn the_pattern_score_is_measured_under_the_grading_standard_whatever_the_scenes_lighting() {
    let ask = request();
    let scene = &ask.scene;
    let finishes = crate::render_core::resolve_facet_finishes(scene);
    let outline = StoneOutline::measure(&scene.planes);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &scene.planes,
            tools: &scene.tools,
        },
        &finishes,
    )
    .with_outline(&outline);
    let standard = TableUpMetrics::from(evaluate_gem_optical_metrics_finished(
        stone,
        &scene.material,
        0.0,
        90.0_f32.to_radians(),
        canonical_environment(),
    ));
    let mut other_lighting = request();
    other_lighting.scene.lighting_preset = LightingPreset::IsoHemisphere;
    other_lighting.scene.exposure = 3.0;
    other_lighting.scene.light_yaw = 2.1;
    other_lighting.scene.light_pitch = 0.2;
    let measure = |ask: &PatternScoreRequest| {
        measure_request(ask, SCORE_THREADS, &AtomicBool::new(false))
            .expect("nothing cancelled the work")
    };

    assert_eq!(measure(&ask).table_up, standard);
    assert_eq!(measure(&other_lighting).table_up, standard);
}

/// Each analysis handler runs its work and writes its reply through `serve::analysis`, with no
/// scoped thread of its own. Fails when a handler brings back a copy of the scaffolding.
#[test]
fn the_three_analysis_handlers_run_and_answer_through_the_one_helper() {
    for (name, source) in [("tilt", TILT), ("ri_range", RI_RANGE), ("pattern", PATTERN)] {
        assert!(source.contains("analysis::run("), "{name}");
        assert!(source.contains("analysis::answer("), "{name}");
        assert!(!source.contains("thread::scope"), "{name}");
    }
}

/// The tilt sweep is the helper's work: it asks for its permits there and runs on the
/// helper's thread. Fails when the handler sweeps on the connection thread again.
#[test]
fn the_tilt_sweep_runs_on_the_helpers_thread_under_its_permits() {
    assert!(TILT.contains("analysis::run("));
    assert!(TILT.contains("TILT_THREADS,"));
    assert!(ANALYSIS.contains("render_core::hold_cpu_threads(wanted_threads, cancel)"));
    assert!(ANALYSIS.contains("starter.start_scoped("));
}

/// The pattern score hands its sweeps the count the pool granted, not the count it asked for.
/// Fails when the measurement is started with `SCORE_THREADS`.
#[test]
fn the_pattern_score_hands_its_sweeps_the_granted_thread_count() {
    assert!(PATTERN.contains("|granted, cancel| measure_request(request, granted, cancel)"));
    assert!(!PATTERN.contains("measure_request(request, SCORE_THREADS"));
}

/// The tilt handler reads the request's scene where it is. Fails when it copies the scene to
/// zero a pose it never reads.
#[test]
fn the_tilt_handler_borrows_the_scene_instead_of_copying_it() {
    assert!(TILT.contains("let scene = &request.scene;"));
    assert!(!TILT.contains("without_pose"));
    assert!(!TILT.contains("scene.clone()"));
}

/// The grading tray and the absorbs test are `pleochroma`'s, which the desktop uses too.
/// Fails when the handler defines its own copy.
#[test]
fn the_tray_and_the_absorbs_test_are_the_ones_pleochroma_defines() {
    assert!(PATTERN.contains("canonical_environment();"));
    assert!(PATTERN.contains("material.absorbs()"));
    assert!(!PATTERN.contains("fn absorbs"));
    assert!(!PATTERN.contains("fn canonical_environment"));
}
