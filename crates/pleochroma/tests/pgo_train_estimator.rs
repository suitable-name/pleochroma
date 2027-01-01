//! The PGO training runs the estimator and the frame loop the applications ship.
//!
//! This binary holds the only test that sets the process default estimator, so no other test
//! in the process can race it.

use glam::Vec3;
// The decisions of `pgo_train` that depend on `PGO_SCALE` and `PLEOCHROMA_SAMPLES`, the module
// the example uses.
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, Estimator, LightingPreset, build_plane_soa, default_estimator,
            set_default_estimator,
        },
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_surface,
        frame_scene::{FrameScene, StoneExtras},
    },
};
use pleochroma_example_support::pgo_scale_rules as scale_rules;

/// The summed radiance of an 8x8 frame of a diamond (convex, ideal surface, studio rig) through
/// the production frame loop, with the process default estimator as it is now.
fn frame_with_current_default() -> Vec<Vec3> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0)
        .expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    trace_pixels_interleaved_surface(&scene, StoneExtras::plain(), &plane_soa, 0, 1, 0, 4)
        .expect("the fixture frame is valid")
}

/// The frame loop `pgo_train` traces through honours the default estimator, so with
/// the apps' default set the frame runs exit collection, not the branching the profile
/// would otherwise record. The two frames differ bit for bit; the default is restored after.
#[test]
fn the_frame_loop_the_training_traces_runs_exit_collection_under_the_app_default() {
    set_default_estimator(Estimator::Branching);
    let branching = frame_with_current_default();
    set_default_estimator(Estimator::APP_DEFAULT);
    assert_eq!(default_estimator(), Estimator::ExitCollection);
    let collected = frame_with_current_default();
    set_default_estimator(Estimator::Branching);
    let bits = |frame: &[Vec3]| -> Vec<[u32; 3]> {
        frame
            .iter()
            .map(|p| p.to_array().map(f32::to_bits))
            .collect()
    };
    assert_ne!(
        bits(&branching),
        bits(&collected),
        "the frame loop ignored the estimator default"
    );
}

