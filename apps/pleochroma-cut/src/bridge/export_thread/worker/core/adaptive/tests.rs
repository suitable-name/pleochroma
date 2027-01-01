//! Tests of the adaptive export: the threaded CPU pass against the reference pass, the render
//! loop's determinism, its image against the reference driver's, cancellation, the refusals, the
//! raw-image tap and the path into the tone map. All CPU only (no adapter needed).

use super::{
    super::{
        super::{
            taps::{LinearImage, RawTapSink},
            types::AccumulationCarry,
        },
        CtxBase, RenderSetup, render_accumulation, with_export_ctx,
    },
    cpu_pass::{CpuTables, PassEnd, trace_live_pass},
    *,
};
use crate::{
    bridge::{
        export_thread::{
            params::{ComputeTarget, ExportParams},
            scene_snapshot::SceneSnapshot,
        },
        render_thread::RenderContext,
    },
    settings::LocalComputeTarget,
};
use pleochroma::{
    optics::raytracer::build_plane_soa,
    renderer::{
        adaptive::{LiveTiles, NoiseMetric, Pass},
        cpu_frame::{render_adaptive_surface, trace_live_tiles_surface},
        engine::{EngineSpec, RayOptions, RenderEngine},
        frame_scene::{FrameScene, SampleRange, StoneExtras},
        gpu_backend::GpuBackend,
    },
};
use std::sync::{Mutex, atomic::AtomicBool};

fn capture() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves")
}

/// Eight-pixel tiles and eight-sample passes, so a small frame has many tiles and a few checks.
fn settings(max_spp: u32, target_noise: f32) -> AdaptiveSettings {
    AdaptiveSettings {
        target_noise,
        metric: NoiseMetric::RelativeLstar,
        min_spp: 16,
        max_spp,
        pass_spp: 8,
        tile: 8,
    }
}

fn taps_with(settings: AdaptiveSettings) -> RenderTaps {
    RenderTaps {
        adaptive: Some(settings),
        ..RenderTaps::default()
    }
}

fn params(scene: &SceneSnapshot, size: u32, spp: u32) -> ExportParams {
    ExportParams {
        engine: scene.engine,
        width: size,
        height: size,
        samples_per_pixel: spp,
        max_bounces: scene.max_bounces,
    }
}

