//! Every transport kernel of the frame renderer counts a failed crystal boundary solve and
//! the host reports it with the frame's sums.
//!
//! The fault is a patch of the one line of the crystal bounce that counts a solve's outcome
//! (`KernelPatch`); nothing of it ships. A test needs an adapter: it skips with a note without
//! one, or fails under `PLEOCHROMA_REQUIRE_GPU=1`.

use glam::Vec3;

use super::{
    BatchEvent, BatchState, ChunkCursor, ChunkTurnOutcome, GpuFrameError, GpuFrameRenderer,
    GpuFrameScene, GpuPipelineKind, LiveSums, SortedSettings, SortedSwitch, TurnRequest,
    bind_groups::pixel_output_cap,
    classify_material,
    dispatch::chunk_len,
    kernel_patch::{COUNT_CHANNEL_THREE_FAILED, COUNTED, KernelPatch},
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, FieldSolveFailures, FrameSolveReport, LightingPreset, NUM_CHANNELS,
            build_plane_soa, refraction::InjectedFieldSolveFailure,
        },
    },
    renderer::{
        adaptive::LiveTiles,
        cpu_frame::trace_pixels_interleaved_surface_reported,
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
        gpu::{lost_light::record_tail, merge_tests::renderer_or_skip},
    },
};

const FRAME: (u32, u32) = (40, 36);
/// The pixel the camera axis goes through.
const CENTRE: u32 = 18 * FRAME.0 + 20;
/// A companion channel (channel 0 is the hero).
const FAILED: usize = 3;
const SPP: u32 = 2;
/// The run owner of the resident frames of these tests.
const OWNER: u64 = 11;

fn zircon() -> GemMaterial {
    GemMaterial::by_name("Zircon").expect("built-in material")
}

fn camera() -> Camera {
    Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera")
}

fn with_request<R>(run: impl FnOnce(&TurnRequest<'_>) -> R) -> R {
    let camera = camera();
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = zircon();
    let scene = GpuFrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    run(&TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools: &[],
        pipeline_class: classify_material(&material),
        sample_offset: 0,
        spp: SPP,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
    })
}

/// A renderer on the plain megakernel, counting with `patched` or as shipped.
fn renderer(test: &str, patched: bool) -> Option<GpuFrameRenderer> {
    let mut renderer = renderer_or_skip(test)?;
    if patched {
        renderer.kernel_patch = KernelPatch::replacing(COUNTED, COUNT_CHANNEL_THREE_FAILED);
    }
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    renderer.set_sorted(SortedSwitch::Off);
    renderer.set_stage_ends(Some(Vec::new()));
    Some(renderer)
}

fn still(renderer: &mut GpuFrameRenderer) -> (Vec<[u32; 3]>, FrameSolveReport) {
    let mut sums = vec![Vec3::ZERO; (FRAME.0 * FRAME.1) as usize];
    with_request(|request| {
        renderer
            .accumulate(request.scene, 0, SPP, &mut sums)
            .expect("a frame renders");
    });
    let bits = sums
        .iter()
        .map(|s| s.to_array().map(f32::to_bits))
        .collect();
    (bits, renderer.take_solve_report())
}

fn assert_only_failed(report: &FrameSolveReport) {
    assert!(report.pixel(CENTRE).is_some(), "the stone pixel");
    for (pixel, lost) in report.pixels() {
        assert!(lost.samples > 0 && lost.samples <= SPP, "pixel {pixel}");
        for k in 0..NUM_CHANNELS {
            assert_eq!(
                lost.channels.channel(k) > 0,
                k == FAILED,
                "pixel {pixel} channel {k}"
            );
            assert_eq!(lost.channels.non_finite_incident_channel(k), 0);
        }
    }
}

