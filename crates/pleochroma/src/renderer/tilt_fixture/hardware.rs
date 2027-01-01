//! The tilted scene of the Path-Traced GPU engines' sky-axis tests: the CPU
//! fixture's stone, cameras and 40 degree tilt, compared sample for sample.
//!
//! The metric is the one of the megakernel's HDR rotation twin: the median relative difference
//! of a pixel's Y sum between the GPU and the CPU is at most three times the same difference of
//! the table-up view plus `1e-3`, and a picture that has to differ is at least ten times
//! further away.

use glam::Vec3;

use crate::{
    geometry::{
        GpuFacetPlane,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, Estimator, LightingPreset, add_finite_sample,
            build_plane_soa,
            camera::FACE_UP_PITCH,
            pixel_rotations, sample_draws,
            surface::SurfaceScene,
            transport::{PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared},
        },
    },
    renderer::frame_scene::FrameScene,
};

use super::{TILT_DEG, camera_at, lopsided_stone};

/// Pixels per side.
pub(in crate::renderer) const SIDE: u32 = 32;
/// Samples per pixel.
pub(in crate::renderer) const SPP: u32 = 4;
/// The bounce limit of every picture.
pub(in crate::renderer) const MAX_BOUNCES: u32 = 8;
/// The two lightings that follow the viewer.
pub(in crate::renderer) const PRESETS: [LightingPreset; 2] =
    [LightingPreset::IsoHemisphere, LightingPreset::Aset];

/// One of the three pictures of a lighting.
#[derive(Clone, Copy, Debug)]
pub(in crate::renderer) enum View {
    /// The camera tilted by 40 degrees, the lighting turned with it.
    Turned,
    /// The camera over the table, the lighting turned for it.
    TableUp,
    /// The camera tilted by 40 degrees, the lighting as built.
    Unturned,
}

/// The camera of `view`.
pub(in crate::renderer) fn view_camera(view: View) -> Camera {
    match view {
        View::TableUp => camera_at(FACE_UP_PITCH),
        View::Turned | View::Unturned => camera_at(FACE_UP_PITCH - TILT_DEG.to_radians()),
    }
}

/// The lighting `preset` of `view`, as the frame's host hands it to an engine.
pub(in crate::renderer) fn view_environment(
    preset: LightingPreset,
    view: View,
) -> EnvironmentSource<'static> {
    let built = preset.studio(1.0, 0.85, 0.95);
    match view {
        View::Turned | View::TableUp => built.for_viewer(view_camera(view).forward),
        View::Unturned => built,
    }
}

/// The stone and its colorless glass.
pub(in crate::renderer) fn stone() -> (Vec<GpuFacetPlane>, GemMaterial) {
    (
        lopsided_stone(),
        GemMaterial::new_custom("tilt fixture glass", 1.76, 0.0, 0.0, [0.0; 3]),
    )
}

/// The CPU tracer's sample sums of `scene`, pixel for pixel the draws of the GPU kernels.
fn cpu_frame(scene: &FrameScene<'_>) -> Vec<Vec3> {
    let soa = build_plane_soa(scene.planes);
    let prepared = PreparedMaterial::new(scene.material).with_estimator(Estimator::Branching);
    (0..SIDE * SIDE)
        .map(|pixel| {
            let rot = pixel_rotations(pixel);
            let mut sum = Vec3::ZERO;
            for sample in 0..SPP {
                let draws = sample_draws(pixel, sample, &rot);
                let ray = scene.camera.generate_ray(
                    (pixel % SIDE) as f32,
                    (pixel / SIDE) as f32,
                    SIDE as f32,
                    SIDE as f32,
                    draws.jitter_x,
                    draws.jitter_y,
                );
                let xyz = trace_spectral_ray_prepared(
                    TraceRequest::new(
                        TraceRay {
                            initial_ray: ray,
                            max_bounces: MAX_BOUNCES,
                            environment: scene.environment,
                            rng_seed: draws.seed,
                            hero_rand: draws.hero_rand,
                        },
                        StoneGeometry {
                            planes: scene.planes,
                            tools: &[],
                        },
                        &soa,
                        PreparedTools::none(),
                        &[],
                    ),
                    &prepared,
                    None,
                    SurfaceScene::IDEAL,
                );
                add_finite_sample(&mut sum, xyz);
            }
            sum
        })
        .collect()
}

/// The sum of Y over the CPU picture of `scene`.
pub(in crate::renderer) fn cpu_total_y(scene: &FrameScene<'_>) -> f64 {
    cpu_frame(scene).iter().map(|v| f64::from(v.y)).sum()
}

/// The pixels of `reference` that hold light.
fn lit(reference: &[Vec3]) -> Vec<usize> {
    (0..reference.len())
        .filter(|&at| reference[at].y > 0.0)
        .collect()
}

/// The pixels whose Y differs by more than a tenth between the two pictures.
pub(in crate::renderer) fn sensitive(a: &[Vec3], b: &[Vec3]) -> Vec<usize> {
    (0..a.len())
        .filter(|&at| (a[at].y - b[at].y).abs() > 0.1 * a[at].y.abs().max(b[at].y.abs()))
        .collect()
}

