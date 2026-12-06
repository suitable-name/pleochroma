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

use std::sync::atomic::Ordering;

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

/// An environment map whose texels exceed `max_storage_buffer_binding_size` must decline
/// cleanly, with [`GpuFrameError::UnsupportedEnvironment`], not panic or hang.
///
/// The limit comes from the adapter (`GpuContext::acquire_async` raises it above the 128 MiB
/// WebGPU baseline), so the map is sized from the device: 4096 texels wide and one row more
/// than fits (`4096*h*16` bytes just over the limit; on a 128 MiB device that is 4096x2049).
/// A device whose limit would need a map over about 700 MiB of host memory skips the test.
#[test]
fn oversized_hdr_environment_is_declined_not_panicked() {
    let Some(mut renderer) = renderer_or_skip("oversized_hdr_environment_is_declined_not_panicked")
    else {
        return;
    };
    let max_binding = renderer.ctx.device.limits().max_storage_buffer_binding_size;
    let width = 4096_usize;
    let row_bytes = u64::try_from(width).expect("4096 fits u64") * 16;
    let height = usize::try_from(max_binding / row_bytes + 1).unwrap_or(usize::MAX);
    // Host memory of the map: 12 bytes per texel (`[f32; 3]`).
    if height.saturating_mul(width).saturating_mul(12) > 700 * 1024 * 1024 {
        eprintln!(
            "oversized_hdr_environment_is_declined_not_panicked: the device binding limit \
             ({max_binding} bytes) is too large to build an oversized map; skipped"
        );
        return;
    }
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let map = EnvironmentMap::from_rgb(width, height, vec![[0.0, 0.0, 0.0]; width * height])
        .expect("black texels of the stated size are a self-consistent buffer");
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
    let result = renderer.accumulate(&scene, 0, 1, &mut accum);
    assert!(
        matches!(result, Err(GpuFrameError::UnsupportedEnvironment)),
        "expected UnsupportedEnvironment, got {result:?}"
    );
    // Must be a clean, per-call decline -- NOT a poisoned/DeviceLost renderer. A
    // later call with an in-bounds map on the SAME renderer must still work.
    let small_map = EnvironmentMap::uniform(1024, 512, [1.0, 1.0, 1.0]);
    let scene2 = GpuFrameScene {
        environment: EnvironmentSource::hdr(&small_map),
        ..scene
    };
    renderer
        .accumulate(&scene2, 0, 1, &mut accum)
        .expect("a 1024x512 HDR map is well within the device's binding limit");
}

/// The in-bounds counterpart to the oversized-map test above: a 1024x512 map --
/// comfortably under 128 MiB (`1024*512*16 = 8_388_608` bytes) -- must render,
/// standalone (not merely as the second half of that test).
#[test]
fn in_bounds_hdr_environment_renders() {
    let Some(mut renderer) = renderer_or_skip("in_bounds_hdr_environment_renders") else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
        matches!(result, Err(GpuFrameError::InvalidRequest(_))),
        "expected InvalidRequest, got {result:?}"
    );
    assert!(untouched.iter().all(|v| *v == Vec3::ZERO));
    renderer
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("the renderer is not poisoned by the declined frame");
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
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
    if renderer.pipeline_kind() != GpuPipelineKind::Wavefront {
        println!(
            "skipping wavefront_1080p_dispatch_does_not_error_as_the_ema_grows: this \
             device cannot bind enough buffers for the wavefront pipeline \
             (set_pipeline_kind fell back to Megakernel)"
        );
        return;
    }
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
        (w * h) as usize * 3,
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

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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

