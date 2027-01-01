//! The bounded, fallible rounds of the legacy wavefront (`GpuFrameRenderer::dispatch_round_and_wait`).
//!
//! Every test needs a real `wgpu` adapter and acquires its own renderer through
//! [`renderer_or_skip`](crate::renderer::gpu::merge_tests::renderer_or_skip), which fails instead of
//! skipping under `PLEOCHROMA_REQUIRE_GPU=1`.

use crate::renderer::gpu::{compute, merge_tests::renderer_or_skip};

use super::GpuFrameError;

/// A kernel that writes 7 into the first word of its only buffer.
const WRITE_SEVEN: &str = "
@group(0) @binding(0) var<storage, read_write> out: array<u32>;

@compute @workgroup_size(1)
fn main() {
    out[0] = 7u;
}
";

#[test]
fn legacy_wavefront_one_pixel_respects_its_stokes_binding_on_a_real_adapter() {
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, Estimator, LightingPreset},
        },
        renderer::{
            gpu::{
                frame::{GpuFrameRenderer, GpuFrameScene, GpuPipelineKind},
                test_support::{able_or_skip, context_or_skip, low_limit_context},
            },
            gpu_backend::GpuSceneDecline,
        },
    };

    const SPP: u32 = 1024;
    let name = "legacy_wavefront_one_pixel_respects_its_stokes_binding_on_a_real_adapter";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let low = low_limit_context(&ctx, u64::from(SPP) * 128);
    let mut renderer = GpuFrameRenderer::with_context(low).expect("a constrained GPU renderer");
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if !able_or_skip(
        name,
        renderer.pipeline_kind() == GpuPipelineKind::Wavefront,
        "requires enough storage bindings for the legacy wavefront",
    ) {
        return;
    }
    renderer.set_estimator(Some(Estimator::Branching));
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };

    for spp in [SPP - 1, SPP] {
        let start = renderer.chunks_dispatched();
        let mut sum = [glam::Vec3::ZERO; 1];
        renderer
            .accumulate(&scene, 11, spp, &mut sum)
            .expect("one complete pixel fits");
        assert_eq!(renderer.chunks_dispatched() - start, 1);
        assert!(sum[0].is_finite() && sum[0].y > 0.0);
    }
    let start = renderer.chunks_dispatched();
    let mut sentinel = [glam::Vec3::ONE; 1];
    let error = renderer
        .accumulate(&scene, 11, SPP + 1, &mut sentinel)
        .expect_err("the Stokes binding cannot hold one pixel at this sample count");
    assert!(matches!(
        error,
        GpuFrameError::SceneDeclined(GpuSceneDecline::SampleBinding)
    ));
    assert_eq!(sentinel, [glam::Vec3::ONE; 1]);
    assert_eq!(renderer.chunks_dispatched(), start);
    assert_eq!(renderer.ctx.failure(), None);
}

/// A bounce round returns `Ok` when the device is healthy, and its kernel has run when the
/// round returns (the wait is part of the round).
#[test]
fn a_wavefront_round_waits_for_its_kernel_and_returns_ok() {
    let name = "a_wavefront_round_waits_for_its_kernel_and_returns_ok";
    let Some(renderer) = renderer_or_skip(name) else {
        return;
    };
    let ctx = &renderer.ctx;
    let pipeline = compute::create_compute_pipeline(&ctx.device, name, WRITE_SEVEN, "main");
    let out = compute::zeroed_buffer::<u32>(
        &ctx.device,
        name,
        4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let bind_group = compute::bind_buffers(&ctx.device, name, &pipeline, &[(0, &out)]);
    renderer
        .dispatch_round_and_wait(&pipeline, &bind_group, 1)
        .expect("a healthy device finishes the round");
    let words: Vec<u32> = ctx
        .checked_readback(&out, 4, name)
        .expect("the round words read back");
    assert_eq!(words[0], 7, "the kernel of the round has run");
}

/// A device failure recorded before or during a bounce round comes back as
/// [`GpuFrameError::DeviceLost`] from the round, as it does on the megakernel path. A
/// round that runs on the panicking self-test helpers (`dispatch_and_wait`, `readback`) cannot
/// return an error.
#[test]
fn a_wavefront_round_reports_a_device_failure_instead_of_panicking() {
    let name = "a_wavefront_round_reports_a_device_failure_instead_of_panicking";
    let Some(renderer) = renderer_or_skip(name) else {
        return;
    };
    let ctx = &renderer.ctx;
    let pipeline = compute::create_compute_pipeline(&ctx.device, name, WRITE_SEVEN, "main");
    let out = compute::zeroed_buffer::<u32>(
        &ctx.device,
        name,
        4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let bind_group = compute::bind_buffers(&ctx.device, name, &pipeline, &[(0, &out)]);
    ctx.record_test_failure("injected device loss".to_owned());
    let result = renderer.dispatch_round_and_wait(&pipeline, &bind_group, 1);
    assert!(
        matches!(result, Err(GpuFrameError::DeviceLost(_))),
        "expected DeviceLost, got {result:?}"
    );
}
