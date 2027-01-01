//! The tiles of the export's CPU pass: the memory they hold and the cancel contract of the render.

use super::{super::cpu_pass::trace_live_pass_gauged, *};
use crate::bridge::{adaptive_tiles::TileGauge, export_thread::batch::ExportCtx};
use std::sync::atomic::Ordering;

/// A target noise that stops some tiles of the 48 x 48 frame at its first check (16 samples, 8
/// of them odd) and leaves others live. A tile stops when its noise is at most the target and
/// its neighbours' are at most twice it, so it needs `max(own, neighbour / 2)`; any target from
/// the smallest need up to below the largest splits the 6 x 6 tiles.
fn splitting_target(frame: &FrameScene<'_>, extras: StoneExtras<'_>) -> f32 {
    let (width, height) = (frame.width, frame.height);
    let live = LiveTiles::all(width, height, 8);
    let pixels = (width * height) as usize;
    let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface(
        frame,
        extras,
        &build_plane_soa(frame.planes),
        &live,
        SampleRange::new(0, 16),
        &mut sum,
        &mut half_b,
    )
    .expect("a valid frame");
    let noises = pleochroma::renderer::adaptive::metric::live_tile_noises(
        &sum,
        &half_b,
        &live,
        (16, 8),
        1.0,
        NoiseMetric::RelativeLstar,
    );
    assert!(noises.iter().all(|noise| noise.is_finite()), "{noises:?}");
    let needs = (0..36_usize).map(|index| {
        let (tx, ty) = (index % 6, index / 6);
        let mut need = noises[index];
        for ny in ty.saturating_sub(1)..=(ty + 1).min(5) {
            for nx in tx.saturating_sub(1)..=(tx + 1).min(5) {
                need = need.max(noises[ny * 6 + nx] / 2.0);
            }
        }
        need
    });
    let (lowest, highest) = needs.fold((f32::INFINITY, 0.0_f32), |(low, high), need| {
        (low.min(need), high.max(need))
    });
    // The relative metric takes targets below 1.
    let highest = highest.min(1.0);
    assert!(lowest < highest, "test premise: the tiles differ in noise");
    f32::midpoint(lowest, highest)
}

/// Fails if the real export pass holds more than four tile buffers per thread, or if merging
/// tile by tile changes a sum a tile's stop depends on.
#[test]
fn an_export_pass_holds_four_tiles_per_thread_and_stops_tiles_as_the_reference_does() {
    let scene = capture();
    let edge = 48_u32;
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (edge, edge),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let frame = FrameScene {
                camera: ctx.camera,
                width: edge,
                height: edge,
                planes: &scene.active_planes,
                facet_finishes: &scene.facet_finishes,
                material: ctx.gpu_scene.material,
                max_bounces: scene.max_bounces,
                environment: ctx.gpu_scene.environment,
            };
            let plane_soa = build_plane_soa(&scene.active_planes);
            let extras = StoneExtras {
                tools: &scene.tools,
                fluorescence: &scene.fluorescence,
                surface: ctx.surface,
            };
            let target = splitting_target(&frame, extras);
            let mut produced =
                AdaptiveRun::new(settings(64, target), edge, edge).expect("valid settings");
            let mut reference = produced.clone();
            let pixels = (edge * edge) as usize;
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            let (mut want_sum, mut want_half) = (sum.clone(), half_b.clone());
            let gauge = TileGauge::default();
            let tables = CpuTables::of(ctx);
            let mut narrowed = false;
            while let Some(pass) = produced.next_pass() {
                assert_eq!(
                    reference.next_pass().as_ref(),
                    Some(&pass),
                    "the same tiles go on"
                );
                // One thread: at most four of the 36 tiles are alive.
                assert_eq!(
                    trace_live_pass_gauged(
                        ctx,
                        &tables,
                        &pass,
                        (&mut sum, &mut half_b),
                        (&cancel, 1, &gauge),
                    ),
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
                    &pass.live,
                    SampleRange::new(pass.first_sample, pass.spp),
                    &mut want_sum,
                    &mut want_half,
                )
                .expect("a valid frame");
                assert_eq!(sum, want_sum);
                assert_eq!(half_b, want_half);
                produced.finish_pass(&sum, &half_b, 1.0);
                reference.finish_pass(&want_sum, &want_half, 1.0);
                narrowed |= pass.live.indices().len() < 36;
            }
            assert_eq!(reference.next_pass(), None);
            assert_eq!(produced.pixel_counts(), reference.pixel_counts());
            assert!(narrowed, "some tile stopped before the others");
            // Four tiles of 8 x 8 pixels, two colors of three floats each.
            assert!(gauge.peak_bytes() > 0 && gauge.peak_bytes() <= 4 * 8 * 8 * 24);
            assert_eq!(gauge.live_bytes(), 0);
        },
    );
}

