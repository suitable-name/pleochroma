//! A failed crystal boundary solve on the event wavefront is counted, read back and reported.
//!
//! A fault is injected by patching the one line of the crystal bounce that counts a solve's
//! outcome; nothing of it ships.

use glam::Vec3;

use super::EventWavefrontRenderer;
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
        adaptive::LiveTiles,
        cpu_frame::trace_pixels_interleaved_surface_reported,
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
        gpu::{
            event_wavefront::{BYTES_PER_RAY, LivePassRequest},
            test_support::context_or_skip,
        },
    },
};

/// 81 pixels: no multiple of a workgroup.
const SIZE: u32 = 9;
const PIXELS: usize = (SIZE * SIZE) as usize;
/// The pixel the camera axis goes through: every sample of it enters the stone.
const CENTRE: u32 = 40;
/// The corner pixel: at the wide field of view its rays pass the stone by.
const CORNER: u32 = 0;
/// A companion channel (channel 0 is the hero).
const FAILED: usize = 3;
/// A field of view at which the stone does not fill the frame.
const WIDE: f32 = 42.0;
/// A field of view at which every pixel's rays hit the stone.
const CLOSE: f32 = 10.0;

/// The counting line of `08e2_crystal_bounce.wgsl`.
const COUNTED: &str = "crystal_note_lost(k, solution.outcome);";
/// Counts channel 3 as failed and keeps its solution, so the picture is the clean one.
const COUNT_FAILED: &str =
    "crystal_note_lost(k, select(solution.outcome, CRYSTAL_SOLVE_FAILED, k == 3u));";
/// Channel 3's solve fails, as `InjectedFieldSolveFailure` makes the CPU's.
const DROP_FAILED: &str = "if (k == 3u) { solution = crystal_dropped(CRYSTAL_SOLVE_FAILED); }
        crystal_note_lost(k, solution.outcome);";
/// Counts channel 2 as having a non-finite incident wave.
const COUNT_NON_FINITE: &str =
    "crystal_note_lost(k, select(solution.outcome, CRYSTAL_INCIDENT_NOT_FINITE, k == 2u));";

/// A renderer whose crystal bounce counts with `replacement`, `None` for the shipped shaders.
fn renderer_or_skip(
    test: &str,
    replacement: Option<&'static str>,
) -> Option<EventWavefrontRenderer> {
    let mut renderer = context_or_skip(test).map(EventWavefrontRenderer::new)?;
    if let Some(replacement) = replacement {
        renderer.pipelines.patch_sources(COUNTED, replacement);
    }
    Some(renderer)
}

fn with_scene<T>(fov: f32, run: impl FnOnce(&FrameScene<'_>) -> T) -> T {
    let camera = Camera::new(0.35, 0.28, 5.0, fov).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Zircon").expect("built-in material");
    run(&FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
    })
}

/// One pass of `spp` samples: its sums and what it lost.
fn render(
    renderer: &mut EventWavefrontRenderer,
    fov: f32,
    spp: u32,
) -> (Vec<Vec3>, FrameSolveReport) {
    with_scene(fov, |scene| {
        let mut sums = vec![Vec3::ZERO; PIXELS];
        pollster::block_on(renderer.accumulate(scene, 0, spp, &mut sums)).expect("a pass");
        (sums, renderer.take_solve_report())
    })
}

fn bits(sums: &[Vec3]) -> Vec<[u32; 3]> {
    sums.iter()
        .map(|s| s.to_array().map(f32::to_bits))
        .collect()
}

/// Every entry of `report` names `channel` as failed and nothing else.
fn assert_only_failed(report: &FrameSolveReport, channel: usize, spp: u32) {
    for (pixel, lost) in report.pixels() {
        assert!(lost.samples > 0 && lost.samples <= spp, "pixel {pixel}");
        for k in 0..NUM_CHANNELS {
            assert_eq!(
                lost.channels.channel(k) > 0,
                k == channel,
                "pixel {pixel} channel {k}"
            );
            assert_eq!(
                lost.channels.non_finite_incident_channel(k),
                0,
                "pixel {pixel} channel {k}"
            );
        }
    }
}

/// Fails when the kernels drop a failed solve, report it at the wrong pixel or channel,
/// report one for a clean frame, or disagree with the CPU about the stone and the channel.
#[test]
fn an_injected_failure_is_reported_at_the_stone_pixels_and_the_failed_channel() {
    let test = "an_injected_failure_is_reported_at_the_stone_pixels";
    let Some(mut shipped) = renderer_or_skip(test, None) else {
        return;
    };
    let (_, clean) = render(&mut shipped, WIDE, 2);
    assert_eq!(
        clean,
        FrameSolveReport::default(),
        "control: no solve fails"
    );

    let Some(mut injected) = renderer_or_skip(test, Some(DROP_FAILED)) else {
        return;
    };
    let (_, gpu) = render(&mut injected, WIDE, 2);
    let cpu = with_scene(WIDE, |scene| {
        let soa = build_plane_soa(scene.planes);
        let _injected = InjectedFieldSolveFailure::channel(FAILED);
        trace_pixels_interleaved_surface_reported(
            scene,
            StoneExtras::plain(),
            &soa,
            PixelPartition {
                first_pixel: 0,
                stride: 1,
            },
            SampleRange::new(0, 2),
        )
        .expect("a valid frame")
        .solve_report
    });
    for (name, report) in [("GPU", &gpu), ("CPU", &cpu)] {
        assert!(report.pixel(CENTRE).is_some(), "{name}: the stone pixel");
        assert!(
            report.pixel(CORNER).is_none(),
            "{name}: a miss solves nothing"
        );
        assert_only_failed(report, FAILED, 2);
    }
    assert!(
        injected.take_solve_report().is_clean(),
        "a report is taken once"
    );
}