/// `GpuContext::validation_error_seen`, set directly (standing
/// in for a real uncaptured `wgpu::Error` the `on_uncaptured_error` handler would
/// otherwise have to be provoked to actually observe), turns the very next turn into
/// [`GpuFrameError::DeviceLost`] -- the mechanism `GpuFrameRenderer::
/// accumulate_turn_body` uses to convert what would otherwise be a wgpu-panicking
/// uncaptured error into an ordinary `Err` return.
#[test]
fn validation_error_seen_flag_turns_the_next_turn_into_device_lost() {
    let Some(mut renderer) =
        renderer_or_skip("validation_error_seen_flag_turns_the_next_turn_into_device_lost")
    else {
        return;
    };
    renderer
        .ctx
        .validation_error_seen
        .store(true, Ordering::Relaxed);

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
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
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    // 3 pixels x 4 samples. Pixel 0 mixes finite, NaN and Inf samples; pixel 1 is all
    // finite; pixel 2 is all non-finite (must come out exactly zero, not NaN).
    let samples: [[f32; 3]; 12] = [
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
    ];
    let (num_pixels, num_samples) = (3u32, 4u32);

    let params = super::GpuReduceParams {
        num_pixels,
        num_samples,
        _pad0: 0,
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
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1));
    let gpu: Vec<f32> = compute::readback(
        &ctx.device,
        &ctx.queue,
        &output_buf,
        (num_pixels * 3) as usize,
    );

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
        let camera = Camera::new(yaw, pitch, 5.0, 18.0);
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

/// A declined out-of-memory error while the sorted wavefront grew its buffers retires that
/// engine for the renderer, and the next frame is the plain megakernel's, bit for bit.
#[test]
fn an_out_of_memory_decline_retires_the_sorted_engine_and_the_next_frame_matches_plain() {
    use super::{SortedSwitch, equivalence::pin_plain_megakernel, failure::GrowingEngine};
    use crate::optics::raytracer::Estimator;

    let name =
        "an_out_of_memory_decline_retires_the_sorted_engine_and_the_next_frame_matches_plain";
    let Some(mut victim) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut plain) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    victim.set_sorted(SortedSwitch::On(super::SortedSettings::with_pool(
        256 * 1024 * 1024,
    )));
    victim.set_stage_ends(Some(Vec::new()));
    victim.set_estimator(Some(Estimator::Branching));
    victim.engine_memory.note_growth(GrowingEngine::Sorted);
    victim.settle_after_error(&GpuFrameError::Declined(
        "[out of memory] Out of Memory".to_string(),
    ));
    assert!(!victim.engine_memory.allows(GrowingEngine::Sorted));

    pin_plain_megakernel(&mut plain);
    let render = |renderer: &mut super::GpuFrameRenderer| {
        let mut accum = vec![Vec3::ZERO; 256];
        renderer
            .accumulate(&scene, 0, 2, &mut accum)
            .expect("the frame renders");
        accum
    };
    let got = render(&mut victim);
    let want = render(&mut plain);
    let same = got
        .iter()
        .zip(&want)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    assert!(
        same,
        "the frame after the retirement differs from the plain megakernel's"
    );
}

/// Warming builds a scene's pipelines up front and changes nothing else: the pipelines held
/// after an accumulation are the ones held after the warm-up, and the frame is bit for bit the
/// frame of a renderer that was never warmed (the warm-up advances no sample index).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn warming_prepares_the_pipelines_and_leaves_the_frame_unchanged() {
    use super::{TurnRequest, classify_material};
    use crate::renderer::gpu_backend::GpuWarmFamilies;

    let name = "warming_prepares_the_pipelines_and_leaves_the_frame_unchanged";
    let Some(mut warmed) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut cold) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let (width, height, spp) = (16u32, 16u32, 2u32);
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    let request = TurnRequest {
        scene: &scene,
        tools: &[],
        pipeline_class: class,
        sample_offset: 0,
        spp,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
    };
    let families = GpuWarmFamilies {
        live: true,
        path_cache: true,
    };
    warmed
        .warm_pipelines(&request, families)
        .expect("warming a supported scene succeeds");
    let held = |renderer: &super::GpuFrameRenderer| {
        renderer.pipelines_specialised.len() + renderer.staged.pipelines.len()
    };
    let after_warm = held(&warmed);

    let num_pixels = (width * height) as usize;
    let mut from_warmed = vec![Vec3::ZERO; num_pixels];
    warmed
        .accumulate_via_pipeline(&scene, class, 0, spp, &mut from_warmed, None)
        .expect("the warmed renderer renders");
    let mut from_cold = vec![Vec3::ZERO; num_pixels];
    cold.accumulate_via_pipeline(&scene, class, 0, spp, &mut from_cold, None)
        .expect("the cold renderer renders");

    assert_eq!(
        held(&warmed),
        after_warm,
        "the first frame still compiled a pipeline after the warm-up"
    );
    assert!(
        from_warmed.iter().any(|v| v.length_squared() > 0.0),
        "the warmed frame is black"
    );
    let same = from_warmed
        .iter()
        .zip(&from_cold)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    assert!(same, "warming changed the frame");
}

