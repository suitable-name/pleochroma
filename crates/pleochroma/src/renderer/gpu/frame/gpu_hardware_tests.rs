//! Hardware tests for renderer poisoning, wavefront chunk-sizing, HDR
//! storage-binding declines, and the reduction's non-finite rule -- unlike
//! `tests` above, every test here needs a real `wgpu` adapter, so each one acquires its
//! OWN `GpuContext`/[`GpuFrameRenderer`] through
//! [`renderer_or_skip`](crate::renderer::gpu::merge_tests::renderer_or_skip), which prints
//! a note and returns (a clean skip, not a failure) when `GpuContext::acquire` finds none
//! -- unless `PLEOCHROMA_REQUIRE_GPU=1` is set, in which case a missing adapter fails the
//! test. Run with:
//!
//! ```text
//! cargo test -p pleochroma --features gpu -- gpu_hardware_tests
//! PLEOCHROMA_REQUIRE_GPU=1 cargo test -p pleochroma --features gpu -- gpu_hardware_tests
//! ```

use glam::Vec3;

use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset, add_finite_sample},
    },
    renderer::{
        env_map::EnvironmentMap,
        gpu::{compute, merge_tests::renderer_or_skip},
    },
};

use super::{GpuFrameError, GpuFrameScene, GpuPipelineKind};

/// A tiny scene that dispatches a real chunk: the fixture of
/// [`super::equivalence::run_pipeline_equivalence`].
fn tiny_scene_material() -> GemMaterial {
    GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material")
}

/// An environment map above the storage binding limit of the device is declined
/// with [`GpuFrameError::UnsupportedEnvironment`] on every adapter, not skipped for a large
/// limit.
///
/// The test runs on a second device whose limit is 1 MiB, so a 512x257 map (2 MiB of texels)
/// is over it and a 64x33 map is under it, whatever the adapter offers. The cache declines the
/// big map without an upload, the frame buffers map that to `UnsupportedEnvironment`, the
/// device stays healthy, and the small map uploads on the same context.
#[test]
fn an_hdr_environment_above_the_binding_limit_is_declined_on_every_adapter() {
    use super::scene_buffers::{FrameSceneBuffers, SceneBufferInputs};
    use crate::renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial},
        env_map_gpu::hdr_env_storage_bytes,
        gpu::{
            hdr_env_cache::HdrEnvCache,
            test_support::{context_or_skip, low_limit_context},
        },
    };

    fn inputs<'a>(
        camera_params: &'a GpuCameraParams,
        material: &'a GpuGemMaterial,
        planes: &'a [crate::geometry::GpuFacetPlane],
        map: &'a EnvironmentMap,
    ) -> SceneBufferInputs<'a> {
        SceneBufferInputs {
            camera_params,
            material,
            planes,
            facet_finishes: &[],
            environment: EnvironmentSource::hdr(map),
        }
    }
    const LIMIT: u64 = 1 << 20;
    let Some(ctx) = context_or_skip("an_hdr_environment_above_the_binding_limit_is_declined")
    else {
        return;
    };
    let low = low_limit_context(&ctx, LIMIT);
    assert_eq!(low.device.limits().max_storage_buffer_binding_size, LIMIT);
    let (big_w, big_h, small_w, small_h) = (512_usize, 257_usize, 64_usize, 33_usize);
    let widest = |w: usize, h: usize| {
        hdr_env_storage_bytes(w as u64, h as u64)
            .into_iter()
            .max()
            .expect("three buffer sizes")
    };
    assert!(
        widest(big_w, big_h) > LIMIT,
        "the big map is over the limit"
    );
    assert!(widest(small_w, small_h) <= LIMIT, "the small map fits");
    let big = EnvironmentMap::uniform(big_w, big_h, [1.0; 3]);
    let small = EnvironmentMap::uniform(small_w, small_h, [1.0; 3]);

    let cache = HdrEnvCache::default();
    assert!(matches!(
        cache.map(&low.device, &big),
        Err(crate::renderer::gpu::hdr_env_cache::HdrError::Unsupported)
    ));
    assert_eq!(cache.uploads(), 0, "a declined map is never uploaded");
    assert!(cache.map(&low.device, &small).is_ok());
    assert_eq!(cache.uploads(), 1);

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let material = tiny_scene_material();
    let camera_params = GpuCameraParams {
        origin: camera.origin.to_array(),
        fov_tan: camera.fov_tan,
        forward: camera.forward.to_array(),
        width: 8.0,
        right: camera.right.to_array(),
        height: 8.0,
        up: camera.up.to_array(),
        num_samples: 1,
    };
    let gpu_material = GpuGemMaterial::encode(&material);
    let planes = [crate::geometry::GpuFacetPlane::new(Vec3::X, -1.0)];
    let declined = FrameSceneBuffers::ensure(
        None,
        &low,
        &inputs(&camera_params, &gpu_material, &planes, &big),
    );
    assert!(
        matches!(declined, Err(GpuFrameError::UnsupportedEnvironment)),
        "expected UnsupportedEnvironment, got {:?}",
        declined.err()
    );
    assert_eq!(low.failure(), None, "the decline leaves the device healthy");
    FrameSceneBuffers::ensure(
        None,
        &low,
        &inputs(&camera_params, &gpu_material, &planes, &small),
    )
    .map(drop)
    .expect("a map under the limit uploads on the same context");
    assert_eq!(low.failure(), None);
}