/// The text of an example source file.
fn example(path: &str) -> String {
    let full = format!("{}/examples/pgo_train/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("reading {full}: {e}"))
}

/// `pgo_train` sets the apps' default estimator before its first stage, traces its
/// frames through `cpu_frame::trace_pixels_interleaved_surface`, and keeps one stage that
/// runs `Branching` for the fallback scenes.
#[test]
fn pgo_train_sets_the_app_estimator_before_the_first_stage_and_keeps_a_branching_stage() {
    let main = example("main.rs");
    let set = main
        .find("set_default_estimator(Estimator::APP_DEFAULT);")
        .expect("main sets the apps' default estimator");
    let first_stage = main
        .find("let tracer_checksum = train_tracer(scale);")
        .expect("main runs the tracer stage");
    assert!(
        set < first_stage,
        "the default is set after the first stage"
    );
    let stages = example("stages.rs");
    assert!(stages.contains("trace_pixels_interleaved_surface("));
    assert!(
        stages.contains("set_default_estimator(Estimator::Branching);"),
        "no stage runs the Branching fallback"
    );
    assert!(main.contains("train_branching_fallback(scale)"));
}

/// The text of a fixture of this crate.
fn fixture(name: &str) -> String {
    let full = format!("{}/tests/fixtures/asc/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("reading {full}: {e}"))
}

/// The compiled-in training designs live inside this crate, so the examples
/// build without the sources of a higher crate; the fixtures parse into real schedules. The
/// files of `tests/fixtures/asc` are copies of the girdle-level designs of
/// `pleochroma-cut-core`; the copies are not compared with those designs (a test of this crate
/// reads no file of another crate) and may drift from them.
#[test]
fn pgo_train_fixtures_live_in_this_crate_and_parse() {
    // The fixtures are included by `schedules.rs`, the file that holds the compiled-in designs.
    let schedules = example("schedules.rs");
    // Only the lines that pull a file in are checked: a doc line may name the higher crate.
    for file in [
        "main.rs",
        "schedules.rs",
        "stages.rs",
        "stages_extra.rs",
        "stages_paths.rs",
    ] {
        for line in example(file).lines() {
            let includes = ["include_str!(", "include_bytes!(", "include!(", "#[path"]
                .iter()
                .any(|marker| line.contains(marker));
            assert!(
                !includes || !(line.contains("pleochroma-cut-core") || line.contains("../../../")),
                "{file} includes a file from a higher crate's src: {line}"
            );
        }
    }
    for name in ["pentalume.asc", "iris.asc"] {
        assert!(
            schedules.contains(&format!(
                "include_str!(\"../../tests/fixtures/asc/{name}\")"
            )),
            "schedules.rs does not include the in-crate fixture {name}"
        );
        let schedule = pleochroma_formats::asc::parse_asc(&fixture(name))
            .ok()
            .unwrap_or_else(|| panic!("{name} does not parse"));
        assert!(schedule.tiers.len() >= 3, "{name} lost its tiers");
    }
}

/// `PLEOCHROMA_SAMPLES=0` (or any count below one) gives one sample, so no frame
/// is divided by zero samples; a count that does not parse falls back to the scaled default.
#[test]
fn pgo_train_sample_count_is_at_least_one() {
    assert_eq!(scale_rules::sample_count(Some("0"), 16), 1);
    assert_eq!(scale_rules::sample_count(None, 0), 1);
    assert_eq!(scale_rules::sample_count(Some("32"), 16), 32);
    assert_eq!(scale_rules::sample_count(Some(" 7 "), 16), 7);
    assert_eq!(scale_rules::sample_count(Some("many"), 16), 16);
    assert_eq!(scale_rules::sample_count(None, 16), 16);
}

/// `PGO_SCALE` reaches the tilt sweep. At a small scale the stepped sweep stops
/// after its share of the 721 evaluations (at least one) and the parallel sweep, which has no
/// hook to stop it, is left out; at a full scale nothing stops.
#[test]
fn pgo_train_scale_limits_the_tilt_sweep() {
    assert!((scale_rules::sweep_share(0.05) - 0.05).abs() < f32::EPSILON);
    assert!((scale_rules::sweep_share(3.0) - 1.0).abs() < f32::EPSILON);
    assert!(scale_rules::sweep_share(-1.0).abs() < f32::EPSILON);

    assert!(!scale_rules::runs_parallel_sweep(0.05));
    assert!(!scale_rules::runs_parallel_sweep(0.24));
    assert!(scale_rules::runs_parallel_sweep(0.25));
    assert!(scale_rules::runs_parallel_sweep(1.0));

    let total = 721;
    let share = scale_rules::sweep_share(0.05);
    // ceil(721 * 0.05) = 37 evaluations.
    assert!(scale_rules::sweep_continues(0, total, share));
    assert!(scale_rules::sweep_continues(36, total, share));
    assert!(!scale_rules::sweep_continues(37, total, share));
    // A tiny share still runs the first evaluation.
    assert!(scale_rules::sweep_continues(0, total, 0.0));
    assert!(!scale_rules::sweep_continues(1, total, 0.0));
    // A full share never stops the sweep.
    assert!(scale_rules::sweep_continues(total, total, 1.0));
    assert!(scale_rules::sweep_continues(total * 2, total, 1.0));
}

/// The example runs the decisions the tests above pin.
#[test]
fn pgo_train_uses_the_tested_scale_rules() {
    let stages = example("stages.rs");
    assert!(stages.contains("scale_rules::sample_count("));
    assert!(!stages.contains(".and_then(|s| s.parse::<u32>().ok())"));
    let extra = example("stages_extra.rs");
    for call in [
        "scale_rules::runs_parallel_sweep(scale)",
        "scale_rules::sweep_share(scale)",
        "scale_rules::sweep_continues(",
    ] {
        assert!(extra.contains(call), "stages_extra.rs lost {call}");
    }
}