/// A frame larger than one chunk at the reduced-output cap. Fails when the chunk plan
/// skips a pixel or traces one twice (its tail would name it with two samples). No adapter.
#[test]
fn chunks_at_the_pixel_cap_cover_every_pixel_exactly_once() {
    // 40 bytes of reduced output a pixel: 100 pixels a binding, 1440 pixels a frame.
    let binding = 4000;
    let limits = wgpu::Limits {
        max_storage_buffer_binding_size: binding,
        max_buffer_size: binding,
        ..wgpu::Limits::default()
    };
    let pixels = (FRAME.0 * FRAME.1) as usize;
    let cap = pixel_output_cap(&limits, pixels);
    assert_eq!(cap, 100);
    let mut report = FrameSolveReport::default();
    let (mut first, mut chunks) = (0, 0);
    while first < pixels {
        let len = chunk_len(cap, first, pixels);
        assert!(len > 0 && len <= cap, "chunk {chunks}");
        // Each pixel of the chunk lost channel 3 (6 bits from bit 18) in one tuple.
        let tail = [262_144.0, 0.0, 0.0, 1.0].repeat(len);
        record_tail(&mut report, &tail, |local| {
            u32::try_from(first + local).expect("a small frame")
        });
        first += len;
        chunks += 1;
    }
    assert_eq!(chunks, 15);
    let mut once = FieldSolveFailures::NONE;
    once.record(FAILED);
    let mut expected = FrameSolveReport::default();
    for pixel in 0..FRAME.0 * FRAME.1 {
        expected.record(pixel, once);
    }
    assert_eq!(report, expected);
}

/// Fails when the megakernel, the staged, sorted or legacy wavefront kernels drop a count,
/// book it at another pixel, change a picture value, or report one for a clean frame; and when
/// one frame's or one renderer's report holds another's.
#[test]
fn every_still_kernel_reports_the_same_losses_and_keeps_the_picture() {
    type Select = fn(&mut GpuFrameRenderer);
    let test = "every_still_kernel_reports_the_same_losses";
    let (Some(mut shipped), Some(mut counting)) = (renderer(test, false), renderer(test, true))
    else {
        return;
    };
    let mut reference = None;
    let engines: [(&str, Select); 4] = [
        ("megakernel", |_| {}),
        ("staged", |r| r.set_stage_ends(Some(vec![2, 5]))),
        ("sorted", |r| {
            r.set_stage_ends(Some(Vec::new()));
            r.set_sorted(SortedSwitch::On(SortedSettings::with_pool(
                64 * 1024 * 1024,
            )));
        }),
        ("split", |r| {
            r.set_sorted(SortedSwitch::Off);
            r.set_pipeline_kind(GpuPipelineKind::Wavefront);
        }),
    ];
    for (name, select) in engines {
        select(&mut shipped);
        select(&mut counting);
        let (clean_bits, clean) = still(&mut shipped);
        let (bits, report) = still(&mut counting);
        assert_eq!(clean, FrameSolveReport::default(), "{name}: clean frame");
        assert_eq!(bits, clean_bits, "{name}: the picture");
        assert_only_failed(&report);
        let reference = reference.get_or_insert_with(|| report.clone());
        assert_eq!(&report, reference, "{name}");
        assert_eq!(still(&mut counting).1, report, "{name}: a second frame");
    }
}