/// The in-bounds counterpart to the oversized-map test above: a 1024x512 map --
/// comfortably under 128 MiB (`1024*512*16 = 8_388_608` bytes) -- must render,
/// standalone (not merely as the second half of that test).
#[test]
fn in_bounds_hdr_environment_renders() {
    let Some(mut renderer) = renderer_or_skip("in_bounds_hdr_environment_renders") else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let map = EnvironmentMap::uniform(1024, 512, [1.0, 1.0, 1.0]);
    let scene = GpuFrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: EnvironmentSource::hdr(&map),
    };
    let mut accum = vec![Vec3::ZERO; 64];
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("a 1024x512 HDR map is well within the device's binding limit");
    assert!(
        accum.iter().any(|v| v.length_squared() > 0.0),
        "a lit uniform environment must leave SOME nonzero radiance in accum"
    );
}

/// A frame with no planes after a frame with planes must be declined, not traced against the
/// previous stone, and must leave the renderer able to render the next real frame.
#[test]
fn an_empty_plane_list_is_declined_and_the_renderer_stays_usable() {
    let Some(mut renderer) =
        renderer_or_skip("an_empty_plane_list_is_declined_and_the_renderer_stays_usable")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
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
    let mut accum = vec![Vec3::ZERO; 64];
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("the stone renders");
    let empty = GpuFrameScene {
        planes: &[],
        ..scene
    };
    let mut untouched = vec![Vec3::ZERO; 64];
    let result = renderer.accumulate(&empty, 0, 1, &mut untouched);
    assert!(
        matches!(
            result,
            Err(GpuFrameError::SceneDeclined(
                crate::renderer::gpu_backend::GpuSceneDecline::EmptyGeometry
            ))
        ),
        "expected SceneDeclined(EmptyGeometry) (a typed decline), got {result:?}"
    );
    assert!(untouched.iter().all(|v| *v == Vec3::ZERO));
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("the renderer is not poisoned by the declined frame");
}

/// An accumulation buffer of the wrong length is declined as an invalid request before the
/// turn starts, so it does not poison a healthy renderer, and nothing is written.
#[test]
fn a_wrong_accumulation_length_is_declined_before_the_turn_and_the_renderer_stays_usable() {
    let name =
        "a_wrong_accumulation_length_is_declined_before_the_turn_and_the_renderer_stays_usable";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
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
    let mut short = vec![Vec3::ZERO; 63];
    let result = renderer.accumulate(&scene, 0, 1, &mut short);
    assert!(
        matches!(result, Err(GpuFrameError::InvalidRequest(_))),
        "expected InvalidRequest, got {result:?}"
    );
    assert!(short.iter().all(|v| *v == Vec3::ZERO));
    let mut accum = vec![Vec3::ZERO; 64];
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("the renderer is not poisoned by the declined request");
}

