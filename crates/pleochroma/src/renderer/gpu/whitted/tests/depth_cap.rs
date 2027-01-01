use std::time::Duration;

use super::{
    Camera, Fluorescence, FrameScene, GemMaterial, LightingPreset, StandardGemCuts,
    WhittedGpuRenderer, WhittedPrep, require_gpu, watchdog,
};
use crate::renderer::gpu::test_support::{ACQUIRE_BOUND, PIPELINE_COMPILE_BOUND, skip_note};

/// A zero weight cutoff leaves the shader depth cap as the only limit on a trapped branch.
#[test]
fn an_unbounded_depth_uniform_ends_and_matches_the_capped_frame() {
    let child = concat!(module_path!(), "::capped_frame_child");
    let observed = watchdog::supervise(
        child,
        "depth-cap",
        ACQUIRE_BOUND + PIPELINE_COMPILE_BOUND,
        Duration::from_secs(60),
    );
    assert!(!observed.timed_out, "shader probe timed out: {observed:?}");
    assert!(
        observed.status.success(),
        "shader probe failed: {observed:?}"
    );
    if observed.progress == ["skipped"] {
        skip_note(child, "no usable GPU adapter");
        return;
    }
    assert_eq!(
        observed.progress,
        ["depth-128", "unbounded-depth", "frames-match"],
    );
}

#[test]
#[ignore = "launched by the native probe supervisor"]
fn capped_frame_child() {
    if watchdog::child_mode().as_deref() != Some("depth-cap") {
        return;
    }
    let Some(context) = require_gpu() else {
        watchdog::report("skipped");
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 1,
        fire: false,
    };
    let scene = FrameScene {
        camera: &camera,
        width: 32,
        height: 32,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 128,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.85, 0.95)
            .with_backdrop(0.81),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
    let mut uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
    let mut trace = |depth, progress| {
        uploaded.params.modes[2] = depth;
        uploaded.params.values[1] = 0.0;
        watchdog::report(progress);
        let frame = renderer
            .trace_chunk(&uploaded, 0, 32 * 32, 0, 1)
            .expect("GPU frame");
        assert_eq!(frame.len(), 32 * 32);
        assert!(frame.iter().all(|pixel| pixel.is_finite()));
        assert!(frame.iter().any(|pixel| pixel.max_element() > 0.0));
        frame
    };
    let capped = trace(128, "depth-128");
    let unbounded = trace(u32::MAX, "unbounded-depth");
    let same = capped
        .iter()
        .zip(&unbounded)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    assert!(same, "the capped uniform changed the frame");
    watchdog::report("frames-match");
}
