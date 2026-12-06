//! The GPU phase B pass against the CPU shader, pixel by pixel (`gpu` feature, adapter needed).
//!
//! The cube of the CPU path cache tests (`renderer::path_cache::tests_support`: a unit cube seen
//! from above, 16 x 16 pixels, 12 bounces, colorless glass of index 1.6; its fixture is private to
//! that module, so it is built again here) is cached on the CPU. The cached pass of the GPU backend
//! shades every cached pixel with `pcb_phase_b_main` and the GPU completion, one sample per pass;
//! the CPU shades the same pixels through `PathCacheFrame::shade_sample`, which is
//! `Shader::shade_position` on the position the sample picks.
//!
//! The two sides use disjoint sample indices (`0..SAMPLES` on the GPU, `SAMPLES..2 * SAMPLES` on
//! the CPU), so their means are independent estimates of the same value and the z score of the
//! difference is a fair test. `assert_z_stats` then bounds every score and the share above 3.
//! (`cached_tests` in `gpu_backend` compares the two sample for sample on the brilliant; this test
//! is the per-pixel-mean, statistical view on the cube the CPU tests use.)

use std::{f32::consts::FRAC_PI_2, sync::atomic::AtomicBool};

use glam::Vec3;

use crate::{
    geometry::GpuFacetPlane,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, build_plane_soa, pixel_rotations, surface::SurfaceScene},
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::FrameScene,
        gpu::test_support::context_or_skip,
        gpu_backend::{CacheTier, GpuAccumulate, GpuBackend, GpuPathCache, GpuSceneRef},
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
        test_stats::{Stats, assert_z_stats, smooth_environment},
    },
};

/// Pixels per side of the frame (the CPU tests' `SIZE`).
const SIZE: u32 = 16;

/// Bounce cap of the frame (the CPU tests' `MAX_BOUNCES`).
const MAX_BOUNCES: u32 = 12;

/// Tile edge in pixels: a 2 x 2 tile frame.
const TILE: u32 = 8;

/// Samples per pixel each side averages.
const SAMPLES: u32 = 96;

/// The largest |z| allowed.
///
/// The neighbouring CPU twins of phase B use 4.0 to 5.0 (`tests_shade`, `cached_tests`). Both
/// sides here draw stratified samples, which only lowers the true spread of a mean below the
/// estimate the z score divides by, so the limit is conservative; the heavy tail of the residual
/// completion (a fired sample is divided by its small probability) is why it is not lower.
const Z_LIMIT: f64 = 4.5;

/// The six faces of the unit cube, as the CPU tests build them.
fn cube_planes() -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .iter()
    .map(|&normal| GpuFacetPlane::new(normal, -1.0))
    .collect()
}

/// The CPU means of every cached pixel: `None` where the cache has no positions for the pixel.
fn cpu_stats(frame: &PathCacheFrame<'_, '_>) -> Vec<Option<Stats>> {
    let mut all = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let rot = pixel_rotations(y * SIZE + x);
            let mut stats = Stats::default();
            let mut cached = false;
            for sample in SAMPLES..2 * SAMPLES {
                let Some(parts) = frame.shade_sample((x, y), sample, &rot) else {
                    break;
                };
                cached = true;
                stats.add(parts.total());
            }
            all.push(cached.then_some(stats));
        }
    }
    all
}

/// The GPU means of the pixels `cached` marks: one single-sample pass per sample index.
fn gpu_stats(
    backend: &GpuBackend,
    scene: &GpuSceneRef<'_>,
    cache: &GpuPathCache<'_, '_, '_>,
    cached: &[bool],
) -> Vec<Stats> {
    let live = LiveTiles::all(SIZE, SIZE, TILE);
    let never_cancel = AtomicBool::new(false);
    let mut stats: Vec<Stats> = cached.iter().map(|_| Stats::default()).collect();
    for sample in 0..SAMPLES {
        let mut accum = vec![Vec3::ZERO; cached.len()];
        let mut half_b = vec![Vec3::ZERO; cached.len()];
        let outcome = backend.try_accumulate_cached_live_cancellable(
            scene,
            &[],
            &SurfaceScene::IDEAL,
            sample,
            1,
            &live,
            cache,
            &mut accum,
            &mut half_b,
            &never_cancel,
        );
        assert_eq!(outcome, GpuAccumulate::Done, "sample {sample}");
        for ((stat, &is_cached), value) in stats.iter_mut().zip(cached).zip(&accum) {
            if is_cached {
                stat.add(*value);
            }
        }
    }
    stats
}

#[test]
fn the_gpu_phase_b_pass_matches_the_cpu_shader_per_pixel_on_the_cube() {
    let name = "the_gpu_phase_b_pass_matches_the_cpu_shader_per_pixel_on_the_cube";
    // The shared skip rule; the backend then makes its own device.
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    drop(ctx);
    let backend = GpuBackend::acquire();

    let planes = cube_planes();
    let soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, FRAC_PI_2, 8.0, 24.0);
    let material = GemMaterial::new_custom("cache test glass", 1.6, 0.0, 0.0, [0.0; 3]);
    // The smooth preset: no small lights, so the statistics are the test's, not the lighting's.
    let environment = smooth_environment();
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: MAX_BOUNCES,
        environment,
    };
    let options = CacheOptions {
        settings: BuildSettings {
            tile: TILE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(
        &scene,
        &soa,
        (&[], Fluorescence::none(), SurfaceScene::IDEAL),
        options,
    )
    .expect("a colorless isotropic cube may use the cache");
    let gpu_scene = GpuSceneRef {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: MAX_BOUNCES,
        environment,
        estimator: None,
    };
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);

    let cpu = cpu_stats(&frame);
    let cached: Vec<bool> = cpu.iter().map(Option::is_some).collect();
    let cached_pixels = cached.iter().filter(|&&is_cached| is_cached).count();
    assert!(
        cached_pixels >= 16,
        "only {cached_pixels} pixels of the cube are cached"
    );
    let gpu = gpu_stats(&backend, &gpu_scene, &cache, &cached);
    backend.release_path_cache(&cache);

    let mut zs = Vec::new();
    for (gpu_pixel, cpu_pixel) in gpu.iter().zip(&cpu) {
        let Some(cpu_pixel) = cpu_pixel else {
            continue;
        };
        zs.extend((0..3).filter_map(|component| gpu_pixel.z_against(cpu_pixel, component)));
    }
    println!(
        "phase B on the cube: {cached_pixels} cached pixels, {} z scores",
        zs.len()
    );
    assert_z_stats(
        &zs,
        Z_LIMIT,
        "GPU phase B against the CPU shader on the cube",
    );
}
