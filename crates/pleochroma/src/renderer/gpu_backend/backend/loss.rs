//! Device loss and recovery of [`GpuBackend`]: recording a loss, the claim on a re-acquisition
//! attempt, and the re-acquisition itself.

use std::sync::{Mutex, MutexGuard, PoisonError, atomic::Ordering};

use super::GpuBackend;
use crate::renderer::{
    gpu::GpuFrameRenderer,
    gpu_backend::recovery::{COOL_DOWN, RecoveryClaim, RecoveryPolicy},
};

impl GpuBackend {
    /// Records a device loss: remembers `reason`, starts the recovery cool-down, and
    /// only then raises [`Self::lost`], so a thread that sees the flag also finds the
    /// cool-down already running.
    pub(in crate::renderer::gpu_backend) fn mark_lost(&self, reason: String) {
        *self
            .last_lost_reason
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(reason);
        self.policy().record_loss(self.clock.now());
        self.lost.store(true, Ordering::Release);
    }

    pub(super) fn policy(&self) -> MutexGuard<'_, RecoveryPolicy> {
        self.recovery.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claims the one re-acquisition attempt a backend runs at a time: `None` while another
    /// thread holds the claim, and when, once the claim is held, the loss is gone or the policy
    /// no longer allows an attempt (another attempt began or finished since the caller's own
    /// check, which restarts the cool-down). Dropping the claim releases it, however the attempt
    /// ends, a panic of a shader back end included.
    pub(in crate::renderer::gpu_backend) fn claim_attempt(&self) -> Option<RecoveryClaim<'_>> {
        let claim = RecoveryClaim::take(&self.recovering)?;
        (self.lost.load(Ordering::Acquire) && self.policy().may_attempt(self.clock.now()))
            .then_some(claim)
    }

    /// How many times the device was acquired anew; compiled kernels belong to one count.
    #[must_use]
    pub fn renderer_epoch(&self) -> u64 {
        self.renderer_epoch.load(Ordering::Acquire)
    }

    /// Whether the device is lost and [`Self::try_recover`] would make an attempt now.
    #[must_use]
    pub fn recovery_due(&self) -> bool {
        self.lost.load(Ordering::Acquire) && self.policy().may_attempt(self.clock.now())
    }

    /// Tries to bring a lost GPU back, subject to the recovery policy: at least
    /// [`COOL_DOWN`] since the loss or the previous attempt, and at most six attempts
    /// per hour. Returns `true` when the backend is usable on return -- it was never lost,
    /// another thread already recovered it, or a fresh device was just acquired --
    /// and `false` when it is still lost (no attempt allowed yet, another thread is
    /// mid-attempt, or the attempt failed).
    ///
    /// [`Self::try_accumulate_cancellable`] calls this at the top of every request while
    /// lost; a caller that must report the backend's state first calls it directly. Never
    /// blocks behind another recovery: the losing thread just declines.
    #[must_use]
    pub fn try_recover(&self) -> bool {
        if !self.lost.load(Ordering::Acquire) {
            return true;
        }
        let Some(slot) = &self.renderer else {
            return false;
        };
        if !self.policy().may_attempt(self.clock.now()) {
            return false;
        }
        let Some(_claim) = self.claim_attempt() else {
            // Another thread recovered meanwhile, or is mid-attempt, or began one inside the
            // cool-down.
            return !self.lost.load(Ordering::Acquire);
        };
        self.reacquire(slot)
    }

    /// Acquires a fresh renderer and swaps it into `slot`. The slow part (adapter,
    /// device, megakernel compile) runs before any lock is taken; the swap itself then
    /// waits for a turnstile turn like a dispatch would, so it never lands inside
    /// another request's turn. A poisoned mutex is cleared by the swap; the replacement gets
    /// the pipeline kind the backend stores, never one read from the old renderer.
    fn reacquire(&self, slot: &Mutex<GpuFrameRenderer>) -> bool {
        if !self.lost.load(Ordering::Acquire) {
            return true;
        }
        self.policy().record_attempt(self.clock.now());
        let reason = self.last_lost_reason().unwrap_or_default();
        tracing::info!("GPU device was lost ({reason}); trying to acquire a fresh one");
        #[cfg(test)]
        assert!(
            !self.panic_next_acquire.swap(false, Ordering::Relaxed),
            "injected acquisition panic (test seam)"
        );
        #[cfg(test)]
        let acquired = if self.fail_next_acquire.swap(false, Ordering::Relaxed) {
            Err(crate::renderer::gpu::GpuFrameError::Declined(
                "injected acquisition failure (test seam)".to_string(),
            ))
        } else {
            GpuFrameRenderer::new()
        };
        #[cfg(not(test))]
        let acquired = GpuFrameRenderer::new();
        let mut fresh = match acquired {
            Ok(fresh) => fresh,
            Err(e) => {
                tracing::info!(
                    "GPU re-acquisition failed, staying on the CPU tracer for at least {} s: {e}",
                    COOL_DOWN.as_secs()
                );
                return false;
            }
        };

        let ticket = self.turnstile.take_ticket();
        let _turn = self.turnstile.wait_for_turn(ticket);
        // Only replaced, never read: the old renderer's state may be unknown after a panic.
        let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
        fresh.set_pipeline_kind(self.stored_pipeline_kind());
        self.remember_renderer(&fresh);
        *guard = fresh;
        drop(guard);
        slot.clear_poison();
        self.policy().record_recovered();
        self.renderer_epoch.fetch_add(1, Ordering::Release);
        self.lost.store(false, Ordering::Release);
        let adapter = self
            .adapter_label()
            .unwrap_or_else(|| "unknown".to_string());
        tracing::info!(adapter = adapter.as_str(), "GPU render backend recovered");
        true
    }
}
