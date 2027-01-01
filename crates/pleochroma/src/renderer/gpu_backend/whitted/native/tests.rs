//! Real-kernel checks of frozen uploads and transactional reuse. They need a GPU adapter.
//!
//! The recovery, buffer refusal and kept-sums tests are in the child modules.
use super::*;
use crate::{
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, build_plane_soa},
    },
    renderer::{
        engine::RayOptions, env_map::EnvironmentMap, gpu::test_support::require_gpu,
        whitted::whitted_pixels_interleaved_geom,
    },
};
use std::sync::atomic::{AtomicUsize, Ordering};

mod recovery;
mod refusals;
mod sums;

/// Work limits and cancellation decline or abort without touching the accumulator.
fn assert_limits_and_cancellation_leave_the_accumulator(
    backend: &WhittedGpuBackend,
    uploaded: &WhittedGpuPrepared,
    accum: &mut [Vec3],
    before: &[Vec3],
) {
    backend.set_work_limits(GpuWorkLimits {
        max_frame_pixels: accum.len() as u64 - 1,
        max_samples_per_call: 1,
        chunk_budget_bytes: 12,
        chunks_per_turn: 1,
    });
    assert_eq!(
        backend.try_accumulate_prepared_cancellable(uploaded, 0, 1, accum, &|| false,),
        GpuAccumulate::Declined(DECLINE_WHITTED_FRAME_BUDGET)
    );
    assert_eq!(accum, before);
    backend.set_work_limits(GpuWorkLimits {
        max_frame_pixels: accum.len() as u64,
        max_samples_per_call: 1,
        chunk_budget_bytes: 12,
        chunks_per_turn: 1,
    });
    assert_eq!(
        backend.try_accumulate_prepared_cancellable(uploaded, 0, 2, accum, &|| false,),
        GpuAccumulate::Declined(DECLINE_WHITTED_SAMPLE_BUDGET)
    );
    let checks = AtomicUsize::new(0);
    assert_eq!(
        backend.try_accumulate_prepared_observed(uploaded, 2, 1, accum, &|| checks
            .fetch_add(1, Ordering::Relaxed)
            >= 2,),
        (GpuAccumulate::Cancelled, 0)
    );
    assert_eq!(
        accum, before,
        "discard earlier successful chunks on cancellation"
    );
}

