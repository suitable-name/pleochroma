//! What the graphics-card passes of an export lose to failed crystal boundary solves raises the
//! export's lost light, once.
//!
//! The fault is the seam `GpuBackend::count_channel_three_as_failed`. The tests need an
//! adapter.

use super::*;
use crate::bridge::{
    export_thread::batch::calibrate_split, gpu_test_support::adapter_or_skip,
    render_thread::RenderContext,
};
use pleochroma::renderer::gpu_backend::{GpuAccumulate, GpuWorkLimits};

/// Pixels per side.
const SIZE: u32 = 16;
const PIXELS: usize = (SIZE * SIZE) as usize;

/// Runs `body` on the context of one export of the default stone in `material` on `gpu`.
fn with_ctx<R>(gpu: &GpuBackend, material: &str, body: impl FnOnce(&ExportCtx<'_>) -> R) -> R {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the default scene resolves");
    scene.material = GemMaterial::by_name(material).expect("a built-in material");
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (SIZE, SIZE),
            gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| body(ctx.expect("the context is built")),
    )
}

/// A backend that counts channel 3 as failed, or `None` without an adapter.
fn lossy(test: &str) -> Option<GpuBackend> {
    let gpu = GpuBackend::acquire();
    if !adapter_or_skip(&gpu) {
        return None;
    }
    assert!(gpu.count_channel_three_as_failed(), "{test}");
    Some(gpu)
}

/// Fails when the card's losses raise no lost light, raise it again on
/// a later batch, or a clean stone, a declined pass or a retired backend raises it.
#[test]
fn an_export_batch_on_the_card_queues_the_solve_note_once() {
    let Some(gpu) = lossy("an_export_batch_on_the_card_queues_the_solve_note_once") else {
        return;
    };
    let mut accum = vec![Vec3::ZERO; PIXELS];
    let never = AtomicBool::new(false);
    with_ctx(&gpu, "Zircon", |ctx| {
        assert_eq!(ctx.try_gpu(0, 2, &mut accum, &never), GpuAccumulate::Done);
        assert!(ctx.take_lost_light());
        assert_eq!(ctx.try_gpu(2, 2, &mut accum, &never), GpuAccumulate::Done);
        assert!(!ctx.take_lost_light(), "once for the whole export");
    });
    with_ctx(&gpu, "Diamond", |ctx| {
        assert_eq!(ctx.try_gpu(0, 2, &mut accum, &never), GpuAccumulate::Done);
        assert!(!ctx.take_lost_light(), "a clean stone");
    });
    with_ctx(&gpu, "Zircon", |ctx| {
        // A retired backend: the calibration asks the card for nothing.
        ctx.gpu_retired.store(true, Ordering::Relaxed);
        let mut done = 0;
        assert_eq!(calibrate_split(ctx, &mut done, &mut accum, &never), None);
        assert_eq!((done, ctx.take_lost_light()), (0, false));
        ctx.gpu_retired.store(false, Ordering::Relaxed);
        // The calibration's two card samples are export samples, and so are their losses.
        assert!(calibrate_split(ctx, &mut done, &mut accum, &never).is_some());
        assert_eq!(done, 2);
        assert!(ctx.take_lost_light());
    });
    gpu.set_work_limits(GpuWorkLimits {
        max_samples_per_call: 1,
        ..GpuWorkLimits::WHITTED
    });
    with_ctx(&gpu, "Zircon", |ctx| {
        let outcome = ctx.try_gpu(0, 2, &mut accum, &never);
        assert!(outcome.is_declined(), "over the sample budget");
        assert!(!ctx.take_lost_light());
    });
}

/// Fails when the export's cancel flag does not reach the backend.
#[test]
fn a_raised_flag_stops_the_card() {
    let gpu = GpuBackend::acquire();
    if !adapter_or_skip(&gpu) {
        return;
    }
    let mut accum = vec![Vec3::ZERO; PIXELS];
    with_ctx(&gpu, "Diamond", |ctx| {
        let raised = AtomicBool::new(true);
        assert_eq!(
            ctx.try_gpu(0, 2, &mut accum, &raised),
            GpuAccumulate::Cancelled
        );
        assert_eq!(ctx.take_cache_note(), None);
    });
    assert!(accum.iter().all(|pixel| *pixel == Vec3::ZERO));
}

/// `try_gpu_live`, as above for an adaptive pass, and a cancelled one raises
/// nothing.
#[test]
fn an_export_live_pass_on_the_card_queues_the_solve_note_once() {
    use pleochroma::renderer::adaptive::{LiveTiles, Pass};

    let Some(gpu) = lossy("an_export_live_pass_on_the_card_queues_the_solve_note_once") else {
        return;
    };
    let pass = |first_sample| Pass {
        first_sample,
        spp: 2,
        live: LiveTiles::all(SIZE, SIZE, 8),
    };
    let mut sum = vec![Vec3::ZERO; PIXELS];
    let mut half_b = sum.clone();
    let mut run = |ctx: &ExportCtx<'_>, first, cancel: bool| {
        let cancel = AtomicBool::new(cancel);
        ctx.try_gpu_live(&pass(first), &mut sum, &mut half_b, &cancel)
    };
    with_ctx(&gpu, "Zircon", |ctx| {
        assert_eq!(run(ctx, 0, true), GpuAccumulate::Cancelled);
        assert!(!ctx.take_lost_light(), "a cancelled pass");
        assert_eq!(run(ctx, 0, false), GpuAccumulate::Done);
        assert!(ctx.take_lost_light());
        assert_eq!(run(ctx, 2, false), GpuAccumulate::Done);
        assert!(!ctx.take_lost_light(), "once for the whole export");
    });
    with_ctx(&gpu, "Diamond", |ctx| {
        assert_eq!(run(ctx, 0, false), GpuAccumulate::Done);
        assert!(!ctx.take_lost_light(), "a clean stone");
    });
}
