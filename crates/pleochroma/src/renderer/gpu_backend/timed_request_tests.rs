//! The timing summary of a request comes back with that request's own result. Needs an adapter: skips with a reported skip without one, and fails under
//! `PLEOCHROMA_REQUIRE_GPU=1` (`tests::acquire_or_skip`).

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    GpuAccumulate, GpuBackend, GpuPass, GpuSceneRef, RequestTiming, tests::acquire_or_skip,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, surface::SurfaceScene},
    },
};

const SIDE: u32 = 8;

/// One request of `spp` samples per pixel on `backend`, with its outcome and its own summary.
fn timed_request(backend: &GpuBackend, spp: u32) -> (GpuAccumulate, Option<RequestTiming>) {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 3,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    };
    let mut accum = vec![Vec3::ZERO; (SIDE * SIDE) as usize];
    backend.try_accumulate_filtered_timed(
        GpuPass {
            scene: &scene,
            tools: &[],
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp,
        },
        &mut accum,
        &AtomicBool::new(false),
        |_| {},
        &mut crate::optics::raytracer::FrameSolveReport::default(),
    )
}

/// Two requests that overlap on one backend each get a summary of their own samples from their own
/// result: the backend's test seam forces timing on (no environment variable, no global), and the
/// tuples of each are its pixels times its own `spp`. Nothing is left behind to be taken by
/// whoever asks next.
#[test]
fn overlapping_requests_each_get_their_own_summary_with_their_own_result() {
    let Some(backend) =
        acquire_or_skip("overlapping_requests_each_get_their_own_summary_with_their_own_result")
    else {
        return;
    };
    backend
        .force_timing
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let pixels = u64::from(SIDE * SIDE);
    let (few, many) = std::thread::scope(|scope| {
        let few = scope.spawn(|| timed_request(&backend, 1));
        let many = scope.spawn(|| timed_request(&backend, 5));
        (
            few.join().expect("the first request does not panic"),
            many.join().expect("the second request does not panic"),
        )
    });
    assert_eq!((few.0, many.0), (GpuAccumulate::Done, GpuAccumulate::Done));
    let few = few
        .1
        .expect("timing is forced on: the first request returns a summary");
    let many = many
        .1
        .expect("timing is forced on: the second request returns a summary");
    assert_eq!((few.tuples, many.tuples), (pixels, 5 * pixels));
    assert!(few.completed && many.completed);
}
