//! A frame renderer on a destroyed device, a child of `gpu_hardware_tests` (it shares that file's
//! scene fixture and skip rule): needs a real adapter and skips without one, or fails under
//! `PLEOCHROMA_REQUIRE_GPU=1`.

use glam::Vec3;

use super::{super::GpuFrameScene, GpuFrameError, tiny_scene_material};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{Camera, LightingPreset},
    renderer::gpu::merge_tests::renderer_or_skip,
};

/// A device that was destroyed gives no submission index, and the frame renderer reports
/// it as [`GpuFrameError::DeviceLost`] naming the refused submission, instead of waiting for
/// work that never started or reading a buffer nothing wrote.
#[test]
fn a_frame_on_a_destroyed_device_is_device_lost_naming_the_refused_submission() {
    let Some(mut renderer) = renderer_or_skip(
        "a_frame_on_a_destroyed_device_is_device_lost_naming_the_refused_submission",
    ) else {
        return;
    };
    renderer.ctx.device.destroy();

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; 16];
    let result = renderer.accumulate(&scene, 0, 1, &mut accum);
    match result {
        Err(GpuFrameError::DeviceLost(text)) => assert!(
            text.contains("the GPU did not accept the submission"),
            "the loss does not name the refused submission: {text}"
        ),
        other => panic!("expected DeviceLost on a destroyed device, got {other:?}"),
    }
}
