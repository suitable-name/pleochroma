//! The test seams of one [`WhittedGpuBackend`]: what a test injects and what it counts at the
//! real renderer lock and the real acquisition. Per backend, so tests run in parallel.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use super::WhittedGpuBackend;
use crate::renderer::gpu::whitted::WhittedGpuError;

/// What a test runs while a replacement renderer is being acquired.
type AcquireHook = Arc<dyn Fn(&WhittedGpuBackend) + Send + Sync>;

/// The seams of one backend.
pub(super) struct Seams {
    injected_chunk_len: Mutex<Option<usize>>,
    during_acquire: Mutex<Option<AcquireHook>>,
    fail_next_acquire: AtomicBool,
    acquisitions: AtomicUsize,
    lock_attempts: AtomicUsize,
}

impl Seams {
    pub(super) const fn new() -> Self {
        Self {
            injected_chunk_len: Mutex::new(None),
            during_acquire: Mutex::new(None),
            fail_next_acquire: AtomicBool::new(false),
            acquisitions: AtomicUsize::new(0),
            lock_attempts: AtomicUsize::new(0),
        }
    }

    /// Makes the next chunk report `len` pixels instead of the renderer's own count.
    pub(super) fn inject_chunk_len(&self, len: usize) {
        *self
            .injected_chunk_len
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(len);
    }

    pub(super) fn take_chunk_len(&self) -> Option<usize> {
        self.injected_chunk_len
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Runs `hook` inside every later acquisition, with no seam lock held.
    pub(super) fn on_acquire(&self, hook: impl Fn(&WhittedGpuBackend) + Send + Sync + 'static) {
        *self
            .during_acquire
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }

    /// Makes the next acquisition fail before it asks for a device.
    pub(super) fn fail_next_acquire(&self) {
        self.fail_next_acquire.store(true, Ordering::Relaxed);
    }

    /// The first step of every acquisition: counts it, runs the hook and applies an injected
    /// failure.
    pub(super) fn before_acquire(
        &self,
        backend: &WhittedGpuBackend,
    ) -> Result<(), WhittedGpuError> {
        self.acquisitions.fetch_add(1, Ordering::Relaxed);
        let hook = self
            .during_acquire
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(hook) = hook {
            hook(backend);
        }
        if self.fail_next_acquire.swap(false, Ordering::Relaxed) {
            return Err(WhittedGpuError::Declined(
                "injected acquisition failure (test seam)".to_owned(),
            ));
        }
        Ok(())
    }

    /// The acquisitions started so far.
    pub(super) fn acquisitions(&self) -> usize {
        self.acquisitions.load(Ordering::Relaxed)
    }

    pub(super) fn count_lock_attempt(&self) {
        self.lock_attempts.fetch_add(1, Ordering::Relaxed);
    }

    /// The renderer locks requests and recoveries have asked for so far.
    pub(super) fn lock_attempts(&self) -> usize {
        self.lock_attempts.load(Ordering::Relaxed)
    }
}
