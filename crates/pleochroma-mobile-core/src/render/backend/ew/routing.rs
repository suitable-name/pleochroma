//! Which backend a stone gets on the device GPU path tracer, and the whole-range trace on it
//! with its CPU fallback.

use super::{EwGpuSession, EwPass, KERNEL_REJECTED, gpu_report, pass_class};
use crate::render::backend::{BackendManager, TraceBackend, replace_due};
use glam::Vec3;
use pleochroma_web_core::{
    render::{ChunkRange, ChunkTrace, finished_chunk, trace_chunk_abortable},
    scene::OwnedScene,
};
use std::{
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

impl BackendManager {
    /// Whether the lost path-tracing `session` may be replaced now; records the replacement
    /// when it may. A session lost to a kernel the driver rejected is replaced at once: its
    /// class now stays on the CPU, so the fresh device is never asked for that pipeline. Any
    /// other loss waits for the cool-down, so a device that is lost on every use is not
    /// re-acquired on every epoch.
    pub(super) fn replace_lost_spectral(&self, session: &EwGpuSession) -> bool {
        let mut last = self
            .gpu
            .spectral_replaced
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let due = session.lost_to_rejected_kernel() || replace_due(*last, now);
        if due {
            *last = Some(now);
        }
        due
    }

    /// Whether the GPU driver could not build a kernel of pass class `class` on this device.
    pub(super) fn class_rejected(&self, class: u32) -> bool {
        self.gpu
            .spectral_rejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&class)
    }

    /// Records that the GPU driver could not build a kernel of pass class `class`.
    pub(super) fn reject_class(&self, class: u32) {
        let mut rejected = self
            .gpu
            .spectral_rejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !rejected.contains(&class) {
            rejected.push(class);
            tracing::warn!(
                target: pleochroma::diag::TRACER_TARGET,
                class,
                "pass class rejected: its stones use the CPU"
            );
        }
        drop(rejected);
    }

    /// Routes a stone that passed the shared scene gates to the event wavefront, or to the CPU
    /// with the reason in the report. Called only by worker-owned scene preparation.
    pub(in crate::render::backend) fn prepare_event_wavefront(
        &self,
        scene: &OwnedScene,
        epoch: u64,
    ) -> TraceBackend {
        let class = match pass_class(scene.material()) {
            Ok(class) => class,
            Err(reason) => {
                self.cpu_fallback(epoch, reason);
                return TraceBackend::Cpu;
            }
        };
        // The driver could not build a kernel of this class: no device is acquired for it.
        if self.class_rejected(class) {
            self.cpu_fallback(epoch, KERNEL_REJECTED);
            return TraceBackend::Cpu;
        }
        // One cached probe per process, including failed probes. The lock covers only the
        // (slow, once-per-process) probe itself; the answer is cloned out so that routing,
        // recovery and reporting never hold it. A session that lost its device is replaced by
        // a fresh one, but not more often than the cool-down allows unless a rejected kernel
        // lost it; a failed probe is remembered and never retried.
        let (session, decline) = {
            let mut slot = self
                .gpu
                .spectral
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if slot.as_ref().is_some_and(|(session, decline)| {
                decline.is_none() && session.is_lost() && self.replace_lost_spectral(session)
            }) {
                *slot = None;
            }
            slot.get_or_insert_with(|| {
                let (session, decline) = EwGpuSession::acquire_with_diagnostics();
                (Arc::new(session), decline)
            })
            .clone()
        };
        if let Some(reason) = &decline {
            self.cpu_fallback(epoch, reason);
            return TraceBackend::Cpu;
        }
        if let Some(reason) = session.lost_reason() {
            self.cpu_fallback(epoch, &reason);
            return TraceBackend::Cpu;
        }
        self.set_report(epoch, gpu_report(session.label()));
        TraceBackend::Gpu(session)
    }

    /// Traces a whole-frame `range` on the event wavefront, or retraces all of it on the CPU
    /// when the device is lost, refuses the pass or returns bad sums.
    ///
    /// The GPU sums are private until the range completes, so GPU and CPU samples are never
    /// mixed or counted twice.
    pub(in crate::render::backend) fn trace_event_wavefront(
        &self,
        gpu: &EwGpuSession,
        scene: &OwnedScene,
        range: ChunkRange,
        cancel: &AtomicBool,
        aborted: &dyn Fn() -> bool,
        epoch: u64,
    ) -> ChunkTrace {
        if range.first_pixel != 0 || range.stride != 1 {
            return ChunkTrace::Aborted;
        }
        // The class was admitted when the backend was prepared; a stone that no longer maps
        // to one is traced exactly on the CPU.
        let class = match pass_class(scene.material()) {
            Ok(class) => class,
            Err(reason) => {
                self.cpu_fallback(epoch, reason);
                return trace_chunk_abortable(scene, range, aborted);
            }
        };
        let Some(pixels) = (scene.width() as usize).checked_mul(scene.height() as usize) else {
            return ChunkTrace::Aborted;
        };
        let mut sum = vec![Vec3::ZERO; pixels];
        let stopped = || cancel.load(Ordering::Acquire) || aborted();
        match gpu.accumulate(scene, class, range, &mut sum, &stopped) {
            EwPass::Done(lost) => finished_chunk(sum, lost),
            EwPass::Cancelled => ChunkTrace::Aborted,
            EwPass::KernelRejected => {
                self.reject_class(class);
                self.cpu_fallback(epoch, KERNEL_REJECTED);
                trace_chunk_abortable(scene, range, aborted)
            }
            EwPass::Lost(reason) | EwPass::Refused(reason) => {
                self.cpu_fallback(epoch, &reason);
                trace_chunk_abortable(scene, range, aborted)
            }
        }
    }
}
