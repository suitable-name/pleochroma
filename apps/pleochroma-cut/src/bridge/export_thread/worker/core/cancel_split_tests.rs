//! The local loop with a scripted graphics card: a cancelled, declined or refused share, the
//! size of a split claim, a render without a card buffer and a calibration that ends early.

use super::{
    cancel_tests::{Card, EDGE, capture, local_run_on, with_scripted_ctx},
    decline_notice_tests::with_cached_ctx,
    *,
};
use crate::bridge::export_thread::batch::{BatchEnd, render_batch};
use pleochroma::renderer::{
    engine::RenderEngine,
    frame_scene::SceneError,
    gpu_backend::GpuAccumulate,
};
use std::sync::PoisonError;

/// The processor's sums of the sample ranges `parts`, each `(spp, first)`, in one buffer.
fn batch_sums(parts: &[(u32, u32)]) -> Vec<Vec3> {
    let scene = capture();
    let camera =
        camera_of(&scene, (scene.yaw, scene.pitch)).expect("the test scene's camera is valid");
    let mut sums = vec![Vec3::ZERO; (EDGE * EDGE) as usize];
    for &(spp, first) in parts {
        render_batch(EDGE, EDGE, spp, first, &camera, &scene, &mut sums)
            .expect("the default material traces");
    }
    sums
}

fn scripted(script: &[GpuAccumulate]) -> Card {
    Card {
        script: script.to_vec(),
        ..Card::default()
    }
}

#[test]
fn a_cancelled_share_on_the_card_ends_the_batch_and_is_not_traced_again() {
    let card = scripted(&[GpuAccumulate::Cancelled]);
    let split = local_run_on(&card, 8, Some(0.5), None);
    assert_eq!(split.end, BatchEnd::Cancelled);
    assert_eq!(split.reports, [] as [(u32, Vec<Vec3>); 0]);
    assert_eq!(split.card_asked, [(0, 2)]);
    assert_eq!(split.asked, 128, "the processor's own share alone");

    let alone = local_run_on(&card, 8, None, None);
    assert_eq!(alone.end, BatchEnd::Cancelled);
    assert_eq!(alone.reports, [] as [(u32, Vec<Vec3>); 0]);
    assert_eq!(alone.card_asked, [(0, 4)]);
    assert_eq!(alone.asked, 0);
}

#[test]
fn a_share_the_card_does_not_take_is_traced_by_the_processor() {
    let panicking = Card {
        panics: true,
        ..Card::default()
    };
    for (card, asked, retired) in [
        (
            scripted(&[GpuAccumulate::Declined("no")]),
            vec![(0, 2), (4, 4)],
            false,
        ),
        (
            scripted(&[GpuAccumulate::Refused(SceneError::Buffer)]),
            vec![(0, 2), (4, 4)],
            false,
        ),
        (panicking, vec![(0, 2)], true),
    ] {
        let run = local_run_on(&card, 8, Some(0.5), None);
        assert_eq!(run.end, BatchEnd::Done);
        assert_eq!(
            run.reports.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            [4, 8]
        );
        // The processor's own share first, then the card's.
        assert_eq!(run.reports[0].1, batch_sums(&[(2, 2), (2, 0)]));
        assert_eq!(run.card_asked, asked);
        assert_eq!(run.gpu_retired, retired);
    }
    let alone = local_run_on(&scripted(&[GpuAccumulate::Declined("no")]), 4, None, None);
    assert_eq!(alone.end, BatchEnd::Done);
    assert_eq!(alone.reports[0].1, batch_sums(&[(4, 0)]));
}

#[test]
fn a_calibration_ends_at_the_first_pass_the_card_does_not_do() {
    let run = |script: &[GpuAccumulate], raised: bool| {
        with_scripted_ctx(&scripted(script), &AtomicBool::new(false), |ctx| {
            let never = AtomicBool::new(raised);
            let pixels = (EDGE * EDGE) as usize;
            let (mut accum, mut gpu_accum) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            let mut done = 0;
            let result = calibrate_split_confirmed(
                ctx,
                &mut done,
                0,
                &mut accum,
                &mut gpu_accum,
                &never,
            );
            (result.is_some(), done)
        })
    };
    let (done, cancelled) = (GpuAccumulate::Done, GpuAccumulate::Cancelled);
    assert_eq!(run(&[cancelled], false), (false, 0));
    assert_eq!(run(&[done, cancelled], false), (false, 1));
    assert_eq!(run(&[GpuAccumulate::Declined("no")], false), (false, 0));
    assert_eq!(run(&[done, done], false), (true, 2));
    assert_eq!(run(&[done, done], true), (false, 2));
}