/// An adaptive CPU render of `scene` at `(0.3, 0.2)`.
fn render(
    scene: &SceneSnapshot,
    size: u32,
    spp: u32,
    taps: RenderTaps,
    compute_target: ComputeTarget,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> AccumulationOutcome {
    render_accumulation(
        RenderSetup {
            scene,
            pose: (0.3, 0.2),
            params: params(scene, size, spp),
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        compute_target,
        None,
        &mut AccumulationCarry::with_taps(taps),
        cancel,
        report_progress,
    )
}

fn completed(outcome: AccumulationOutcome) -> Accumulation {
    match outcome {
        AccumulationOutcome::Completed(done) => done,
        AccumulationOutcome::Cancelled => panic!("the render was cancelled"),
        AccumulationOutcome::Failed(message) => panic!("the render failed: {message}"),
    }
}

fn failure(outcome: AccumulationOutcome) -> String {
    match outcome {
        AccumulationOutcome::Failed(message) => message,
        AccumulationOutcome::Completed(_) => panic!("the render should have been refused"),
        AccumulationOutcome::Cancelled => panic!("the render was cancelled"),
    }
}

#[test]
fn the_threaded_cpu_pass_equals_the_reference_live_pass_bit_for_bit() {
    let scene = capture();
    let (width, height) = (24_u32, 24_u32);
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (width, height),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            // The middle tile, the first and the last: an odd first sample, so the half-buffer
            // takes the first sample of the pass.
            let live = LiveTiles::from_indices(width, height, 8, vec![0, 4, 8]);
            let pass = Pass {
                first_sample: 5,
                spp: 6,
                live: live.clone(),
            };
            let pixels = (width * height) as usize;
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            let tables = CpuTables::of(ctx);
            assert_eq!(
                trace_live_pass(ctx, &tables, &pass, &mut sum, &mut half_b, &cancel),
                PassEnd::Traced
            );

            let frame = FrameScene {
                camera: ctx.camera,
                width,
                height,
                planes: &scene.active_planes,
                facet_finishes: &scene.facet_finishes,
                material: ctx.gpu_scene.material,
                max_bounces: scene.max_bounces,
                environment: ctx.gpu_scene.environment,
            };
            let plane_soa = build_plane_soa(&scene.active_planes);
            let (mut want_sum, mut want_half) =
                (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            trace_live_tiles_surface(
                &frame,
                StoneExtras {
                    tools: &scene.tools,
                    fluorescence: &scene.fluorescence,
                    surface: ctx.surface,
                },
                &plane_soa,
                &live,
                SampleRange::new(5, 6),
                &mut want_sum,
                &mut want_half,
            )
            .expect("a valid frame");
            assert_eq!(
                sum, want_sum,
                "the sums are the reference pass's, bit for bit"
            );
            assert_eq!(half_b, want_half, "so is the odd-sample half-buffer");
            assert!(sum.iter().any(|v| *v != Vec3::ZERO), "something was traced");
            // Tile 1 (x 8..16, y 0..8) is not live: its pixels are untouched.
            assert_eq!(sum[8], Vec3::ZERO);
            assert_eq!(half_b[8], Vec3::ZERO);

            // A second pass adds to the first, as one pass of twice the length would.
            let again = Pass {
                first_sample: 11,
                spp: 6,
                live: live.clone(),
            };
            assert_eq!(
                trace_live_pass(ctx, &tables, &again, &mut sum, &mut half_b, &cancel),
                PassEnd::Traced
            );
            trace_live_tiles_surface(
                &frame,
                StoneExtras {
                    tools: &scene.tools,
                    fluorescence: &scene.fluorescence,
                    surface: ctx.surface,
                },
                &plane_soa,
                &live,
                SampleRange::new(11, 6),
                &mut want_sum,
                &mut want_half,
            )
            .expect("a valid frame");
            assert_eq!(sum, want_sum);
            assert_eq!(half_b, want_half);
        },
    );
}

/// A frame with far more tiles than are alive at one time (merged and released one by one as they
/// arrive) still equals the reference pass bit for bit.
#[test]
fn a_pass_of_many_tiles_equals_the_reference_live_pass_bit_for_bit() {
    let scene = capture();
    let (width, height) = (96_u32, 96_u32);
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (width, height),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let live = LiveTiles::all(width, height, 8);
            let pass = Pass {
                first_sample: 0,
                spp: 1,
                live: live.clone(),
            };
            let pixels = (width * height) as usize;
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            assert_eq!(
                trace_live_pass(
                    ctx,
                    &CpuTables::of(ctx),
                    &pass,
                    &mut sum,
                    &mut half_b,
                    &cancel
                ),
                PassEnd::Traced
            );
            let frame = FrameScene {
                camera: ctx.camera,
                width,
                height,
                planes: &scene.active_planes,
                facet_finishes: &scene.facet_finishes,
                material: ctx.gpu_scene.material,
                max_bounces: scene.max_bounces,
                environment: ctx.gpu_scene.environment,
            };
            let plane_soa = build_plane_soa(&scene.active_planes);
            let (mut want_sum, mut want_half) =
                (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            trace_live_tiles_surface(
                &frame,
                StoneExtras {
                    tools: &scene.tools,
                    fluorescence: &scene.fluorescence,
                    surface: ctx.surface,
                },
                &plane_soa,
                &live,
                SampleRange::new(0, 1),
                &mut want_sum,
                &mut want_half,
            )
            .expect("a valid frame");
            assert_eq!(sum, want_sum);
            assert_eq!(half_b, want_half);
        },
    );
}

#[test]
fn a_cancelled_cpu_pass_leaves_the_buffers_alone() {
    let scene = capture();
    let cancel = AtomicBool::new(true);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (16, 16),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let pass = Pass {
                first_sample: 0,
                spp: 4,
                live: LiveTiles::all(16, 16, 8),
            };
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
            let tables = CpuTables::of(ctx);
            assert_eq!(
                trace_live_pass(ctx, &tables, &pass, &mut sum, &mut half_b, &cancel),
                PassEnd::Cancelled
            );
            assert!(sum.iter().chain(&half_b).all(|v| *v == Vec3::ZERO));
        },
    );
}

