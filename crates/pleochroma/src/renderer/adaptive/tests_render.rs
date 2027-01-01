//! Tests of the CPU adaptive render on a small real scene.

use glam::Vec3;

use super::{AdaptiveImage, AdaptiveRun, AdaptiveSettings, LiveTiles, NoiseMetric};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{BACKDROP_GREY, Camera, LightingPreset, build_plane_soa},
    },
    renderer::{
        cpu_frame::{
            growing_run, render_adaptive_surface, render_adaptive_surface_cached,
            trace_live_tiles_surface, trace_pixels_interleaved_surface,
        },
        frame_scene::{FrameScene, SampleRange, StoneExtras},
    },
    simd::PlanesSoA32,
};

const SIZE: u32 = 16;

/// Runs `f` on a 16 x 16 round brilliant in diamond under the light tent.
fn with_scene<R>(f: impl FnOnce(&FrameScene<'_>, &PlanesSoA32) -> R) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.4, 0.35)
            .with_backdrop(BACKDROP_GREY),
    };
    f(&scene, &soa)
}

fn extras() -> StoneExtras<'static> {
    StoneExtras::plain()
}

fn bits(values: &[Vec3]) -> Vec<[u32; 3]> {
    values
        .iter()
        .map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()])
        .collect()
}

#[test]
fn live_tiles_all_trace_what_the_interleaved_tracer_traces() {
    with_scene(|scene, soa| {
        let pixels = (SIZE * SIZE) as usize;
        let (first, spp) = (3, 6);
        let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
        let live = LiveTiles::all(SIZE, SIZE, 8);
        let pass = SampleRange {
            offset: first,
            count: spp,
        };
        trace_live_tiles_surface(scene, extras(), soa, &live, pass, &mut sum, &mut half)
            .expect("a valid frame");

        let reference = trace_pixels_interleaved_surface(scene, extras(), soa, 0, 1, first, spp)
            .expect("a valid frame");
        assert_eq!(bits(&sum), bits(&reference));

        // The odd-index half is a trace of only the odd samples (3 and 5), added in order.
        let mut odd = vec![Vec3::ZERO; pixels];
        for sample in (first..first + spp).filter(|s| !s.is_multiple_of(2)) {
            let one = trace_pixels_interleaved_surface(scene, extras(), soa, 0, 1, sample, 1)
                .expect("a valid frame");
            for (acc, value) in odd.iter_mut().zip(one) {
                *acc += value;
            }
        }
        assert_eq!(bits(&half), bits(&odd));
        assert!(sum.iter().any(|v| v.length_squared() > 0.0), "a real image");
    });
}

#[test]
fn pixels_outside_the_live_tiles_are_untouched() {
    with_scene(|scene, soa| {
        let pixels = (SIZE * SIZE) as usize;
        let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
        // Tiles 0 (top-left) and 3 (bottom-right) of 2 x 2 tiles.
        let live = LiveTiles::from_indices(SIZE, SIZE, 8, vec![0, 3]);
        let pass = SampleRange {
            offset: 0,
            count: 4,
        };
        trace_live_tiles_surface(scene, extras(), soa, &live, pass, &mut sum, &mut half)
            .expect("a valid frame");
        let reference = trace_pixels_interleaved_surface(scene, extras(), soa, 0, 1, 0, 4)
            .expect("a valid frame");
        for y in 0..SIZE {
            for x in 0..SIZE {
                let index = (y * SIZE + x) as usize;
                let is_live = (x < 8) == (y < 8);
                if is_live {
                    assert_eq!(bits(&sum[index..=index]), bits(&reference[index..=index]));
                } else {
                    assert_eq!(sum[index], Vec3::ZERO);
                    assert_eq!(half[index], Vec3::ZERO);
                }
            }
        }
    });
}

/// A buffer of another frame is the typed `SceneError::Buffer` refusal and
/// is left alone, not a silent no-op.
#[test]
fn buffers_of_the_wrong_size_are_refused_and_left_alone() {
    with_scene(|scene, soa| {
        let live = LiveTiles::all(SIZE, SIZE, 8);
        let (mut sum, mut half) = (vec![Vec3::ZERO; 10], vec![Vec3::ZERO; 10]);
        let pass = SampleRange {
            offset: 0,
            count: 2,
        };
        assert_eq!(
            trace_live_tiles_surface(scene, extras(), soa, &live, pass, &mut sum, &mut half),
            Err(crate::renderer::frame_scene::SceneError::Buffer)
        );
        assert!(sum.iter().chain(&half).all(|v| *v == Vec3::ZERO));
    });
}