/// Runs `body` on the context of a 16 x 16 render of the default scene without a graphics card.
fn with_small_ctx(body: impl FnOnce(&ExportCtx<'_>, &AtomicBool)) {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (16, 16),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| body(ctx.expect("the context builds"), &cancel),
    );
}

/// A pass of `spp` samples from `first_sample` over all four tiles of the 16 x 16 frame.
fn whole_pass(first_sample: u32, spp: u32) -> Pass {
    Pass {
        first_sample,
        spp,
        live: LiveTiles::all(16, 16, 8),
    }
}

#[test]
fn a_pass_that_does_not_fit_the_picture_fails_the_render() {
    const WHY: &str = "The adaptive pass does not fit the picture.";
    with_small_ctx(|ctx, cancel| {
        let tables = CpuTables::of(ctx);
        for (sum_len, half_len, width, height) in [
            (255_usize, 256_usize, 16_u32, 16_u32),
            (256, 255, 16, 16),
            (256, 256, 24, 16),
            (256, 256, 16, 24),
        ] {
            let pass = Pass {
                first_sample: 0,
                spp: 2,
                live: LiveTiles::all(width, height, 8),
            };
            let (mut sum, mut half_b) = (vec![Vec3::ONE; sum_len], vec![Vec3::ONE; half_len]);
            let end = trace_live_pass(ctx, &tables, &pass, &mut sum, &mut half_b, cancel);
            assert_eq!(end, PassEnd::Failed(WHY.to_owned()));
            assert!(sum.iter().chain(&half_b).all(|v| *v == Vec3::ONE));
        }

        let mut engines = PassEngines::new(ctx, cancel, false, RemoteLane::local_only(), 4);
        let (mut sum, mut half_b) = (vec![Vec3::ONE; 255], vec![Vec3::ONE; 256]);
        let result = engines.trace(&whole_pass(0, 2), &mut sum, &mut half_b);
        let Err(AccumulationOutcome::Failed(why)) = result else {
            panic!("a pass that was not traced fails the render");
        };
        assert_eq!(why, WHY);
    });
}

#[test]
fn the_cpu_tables_are_built_by_the_first_cpu_pass_and_kept() {
    with_small_ctx(|ctx, cancel| {
        let mut engines = PassEngines::new(ctx, cancel, false, RemoteLane::local_only(), 4);
        let (mut sum, mut half_b) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
        assert!(engines.tables().get().is_none());
        let none = Pass {
            first_sample: 0,
            spp: 2,
            live: LiveTiles::from_indices(16, 16, 8, Vec::new()),
        };
        assert!(matches!(
            engines.trace(&none, &mut sum, &mut half_b),
            Ok(None)
        ));
        assert!(engines.tables().get().is_none());

        assert!(matches!(
            engines.trace(&whole_pass(0, 2), &mut sum, &mut half_b),
            Ok(None)
        ));
        let first = engines.tables().get().map(std::ptr::from_ref);
        assert!(first.is_some());
        assert!(matches!(
            engines.trace(&whole_pass(2, 2), &mut sum, &mut half_b),
            Ok(None)
        ));
        assert_eq!(engines.tables().get().map(std::ptr::from_ref), first);
    });
}

#[test]
fn a_pass_without_work_is_traced() {
    with_small_ctx(|ctx, cancel| {
        let tables = CpuTables::of(ctx);
        let none = Pass {
            first_sample: 0,
            spp: 2,
            live: LiveTiles::from_indices(16, 16, 8, Vec::new()),
        };
        for pass in [none, whole_pass(0, 0)] {
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; 256], vec![Vec3::ZERO; 256]);
            let end = trace_live_pass(ctx, &tables, &pass, &mut sum, &mut half_b, cancel);
            assert_eq!(end, PassEnd::Traced);
            assert!(sum.iter().chain(&half_b).all(|v| *v == Vec3::ZERO));
        }
    });
}

/// A cancel that arrives while the render runs ends it as `Cancelled`, and no image (final or
/// snapshot) is read from the sums of the pass that was cut off: the tiles a cancelled pass merged
/// die with the render.
#[test]
fn a_render_cancelled_between_passes_publishes_nothing_from_the_cut_off_sums() {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let recorder = std::sync::Arc::new(Recorder::default());
    let taps = RenderTaps {
        sink: Some(recorder.clone()),
        snapshots: true,
        adaptive: Some(settings(64, 1.0e-6)),
        ..RenderTaps::default()
    };
    let outcome = render(
        &scene,
        24,
        64,
        taps,
        ComputeTarget::LocalOnly,
        &cancel,
        // The cancel arrives while the first snapshot (16 samples) is out.
        |progress| {
            if let ExportProgress::Tracing(tick) = &progress
                && tick.samples_done >= 16
            {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert!(matches!(outcome, AccumulationOutcome::Cancelled));
    let seen = recorder.seen.lock().unwrap();
    assert!(
        seen.iter().all(|(_, samples, _, _)| *samples <= 16),
        "no snapshot was read from sums beyond the pass that finished"
    );
    drop(seen);
}