/// Two maps with the same texels but different identities are different uploads: the frame
/// lit by the second map must not reuse the first map's upload, whatever address it lives at.
#[test]
fn a_new_environment_map_is_uploaded_even_when_it_replaces_one_in_place() {
    let Some(mut renderer) =
        renderer_or_skip("a_new_environment_map_is_uploaded_even_when_it_replaces_one_in_place")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let mut map = EnvironmentMap::uniform(32, 16, [0.2, 0.2, 0.2]);
    let render = |renderer: &mut super::GpuFrameRenderer, map: &EnvironmentMap| {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: EnvironmentSource::hdr(map),
        };
        let mut accum = vec![Vec3::ZERO; 64];
        renderer
            .accumulate(&scene, 0, 1, &mut accum)
            .expect("the map renders");
        accum
    };
    let dim = render(&mut renderer, &map);
    // Assigned in place: the new map lives at the address the old one had.
    map = EnvironmentMap::uniform(32, 16, [2.0, 2.0, 2.0]);
    let bright = render(&mut renderer, &map);
    let sum = |frame: &[Vec3]| frame.iter().map(|v| v.x + v.y + v.z).sum::<f32>();
    assert!(
        sum(&bright) > sum(&dim) * 2.0,
        "the brighter map must light the frame, not the first map's upload"
    );
}

/// The scene exposure reaches the megakernel (`GpuTransportParams::hdr_exposure`): the same
/// samples of an HDR frame at exposure 2 are twice the frame at exposure 1, through the miss
/// lookups of a polished stone and the frosted-exterior NEE draws of a frosted one. The GPU
/// twin of the CPU's `hdr_exposure_tests`; the CPU-vs-GPU agreement at exposure 1 is the
/// estimator checks' job.
#[test]
fn the_hdr_exposure_scales_the_gpu_frame() {
    let Some(mut renderer) = renderer_or_skip("the_hdr_exposure_scales_the_gpu_frame") else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let (map_w, map_h) = (32_usize, 16_usize);
    let texels = (0..map_w * map_h)
        .map(|i| {
            let u = (i % map_w) as f32 / map_w as f32;
            let v = (i / map_w) as f32 / map_h as f32;
            [0.2 + u, 0.5f32.mul_add(v, 0.3), u.mul_add(v, 0.1)]
        })
        .collect();
    let map = EnvironmentMap::from_rgb(map_w, map_h, texels).expect("self-consistent texels");
    let frosted = vec![crate::optics::raytracer::FacetFinish::Frosted; planes.len()];
    for finishes in [&[][..], &frosted[..]] {
        let mut frame = |exposure: f32| {
            let scene = GpuFrameScene {
                camera: &camera,
                width: 8,
                height: 8,
                planes: &planes,
                facet_finishes: finishes,
                material: &material,
                max_bounces: 6,
                environment: EnvironmentSource::hdr_at(&map, exposure),
            };
            let mut accum = vec![Vec3::ZERO; 64];
            renderer
                .accumulate(&scene, 0, 4, &mut accum)
                .expect("a small HDR frame renders");
            accum
        };
        let base = frame(1.0);
        let doubled = frame(2.0);
        assert!(
            base.iter().any(|v| v.max_element() > 0.0),
            "the map lights the frame"
        );
        for (pixel, (b, d)) in base.iter().zip(&doubled).enumerate() {
            let expected = *b * 2.0;
            assert!(
                (*d - expected).abs().max_element() <= 1e-5 * expected.max_element().max(1e-9),
                "pixel {pixel} ({} frosted facets): {d} at exposure 2, {expected} expected",
                finishes.len()
            );
        }
    }
}