/// Fails when the lost-light tail is written over a picture value (an output without the
/// tail: robust access clamps the write onto the last one) or changes any sum, on a frame whose
/// size is no multiple of the workgroup.
#[test]
fn the_tail_leaves_every_picture_value_bit_for_bit() {
    let test = "the_tail_leaves_every_picture_value";
    let Some(mut shipped) = renderer_or_skip(test, None) else {
        return;
    };
    let (clean, _) = render(&mut shipped, CLOSE, 1);
    let Some(mut counting) = renderer_or_skip(test, Some(COUNT_FAILED)) else {
        return;
    };
    let (counted, report) = render(&mut counting, CLOSE, 1);
    let last = PIXELS - 1;
    assert!(clean[last].length_squared() > 0.0, "the last pixel is lit");
    assert!(
        report.pixel(u32::try_from(last).expect("small")).is_some(),
        "the last pixel has a count to write"
    );
    assert_eq!(bits(&counted), bits(&clean));
}

/// Fails when a count wraps into a neighbouring channel instead of stopping at its field's
/// largest value: 3 per path, 63 per pixel and chunk, 7 for paths with a non-finite incident wave.
#[test]
fn a_full_counter_stays_in_its_field() {
    let test = "a_full_counter_stays_in_its_field";
    let Some(mut counting) = renderer_or_skip(test, Some(COUNT_FAILED)) else {
        return;
    };
    // One sample per pixel: the pixel's count is its path's.
    let (_, paths) = render(&mut counting, CLOSE, 1);
    assert_only_failed(&paths, FAILED, 1);
    let largest = paths
        .pixels()
        .map(|(_, lost)| lost.channels.channel(FAILED))
        .max();
    assert_eq!(
        largest,
        Some(3),
        "some path solves at three or more bounces"
    );
    let (_, many) = render(&mut counting, CLOSE, 128);
    assert_only_failed(&many, FAILED, 128);
    let centre = many.pixel(CENTRE).expect("the centre pixel lost light");
    assert_eq!((centre.samples, centre.channels.channel(FAILED)), (128, 63));

    let Some(mut non_finite) = renderer_or_skip(test, Some(COUNT_NON_FINITE)) else {
        return;
    };
    let (_, report) = render(&mut non_finite, CLOSE, 16);
    let centre = report.pixel(CENTRE).expect("the centre pixel");
    for k in 0..NUM_CHANNELS {
        assert_eq!(centre.channels.channel(k), 0, "channel {k}");
        assert_eq!(
            centre.channels.non_finite_incident_channel(k),
            if k == 2 { 7 } else { 0 },
            "channel {k}"
        );
    }
}

/// Fails when a later chunk's losses are booked at the first chunk's pixels, or when a live
/// pass drops them or books them at the live list's place instead of the frame pixel.
#[test]
fn chunked_and_live_passes_report_the_same_frame_pixels() {
    let test = "chunked_and_live_passes_report_the_same_frame_pixels";
    let Some(mut counting) = renderer_or_skip(test, Some(COUNT_FAILED)) else {
        return;
    };
    let (_, whole) = render(&mut counting, WIDE, 2);
    assert!(!whole.is_clean());

    // 8 pixels a chunk at 2 samples: 11 chunks.
    counting.set_chunk_budget_bytes(BYTES_PER_RAY * 16);
    let (_, chunked) = render(&mut counting, WIDE, 2);
    assert_eq!(chunked, whole);

    // The middle tile of 4 x 4 pixels, x and y in 4..8.
    let live = LiveTiles::from_indices(SIZE, SIZE, 4, vec![4]);
    let report = with_scene(WIDE, |scene| {
        let mut sum = vec![Vec3::ZERO; PIXELS];
        let mut half_b = vec![Vec3::ZERO; PIXELS];
        let request = LivePassRequest {
            scene,
            tools: &[],
            live: &live,
            sample_offset: 0,
            spp: 2,
        };
        pollster::block_on(counting.accumulate_live_with_tools(request, &mut sum, &mut half_b))
            .expect("a live pass");
        counting.take_solve_report()
    });
    let in_tile = |pixel: u32| (4..8).contains(&(pixel % SIZE)) && (4..8).contains(&(pixel / SIZE));
    let expected: Vec<_> = whole
        .pixels()
        .filter(|&(pixel, _)| in_tile(pixel))
        .collect();
    assert!(report.pixel(CENTRE).is_some());
    assert_eq!(report.pixels().collect::<Vec<_>>(), expected);
}