#[test]
fn prepared_uploads_are_frozen_reusable_and_transactional() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<WhittedGpuPrepared>();
    let Some(context) = require_gpu() else {
        return;
    };
    let renderer =
        pollster::block_on(WhittedGpuRenderer::from_context_async(context)).expect("Ray pipeline");
    let label = renderer.adapter_label().to_owned();
    let backend = WhittedGpuBackend::with_renderer(Some(renderer), Some(label));
    assert!(
        backend.try_recover(),
        "a healthy backend is usable, nothing to recover"
    );
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let scene = FrameScene {
        camera: &camera,
        width: 8,
        height: 4,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 16,
        environment: EnvironmentSource::hdr(&env),
    };
    let mut prep =
        WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).expect("prep");
    let expected = whitted_pixels_interleaved_geom(
        &scene,
        &[],
        &build_plane_soa(&[]),
        &prep,
        0,
        1,
        crate::renderer::frame_scene::SampleRange::new(0, 2),
    );
    let uploaded = backend
        .prepare_cancellable(&scene, &[], &prep, &|| false)
        .expect("upload");
    // Public CPU prep can change after uploading. This snapshot retains its image.
    prep.rgb_to_xyz = glam::Mat3::ZERO;
    prep.taps = 0;
    prep.chain_count = 0;
    // Force a partial tail and two in-flight chunks while retaining absolute taps.
    backend.set_work_limits(GpuWorkLimits {
        max_frame_pixels: expected.len() as u64,
        max_samples_per_call: 1,
        chunk_budget_bytes: 7 * 12,
        chunks_per_turn: 2,
    });
    let mut accum = vec![Vec3::ZERO; expected.len()];
    for offset in 0..2 {
        assert_eq!(
            backend.try_accumulate_prepared_observed(&uploaded, offset, 1, &mut accum, &|| false,),
            (GpuAccumulate::Done, 32)
        );
    }
    let difference =
        crate::renderer::gpu::event_wavefront::compare::compare_frames(&expected, &accum, 2);
    assert_eq!(difference.non_finite_pixels, 0, "{difference:?}");
    assert_eq!(difference.tol_failing_pixels, 0, "{difference:?}");
    let before = accum.clone();
    assert_eq!(
        backend.try_accumulate_prepared_observed(&uploaded, 8, 1, &mut accum, &|| false,),
        (GpuAccumulate::Declined(DECLINE_WHITTED_TAPS), 0)
    );
    assert_eq!(accum, before);
    // A wrong length is the typed refusal: see
    // `the_prepared_entry_refuses_a_wrong_accumulator_length`.
    assert_limits_and_cancellation_leave_the_accumulator(&backend, &uploaded, &mut accum, &before);
    // A replacement renderer/device must not consume a prior device's buffers.
    let Some(replacement) = require_gpu() else {
        return;
    };
    *backend.renderer.lock().unwrap() = Some(
        pollster::block_on(WhittedGpuRenderer::from_context_async(replacement))
            .expect("replacement"),
    );
    let replaced =
        backend.try_accumulate_prepared_cancellable(&uploaded, 0, 1, &mut accum, &|| false);
    assert!(replaced.is_declined(), "{replaced:?}");
    assert_eq!(accum, before);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = backend.renderer.lock().unwrap();
        panic!("simulate a GPU panic while owning the renderer");
    }));
    assert!(panic.is_err());
    assert!(
        !backend.try_recover(),
        "a poisoned renderer is a loss: the cool-down holds the replacement back"
    );
    assert!(matches!(
        backend.prepare_cancellable(&scene, &[], &prep, &|| false),
        Err(GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER))
    ));
    assert_eq!(
        backend.try_accumulate_prepared_cancellable(&uploaded, 0, 1, &mut accum, &|| false,),
        GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER)
    );
    assert_eq!(accum, before);
}

/// The Ray-Traced GPU kernel has no zone tables, so it declines a zoned stone (the CPU
/// chain renders its zones) and still takes the same stone without zones.
#[test]
fn a_zoned_material_is_declined_by_the_ray_traced_gpu_kernel() {
    let Some(context) = require_gpu() else {
        return;
    };
    let renderer =
        pollster::block_on(WhittedGpuRenderer::from_context_async(context)).expect("Ray pipeline");
    let label = renderer.adapter_label().to_owned();
    let backend = WhittedGpuBackend::with_renderer(Some(renderer), Some(label));
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let zoned = GemMaterial::by_name("Ametrine").expect("built-in ametrine");
    let mut plain = zoned.clone();
    plain.zoning = None;
    let prepared = |material: &GemMaterial| {
        let scene = FrameScene {
            camera: &camera,
            width: 8,
            height: 4,
            planes: &[],
            facet_finishes: &[],
            material,
            max_bounces: 16,
            environment: EnvironmentSource::hdr(&env),
        };
        let prep =
            WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).expect("prep");
        backend
            .prepare_cancellable(&scene, &[], &prep, &|| false)
            .err()
    };
    assert_eq!(
        prepared(&zoned),
        Some(GpuAccumulate::Declined(DECLINE_WHITTED_REFUSED))
    );
    assert_eq!(
        prepared(&plain),
        None,
        "the same stone without zones uploads"
    );
}