/// A full-size (1920x1080) wavefront dispatch must not error.
///
/// The chunk's `stokes` request must stay within the storage binding limit as the EMA-driven
/// chunk size grows, and that growth starts only after the first chunks drain, so several
/// `accumulate` calls are needed. See `GpuFrameRenderer::next_chunk_pixels` and
/// `GpuFrameRenderer::cap_byte_budget_for_wavefront`.
#[test]
fn wavefront_1080p_dispatch_does_not_error_as_the_ema_grows() {
    let Some(mut renderer) =
        renderer_or_skip("wavefront_1080p_dispatch_does_not_error_as_the_ema_grows")
    else {
        return;
    };
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if !crate::renderer::gpu::test_support::able_or_skip(
        "wavefront_1080p_dispatch_does_not_error_as_the_ema_grows",
        renderer.pipeline_kind() == GpuPipelineKind::Wavefront,
        "cannot bind enough buffers for the wavefront pipeline (set_pipeline_kind fell back to \
         Megakernel)",
    ) {
        return;
    }
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let (width, height) = (1920u32, 1080u32);
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; (width * height) as usize];
    // Several calls: the timing EMA grows the chunk size only after earlier chunks have
    // drained (see `next_chunk_pixels`). The first chunk is bounded by
    // FIRST_DISPATCH_MAX_TUPLES, so this loop is what drives the chunk size to its limit.
    for sample in 0..4u32 {
        renderer
            .accumulate(&scene, sample, 1, &mut accum)
            .unwrap_or_else(|e| panic!("wavefront 1920x1080 dispatch #{sample} errored: {e}"));
    }
    assert!(
        accum.iter().any(|v| v.length_squared() > 0.0),
        "a lit studio-rig scene must leave SOME nonzero radiance in accum"
    );
}

/// The readback copies only the live prefix of the staging buffer: after a large frame has
/// grown the staging slots, a small frame's single chunk must leave `xyz_scratch` at exactly
/// `pixels * 3` floats, not at the staging capacity.
#[test]
fn readback_copies_only_the_live_chunk_prefix_after_staging_has_grown() {
    let Some(mut renderer) =
        renderer_or_skip("readback_copies_only_the_live_chunk_prefix_after_staging_has_grown")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);

    // Large frame first: grows both staging slots to its byte-budget capacity.
    let (big_w, big_h) = (480u32, 360u32);
    let big = GpuFrameScene {
        camera: &camera,
        width: big_w,
        height: big_h,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment,
    };
    let mut big_accum = vec![Vec3::ZERO; (big_w * big_h) as usize];
    renderer
        .accumulate(&big, 0, 1, &mut big_accum)
        .expect("the large frame renders");

    // Small frame: one chunk of exactly 8x8 pixels.
    let (w, h) = (8u32, 8u32);
    let small = GpuFrameScene {
        width: w,
        height: h,
        ..big
    };
    let mut accum = vec![Vec3::ZERO; (w * h) as usize];
    renderer
        .accumulate(&small, 0, 1, &mut accum)
        .expect("the small frame renders");
    assert_eq!(
        renderer.xyz_scratch[0].len(),
        // Three XYZ sums and four lost-light values per pixel.
        (w * h) as usize * 7,
        "xyz_scratch must hold only the last chunk's live floats, not the staging capacity"
    );
}

/// After [`GpuFrameRenderer::abandon_in_flight`], the renderer is
/// permanently poisoned -- `GpuFrameRenderer::accumulate_turn` (reached here via
/// the public [`GpuFrameRenderer::accumulate`]) must return
/// [`GpuFrameError::DeviceLost`], every time, never dispatch into it again.
#[test]
fn abandon_in_flight_poisons_the_renderer_permanently() {
    let Some(mut renderer) = renderer_or_skip("abandon_in_flight_poisons_the_renderer_permanently")
    else {
        return;
    };
    renderer.abandon_in_flight();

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
    let first = renderer.accumulate(&scene, 0, 1, &mut accum);
    assert!(
        matches!(first, Err(GpuFrameError::DeviceLost(_))),
        "expected DeviceLost right after abandon_in_flight, got {first:?}"
    );
    // A SECOND call must decline identically -- poisoning is permanent, not a
    // one-shot signal that clears itself.
    let second = renderer.accumulate(&scene, 0, 1, &mut accum);
    assert!(
        matches!(second, Err(GpuFrameError::DeviceLost(_))),
        "expected DeviceLost again on a second call, got {second:?}"
    );
}

/// An injected device loss (standing
/// in for a real uncaptured `wgpu::Error` the `on_uncaptured_error` handler would
/// otherwise have to be provoked to actually observe), turns the very next turn into
/// [`GpuFrameError::DeviceLost`] -- the mechanism `GpuFrameRenderer::
/// accumulate_turn_body` uses to convert what would otherwise be a wgpu-panicking
/// uncaptured error into an ordinary `Err` return.
#[test]
fn recorded_loss_turns_the_next_frame_into_device_lost() {
    let Some(mut renderer) =
        renderer_or_skip("recorded_loss_turns_the_next_frame_into_device_lost")
    else {
        return;
    };
    renderer
        .ctx
        .record_test_failure("injected device loss".to_owned());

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
    assert!(
        matches!(result, Err(GpuFrameError::DeviceLost(_))),
        "expected DeviceLost, got {result:?}"
    );
}

