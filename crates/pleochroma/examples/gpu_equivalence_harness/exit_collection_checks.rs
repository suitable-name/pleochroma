//! Exit collection, the estimator every application runs by default.
//!
//! The library's process default is `Branching`, so every other group of this harness dispatches
//! the branching variant of each kernel. This group asks the production frame renderer for both
//! estimators on an isotropic stone (Diamond) and a uniaxial one (Zircon) under a studio rig, the
//! frames the applications trace with exit collection, and compares them with the CPU tracer's
//! frames of the same samples.

use glam::Vec3;
use pleochroma::{
    geometry::{GpuFacetPlane, StandardGemCuts, tool::StoneGeometry},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, Estimator, LightingPreset, add_finite_sample, build_plane_soa,
            intersect_polyhedron, pixel_rotations, sample_draws,
            surface::SurfaceScene,
            transport::{PreparedMaterial, trace_spectral_ray_prepared},
        },
    },
    renderer::gpu::{GpuFrameRenderer, GpuFrameScene},
};

use crate::{common::new_frame_renderer, summary::record_check};

/// Frame edge in pixels.
const SIZE: u32 = 32;
/// Samples per pixel of every frame.
const SPP: u32 = 64;
/// The fewest stone pixels the test frame must have for the statistics to mean anything.
const MIN_STONE_PIXELS: usize = 64;

/// The CPU tracer's frame of `scene` (per-pixel sums of samples `0..SPP`) with `estimator`,
/// traced as `renderer::cpu_frame` traces a pixel.
fn cpu_frame(scene: &GpuFrameScene<'_>, estimator: Estimator) -> Vec<Vec3> {
    let plane_soa = build_plane_soa(scene.planes);
    let prepared = PreparedMaterial::new(scene.material).with_estimator(estimator);
    (0..scene.width * scene.height)
        .map(|pixel| {
            let rot = pixel_rotations(pixel);
            let mut sum = Vec3::ZERO;
            for sample in 0..SPP {
                let draws = sample_draws(pixel, sample, &rot);
                let ray = scene.camera.generate_ray(
                    (pixel % scene.width) as f32,
                    (pixel / scene.width) as f32,
                    scene.width as f32,
                    scene.height as f32,
                    draws.jitter_x,
                    draws.jitter_y,
                );
                let xyz = trace_spectral_ray_prepared(
                    ray,
                    StoneGeometry {
                        planes: scene.planes,
                        tools: &[],
                    },
                    &plane_soa,
                    &[],
                    &prepared,
                    Fluorescence::none(),
                    scene.max_bounces,
                    scene.environment,
                    draws.seed,
                    draws.hero_rand,
                    None,
                    SurfaceScene::IDEAL,
                );
                add_finite_sample(&mut sum, xyz);
            }
            sum
        })
        .collect()
}

/// The median, over the stone pixels, of the relative difference of two frames' Y sums.
fn median_relative_difference(a: &[Vec3], b: &[Vec3], stone: &[bool]) -> f32 {
    let mut diffs: Vec<f32> = a
        .iter()
        .zip(b)
        .zip(stone)
        .filter(|&(_, &on)| on)
        .map(|((a, b), _)| (a.y - b.y).abs() / a.y.abs().max(b.y.abs()).max(1e-6))
        .collect();
    assert!(
        !diffs.is_empty(),
        "median_relative_difference: no stone pixels; callers gate on MIN_STONE_PIXELS"
    );
    diffs.sort_by(f32::total_cmp);
    diffs[diffs.len() / 2]
}

/// The sum over the stone pixels of the difference of two frames' Y, and the root of the sum of
/// its squares. For two unbiased frames of one scene the second number estimates the standard
/// deviation of the first.
fn paired_light_difference(a: &[Vec3], b: &[Vec3], stone: &[bool]) -> (f64, f64) {
    let (mut sum, mut squares) = (0.0f64, 0.0f64);
    for ((a, b), _) in a.iter().zip(b).zip(stone).filter(|&(_, &on)| on) {
        let difference = f64::from(a.y) - f64::from(b.y);
        sum += difference;
        squares = difference.mul_add(difference, squares);
    }
    (sum, squares.sqrt())
}

/// One GPU frame of `scene` with `estimator`, or the error text.
fn gpu_frame(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
) -> Result<Vec<Vec3>, String> {
    renderer.set_estimator(Some(estimator));
    let mut accum = vec![Vec3::ZERO; (SIZE * SIZE) as usize];
    renderer
        .accumulate(scene, 0, SPP, &mut accum)
        .map_err(|error| error.to_string())?;
    Ok(accum)
}

