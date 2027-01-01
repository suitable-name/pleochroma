use super::{WhittedGpuRenderer, env_cache::uploads_on_this_thread};
use crate::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, build_plane_soa},
    },
    renderer::{
        buffers::whitted::GpuWhittedParams,
        env_map::{EnvRotation, EnvironmentMap},
        frame_scene::FrameScene,
        gpu::{
            event_wavefront::compare::{FrameDiff, compare_frames},
            test_support::require_gpu,
        },
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
use glam::Vec3;
use std::sync::Arc;

const fn hdr_scene<'a>(
    camera: &'a Camera,
    planes: &'a [crate::geometry::GpuFacetPlane],
    material: &'a GemMaterial,
    map: &'a EnvironmentMap,
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width: 8,
        height: 8,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 4,
        environment: EnvironmentSource::hdr(map),
    }
}

/// An orbit step changes the camera, not the map: the owned map is repacked and uploaded
/// once, a different map replaces the entry, and a borrowed map is never cached.
#[test]
fn an_owned_hdr_map_is_uploaded_once_across_camera_changes() {
    let Some(context) = require_gpu() else {
        return;
    };
    let renderer =
        pollster::block_on(WhittedGpuRenderer::from_context_async(context)).expect("pipeline");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let options = crate::renderer::engine::RayOptions::default();
    let owned_prep = |camera: &Camera, map: &Arc<EnvironmentMap>| {
        WhittedPrep::new(
            &hdr_scene(camera, &planes, &material, map),
            Fluorescence::none(),
            options,
        )
        .expect("prep")
        .into_owned_with_hdr(Some(Arc::clone(map)))
    };
    let first = Arc::new(EnvironmentMap::uniform(8, 4, [0.7, 0.5, 0.3]));
    let base = uploads_on_this_thread();

    let camera_a = Camera::new(0.2, 0.3, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let scene_a = renderer
        .prepare(
            &hdr_scene(&camera_a, &planes, &material, &first),
            &[],
            &owned_prep(&camera_a, &first),
        )
        .expect("first upload");
    assert_eq!(uploads_on_this_thread(), base + 1);
    assert_eq!(renderer.cached_environment_bytes(), 8 * 4 * 16);

    let camera_b = Camera::new(0.9, 0.3, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let scene_b = renderer
        .prepare(
            &hdr_scene(&camera_b, &planes, &material, &first),
            &[],
            &owned_prep(&camera_b, &first),
        )
        .expect("orbit step");
    assert_eq!(
        uploads_on_this_thread(),
        base + 1,
        "camera-only change hits"
    );
    // Buffer equality is wgpu object identity: the same GPU buffer, not a copy.
    assert_eq!(scene_a.environment, scene_b.environment);

    let second = Arc::new(EnvironmentMap::uniform(16, 8, [0.1, 0.2, 0.3]));
    let scene_c = renderer
        .prepare(
            &hdr_scene(&camera_a, &planes, &material, &second),
            &[],
            &owned_prep(&camera_a, &second),
        )
        .expect("different map");
    assert_eq!(uploads_on_this_thread(), base + 2);
    assert_ne!(scene_a.environment, scene_c.environment);
    assert_eq!(
        renderer.cached_environment_bytes(),
        16 * 8 * 16,
        "one entry: the old map was released from the cache"
    );
    assert_eq!(Arc::strong_count(&first), 1, "the cache dropped its pin");

    // A borrowed `Hdr(&map)` has no owner to pin, so every prepare uploads again.
    let borrowed = WhittedPrep::new(
        &hdr_scene(&camera_a, &planes, &material, &second),
        Fluorescence::none(),
        options,
    )
    .expect("prep");
    for step in 1..=2 {
        renderer
            .prepare(
                &hdr_scene(&camera_a, &planes, &material, &second),
                &[],
                &borrowed,
            )
            .expect("borrowed upload");
        assert_eq!(uploads_on_this_thread(), base + 2 + step);
    }
}

/// A map whose texels differ in every column, so a turn of the lookup changes the picture.
fn gradient_map(width: u8, height: u8) -> EnvironmentMap {
    let mut pixels = Vec::with_capacity(usize::from(width) * usize::from(height));
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (f32::from(x), f32::from(y));
            pixels.push([
                fx.mul_add(0.3, 1.0),
                fy.mul_add(0.2, 0.5),
                fx.mul_add(-0.1, 2.0),
            ]);
        }
    }
    EnvironmentMap::from_rgb(usize::from(width), usize::from(height), pixels).expect("gradient map")
}

/// The CPU and the device frame of the 24 x 16 clear-stone scene lit by `environment`.
fn hdr_cpu_and_gpu_frames(
    renderer: &mut WhittedGpuRenderer,
    environment: EnvironmentSource<'_>,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment,
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        crate::renderer::engine::RayOptions {
            aa_taps: 4,
            fire: true,
        },
    )
    .expect("prep");
    let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
    let gpu = renderer
        .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
        .expect("GPU frame");
    let cpu = whitted_pixels_interleaved_geom(
        &scene,
        &[],
        &build_plane_soa(&planes),
        &prep,
        0,
        1,
        crate::renderer::frame_scene::SampleRange::new(0, 4),
    );
    (cpu, gpu)
}