#[test]
fn an_adaptive_export_is_deterministic_and_equals_the_reference_driver() {
    let scene = capture();
    let (size, cap) = (40_u32, 64_u32);
    let settings = settings(cap, 0.5);
    let cancel = AtomicBool::new(false);
    let run = || {
        completed(render(
            &scene,
            size,
            cap,
            taps_with(settings),
            ComputeTarget::LocalOnly,
            &cancel,
            |_| {},
        ))
    };
    let first = run();
    let second = run();
    assert_eq!(first.accum, second.accum, "two runs are byte-identical");
    assert_eq!(first.adaptive, second.adaptive);
    assert_eq!(first.samples_per_pixel, 1, "the buffer holds means");

    let stats = first.adaptive.as_ref().expect("an adaptive render says so");
    assert_eq!(stats.counts.len(), (size * size) as usize);
    assert!(
        stats
            .counts
            .iter()
            .all(|&count| (16..=cap).contains(&count)),
        "no pixel stops before the minimum or passes the cap"
    );
    assert!(
        stats.counts.iter().any(|&count| count < cap),
        "some tiles stop before the cap"
    );
    assert_eq!(
        stats.samples_traced,
        stats
            .counts
            .iter()
            .map(|&count| u64::from(count))
            .sum::<u64>()
    );
    assert_eq!(stats.max_spp, cap);
    assert_eq!(stats.tiles_total, 25);
    assert!(stats.tiles_converged >= 1 && stats.tiles_converged <= 25);

    // The resolved image is the reference driver's: every pixel is its own sum over its own
    // count, and the decisions between the passes agree.
    let cancel_ref = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (size, size),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel_ref,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let frame = FrameScene {
                camera: ctx.camera,
                width: size,
                height: size,
                planes: &scene.active_planes,
                facet_finishes: &scene.facet_finishes,
                material: ctx.gpu_scene.material,
                max_bounces: scene.max_bounces,
                environment: ctx.gpu_scene.environment,
            };
            let plane_soa = build_plane_soa(&scene.active_planes);
            let reference = render_adaptive_surface(
                &frame,
                StoneExtras {
                    tools: &scene.tools,
                    fluorescence: &scene.fluorescence,
                    surface: ctx.surface,
                },
                &plane_soa,
                &settings,
                0,
                1.0,
            )
            .expect("valid settings");
            assert_eq!(reference.counts, stats.counts);
            assert_eq!(reference.pixels, first.accum);
        },
    );
}

#[test]
fn progress_counts_samples_per_pixel_over_the_cap_and_the_last_report_carries_the_log_line() {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let mut reports = Vec::new();
    let done = completed(render(
        &scene,
        24,
        64,
        taps_with(settings(64, 0.5)),
        ComputeTarget::LocalOnly,
        &cancel,
        |progress| reports.push(progress),
    ));
    assert!(
        reports.len() >= 2,
        "at least the passes and the closing report"
    );
    let total = reports.len();
    let (mut ticks, mut notes) = (Vec::new(), Vec::new());
    for (at, report) in reports.into_iter().enumerate() {
        match report {
            ExportProgress::Tracing(tick) => ticks.push(tick),
            ExportProgress::Note(text) => notes.push((at, text)),
            ExportProgress::Shadow { .. }
            | ExportProgress::Diagnostics { .. }
            | ExportProgress::LostLight => {}
        }
    }
    let mut previous = 0.0;
    for tick in &ticks {
        assert!(tick.fraction >= previous, "progress never goes back");
        assert!(tick.fraction <= 1.0);
        assert_eq!(tick.samples_total, 64);
        previous = tick.fraction;
    }
    let last = ticks.last().expect("ticks");
    assert!((last.fraction - 1.0).abs() < f32::EPSILON);
    let stats = done.adaptive.expect("stats");
    assert_eq!(last.samples_done, stats.samples_done);
    assert_eq!(notes.len(), 1, "the note comes once");
    let (at, note) = &notes[0];
    assert_eq!(*at, total - 1, "and it is the last message");
    assert!(note.starts_with("Adaptive sampling: "), "{note}");
    assert!(note.contains("samples traced"), "{note}");
    assert!(note.contains("tiles converged"), "{note}");
    assert!(note.contains("24 x 24 x 64"), "{note}");
}

#[test]
fn a_cancelled_adaptive_render_ends_cancelled() {
    let scene = capture();
    let cancel = AtomicBool::new(true);
    let outcome = render(
        &scene,
        16,
        32,
        taps_with(settings(32, 0.5)),
        ComputeTarget::LocalOnly,
        &cancel,
        |_| {},
    );
    assert!(matches!(outcome, AccumulationOutcome::Cancelled));
}