/// Fails when a live or resident pass drops its losses or books them at the place in the live
/// list instead of the frame pixel.
#[test]
fn live_and_resident_passes_report_their_frame_pixels() {
    let test = "live_and_resident_passes_report_their_frame_pixels";
    let Some(mut counting) = renderer(test, true) else {
        return;
    };
    let (_, whole) = still(&mut counting);
    let live = LiveTiles::from_indices(FRAME.0, FRAME.1, 16, vec![1, 4]);

    let pass = counting.begin_live_pass(&live).expect("a live pass");
    let expected: Vec<_> = whole
        .pixels()
        .filter(|(pixel, _)| pass.pixels().contains(pixel))
        .collect();
    assert!(!expected.is_empty(), "the live tiles hold stone pixels");
    let mut sum = vec![Vec3::ZERO; pass.pixels().len()];
    let mut half_b = sum.clone();
    with_request(|request| {
        let mut cursor = ChunkCursor::default();
        let mut sums = LiveSums {
            sum: &mut sum,
            half_b: &mut half_b,
        };
        while counting
            .accumulate_live_turn(request, &pass, &mut sums, &mut cursor)
            .expect("a live turn")
            == ChunkTurnOutcome::MoreWork
        {}
    });
    let report = counting.take_solve_report();
    assert_eq!(report.pixels().collect::<Vec<_>>(), expected, "live");

    counting
        .begin_resident(OWNER, FRAME.0, FRAME.1)
        .expect("the resident frame fits");
    let pass = counting.begin_live_pass(&live).expect("a live pass");
    with_request(|request| {
        let mut cursor = ChunkCursor::default();
        while counting
            .accumulate_live_resident_turn(OWNER, request, &pass, &mut cursor)
            .expect("a resident turn")
            == ChunkTurnOutcome::MoreWork
        {}
    });
    let (_, _, report) = counting.read_resident(OWNER).expect("the frame reads back");
    assert_eq!(report.pixels().collect::<Vec<_>>(), expected, "resident");
    assert!(
        counting.take_solve_report().is_clean(),
        "the run's losses leave with its sums only"
    );
}

/// Fails when a batch picture's event carries another picture's losses, when the pictures'
/// losses merge in the renderer, or when a clean picture between two lossy ones reports any.
#[test]
fn every_batch_picture_carries_its_own_losses() {
    let test = "every_batch_picture_carries_its_own_losses";
    let Some(mut counting) = renderer(test, true) else {
        return;
    };
    let camera = camera();
    let planes = StandardGemCuts::standard_round_brilliant();
    let materials = [zircon(), GemMaterial::diamond(), zircon()];
    let samples = [SPP, SPP, 1];
    let scenes: Vec<_> = materials
        .iter()
        .map(|material| GpuFrameScene {
            camera: &camera,
            width: FRAME.0,
            height: FRAME.1,
            planes: &planes,
            facet_finishes: &[],
            material,
            max_bounces: 6,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        })
        .collect();
    let requests: Vec<_> = scenes
        .iter()
        .zip(samples)
        .map(|(scene, spp)| TurnRequest {
            interior_extent: None,
            scene,
            tools: &[],
            pipeline_class: classify_material(scene.material),
            sample_offset: 0,
            spp,
            cancel: None,
            max_chunks: usize::MAX,
            surface: None,
            estimator: None,
        })
        .collect();
    let alone: Vec<_> = requests
        .iter()
        .map(|request| {
            let mut sums = vec![Vec3::ZERO; (FRAME.0 * FRAME.1) as usize];
            counting
                .accumulate(request.scene, 0, request.spp, &mut sums)
                .expect("a frame renders");
            counting.take_solve_report()
        })
        .collect();
    assert!(!alone[0].is_clean() && alone[1].is_clean() && alone[0] != alone[2]);

    let mut scratches = vec![vec![Vec3::ZERO; (FRAME.0 * FRAME.1) as usize]; requests.len()];
    let mut state = BatchState::new();
    let mut reports = Vec::new();
    while reports.len() < requests.len() {
        let step = counting
            .batch_step(&requests, &mut scratches, &mut state)
            .expect("a batch step");
        for event in step.events {
            match event {
                BatchEvent::Done(index, lost) => reports.push((index, lost)),
                other => panic!("unexpected {other:?}"),
            }
        }
    }
    let expected: Vec<_> = alone.into_iter().enumerate().collect();
    assert_eq!(reports, expected);
    assert!(counting.take_solve_report().is_clean());
}

/// Fails when the losses of the chunks read back before a frame failed stay in the renderer
/// and join the next frame's report.
#[test]
fn a_failed_frame_leaves_no_losses_behind() {
    let test = "a_failed_frame_leaves_no_losses_behind";
    let Some(mut counting) = renderer(test, true) else {
        return;
    };
    // 100 pixels a chunk at 2 samples.
    counting.set_chunk_budget_bytes(200 * 3 * size_of::<f32>());
    let (_, reference) = still(&mut counting);
    assert!(!reference.is_clean());
    counting.test_oom_at_chunk = Some(8);
    let mut sums = vec![Vec3::ZERO; (FRAME.0 * FRAME.1) as usize];
    with_request(|request| {
        assert!(
            counting
                .accumulate(request.scene, 0, SPP, &mut sums)
                .is_err()
        );
    });
    assert!(counting.take_solve_report().is_clean());
    assert_eq!(still(&mut counting).1, reference);
}

