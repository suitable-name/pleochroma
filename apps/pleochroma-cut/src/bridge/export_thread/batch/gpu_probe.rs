//! A scripted graphics card for tests: what `ExportCtx::try_gpu` answers before it asks the
//! backend, and what it was asked.

use pleochroma::renderer::gpu_backend::GpuAccumulate;
use std::{
    collections::VecDeque,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// The script and the record of one export context's card.
#[derive(Default)]
pub(in crate::bridge::export_thread) struct GpuProbe {
    /// The outcomes the next calls report instead of asking the backend. A scripted `Done` adds
    /// nothing to the buffer.
    pub(in crate::bridge::export_thread) script: Mutex<VecDeque<GpuAccumulate>>,
    /// The `(first_sample, spp)` of every call, in order.
    pub(in crate::bridge::export_thread) asked: Mutex<Vec<(u32, u32)>>,
    /// The next call panics, once.
    pub(in crate::bridge::export_thread) panic_next: AtomicBool,
}

impl GpuProbe {
    /// Notes the call and returns its scripted outcome, `None` once the script is used up.
    pub(super) fn answer(&self, first_sample: u32, spp: u32) -> Option<GpuAccumulate> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((first_sample, spp));
        assert!(
            !self.panic_next.swap(false, Ordering::Relaxed),
            "scripted panic"
        );
        self.script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    /// Whether outcomes are waiting: a scripted card counts as an adapter.
    pub(super) fn is_scripted(&self) -> bool {
        !self
            .script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }
}