fn settings(target_noise: f32) -> AdaptiveSettings {
    AdaptiveSettings {
        target_noise,
        metric: NoiseMetric::RelativeLstar,
        min_spp: 8,
        max_spp: 64,
        pass_spp: 8,
        tile: 8,
    }
}

/// Settings under which no tile can stop: the first check would be at the cap itself.
fn never_stops() -> AdaptiveSettings {
    AdaptiveSettings {
        min_spp: 64,
        ..settings(1e-9)
    }
}

#[test]
fn two_adaptive_renders_with_the_same_inputs_are_byte_identical() {
    with_scene(|scene, soa| {
        let render = || {
            render_adaptive_surface(scene, extras(), soa, &settings(0.35), 0, 1.0)
                .expect("valid settings")
        };
        let (first, second) = (render(), render());
        assert_eq!(bits(&first.sum), bits(&second.sum));
        assert_eq!(bits(&first.half_b), bits(&second.half_b));
        assert_eq!(bits(&first.pixels), bits(&second.pixels));
        assert_eq!(first.counts, second.counts);
        assert_eq!(first.samples_traced, second.samples_traced);
    });
}

#[test]
fn an_invalid_setting_is_an_error_not_a_render() {
    with_scene(|scene, soa| {
        let bad = AdaptiveSettings {
            tile: 12,
            ..settings(0.35)
        };
        assert!(render_adaptive_surface(scene, extras(), soa, &bad, 0, 1.0).is_err());
    });
}

#[test]
fn a_target_that_is_never_met_equals_the_fixed_render() {
    with_scene(|scene, soa| {
        let never = render_adaptive_surface(scene, extras(), soa, &never_stops(), 0, 1.0)
            .expect("valid settings");
        assert!(never.counts.iter().all(|&c| c == 64));
        let fixed = trace_pixels_interleaved_surface(scene, extras(), soa, 0, 1, 0, 64)
            .expect("a valid frame");
        // The passes grow with the samples done: 8, 8, 16 and 32 samples (the pass is as long as
        // the samples done, cut at the minimum of 64). Added up, they are compared against one
        // sum of 64: equal up to float rounding.
        for (adaptive, reference) in never.sum.iter().zip(&fixed) {
            let tolerance = 1e-4 * reference.abs().max_element().max(1.0);
            assert!((*adaptive - *reference).abs().max_element() <= tolerance);
        }
    });
}

/// Squared standard error of pixel `index`'s luminance mean, from its two halves.
///
/// `(A - B)^2 / 4` is unbiased for the variance of the full mean when the halves hold the even
/// and odd samples of an even-offset run.
fn variance_of_mean(image: &AdaptiveImage, index: usize) -> f64 {
    let n = f64::from(image.counts[index]);
    let n_b = (n / 2.0).floor();
    let b = f64::from(image.half_b[index].y) / n_b;
    let a = f64::from(image.sum[index].y - image.half_b[index].y) / (n - n_b);
    ((a - b) / 2.0).powi(2)
}

/// The adaptive run stops tiles early (`samples_traced < full`) before the z-test runs,
/// so the z-test compares an adaptive render against an independent full one.
#[test]
fn adaptive_and_fixed_renders_agree_within_the_z_tolerance() {
    with_scene(|scene, soa| {
        // A cap of 4096 samples at target 0.5 (pass 8, minimum 8: a valid ordering) lets a noisy
        // tile stop long before the cap, because the tile noise falls as 1 / sqrt(n).
        let capped = AdaptiveSettings {
            max_spp: 4096,
            ..settings(0.5)
        };
        let adaptive =
            render_adaptive_surface(scene, extras(), soa, &capped, 0, 1.0).expect("valid settings");
        // A reference that never stops, on samples 4096..4160: past every sample the adaptive
        // render can use, so the two are independent. The offset is even, as the variance needs.
        let reference = render_adaptive_surface(scene, extras(), soa, &never_stops(), 4096, 1.0)
            .expect("valid settings");
        let full = u64::from(SIZE * SIZE) * 4096;
        assert!(
            adaptive.samples_traced < full,
            "no tile stopped early, so the z-test compares an adaptive render against a full one"
        );

        let mut difference = 0.0_f64;
        let mut variance = 0.0_f64;
        for index in 0..(SIZE * SIZE) as usize {
            difference += f64::from(adaptive.pixels[index].y - reference.pixels[index].y);
            variance += variance_of_mean(&adaptive, index) + variance_of_mean(&reference, index);
        }
        assert!(variance > 0.0, "the scene has noise");
        let z = difference / variance.sqrt();
        assert!(
            z.abs() < 4.0,
            "z = {z} (difference {difference}, samples {} of {full})",
            adaptive.samples_traced
        );
    });
}