/// A turned map: the kernel's `hdr_world_to_map` agrees with `EnvRotation::to_map`, so the CPU
/// and device frames stay close, and the turn really changes the picture.
///
/// The kernel's `atan2` and `acos` are not bit-identical to the CPU's. Over a gradient map each
/// escape can land a few 1e-5 off, beyond the golden tolerance but within the rounding bound. A
/// wrong turn moves the texel a direction reads, which changes a pixel by percent, so the
/// rounding bound separates the two cases.
#[test]
fn whitted_cpu_gpu_frames_agree_with_a_turned_hdr_map() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let env = gradient_map(16, 8);
    let turned = EnvironmentSource::hdr_at(&env, 1.0).with_hdr_rotation(EnvRotation::from_yaw(0.7));
    let (cpu, gpu) = hdr_cpu_and_gpu_frames(&mut renderer, turned);
    let (cpu_unturned, unturned) =
        hdr_cpu_and_gpu_frames(&mut renderer, EnvironmentSource::hdr_at(&env, 1.0));
    let difference = compare_frames(&cpu, &gpu, 4);
    let unturned_difference = compare_frames(&cpu_unturned, &unturned, 4);
    let allowed = FrameDiff::allowed_rounding_outliers(cpu.len());
    assert!(
        difference.non_finite_pixels == 0 && difference.rounding_failing_pixels <= allowed,
        "{difference:?}; the unturned map: {unturned_difference:?}"
    );
    let moved = compare_frames(&cpu, &unturned, 4).rounding_failing_pixels;
    assert!(
        moved > allowed,
        "the turn moves only {moved} pixels beyond the rounding bound"
    );
}

/// An identity rotation is the default: the same bits on the same device, however it is spelled.
#[test]
fn whitted_identity_hdr_rotation_is_bitwise_the_default_frame() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let env = gradient_map(16, 8);
    let (_, default) = hdr_cpu_and_gpu_frames(&mut renderer, EnvironmentSource::hdr_at(&env, 1.0));
    for rotation in [EnvRotation::IDENTITY, EnvRotation::from_yaw(0.0)] {
        let environment = EnvironmentSource::hdr_at(&env, 1.0).with_hdr_rotation(rotation);
        let (_, frame) = hdr_cpu_and_gpu_frames(&mut renderer, environment);
        assert_eq!(frame, default);
    }
}

/// Turning the map by whole columns (2 pi k / W) equals shifting its columns by k: the device
/// frame of the turned map matches the device frame of the shifted map.
#[test]
fn whitted_gpu_column_shift_equals_a_turned_hdr_map() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let (width, height, shift) = (16_usize, 8_usize, 3_usize);
    let env = gradient_map(16, 8);
    // Texel `x` of the shifted map is texel `x - shift` of the original (wrapping): the turn
    // puts the map's u = 0 at azimuth `shift` columns on.
    let mut shifted_pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            shifted_pixels.push(env.texels()[y * width + (x + width - shift) % width]);
        }
    }
    let shifted = EnvironmentMap::from_rgb(width, height, shifted_pixels).expect("shifted map");
    // 2 pi * 3 / 16.
    let yaw = std::f32::consts::TAU * 3.0 / 16.0;
    let turned = EnvironmentSource::hdr_at(&env, 1.0).with_hdr_rotation(EnvRotation::from_yaw(yaw));
    let (_, turned_frame) = hdr_cpu_and_gpu_frames(&mut renderer, turned);
    let (_, shifted_frame) =
        hdr_cpu_and_gpu_frames(&mut renderer, EnvironmentSource::hdr_at(&shifted, 1.0));
    let difference = compare_frames(&shifted_frame, &turned_frame, 4);
    assert!(difference.tol_passed(turned_frame.len()), "{difference:?}");
}

/// The uniform carries the map's yaw in `key_dir.xy` for the HDR mode and [1, 0] unturned.
#[test]
fn whitted_hdr_uniform_carries_the_rotation_in_key_dir() {
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let env = gradient_map(16, 8);
    let rotation = EnvRotation::from_yaw(0.7);
    for (environment, expected) in [
        (EnvironmentSource::hdr_at(&env, 1.0), [1.0, 0.0, 0.0, 0.0]),
        (
            EnvironmentSource::hdr_at(&env, 1.0).with_hdr_rotation(rotation),
            [rotation.cos_sin()[0], rotation.cos_sin()[1], 0.0, 0.0],
        ),
    ] {
        let scene = FrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment,
        };
        let prep = WhittedPrep::new(
            &scene,
            Fluorescence::none(),
            crate::renderer::engine::RayOptions::default(),
        )
        .expect("prep");
        let params = GpuWhittedParams::new(&scene, 0, &prep);
        assert_eq!(params.modes[1], 2);
        assert_eq!(params.key_dir.map(f32::to_bits), expected.map(f32::to_bits));
    }
}
