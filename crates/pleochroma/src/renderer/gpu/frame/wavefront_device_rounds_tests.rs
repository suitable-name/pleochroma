//! The rounds of the legacy wavefront run on the device, and the host waits
//! for none of them. Needs a real adapter; fails instead of skipping under
//! `PLEOCHROMA_REQUIRE_GPU=1` (`context_or_skip`, `able_or_skip`).

use std::sync::atomic::Ordering;

use glam::Vec3;

use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, Estimator, LightingPreset},
    },
    renderer::gpu::{
        frame::{GpuFrameRenderer, GpuFrameScene, GpuPipelineKind},
        test_support::{able_or_skip, context_or_skip},
    },
};

const SIDE: u32 = 16;
const SPP: u32 = 4;

/// One frame through the legacy wavefront of `renderer` at `max_bounces`.
fn wavefront_frame(renderer: &mut GpuFrameRenderer, max_bounces: u32) -> Vec<Vec3> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut sum = vec![Vec3::ZERO; (SIDE * SIDE) as usize];
    renderer
        .accumulate(&scene, 3, SPP, &mut sum)
        .expect("the wavefront frame renders");
    sum
}

/// The device-driven rounds give the host-synced loop's frame bit for bit (the same kernels over
/// the same rays, only the driver of the rounds differs), with a frame that ends by exhausting the
/// bounce budget (survivors to finalize, 1 bounce) and one that ends by every ray dying (6 and
/// 12 bounces); and the host makes no wait or readback between their kernels, where the reference
/// makes one per kernel and one per round. The survival curve the device logs (read once after the
/// single submission) equals the curve the reference measures round by round.
#[test]
fn the_device_driven_wavefront_rounds_match_the_host_synced_loop_with_no_host_wait() {
    let name = "the_device_driven_wavefront_rounds_match_the_host_synced_loop_with_no_host_wait";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut device_driven = GpuFrameRenderer::with_context(ctx.clone()).expect("a renderer");
    let mut host_synced = GpuFrameRenderer::with_context(ctx).expect("a renderer");
    for renderer in [&mut device_driven, &mut host_synced] {
        renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    }
    if !able_or_skip(
        name,
        device_driven.pipeline_kind() == GpuPipelineKind::Wavefront,
        "requires enough storage bindings for the legacy wavefront",
    ) {
        return;
    }
    for renderer in [&mut device_driven, &mut host_synced] {
        renderer.set_estimator(Some(Estimator::Branching));
    }
    host_synced.wavefront_seam.host_synced = true;

    for max_bounces in [1, 6, 12] {
        let want = wavefront_frame(&mut host_synced, max_bounces);
        let got = wavefront_frame(&mut device_driven, max_bounces);
        let same = got
            .iter()
            .zip(&want)
            .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
        assert!(
            same,
            "{max_bounces} bounces: the device-driven frame differs from the host-synced one"
        );
        assert!(
            want.iter().any(|pixel| pixel.y > 0.0),
            "{max_bounces} bounces: no light traced"
        );
    }
    let curves = |renderer: &GpuFrameRenderer| {
        renderer
            .wavefront_seam
            .curves
            .lock()
            .expect("the curve log")
            .clone()
    };
    let (device_curves, reference_curves) = (curves(&device_driven), curves(&host_synced));
    assert!(
        !reference_curves.is_empty(),
        "the reference logged no survival curve"
    );
    assert_eq!(
        device_curves, reference_curves,
        "the device-logged survival curve differs from the host-synced one"
    );
    assert_eq!(
        device_driven
            .wavefront_seam
            .host_waits
            .load(Ordering::Relaxed),
        0,
        "the device-driven rounds waited for the host"
    );
    assert!(
        host_synced
            .wavefront_seam
            .host_waits
            .load(Ordering::Relaxed)
            > 0,
        "the reference loop must count its waits, or the zero above proves nothing"
    );
}

/// At 1, 6 and 12 bounces every chunk of a frame cut
/// into several (the last one partial) makes exactly one queue submission for its rounds. Fails
/// when a round or a kernel is submitted on its own, waited for or not.
#[test]
fn each_wavefront_chunk_submits_its_rounds_once() {
    let name = "each_wavefront_chunk_submits_its_rounds_once";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = GpuFrameRenderer::with_context(ctx).expect("a renderer");
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if !able_or_skip(
        name,
        renderer.pipeline_kind() == GpuPipelineKind::Wavefront,
        "requires enough storage bindings for the legacy wavefront",
    ) {
        return;
    }
    renderer.set_estimator(Some(Estimator::Branching));
    // 700 tuples a chunk: the frame's 1024 tuples do not divide into it.
    renderer.set_chunk_budget_bytes(700 * super::FLOATS_PER_TUPLE * size_of::<f32>());
    for max_bounces in [1, 6, 12] {
        let chunks_before = renderer.chunks_dispatched();
        let frame = wavefront_frame(&mut renderer, max_bounces);
        assert!(frame.iter().any(|pixel| pixel.y > 0.0), "no light traced");
        let chunks = renderer.chunks_dispatched() - chunks_before;
        assert!(chunks >= 2, "{max_bounces} bounces: {chunks} chunk");
        let counts = std::mem::take(
            &mut *renderer
                .wavefront_seam
                .round_submissions
                .lock()
                .expect("the submission log"),
        );
        assert_eq!(counts, vec![1; chunks], "{max_bounces} bounces");
    }
}