/// The CPU adaptive entries run growing passes. A run no tile ever leaves (every tile
/// unmeasured, so infinite) checks a few dozen times, not once per `pass_spp` samples.
#[test]
fn the_cpu_adaptive_run_checks_a_few_dozen_times_not_after_every_pass() {
    with_scene(|scene, _soa| {
        let long = AdaptiveSettings {
            min_spp: 16,
            max_spp: 512,
            pass_spp: 2,
            ..settings(1e-9)
        };
        let mut run = growing_run(scene, &long, 0).expect("valid settings");
        let mut passes = 0_u32;
        while run.next_pass().is_some() {
            run.finish_pass_with_tile_errors(&[]);
            passes += 1;
        }
        assert_eq!(run.samples_done(), 512, "the run reaches the cap");
        let fixed_passes = long.max_spp / long.pass_spp;
        assert!(
            passes * 4 < fixed_passes,
            "{passes} passes against {fixed_passes} of a fixed pass size"
        );
    });
}

/// The cached CPU entry (without a cache) is the plain entry, so both use one schedule.
#[test]
fn the_cached_and_the_plain_cpu_adaptive_entries_share_one_pass_schedule() {
    with_scene(|scene, soa| {
        let plain = render_adaptive_surface(scene, extras(), soa, &settings(0.35), 0, 1.0)
            .expect("valid settings");
        let cached =
            render_adaptive_surface_cached(scene, extras(), soa, &settings(0.35), 0, 1.0, None)
                .expect("valid settings");
        assert_eq!(plain, cached);
    });
}

/// Both CPU adaptive entries are exactly the growing-pass schedule driven by hand, and not
/// the fixed `pass_spp` schedule: the pass lengths decide the order the samples are added in, so
/// an entry that went back to fixed passes would give other bits.
#[test]
fn both_cpu_adaptive_entries_run_the_growing_pass_schedule() {
    with_scene(|scene, soa| {
        let settings = never_stops();
        let drive = |run: AdaptiveRun| {
            run.run_with(1.0, |pass, sum, half_b| {
                trace_live_tiles_surface(
                    scene,
                    extras(),
                    soa,
                    &pass.live,
                    SampleRange {
                        offset: pass.first_sample,
                        count: pass.spp,
                    },
                    sum,
                    half_b,
                )
                .expect("a valid frame");
            })
        };
        let new_run = || AdaptiveRun::new(settings, SIZE, SIZE).expect("valid settings");
        let growing = drive(new_run().with_growing_passes());
        let fixed = drive(new_run());
        assert_ne!(
            bits(&growing.sum),
            bits(&fixed.sum),
            "the fixture must tell the two schedules apart"
        );

        let plain = render_adaptive_surface(scene, extras(), soa, &settings, 0, 1.0)
            .expect("valid settings");
        assert_eq!(
            plain, growing,
            "the plain entry is not the growing schedule"
        );
        let cached = render_adaptive_surface_cached(scene, extras(), soa, &settings, 0, 1.0, None)
            .expect("valid settings");
        assert_eq!(
            cached, growing,
            "the cached entry is not the growing schedule"
        );
    });
}

/// A partition step that would pass `u32::MAX` ends the partition after its last pixel;
/// it neither wraps to an earlier pixel nor panics.
#[test]
fn a_partition_stride_past_u32_max_ends_the_partition() {
    with_scene(|scene, soa| {
        let owned = trace_pixels_interleaved_surface(scene, extras(), soa, 5, u32::MAX, 0, 2)
            .expect("a valid frame");
        let reference = trace_pixels_interleaved_surface(scene, extras(), soa, 5, 1, 0, 2)
            .expect("a valid frame");
        assert_eq!(owned.len(), 1);
        assert_eq!(bits(&owned), bits(&reference[..1]));
    });
}

/// The sample index is a stream position that wraps at `u32::MAX`, as in the Whitted
/// frame, instead of overflowing.
#[test]
fn the_cpu_sample_index_wraps_at_u32_max() {
    with_scene(|scene, soa| {
        let trace = |offset, count| {
            trace_pixels_interleaved_surface(scene, extras(), soa, 0, 1, offset, count)
                .expect("a valid frame")
        };
        let (wrapped, last, first) = (trace(u32::MAX, 2), trace(u32::MAX, 1), trace(0, 1));
        let expected: Vec<Vec3> = last
            .iter()
            .zip(&first)
            .map(|(a, b)| Vec3::ZERO + *a + *b)
            .collect();
        assert_eq!(bits(&wrapped), bits(&expected));
    });
}