/// Fails when the samples the calibration traced are not counted for a share that is stopped
/// before its first batch. The scripted card does both probes although the flag is raised; a
/// real card would end at the first one.
#[test]
fn a_share_stopped_after_its_calibration_counts_the_probes() {
    let probe = GpuAccumulate::Done;
    let never = AtomicBool::new(false);
    with_scripted_ctx(&scripted(&[probe, probe]), &never, |ctx| {
        let stop = AtomicBool::new(true);
        let counted = AtomicU32::new(0);
        let mut hybrid_frac = None;
        let end = trace_share(
            ctx,
            (0, 64),
            LocalComputeTarget::CpuGpu,
            &mut hybrid_frac,
            (&stop, &counted),
            &mut false,
        );
        assert_eq!(end, LocalShareEnd::Stopped);
        assert_eq!(counted.load(Ordering::Relaxed), 2);
    });
}

#[test]
fn an_export_with_few_samples_uses_both_engines() {
    let card = Card {
        script: vec![GpuAccumulate::Done; 6],
        claim: Some(ClaimSize {
            samples: 1,
            limit: 64,
        }),
        ..Card::default()
    };
    let run = local_run_on(&card, 6, Some(0.65), None);
    assert_eq!(run.card_asked[0], (0, 2));
    assert_eq!(run.reports[0].0, 3);
    assert_eq!(run.reports[0].1, batch_sums(&[(1, 2)]));
    assert_eq!(run.end, BatchEnd::Done);
    assert_eq!(run.reports.last().map(|(n, _)| *n), Some(6));
}

#[test]
fn a_render_without_a_card_takes_no_second_buffer() {
    let card = Card {
        script: vec![GpuAccumulate::Done; 2],
        no_buffer: true,
        ..Card::default()
    };
    let run = local_run_on(&card, 8, None, None);
    assert_eq!(run.end, BatchEnd::Done);
    assert_eq!(
        run.reports.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        [4, 8]
    );
    assert_eq!(run.with_card, [false, false]);
    assert_eq!(
        run.reports.last().map(|(_, sums)| sums.clone()),
        Some(batch_sums(&[(4, 0), (4, 4)]))
    );
    assert_eq!(run.card_asked, [] as [(u32, u32); 0]);
}

#[test]
fn only_a_render_a_card_can_trace_asks_for_its_buffer() {
    let script = |ctx: &ExportCtx<'_>| {
        ctx.gpu_probe
            .script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(GpuAccumulate::Done);
    };
    let buffer = |ctx: &ExportCtx<'_>, target| ctx.card_buffer(target, 64);
    let empty = Some(vec![Vec3::ZERO; 64]);
    let never = AtomicBool::new(false);

    with_scripted_ctx(&Card::default(), &never, |ctx| {
        assert!(!ctx.gpu_may_trace(), "no adapter");
        assert_eq!(buffer(ctx, LocalComputeTarget::Gpu), None);
    });
    with_scripted_ctx(&scripted(&[GpuAccumulate::Done]), &never, |ctx| {
        assert!(ctx.gpu_may_trace(), "a card");
        assert_eq!(buffer(ctx, LocalComputeTarget::Cpu), None);
        assert_eq!(buffer(ctx, LocalComputeTarget::CpuGpu), empty);
        assert_eq!(buffer(ctx, LocalComputeTarget::Gpu), empty);
        ctx.gpu_retired.store(true, Ordering::Relaxed);
        assert!(!ctx.gpu_may_trace(), "retired");
    });

    let mut scene = capture();
    scene.engine.engine = RenderEngine::RayTraced;
    let gpu = GpuBackend::disabled();
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (EDGE, EDGE),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &never,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            script(ctx);
            assert!(!ctx.gpu_may_trace(), "the ray engine");
        },
    );
    with_cached_ctx(false, &[], |ctx, _| {
        script(ctx);
        assert!(!ctx.gpu_may_trace(), "a path cache");
    });
}