/// The count worked out by hand. The view is so narrow (8 degrees; the frame's top corners
/// leave the stone beyond 8.7) that every camera ray enters the
/// stone, and with one bounce a path ends after the entry: exactly one crystal boundary solve per
/// sample, so channel 3 fails once per sample in every pixel. Fails when the CPU tracer or the
/// megakernel counts a solve twice, misses one, or names another pixel or channel.
#[test]
fn one_solve_per_path_gives_the_count_worked_out_by_hand() {
    const SAMPLES: u32 = 4;
    let test = "one_solve_per_path_gives_the_count_worked_out_by_hand";
    let Some(mut counting) = renderer(test, true) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 8.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = zircon();

    let scene = GpuFrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 1,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut sums = vec![Vec3::ZERO; (FRAME.0 * FRAME.1) as usize];
    counting
        .accumulate(&scene, 0, SAMPLES, &mut sums)
        .expect("a frame renders");
    let gpu = counting.take_solve_report();

    let scene = FrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 1,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let soa = build_plane_soa(scene.planes);
    let injected = InjectedFieldSolveFailure::channel(FAILED);
    let cpu = trace_pixels_interleaved_surface_reported(
        &scene,
        StoneExtras::plain(),
        &soa,
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange::new(0, SAMPLES),
    )
    .expect("a valid frame")
    .solve_report;
    drop(injected);

    let mut expected = FrameSolveReport::default();
    let mut once = FieldSolveFailures::NONE;
    once.record(FAILED);
    for pixel in 0..FRAME.0 * FRAME.1 {
        for _ in 0..SAMPLES {
            expected.record(pixel, once);
        }
    }
    assert_eq!(cpu, expected, "CPU");
    assert_eq!(gpu, expected, "megakernel");
}

/// Fails when a refused resident allocation is noticed only by the first pass (a
/// `begin_resident` that answers `Ok`), leaves the device marked as failed, or keeps the frame taken.
#[test]
fn a_refused_resident_allocation_declines_and_loses_nothing() {
    let test = "a_refused_resident_allocation_declines_and_loses_nothing";
    let (Some(mut fresh), Some(mut refused)) = (renderer(test, false), renderer(test, false))
    else {
        return;
    };
    refused.live.resident.oversize_next = true;
    assert!(matches!(
        refused.begin_resident(OWNER, FRAME.0, FRAME.1),
        Err(GpuFrameError::LivePassUnavailable(_))
    ));
    assert!(!refused.holds_resident(OWNER, FRAME.0, FRAME.1));
    assert_eq!(still(&mut refused).0, still(&mut fresh).0, "the host path");
    refused
        .begin_resident(OWNER, FRAME.0, FRAME.1)
        .expect("the next run gets its buffers");
}

/// Fails when the CPU tracer and the megakernel name another stone pixel or channel for the
/// same failing channel.
#[test]
fn the_megakernel_and_the_cpu_name_the_same_channel() {
    let test = "the_megakernel_and_the_cpu_name_the_same_channel";
    let Some(mut counting) = renderer(test, true) else {
        return;
    };
    let (_, gpu) = still(&mut counting);
    let camera = camera();
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = zircon();
    let scene = FrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let soa = build_plane_soa(scene.planes);
    let injected = InjectedFieldSolveFailure::channel(FAILED);
    let cpu = trace_pixels_interleaved_surface_reported(
        &scene,
        StoneExtras::plain(),
        &soa,
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange::new(0, SPP),
    )
    .expect("a valid frame")
    .solve_report;
    drop(injected);
    assert_only_failed(&gpu);
    assert_only_failed(&cpu);
}