/// The checks of one material. Returns whether they all passed.
fn check_material(
    renderer: &mut GpuFrameRenderer,
    name: &str,
    camera: &Camera,
    planes: &[GpuFacetPlane],
    stone: &[bool],
) -> bool {
    let material =
        GemMaterial::by_name(name).unwrap_or_else(|| panic!("{name} must be a built-in material"));
    let scene = GpuFrameScene {
        camera,
        width: SIZE,
        height: SIZE,
        planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let frames = gpu_frame(renderer, &scene, Estimator::Branching).and_then(|branching| {
        gpu_frame(renderer, &scene, Estimator::ExitCollection).map(|collect| (branching, collect))
    });
    let (gpu_branching, gpu_collect) = match frames {
        Ok(frames) => frames,
        Err(error) => {
            println!("[Exit collection] {name}: FAIL -- the GPU frame failed: {error}");
            return false;
        }
    };
    let switch_honoured = gpu_branching.iter().zip(&gpu_collect).any(|(a, b)| a != b);
    let (light_gap, light_noise) = paired_light_difference(&gpu_collect, &gpu_branching, stone);
    let unbiased = light_gap.abs() <= 4.0 * light_noise;
    let cpu_branching = cpu_frame(&scene, Estimator::Branching);
    let cpu_collect = cpu_frame(&scene, Estimator::ExitCollection);
    let twin_branching = median_relative_difference(&gpu_branching, &cpu_branching, stone);
    let twin_collect = median_relative_difference(&gpu_collect, &cpu_collect, stone);
    let crossed = median_relative_difference(&gpu_collect, &cpu_branching, stone);
    // The branching pair is the yardstick of how closely the two engines agree per pixel.
    let twin_ok = twin_collect <= 3.0f32.mul_add(twin_branching, 1e-3);
    let sample_for_sample = twin_branching < 0.25 * crossed;
    let sample_for_sample_ok = !sample_for_sample || twin_collect < 0.25 * crossed;
    println!(
        "[Exit collection] {name}: GPU against CPU, median relative difference of a stone pixel: \
         branching {twin_branching:.3e}, collected {twin_collect:.3e}, collected against branching \
         {crossed:.3e}; light collected minus branching {light_gap:.3e} against a noise of \
         {light_noise:.3e}"
    );
    let stone_pixels = stone.iter().filter(|&&on| on).count();
    let mut all_ok = true;
    for (ok, what) in [
        (
            switch_honoured,
            "the estimator switch changes the GPU frame",
        ),
        (
            unbiased,
            "the collected GPU frame holds the branching frame's light",
        ),
        (twin_ok, "the GPU collects the CPU's leaves"),
        (
            sample_for_sample_ok,
            "the collected frames agree sample for sample where the branching ones do",
        ),
    ] {
        let ok = record_check(
            &format!("exit collection, {name}: {what}"),
            stone_pixels,
            ok,
        );
        println!("  {what} ... {}", if ok { "PASS" } else { "FAIL" });
        all_ok &= ok;
    }
    all_ok
}

/// The exit-collection group: Diamond and Zircon on the production frame renderer against the
/// CPU tracer, branching and collected. Builds its own `GpuFrameRenderer`, as the other
/// production-renderer groups do. Returns whether every check passed.
pub fn run_exit_collection_checks() -> bool {
    println!();
    println!("== Exit collection (the estimator the applications run) ==");
    let mut renderer = match new_frame_renderer() {
        Ok(renderer) => renderer,
        Err(error) => {
            println!("[Exit collection] FAIL -- could not build a frame renderer: {error}");
            return false;
        }
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone: Vec<bool> = (0..SIZE * SIZE)
        .map(|pixel| {
            let ray = camera.generate_ray(
                (pixel % SIZE) as f32,
                (pixel / SIZE) as f32,
                SIZE as f32,
                SIZE as f32,
                0.0,
                0.0,
            );
            intersect_polyhedron(ray, &planes).is_some()
        })
        .collect();
    let stone_pixels = stone.iter().filter(|&&on| on).count();
    if stone_pixels < MIN_STONE_PIXELS {
        println!(
            "[Exit collection] FAIL -- the stone covers {stone_pixels} pixels of the test frame, \
             fewer than {MIN_STONE_PIXELS}"
        );
        return false;
    }
    let mut all_passed = true;
    for name in ["Diamond", "Zircon"] {
        all_passed &= check_material(&mut renderer, name, &camera, &planes, &stone);
    }
    all_passed
}
