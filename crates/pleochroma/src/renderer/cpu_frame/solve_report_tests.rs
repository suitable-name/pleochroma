//! A failed field solve reaches the frame output of the plain CPU entries.

use glam::Vec3;

use super::{
    StoneExtras, render_adaptive_surface, trace_live_tiles_surface_reported,
    trace_pixels_interleaved_surface, trace_pixels_interleaved_surface_reported,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, FrameSolveReport, LightingPreset, NUM_CHANNELS, build_plane_soa,
            refraction::InjectedFieldSolveFailure,
        },
    },
    renderer::{
        adaptive::{AdaptiveSettings, LiveTiles, NoiseMetric},
        frame_scene::{FrameScene, PixelPartition, SampleRange},
        scene_admission::SceneError,
    },
};

const SIZE: u32 = 9;
/// The pixel the camera axis goes through: every sample of it enters the stone.
const CENTRE: u32 = 40;
/// The corner pixel: at this field of view its rays pass the stone by.
const CORNER: u32 = 0;
/// A companion channel (channel 0 is the hero).
const FAILED: usize = 3;
const SAMPLES: u32 = 2;

fn with_scene(run: impl FnOnce(&FrameScene<'_>, &crate::simd::PlanesSoA32)) {
    let camera = Camera::new(0.35, 0.28, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Zircon").expect("built-in material");
    let soa = build_plane_soa(&planes);
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
    };
    run(&scene, &soa);
}

fn bits(value: Vec3) -> [u32; 3] {
    value.to_array().map(f32::to_bits)
}

const fn partition(first_pixel: u32, stride: u32) -> PixelPartition {
    PixelPartition {
        first_pixel,
        stride,
    }
}

/// Every entry of `report` names the failed channel and no other.
fn assert_only_the_failed_channel(report: &FrameSolveReport) {
    for (pixel, lost) in report.pixels() {
        assert!(lost.samples > 0 && lost.samples <= SAMPLES, "pixel {pixel}");
        for channel in 0..NUM_CHANNELS {
            assert_eq!(
                lost.channels.channel(channel) > 0,
                channel == FAILED,
                "pixel {pixel} channel {channel}"
            );
        }
    }
}

/// Fails if the plain CPU frame drops the failure counts (no pixel is reported and the strict
/// entry returns the sums as a full measurement).
#[test]
fn a_failed_channel_is_reported_by_the_frame_and_refused_by_the_strict_entry() {
    with_scene(|scene, soa| {
        let extras = StoneExtras::plain();
        let trace = |part| {
            trace_pixels_interleaved_surface_reported(
                scene,
                extras,
                soa,
                part,
                SampleRange::new(0, SAMPLES),
            )
            .expect("a valid frame")
        };
        let strict = || trace_pixels_interleaved_surface(scene, extras, soa, 0, 1, 0, SAMPLES);

        let clean = trace(partition(0, 1));
        assert!(clean.solve_report.is_clean(), "control: no solve fails");
        assert_eq!(strict().as_ref(), Ok(&clean.sums));

        let _injected = InjectedFieldSolveFailure::channel(FAILED);
        let faulty = trace(partition(0, 1));
        let report = &faulty.solve_report;
        assert!(
            report.pixel(CENTRE).is_some(),
            "the stone pixel is reported"
        );
        assert!(report.pixel(CORNER).is_none(), "a miss solves nothing");
        assert_only_the_failed_channel(report);
        for (pixel, (sum, before)) in (0u32..).zip(faulty.sums.iter().zip(&clean.sums)) {
            if report.pixel(pixel).is_none() {
                assert_eq!(bits(*sum), bits(*before), "pixel {pixel}");
            }
        }
        assert!(
            faulty.sums[CENTRE as usize].length_squared() > 0.0,
            "the valid channels keep their light"
        );
        assert_eq!(
            strict(),
            Err(SceneError::FieldSolve {
                pixels: report.pixel_count(),
                solves: report.solve_count(),
            })
        );

        let mut merged = FrameSolveReport::default();
        for first in 0..3 {
            merged.merge(trace(partition(first, 3)).solve_report);
        }
        assert_eq!(&merged, report, "partitions merge to the whole frame");
    });
}

/// Fails if the tile pass or the adaptive render drops the report of a pass.
#[test]
fn tile_passes_and_adaptive_renders_carry_the_report() {
    with_scene(|scene, soa| {
        let extras = StoneExtras::plain();
        let pixels = (SIZE * SIZE) as usize;
        let live = LiveTiles::all(SIZE, SIZE, 8);
        let settings = AdaptiveSettings {
            target_noise: 0.35,
            metric: NoiseMetric::RelativeLstar,
            min_spp: 8,
            max_spp: 16,
            pass_spp: 8,
            tile: 8,
        };
        let pass = || {
            let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            trace_live_tiles_surface_reported(
                scene,
                extras,
                soa,
                &live,
                SampleRange::new(0, SAMPLES),
                (&mut sum, &mut half),
            )
            .expect("a valid frame")
        };
        let adaptive = || {
            render_adaptive_surface(scene, extras, soa, &settings, 0, 1.0).expect("valid settings")
        };
        assert!(
            pass().is_clean() && adaptive().solve_report.is_clean(),
            "control"
        );

        let _injected = InjectedFieldSolveFailure::channel(FAILED);
        let report = pass();
        assert!(report.pixel(CENTRE).is_some());
        assert_only_the_failed_channel(&report);
        let image = adaptive();
        assert!(image.solve_report.pixel(CENTRE).is_some());
        assert!(image.solve_report.pixel(CORNER).is_none());
    });
}