/// Diagnostic: the energy a sample escapes with per bounce cap, CPU against GPU.
///
/// Both sides of this test run the same estimator, so they agree at every cap (within 0.0002
/// percent on the server's GPU). The two sides of the scattering furnace anchor do not run the
/// same estimator (see `SCATTERING_FURNACE_MAX_BOUNCES` in `estimator_check/furnace.rs`).
///
/// It renders the lossless scattering furnace stone (`sigma_a == 0`, `sigma_s = 1.2`, `g = 0.4`, a
/// uniform HDR map of radiance 2.5) on the CPU and on the GPU at bounce caps 1 to 12, over the
/// same sample indices, and prints per cap the mean Y a sample escapes with on each side, the
/// step from the cap before, and the relative difference of the GPU from the CPU. A cap at which
/// the two steps part is where the engines count a path differently. The GPU runs the plain
/// megakernel with the branching estimator; the CPU side follows the process estimator. The test
/// asserts only that both sides traced light.
#[cfg(feature = "gpu-self-test")]
#[test]
#[ignore = "diagnostic: prints the escaped energy per bounce cap; run on request"]
fn the_escaped_energy_per_bounce_cap_of_the_scattering_furnace_cpu_against_gpu() {
    use crate::renderer::gpu::{estimator_check::furnace_material, hybrid::cpu_accumulate};

    let name = "the_escaped_energy_per_bounce_cap_of_the_scattering_furnace_cpu_against_gpu";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    super::equivalence::pin_plain_megakernel(&mut renderer);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = furnace_material().with_scattering(1.2, 0.4);
    let map = EnvironmentMap::uniform(4, 4, [2.5, 2.5, 2.5]);
    let (width, height, spp) = (32u32, 32u32, 400u32);
    let pixels = (width * height) as usize;
    let samples = f64::from(width * height * spp);
    let escaped = |frame: &[Vec3]| frame.iter().map(|p| f64::from(p.y)).sum::<f64>() / samples;

    println!("cap    cpu mean Y    gpu mean Y      cpu step      gpu step   gpu vs cpu %");
    let mut previous: Option<(f64, f64)> = None;
    for max_bounces in 1..=12u32 {
        let scene = GpuFrameScene {
            camera: &camera,
            width,
            height,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces,
            environment: EnvironmentSource::hdr(&map),
        };
        let mut cpu = vec![Vec3::ZERO; pixels];
        cpu_accumulate(&scene, 0, spp, &mut cpu);
        let mut gpu = vec![Vec3::ZERO; pixels];
        renderer
            .accumulate(&scene, 0, spp, &mut gpu)
            .expect("the scattering furnace stone is GPU-supported");
        let (cpu_y, gpu_y) = (escaped(&cpu), escaped(&gpu));
        let (cpu_step, gpu_step) = previous.map_or((cpu_y, gpu_y), |(cpu_before, gpu_before)| {
            (cpu_y - cpu_before, gpu_y - gpu_before)
        });
        let relative = (gpu_y - cpu_y) / cpu_y * 100.0;
        println!(
            "{max_bounces:>3} {cpu_y:>13.6} {gpu_y:>13.6} {cpu_step:>13.6} {gpu_step:>13.6} \
             {relative:>13.4}"
        );
        previous = Some((cpu_y, gpu_y));
    }
    let (cpu_y, gpu_y) = previous.expect("the loop ran for twelve caps");
    assert!(
        cpu_y > 0.0 && gpu_y > 0.0,
        "both sides must have traced light: cpu {cpu_y}, gpu {gpu_y}"
    );
}
