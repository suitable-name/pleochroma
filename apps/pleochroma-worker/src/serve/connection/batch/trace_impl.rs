//! The CPU trace of one batch item: the stream's CPU thread runs it for the items the GPU
//! cannot take, declines or loses.

use super::{AssertUnwindSafe, AtomicBool, BatchItem, TraceEnv, Vec3, catch_unwind, render_core};
use crate::assets;
use pleochroma::optics::raytracer::FrameSolveReport;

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
    // Rows the CPU tracer finishes count into the session's heartbeat while the item runs.
    let rows: &dyn render_core::row_progress::RowSink = env.traced_rows.as_ref();
    settle_trace(env, request_id, item, || {
        if item.scene.engine.is_ray() {
            let mut out = vec![Vec3::ZERO; item.scene.width as usize * item.scene.height as usize];
            return render_core::whitted::trace_frame_counted(
                &item.scene,
                tray,
                (item.first_sample, item.samples),
                (env.threads, env.prefer_ray_gpu),
                cancel,
                render_core::Frame::Fresh(&mut out),
                Some(rows),
            )
            .into_result(out)
            .map(|accum| (accum, FrameSolveReport::default()));
        }
        let mut lost = FrameSolveReport::default();
        let traced = render_core::trace_samples_with_gpu_counting(
            &env.cpu,
            &item.scene,
            (item.first_sample, item.samples),
            (env.threads, Some(rows)),
            cancel,
            (tray, &mut lost),
        );
        traced.map(|accum| (accum, lost))
    })
}

/// Runs `trace` under `catch_unwind` and answers the item by how it ended: handed to the
/// encoder, nothing owed (cancelled), or reported failed (refused, or a panic on a scene that
/// passed validation). The same return as [`trace_cpu_item`].
fn settle_trace(
    env: &TraceEnv,
    request_id: u32,
    item: &BatchItem,
    trace: impl FnOnce() -> Result<(Vec<Vec3>, FrameSolveReport), render_core::TraceStop>,
) -> bool {
    let traced = catch_unwind(AssertUnwindSafe(trace));
    match traced {
        Ok(Ok((accum, lost))) => {
            env.traced(request_id, item);
            env.picture(request_id, item, accum, lost);
            true
        }
        // Cancelled mid-trace: nothing was added, and nothing is owed.
        Ok(Err(render_core::TraceStop::Cancelled)) => false,
        Ok(Err(render_core::TraceStop::Refused(reason))) => {
            env.fail(
                request_id,
                item.item_id,
                format!("the renderer could not trace this item's complete sample range: {reason}"),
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

#[cfg(test)]
mod tests {
    use super::{super::StageJob, *};
    use crate::{serve::connection::batch::Tracker, test_support::tiny_scene};
    use pleochroma::renderer::gpu_backend::GpuBackend;
    use std::sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64},
        mpsc,
    };

    /// A tracer-thread environment over channels the test reads, with batch `request_id`
    /// of one item open in its tracker.
    fn env(request_id: u32) -> (TraceEnv, mpsc::Receiver<StageJob>) {
        let (out, _events) = mpsc::channel();
        let (stage, staged) = mpsc::channel();
        let tracker = Arc::new(Tracker::new(stage.clone()));
        tracker.begin(
            request_id,
            1,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let env = TraceEnv {
            gpu: Arc::new(GpuBackend::disabled()),
            cpu: GpuBackend::disabled(),
            prefer_ray_gpu: false,
            threads: 1,
            traced_total: Arc::new(AtomicU32::new(0)),
            traced_rows: Arc::new(AtomicU64::new(0)),
            out: out.into(),
            stage,
            tracker,
        };
        (env, staged)
    }

    fn item() -> BatchItem {
        BatchItem {
            item_id: 3,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 2,
            width: 4,
            height: 4,
        }
    }

    /// A trace that panics fails its item with the panic reason, and the batch still ends: the
    /// item is answered once, so its batch is not left unfinished. Fails when the batch path
    /// loses the `catch_unwind` (the tracer thread dies) or skips the answer.
    #[test]
    fn a_panicking_trace_fails_the_item_and_still_ends_its_batch() {
        let (env, staged) = env(7);

        let go_on = settle_trace(&env, 7, &item(), || panic!("injected trace panic"));

        assert!(go_on, "the batch goes on with its next item");
        match staged.try_recv().expect("the failure is staged") {
            StageJob::Failed {
                request_id,
                item_id,
                reason,
            } => {
                assert_eq!((request_id, item_id), (7, 3));
                assert!(reason.contains("panicked"), "{reason}");
            }
            _ => panic!("expected the item's failure first"),
        }
        match staged.try_recv().expect("the batch end follows") {
            StageJob::End {
                request_id,
                cancelled,
            } => assert_eq!((request_id, cancelled), (7, false)),
            _ => panic!("expected the batch end"),
        }
        assert!(staged.try_recv().is_err(), "nothing else is staged");
    }

    /// The CPU trace of an item counts its finished rows on the session's counter
    /// (`TraceEnv::traced_rows`, the heartbeat's `rows_done`), through the value the item's
    /// trace carries and no thread-local. Fails when the counter stays at zero.
    #[test]
    fn the_cpu_trace_of_an_item_counts_its_rows_on_the_sessions_counter() {
        let (env, _staged) = env(7);
        let item = item();
        let rows = u64::from(item.scene.height);

        let go_on = trace_cpu_item(
            &env,
            7,
            &item,
            assets::TrayRef::default(),
            &AtomicBool::new(false),
        );

        assert!(go_on);
        assert_eq!(
            env.traced_rows.load(std::sync::atomic::Ordering::Relaxed),
            rows
        );
    }

    /// A trace the cancel flag ended owes nothing: no picture, no failure, and the batch stops.
    #[test]
    fn a_cancelled_trace_stages_nothing_and_stops_the_batch() {
        let (env, staged) = env(7);

        let go_on = settle_trace(&env, 7, &item(), || Err(render_core::TraceStop::Cancelled));

        assert!(!go_on);
        assert!(staged.try_recv().is_err(), "nothing is owed for it");
    }
}