#[test]
fn what_an_adaptive_render_cannot_do_is_refused_with_a_message() {
    let cancel = AtomicBool::new(false);
    let scene = capture();

    let message = failure(render(
        &scene,
        16,
        32,
        taps_with(settings(32, 0.5)),
        ComputeTarget::RemoteOnly,
        &cancel,
        |_| {},
    ));
    assert!(message.contains("this computer only"), "{message}");

    // Settings that break a rule are an error, not a panic: 20 is not a whole number of passes.
    let broken = AdaptiveSettings {
        min_spp: 20,
        ..settings(32, 0.5)
    };
    let message = failure(render(
        &scene,
        16,
        32,
        taps_with(broken),
        ComputeTarget::LocalOnly,
        &cancel,
        |_| {},
    ));
    assert!(message.starts_with("Adaptive sampling: "), "{message}");
    assert!(message.contains("multiple of the pass size"), "{message}");

    let mut ray = capture();
    ray.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: true,
        },
    };
    let message = failure(render(
        &ray,
        16,
        4,
        taps_with(settings(4, 0.5)),
        ComputeTarget::LocalOnly,
        &cancel,
        |_| {},
    ));
    assert!(message.contains("Path-Traced"), "{message}");
}

#[test]
fn compute_both_without_a_worker_renders_locally() {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let done = completed(render(
        &scene,
        16,
        16,
        taps_with(AdaptiveSettings {
            max_spp: 16,
            ..settings(16, 0.5)
        }),
        ComputeTarget::Both,
        &cancel,
        |_| {},
    ));
    assert!(done.adaptive.is_some());
}

/// One published image: kind, samples, counts and means.
type SeenImage = (LinearImageKind, u32, Vec<u32>, Vec<[f32; 3]>);

/// Records the images a render publishes: kind, samples, counts and means.
#[derive(Debug, Default)]
struct Recorder {
    seen: Mutex<Vec<SeenImage>>,
}

impl RawTapSink for Recorder {
    fn linear_image(&self, image: &LinearImage<'_>) {
        self.seen.lock().unwrap().push((
            image.kind,
            image.samples_per_pixel,
            image.pixel_counts(),
            image.mean_xyz(),
        ));
    }
}

#[test]
fn snapshots_follow_the_passes_and_the_final_image_carries_each_pixels_own_count() {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let recorder = std::sync::Arc::new(Recorder::default());
    // A target no stone tile meets, so the live tiles run to the cap.
    let taps = RenderTaps {
        sink: Some(recorder.clone()),
        snapshots: true,
        adaptive: Some(settings(64, 1.0e-6)),
        ..RenderTaps::default()
    };
    let size = 24;
    let done = completed(render(
        &scene,
        size,
        64,
        taps,
        ComputeTarget::LocalOnly,
        &cancel,
        |_| {},
    ));
    let stats = done.adaptive.clone().expect("stats");
    assert_eq!(stats.samples_done, 64, "the stone tiles ran to the cap");

    // The render itself publishes snapshots only; the final image goes out through
    // `render_image_rgba` (see `entry`), so here: snapshots at 16, 32 and 64.
    let seen = recorder.seen.lock().unwrap();
    let snapshot_samples: Vec<u32> = seen.iter().map(|(_, samples, _, _)| *samples).collect();
    assert_eq!(snapshot_samples, vec![16, 32, 64]);
    for (kind, samples, counts, means) in seen.iter() {
        assert_eq!(*kind, LinearImageKind::Snapshot);
        assert_eq!(counts.len(), (size * size) as usize);
        assert!(counts.iter().all(|count| count <= samples));
        assert!(counts.iter().all(|&count| count >= 16));
        assert_eq!(means.len(), counts.len());
    }
    // The last snapshot is the finished image: same counts, same means.
    let last = seen.last().expect("snapshots").clone();
    drop(seen);
    let (_, _, last_counts, last_means) = &last;
    assert_eq!(*last_counts, stats.counts);
    let finished: Vec<[f32; 3]> = done.accum.iter().map(glam::Vec3::to_array).collect();
    assert_eq!(*last_means, finished);
}

// The export's entry point drops an adaptive request in a build without the feature, so its
// adaptive tests need the feature.
#[cfg(feature = "adaptive-sampling")]
mod entry;
mod remote;
mod tiles;
