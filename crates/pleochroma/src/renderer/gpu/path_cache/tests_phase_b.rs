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
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, build_plane_soa, pixel_rotations, surface::SurfaceScene,
            transport::PreparedMaterial,
        },
    },
    renderer::{
        adaptive::LiveTiles,
        env_map::EnvironmentMap,
        frame_scene::{FrameScene, StoneExtras},
        gpu::test_support::context_or_skip,
        gpu_backend::{CacheTier, GpuAccumulate, GpuBackend, GpuPathCache, GpuSceneRef},
        path_cache::{
            BuildSettings, CacheOptions, DISPERSION_GATE_BG, PathCacheFrame, Shader,
            build::dispersion_b_minus_g,
        },
        test_stats::{Stats, ZScores, assert_z_stats, component_zs, smooth_environment},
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
fn cpu_stats(frame: &PathCacheFrame<'_, '_>, shader: &Shader<'_, '_>) -> Vec<Option<Stats>> {
    let mut all = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let rot = pixel_rotations(y * SIZE + x);
            let mut stats = Stats::default();
            let mut cached = false;
            for sample in SAMPLES..2 * SAMPLES {
                let Some(parts) = frame.shade_sample(shader, (x, y), sample, &rot) else {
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
            crate::renderer::gpu_backend::GpuPass {
                scene,
                tools: &[],
                surface: &SurfaceScene::IDEAL,
                sample_offset: sample,
                spp: 1,
            },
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

/// Appends the z scores of the GPU means of one pixel against the CPU means, component by
/// component. A component where neither side varies has no z score; there the two means must
/// agree, which is asserted instead of dropping the component.
fn push_pixel_zs(gpu: &Stats, cpu: &Stats, pixel: usize, zs: &mut ZScores) {
    zs.extend(
        &component_zs(gpu, cpu, &format!("pixel {pixel}"))
            .unwrap_or_else(|error| panic!("{error}")),
    );
}

#[test]
fn the_gpu_phase_b_pass_matches_the_cpu_shader_per_pixel_on_the_cube() {
    let material = GemMaterial::new_custom("cache test glass", 1.6, 0.0, 0.0, [0.0; 3]);
    // The smooth preset: no small lights, so the statistics are the test's, not the lighting's.
    assert_phase_b_matches_cpu(
        "the_gpu_phase_b_pass_matches_the_cpu_shader_per_pixel_on_the_cube",
        &material,
        smooth_environment(),
    );
}

/// Phase B reads a record's wavelength bin with `PCB_BIN_SHIFT` /
/// `PCB_BIN_MASK`, the twins of `record::BIN_SHIFT` / `record::BIN_MASK`. A glass far above the
/// dispersion gate caches per-bin records only, and a sky whose radiance differs strongly by
/// wavelength shades each one under its own bin: a shader that read another bin would shift the
/// colors of the GPU frame away from the CPU shader's.
#[test]
fn phase_b_shades_a_per_bin_record_in_its_own_bin() {
    let material = GemMaterial::new_custom("cache test dispersive", 1.8, 0.12, 0.0, [0.0; 3]);
    assert!(
        dispersion_b_minus_g(&material) > DISPERSION_GATE_BG,
        "every record of this glass is per bin"
    );
    // Red-heavy sky: the long-wavelength bins carry far more light than the short ones.
    let sky = EnvironmentMap::uniform(4, 2, [2.0, 0.3, 0.02]);
    assert_phase_b_matches_cpu(
        "phase_b_shades_a_per_bin_record_in_its_own_bin",
        &material,
        EnvironmentSource::hdr(&sky),
    );
}

/// Caches the cube in `material` under `environment` on the CPU, shades every cached pixel on the
/// GPU and on the CPU with disjoint samples, and bounds the z scores of the per-pixel means.
fn assert_phase_b_matches_cpu(
    name: &str,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) {
    // The shared skip rule; the backend then makes its own device.
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    drop(ctx);
    let backend = GpuBackend::acquire();

    let planes = cube_planes();
    let soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, FRAC_PI_2, 8.0, 24.0).expect("a fixed pose is a valid camera");
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material,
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
    let frame = PathCacheFrame::new(&scene, &soa, StoneExtras::plain(), options)
        .expect("a colorless isotropic cube may use the cache");
    let gpu_scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces: MAX_BOUNCES,
        environment,
        estimator: None,
    };
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);

    let shader = frame
        .current_shader(
            &scene,
            &soa,
            StoneExtras::plain(),
            &PreparedMaterial::new(material),
        )
        .expect("the cache serves its own scene");
    let cpu = cpu_stats(&frame, &shader);
    let cached: Vec<bool> = cpu.iter().map(Option::is_some).collect();
    let cached_pixels = cached.iter().filter(|&&is_cached| is_cached).count();
    assert!(
        cached_pixels >= 16,
        "only {cached_pixels} pixels of the cube are cached"
    );
    let gpu = gpu_stats(&backend, &gpu_scene, &cache, &cached);
    backend.release_path_cache(&cache);

    assert_eq!(cpu.len(), gpu.len(), "CPU and GPU pixel coverage");
    let mut zs = ZScores::default();
    for (pixel, (gpu_pixel, cpu_pixel)) in gpu.iter().zip(&cpu).enumerate() {
        let Some(cpu_pixel) = cpu_pixel else {
            continue;
        };
        push_pixel_zs(gpu_pixel, cpu_pixel, pixel, &mut zs);
    }
    println!(
        "phase B on the cube ({name}): {cached_pixels} cached pixels, {} z scores",
        zs.len()
    );
    assert_z_stats(
        &zs,
        Z_LIMIT,
        "GPU phase B against the CPU shader on the cube",
    );
}
