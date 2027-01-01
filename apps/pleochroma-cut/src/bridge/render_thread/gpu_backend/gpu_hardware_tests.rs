//! Hardware tests of [`ViewportGpu::try_accumulate`]. The crate-level test
//! `renderer::gpu_backend::tests::viewport_frames_with_camera_changes_never_poison_the_backend`
//! covers `GpuBackend` itself. These cover this wrapper's self-healing and guide-buffer
//! logic, and they need its private fields. Each test acquires its own `ViewportGpu`, skips
//! with a reported skip without an adapter, and fails then with `PLEOCHROMA_REQUIRE_GPU=1`.

use super::*;
use pleochroma::{
    geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset,
    renderer::gpu_backend::GpuPipelineKind,
};

/// Drives `ViewportGpu::try_accumulate` over 12 frames, each with a different camera pose
/// and an advancing `sample_offset`, for the given pipeline kind. Every call must succeed,
/// and `status_message()` must stay `None`. Any `Some` means the device was reported
/// lost during the run.
fn assert_twelve_rotated_frames_never_lose_the_device(pipeline_kind: GpuPipelineKind) {
    let mut viewport = ViewportGpu::acquire(std::sync::Arc::default());
    if !viewport.adapter_or_skip() {
        return;
    }
    viewport.gpu.set_pipeline_kind(pipeline_kind);

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let (width, height) = (480u32, 360u32);
    let spp = 2u32;
    let pixel_count = (width * height) as usize;
    let mut accum = vec![Vec3::ZERO; pixel_count];
    let mut depth = vec![1.0e6; pixel_count];
    let mut normal = vec![Vec3::ZERO; pixel_count];
    let mut facet_id = vec![-1i32; pixel_count];

    for frame in 0..12u32 {
        let yaw = (frame as f32).mul_add(0.29, 0.1);
        let pitch = (frame as f32).mul_add(0.13, 0.2).clamp(-1.4, 1.4);
        let camera = Camera::new(yaw, pitch, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let backend_frame = BackendFrame {
            width,
            height,
            yaw,
            pitch,
            distance: 5.0,
            camera: &camera,
            planes: &planes,
            tools: &[],
            fluorescence: Fluorescence::none(),
            facet_finishes: &[],
            surface: SurfaceScene::IDEAL,
            ray_surface_words: &[],
            material: &material,
            max_bounces: 4,
            environment,
            spp,
            sample_offset: frame * spp,
            scene_generation: None,
        };
        // A pass starts from a zeroed buffer.
        accum.fill(Vec3::ZERO);
        let ok = viewport.try_accumulate(
            &backend_frame,
            &mut FrameOutputs {
                accum: &mut accum,
                depth: &mut depth,
                normal: &mut normal,
                facet_id: &mut facet_id,
            },
        );
        assert!(
            ok,
            "frame {frame} ({pipeline_kind:?}, yaw={yaw}, pitch={pitch}) declined -- \
             status: {:?}",
            viewport.status_message()
        );
        assert_eq!(
            viewport.status_message(),
            None,
            "frame {frame} ({pipeline_kind:?}) left a self-healing status behind -- \
             the device was lost at some point during this run"
        );
        assert!(
            accum.iter().any(|v| v.length_squared() > 0.0),
            "frame {frame} ({pipeline_kind:?}) of a lit studio-rig scene must leave light"
        );
    }
}

#[test]
fn twelve_rotated_frames_never_lose_the_device_megakernel() {
    assert_twelve_rotated_frames_never_lose_the_device(GpuPipelineKind::Megakernel);
}

#[test]
fn twelve_rotated_frames_never_lose_the_device_wavefront() {
    assert_twelve_rotated_frames_never_lose_the_device(GpuPipelineKind::Wavefront);
}