/// The median over `pixels` of the relative difference of the two pictures' Y sums.
pub(in crate::renderer) fn median_difference(a: &[Vec3], b: &[Vec3], pixels: &[usize]) -> f32 {
    assert!(!pixels.is_empty(), "no pixel to compare");
    let mut differences: Vec<f32> = pixels
        .iter()
        .map(|&at| {
            let (a, b) = (a[at].y, b[at].y);
            (a - b).abs() / a.abs().max(b.abs()).max(1e-6)
        })
        .collect();
    differences.sort_by(f32::total_cmp);
    differences[differences.len() / 2]
}

/// Holds one GPU engine to the CPU engine for both viewer lightings; `render` gives the sample
/// sums of samples `0..SPP` of a scene.
///
/// Each lighting draws the turned view, the table-up control and the unturned view. The
/// sensitive region is where the CPU's turned and unturned pictures differ; inside it the GPU
/// follows the CPU picture of the same lighting and not the other one.
pub(in crate::renderer) fn assert_follows_the_cpu(
    label: &str,
    mut render: impl FnMut(&FrameScene<'_>) -> Vec<Vec3>,
) {
    let (planes, material) = stone();
    for preset in PRESETS {
        let mut pair = |view| {
            let camera = view_camera(view);
            let scene = FrameScene {
                camera: &camera,
                width: SIDE,
                height: SIDE,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: MAX_BOUNCES,
                environment: view_environment(preset, view),
            };
            (render(&scene), cpu_frame(&scene))
        };
        let (gpu_turned, cpu_turned) = pair(View::Turned);
        let (gpu_up, cpu_up) = pair(View::TableUp);
        let (gpu_unturned, cpu_unturned) = pair(View::Unturned);

        let region = sensitive(&cpu_turned, &cpu_unturned);
        assert!(
            region.len() >= 20,
            "{label} {preset:?}: only {} pixels show the axis",
            region.len()
        );
        let control = median_difference(&gpu_up, &cpu_up, &lit(&cpu_up));
        let limit = 3.0_f32.mul_add(control, 1e-3);
        let turned = median_difference(&gpu_turned, &cpu_turned, &lit(&cpu_turned));
        let turned_there = median_difference(&gpu_turned, &cpu_turned, &region);
        let unturned_there = median_difference(&gpu_unturned, &cpu_unturned, &region);
        let crossed = median_difference(&gpu_turned, &cpu_unturned, &region);
        let crossed_back = median_difference(&gpu_unturned, &cpu_turned, &region);
        println!(
            "sky axis twin -- {label} {preset:?}: {} sensitive pixels; median relative \
             difference GPU to CPU: table up {control:.3e}, turned {turned:.3e} \
             ({turned_there:.3e} in the region), unturned {unturned_there:.3e}; crossed \
             {crossed:.3e} and {crossed_back:.3e}",
            region.len()
        );
        for (what, got) in [
            ("turned", turned),
            ("turned, sensitive pixels", turned_there),
            ("unturned, sensitive pixels", unturned_there),
        ] {
            assert!(
                got <= limit,
                "{label} {preset:?} {what}: {got:.3e} from the CPU, limit {limit:.3e}"
            );
        }
        assert!(
            crossed > 10.0 * turned_there.max(1e-4),
            "{label} {preset:?}: the turned frame also matches the unturned lighting \
             ({crossed:.3e})"
        );
        assert!(
            crossed_back > 10.0 * unturned_there.max(1e-4),
            "{label} {preset:?}: the unturned frame also matches the turned lighting \
             ({crossed_back:.3e})"
        );
    }
}

/// The picture a GPU engine draws of a tilted view under the lighting as built is the
/// CPU picture under that lighting, its dome over the table, and not the turned one.
pub(in crate::renderer) fn assert_keeps_the_dome_over_the_table(
    label: &str,
    mut render: impl FnMut(&FrameScene<'_>) -> Vec<Vec3>,
) {
    let (planes, material) = stone();
    let camera = view_camera(View::Unturned);
    for preset in PRESETS {
        let scene = FrameScene {
            camera: &camera,
            width: SIDE,
            height: SIDE,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: MAX_BOUNCES,
            environment: view_environment(preset, View::Unturned),
        };
        assert_eq!(scene.environment.sky_axis(), Vec3::Y, "{preset:?}");
        let gpu = render(&scene);
        assert_eq!(scene.environment.sky_axis(), Vec3::Y, "{preset:?}");
        let over_the_table = cpu_frame(&scene);
        let turned = cpu_frame(&scene.lit_for_viewer());
        let region = sensitive(&over_the_table, &turned);
        assert!(
            region.len() >= 20,
            "{label} {preset:?}: only {} pixels show the axis",
            region.len()
        );
        let near = median_difference(&gpu, &over_the_table, &region);
        let far = median_difference(&gpu, &turned, &region);
        println!(
            "unturned tilted frame -- {label} {preset:?}: {near:.3e} from the dome over the \
             table, {far:.3e} from the turned one, {} pixels",
            region.len()
        );
        assert!(
            far > 10.0 * near.max(1e-4),
            "{label} {preset:?}: {near:.3e} from the dome over the table, {far:.3e} from the \
             turned one"
        );
    }
}
