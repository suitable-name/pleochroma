//! The CPU trace of one batch item: the stream's CPU thread runs it for the items the GPU
//! cannot take, declines or loses.

use super::{
    AssertUnwindSafe, AtomicBool, BatchItem, Ordering, TraceEnv, Vec3, assets, catch_unwind,
    render_core,
};

/// Traces one item on the CPU and hands it to the encoder (or reports its failure).
///
/// Returns `false` when `cancel` ended the trace, so nothing was handed over and nothing is
/// owed; the batch stops there.
pub(super) fn trace_cpu_item(
    env: &TraceEnv,
    request_id: u32,
    item: &BatchItem,
    tray: assets::TrayRef<'_>,
    cancel: &AtomicBool,
) -> bool {
    let traced = catch_unwind(AssertUnwindSafe(|| {
        if item.scene.engine.is_ray() {
            let mut out = vec![Vec3::ZERO; item.scene.width as usize * item.scene.height as usize];
            return render_core::whitted::trace(
                &item.scene,
                tray,
                item.first_sample,
                item.samples,
                env.threads,
                env.prefer_ray_gpu,
                cancel,
                &mut out,
            )
            .then_some(out);
        }
        render_core::trace_samples_with_gpu_cancellable(
            &env.cpu,
            &item.scene,
            (item.first_sample, item.samples),
            env.threads,
            cancel,
            tray,
        )
    }));
    match traced {
        Ok(Some(accum)) => {
            env.traced(request_id, item);
            env.picture(request_id, item, accum);
            true
        }
        // Cancelled mid-trace: nothing was added, and nothing is owed.
        Ok(None) if !item.scene.engine.is_ray() || cancel.load(Ordering::Acquire) => false,
        Ok(None) => {
            env.fail(
                request_id,
                item.item_id,
                "the renderer could not trace this item's complete sample range",
            );
            true
        }
        Err(_) => {
            env.fail(
                request_id,
                item.item_id,
                "tracing panicked on a scene that passed validation",
            );
            true
        }
    }
}
