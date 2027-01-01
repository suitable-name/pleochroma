//! Tests of the batch and stream paths' request checks (`GpuFrameRenderer::batch_step`,
//! `GpuFrameRenderer::stream_bind`).

use bytemuck::Zeroable;
use glam::Vec3;

use super::{BatchEvent, BatchState};
use crate::{
    geometry::{
        cuts::StandardGemCuts,
        tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, surface::SurfaceScene},
    },
    renderer::{
        gpu::{
            frame::{
                DECLINE_INVALID, GpuFrameError, GpuFrameRenderer, GpuFrameScene,
                MAX_WORKGROUPS_PER_DIMENSION, PreparedPicture, TurnRequest, WORKGROUP_SIZE,
                classify_material,
            },
            merge_tests::renderer_or_skip,
        },
        gpu_backend::GpuSceneRef,
    },
};

/// One more sample per pixel than one dispatch holds.
fn too_many_samples() -> u32 {
    u32::try_from(MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE).expect("fits u32") + 1
}

/// Runs a one-picture batch of an 8x8 frame with `scratch_len` scratch entries, `spp` samples and
/// `tools`, and returns the events of its first step; then checks the renderer still renders.
fn batch_events(
    renderer: &mut GpuFrameRenderer,
    scratch_len: usize,
    spp: u32,
    tools: &[ToolPrimitive],
) -> Vec<BatchEvent> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let scene = GpuFrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let requests = [TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools,
        pipeline_class: classify_material(&material),
        sample_offset: 0,
        spp,
        cancel: None,
        max_chunks: 1,
        surface: None,
        estimator: None,
    }];
    let mut scratches = vec![vec![Vec3::ZERO; scratch_len]];
    let mut state = BatchState::new();
    let step = renderer
        .batch_step(&requests, &mut scratches, &mut state)
        .expect("a request wrong on its face is a per-picture decline, not an error");
    assert!(
        scratches[0].iter().all(|v| *v == Vec3::ZERO),
        "nothing of the declined picture was summed"
    );
    let mut accum = vec![Vec3::ZERO; 64];
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("the renderer is not poisoned by the declined picture");
    step.events
}

/// A picture whose scratch buffer is shorter than its pixel count is declined by the batch
/// instead of indexing out of bounds inside the turn, and the renderer stays usable.
#[test]
fn a_batch_picture_with_a_short_scratch_is_declined_and_the_renderer_stays_usable() {
    let name = "a_batch_picture_with_a_short_scratch_is_declined_and_the_renderer_stays_usable";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    assert_eq!(
        batch_events(&mut renderer, 3, 1, &[]),
        vec![BatchEvent::Declined(0, DECLINE_INVALID)]
    );
}

/// A batch picture asking for more samples per pixel than one dispatch holds is declined
/// (it would need more workgroups than a dispatch allows), and the renderer stays usable.
#[test]
fn a_batch_picture_with_too_many_samples_is_declined_and_the_renderer_stays_usable() {
    let name = "a_batch_picture_with_too_many_samples_is_declined_and_the_renderer_stays_usable";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    assert_eq!(
        batch_events(&mut renderer, 64, too_many_samples(), &[]),
        vec![BatchEvent::Declined(
            0,
            crate::renderer::gpu_backend::GpuSceneDecline::SampleCount.message(),
        )]
    );
}

/// A batch picture with more tools than the packed record layout supports is declined, and
/// the renderer stays usable.
#[test]
fn a_batch_picture_with_too_many_tools_is_declined_and_the_renderer_stays_usable() {
    let name = "a_batch_picture_with_too_many_tools_is_declined_and_the_renderer_stays_usable";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let tools = vec![ToolPrimitive::zeroed(); GPU_MAX_TOOL_PRIMITIVES + 1];
    assert_eq!(
        batch_events(&mut renderer, 64, 1, &tools),
        vec![BatchEvent::Declined(
            0,
            crate::renderer::gpu_backend::GpuSceneDecline::TooManyTools(tools.len()).message(),
        )]
    );
}

/// Binding a stream picture for more samples per pixel than one dispatch holds is an
/// typed sample-count decline that leaves the renderer usable for the next bind.
#[test]
fn a_stream_bind_over_the_sample_limit_is_declined_and_the_renderer_stays_usable() {
    let name = "a_stream_bind_over_the_sample_limit_is_declined_and_the_renderer_stays_usable";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let reference = GpuSceneRef {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
        interior_extent: None,
    };
    let picture = PreparedPicture::build(&reference, &[], SurfaceScene::IDEAL)
        .expect("a plain scene prepares");
    let refused = renderer.stream_bind(&picture, 0, too_many_samples());
    assert!(
        matches!(
            refused,
            Err(GpuFrameError::SceneDeclined(
                crate::renderer::gpu_backend::GpuSceneDecline::SampleCount
            ))
        ),
        "expected the sample-count decline, got {:?}",
        refused.err()
    );
    renderer
        .stream_bind(&picture, 0, 1)
        .expect("the renderer is not poisoned by the declined bind");
}
