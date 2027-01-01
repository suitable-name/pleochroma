//! The caller-facing half of one batch run ([`BatchOutput`]).
//!
//! A child module of `backend`, so it can reach the backend's private scratch pool.

use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
};

use glam::Vec3;

use super::{GpuAccumulate, GpuBackend};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{gpu::frame::BatchEvent, gpu_backend::GpuBatchItem},
};

/// Output buffers, per-picture scratch and the `on_done` sink of one batch run. Every
/// picture is reported exactly once, in input order.
pub(super) struct BatchOutput<'b, 'a> {
    pub(super) items: &'b mut [GpuBatchItem<'a>],
    /// One scratch per picture: empty until the picture starts, taken back when it is
    /// reported.
    pub(super) scratches: Vec<Vec<Vec3>>,
    pub(super) on_done: &'b mut dyn FnMut(usize, GpuAccumulate, FrameSolveReport),
    /// Number of pictures already reported (the next one to report has this index).
    pub(super) reported: usize,
    pub(super) scratch_bytes: usize,
    pub(super) callback_panic: Option<Box<dyn Any + Send>>,
}

pub(super) fn call_callback(
    callback: &mut dyn FnMut(usize, GpuAccumulate, FrameSolveReport),
    index: usize,
    (outcome, lost): (GpuAccumulate, FrameSolveReport),
    first_panic: &mut Option<Box<dyn Any + Send>>,
) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(index, outcome, lost)))
        && first_panic.is_none()
    {
        *first_panic = Some(payload);
    }
}

impl BatchOutput<'_, '_> {
    /// Reports picture `index`. On `Done` its scratch is added into the caller's buffer
    /// (the same final `+=` as the single-picture path), then the scratch returns to the pool.
    pub(super) fn report(&mut self, backend: &GpuBackend, index: usize, outcome: GpuAccumulate) {
        self.report_traced(backend, index, (outcome, FrameSolveReport::default()));
    }

    /// [`Self::report`] with what a traced picture lost.
    fn report_traced(
        &mut self,
        backend: &GpuBackend,
        index: usize,
        (outcome, lost): (GpuAccumulate, FrameSolveReport),
    ) {
        debug_assert_eq!(
            index, self.reported,
            "batch outcomes must be reported in input order"
        );
        let scratch = std::mem::take(&mut self.scratches[index]);
        self.scratch_bytes -= scratch.capacity() * size_of::<Vec3>();
        if outcome == GpuAccumulate::Done {
            for (total, traced) in self.items[index].out.iter_mut().zip(&scratch) {
                *total += *traced;
            }
        }
        backend.return_scratch(scratch);
        self.reported = index + 1;
        call_callback(
            self.on_done,
            index,
            (outcome, lost),
            &mut self.callback_panic,
        );
    }

    /// Reports what the renderer's stepper concluded.
    pub(super) fn deliver(&mut self, backend: &GpuBackend, event: BatchEvent) {
        match event {
            BatchEvent::Done(index, lost) => {
                self.report_traced(backend, index, (GpuAccumulate::Done, lost));
            }
            BatchEvent::Declined(index, reason) => {
                self.report(backend, index, GpuAccumulate::Declined(reason));
            }
            BatchEvent::Cancelled(first) => {
                for index in first..self.items.len() {
                    self.report(backend, index, GpuAccumulate::Cancelled);
                }
            }
        }
    }

    /// Reports every picture not reported yet with `outcome`.
    pub(super) fn finish_rest(&mut self, backend: &GpuBackend, outcome: GpuAccumulate) {
        for index in self.reported..self.items.len() {
            self.report(backend, index, outcome);
        }
    }
}
