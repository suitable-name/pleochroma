//! The native half of the pool's port: the same items as the browser half, on the
//! per-thread doubles of [`crate::host::native`].

use std::{cell::RefCell, rc::Rc};

use super::{post_error, spawn_error};
pub use crate::host::native::{
    clock::now_ms,
    console::{error, warn},
    tasks::spawn_local,
    workers::hardware_concurrency,
};
use crate::{
    GPU_WORKER_LOADER_URL, WORKER_LOADER_URL,
    host::native::{
        clock,
        workers::{self, WorkerId},
    },
    protocol::{FromWorker, ToWorker, encode_to_worker},
};

/// A timer of the thread's [`clock`], cleared when dropped.
pub struct Timer {
    id: u64,
}

impl Timer {
    /// Calls `call` once after `ms` milliseconds; `None` when the thread is ending.
    pub fn once(ms: u32, call: impl FnMut() + 'static) -> Option<Self> {
        clock::schedule(ms, false, Rc::new(RefCell::new(call))).map(|id| Self { id })
    }

    /// Calls `call` every `ms` milliseconds; `None` as for [`Self::once`].
    pub fn every(ms: u32, call: impl FnMut() + 'static) -> Option<Self> {
        clock::schedule(ms, true, Rc::new(RefCell::new(call))).map(|id| Self { id })
    }

    /// Stops the timer now.
    pub fn clear(&self) {
        clock::cancel(self.id);
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A live cancel URL, revoked when dropped.
pub struct CancelUrl(String);

impl CancelUrl {
    /// A fresh URL; `None` when the thread is ending.
    pub fn create() -> Option<Self> {
        workers::create_url().map(Self)
    }

    /// The URL to hand to the Worker.
    pub fn url(&self) -> &str {
        &self.0
    }
}

impl Drop for CancelUrl {
    fn drop(&mut self) {
        workers::revoke_url(&self.0);
    }
}

/// One Worker of [`workers`].
pub struct WorkerHandle {
    id: WorkerId,
}

impl WorkerHandle {
    fn spawn_url(
        url: &str,
        gpu: bool,
        on_message: impl FnMut(FromWorker) + 'static,
        on_error: impl FnMut(String) + 'static,
    ) -> Result<Self, String> {
        workers::spawn(
            gpu,
            Rc::new(RefCell::new(on_message)),
            Rc::new(RefCell::new(on_error)),
        )
        .map(|id| Self { id })
        .map_err(|reason| spawn_error(url, &reason))
    }

    /// Starts a Worker, as from [`WORKER_LOADER_URL`].
    pub fn spawn(
        on_message: impl FnMut(FromWorker) + 'static,
        on_error: impl FnMut(String) + 'static,
    ) -> Result<Self, String> {
        Self::spawn_url(WORKER_LOADER_URL, false, on_message, on_error)
    }

    /// Starts the GPU Worker, as from [`GPU_WORKER_LOADER_URL`].
    pub fn spawn_gpu(
        on_message: impl FnMut(FromWorker) + 'static,
        on_error: impl FnMut(String) + 'static,
    ) -> Result<Self, String> {
        Self::spawn_url(GPU_WORKER_LOADER_URL, true, on_message, on_error)
    }

    /// Posts `message` in the bytes the browser would transfer.
    pub fn post(&self, message: &ToWorker) -> Result<(), String> {
        let bytes = encode_to_worker(message)?;
        workers::post(self.id, bytes).map_err(|reason| post_error(&reason))
    }

    /// Stops the Worker at once and unhooks its callbacks.
    pub fn terminate(&self) {
        workers::terminate(self.id);
    }
}