/// A validation or out-of-memory error recorded by the uncaptured-error handler declines
/// the one request that met it ([`GpuFrameError::Declined`]) and is forgotten; it is not a device
/// loss, so the renderer renders the next request. A loss text after it stays a loss.
#[test]
fn a_recorded_validation_error_declines_one_request_and_keeps_the_device() {
    use crate::renderer::gpu::context::DECLINED_PREFIX;

    let name = "a_recorded_validation_error_declines_one_request_and_keeps_the_device";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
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
    let record = |renderer: &super::GpuFrameRenderer, text: String| {
        renderer.ctx.record_test_failure(text);
    };
    let mut accum = vec![Vec3::splat(7.0); 16];

    record(
        &renderer,
        format!("{DECLINED_PREFIX}Validation Error: bind group"),
    );
    let declined = renderer.accumulate(&scene, 0, 1, &mut accum);
    assert!(
        matches!(&declined, Err(GpuFrameError::Declined(text)) if text.contains("bind group")),
        "expected Declined, got {declined:?}"
    );
    // A declined frame leaves the caller's sums as they were.
    assert!(
        accum.iter().all(|p| *p == Vec3::splat(7.0)),
        "accum changed by a declined frame"
    );
    assert!(
        renderer.ctx.failure().is_none(),
        "the declined error is forgotten"
    );
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("the device and the renderer stay in use after a declined request");

    record(&renderer, format!("{DECLINED_PREFIX}Validation Error: x"));
    record(&renderer, "device lost (Unknown): reset".to_owned());
    let lost = renderer.accumulate(&scene, 0, 1, &mut accum);
    assert!(
        matches!(lost, Err(GpuFrameError::DeviceLost(_))),
        "a loss behind the error stays a loss, got {lost:?}"
    );
}

/// Three pixels with four tuples each for the CPU and GPU reduction comparison.
const fn reduction_samples() -> [[f32; 3]; 12] {
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    // 3 pixels x 4 samples. Pixel 0 mixes finite, NaN and Inf samples; pixel 1 is all
    // finite; pixel 2 is all non-finite (must come out exactly zero, not NaN).
    [
        [1.0, 2.0, 3.0],
        [nan, 1.0, 1.0],
        [4.0, 5.0, 6.0],
        [1.0, inf, 1.0],
        [0.5, 0.25, 0.125],
        [0.5, 0.25, 0.125],
        [0.5, 0.25, 0.125],
        [0.5, 0.25, 0.125],
        [nan, nan, nan],
        [-inf, 0.0, 0.0],
        [0.0, 0.0, inf],
        [f32::from_bits(0x7fc0_1234), 1.0, 1.0],
    ]
}