/// A turn advances the frame only by a count inside what is left. An empty answer would
/// loop forever; a longer one would write past the frame and panic under the renderer lock.
#[test]
fn a_turn_advances_only_by_a_count_inside_the_remaining_frame() {
    assert_eq!(chunk_advance(1, 10), Some(1));
    assert_eq!(chunk_advance(10, 10), Some(10));
    assert_eq!(chunk_advance(0, 10), None, "an empty part never advances");
    assert_eq!(
        chunk_advance(11, 10),
        None,
        "a part past the frame is refused"
    );
    assert_eq!(chunk_advance(usize::MAX, u32::MAX), None);
    assert_eq!(chunk_advance(1, 0), None, "nothing left, nothing to take");
}

/// A Ray-Traced backend with a real renderer, or `None` without an adapter.
fn whitted_backend_or_skip() -> Option<WhittedGpuBackend> {
    let context = require_gpu()?;
    let renderer =
        pollster::block_on(WhittedGpuRenderer::from_context_async(context)).expect("Ray pipeline");
    let label = renderer.adapter_label().to_owned();
    Some(WhittedGpuBackend::with_renderer(
        Some(renderer),
        Some(label),
    ))
}

/// The health questions (`is_lost`, `adapter_label`, `try_recover` of a healthy backend)
/// never wait for the renderer mutex, which a render holds for a whole turn. Asked from the
/// thread that holds the lock, a waiting implementation would deadlock the test.
#[test]
fn the_health_questions_of_a_busy_ray_traced_backend_do_not_wait_for_the_renderer() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    let answers = crate::renderer::gpu_backend::backend_state_tests::finishes_while_held(
        backend.renderer.lock().unwrap(),
        || {
            (
                backend.adapter_label().is_some(),
                backend.is_lost(),
                backend.try_recover(),
            )
        },
    );
    assert_eq!(
        answers,
        Some((true, false, true)),
        "a health question waited for the busy renderer, or a healthy backend was not usable"
    );
}

/// The diamond scene of `size` pixels under a uniform environment, handed to `body` with its
/// preparation.
fn with_scene<T>(size: (u32, u32), body: impl FnOnce(&FrameScene<'_>, &WhittedPrep<'_>) -> T) -> T {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let scene = FrameScene {
        camera: &camera,
        width: size.0,
        height: size.1,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 16,
        environment: EnvironmentSource::hdr(&env),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).expect("prep");
    body(&scene, &prep)
}

/// The upload of a frame of `size` pixels.
fn prepared_of(backend: &WhittedGpuBackend, size: (u32, u32)) -> WhittedGpuPrepared {
    with_scene(size, |scene, prep| {
        backend
            .prepare_cancellable(scene, &[], prep, &|| false)
            .expect("upload")
    })
}

/// A backend and a prepared 8 x 4 frame, handed to `body` with the frame's pixel count.
fn with_prepared(body: impl FnOnce(&WhittedGpuBackend, &WhittedGpuPrepared, usize)) {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    let prepared = prepared_of(&backend, (8, 4));
    body(&backend, &prepared, 32);
}

/// An unexpected chunk size from the renderer (none, or more than is left) declines the
/// request and leaves the accumulator alone, through the loop's own wiring of `chunk_advance`.
#[test]
fn an_unexpected_chunk_size_declines_the_request_and_leaves_the_accumulator() {
    with_prepared(|backend, prepared, pixels| {
        for injected in [0, pixels + 1] {
            backend.seams.inject_chunk_len(injected);
            let mut accum = vec![Vec3::ZERO; pixels];
            assert_eq!(
                backend.try_accumulate_prepared_cancellable(prepared, 0, 1, &mut accum, &|| false),
                GpuAccumulate::Declined(DECLINE_WHITTED_CHUNK),
                "a chunk of {injected} pixels"
            );
            assert!(accum.iter().all(|pixel| *pixel == Vec3::ZERO));
        }
        let mut accum = vec![Vec3::ZERO; pixels];
        assert_eq!(
            backend.try_accumulate_prepared_cancellable(prepared, 0, 1, &mut accum, &|| false),
            GpuAccumulate::Done,
            "the seam fired once; the next request is served"
        );
    });
}