/// `reduce_xyz_main` applies the shared non-finite rule: a tuple with any NaN/±Inf
/// component is dropped from its pixel's sum (the caller still counts it), exactly as
/// its CPU twin `add_finite_sample` does. Dispatches the real `reduce_xyz.wgsl` source
/// standalone over hand-written tuples -- the transport kernel has no reachable NaN
/// producer to provoke one with -- and checks every pixel sum is finite and
/// bit-identical to the CPU rule's sum over the same tuples in the same order.
#[test]
fn reduce_drops_non_finite_samples_like_its_cpu_twin() {
    let Some(renderer) = renderer_or_skip("reduce_drops_non_finite_samples_like_its_cpu_twin")
    else {
        return;
    };
    let ctx = &renderer.ctx;
    let samples = reduction_samples();
    let (num_pixels, num_samples) = (3u32, 4u32);

    // Exact-sized buffers without a tail.
    let params = super::GpuReduceParams {
        num_pixels,
        num_samples,
        lost_tail: 0,
        _pad1: 0,
    };
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "reduce non-finite test",
        super::REDUCE_SHADER_SRC,
        "reduce_xyz_main",
    );
    let params_buf = compute::upload(
        &ctx.device,
        "reduce non-finite test params",
        std::slice::from_ref(&params),
        wgpu::BufferUsages::UNIFORM,
    );
    let input_buf = compute::upload(
        &ctx.device,
        "reduce non-finite test input",
        samples.as_flattened(),
        wgpu::BufferUsages::STORAGE,
    );
    let output_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "reduce non-finite test output",
        (num_pixels * 3) as usize,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "reduce non-finite test bind group",
        &pipeline,
        &[(0, &params_buf), (1, &input_buf), (2, &output_buf)],
    );
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .expect("the non finite reduce dispatch finishes");
    let gpu: Vec<f32> = ctx
        .checked_readback(
            &output_buf,
            (num_pixels * 3) as usize,
            "gpu_hardware_tests::reduce_non_finite",
        )
        .expect("the non finite reduce reads back");

    for (pixel, tuples) in samples.chunks(num_samples as usize).enumerate() {
        let mut cpu = Vec3::ZERO;
        for t in tuples {
            add_finite_sample(&mut cpu, Vec3::from_array(*t));
        }
        let gpu_sum = Vec3::new(gpu[pixel * 3], gpu[pixel * 3 + 1], gpu[pixel * 3 + 2]);
        assert!(
            gpu_sum.is_finite(),
            "pixel {pixel}: GPU sum {gpu_sum} is not finite"
        );
        assert_eq!(
            gpu_sum.to_array().map(f32::to_bits),
            cpu.to_array().map(f32::to_bits),
            "pixel {pixel}: GPU reduction {gpu_sum} differs from the CPU rule's {cpu}"
        );
    }
    assert_eq!(
        Vec3::from_slice(&gpu[0..3]),
        Vec3::new(5.0, 7.0, 9.0),
        "pixel 0 keeps only its finite samples"
    );
    assert_eq!(
        Vec3::from_slice(&gpu[6..9]),
        Vec3::ZERO,
        "an all-non-finite pixel sums to zero"
    );
}

/// Repeated turns with changing cameras and sizes never poison the renderer. Mirrors the
/// viewport's render loop: full-frame `accumulate` calls at a realistic resolution, each with
/// a new camera pose (as orbit drags produce), an advancing `sample_offset`, and a reduced
/// preview size while the camera moves. Every call must succeed. The panic message on a
/// `DeviceLost` carries the captured error text.
#[test]
fn repeated_turns_with_camera_changes_never_poison_the_renderer() {
    let Some(mut renderer) =
        renderer_or_skip("repeated_turns_with_camera_changes_never_poison_the_renderer")
    else {
        return;
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);

    // Full viewport size, then a reduced preview size, then back to full. See
    // `effective_dimensions` in `apps/pleochroma-cut/src/bridge/render_thread/local_preview.rs`.
    let full = (480u32, 360u32);
    let preview = (160u32, 120u32);
    let sizes = [full, full, preview, preview, full, full, full];

    let mut sample_offset = 0u32;
    for (turn, &(width, height)) in sizes.iter().enumerate() {
        // A fresh yaw/pitch every turn -- exactly what `on_camera_orbit` writes into
        // `RenderContext` on every `moved` event mid-drag.
        let yaw = (turn as f32).mul_add(0.37, 0.1);
        let pitch = (turn as f32).mul_add(0.11, 0.2).clamp(-1.4, 1.4);
        let camera = Camera::new(yaw, pitch, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let scene = GpuFrameScene {
            camera: &camera,
            width,
            height,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment,
        };
        let spp = 2u32;
        let mut accum = vec![Vec3::ZERO; (width * height) as usize];
        let result = renderer.accumulate(&scene, sample_offset, spp, &mut accum);
        if let Err(GpuFrameError::DeviceLost(ref why)) = result {
            panic!(
                "turn {turn} ({width}x{height}, yaw={yaw}, pitch={pitch}) was declared \
                 DeviceLost -- this is the exact poisoning the bug report describes: \
                 {why}"
            );
        }
        result.unwrap_or_else(|e| panic!("turn {turn} failed: {e}"));
        sample_offset += spp;
    }
}

// The destroyed-device test.
mod destroyed;

// The whole-frame decline of an oversized environment map.
mod oversized_frame;

// The out-of-memory retirement test.
mod retire;

// The warm-up test and the escaped-energy diagnostic.
mod warm;
