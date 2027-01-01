//! The tracer's reporting handle: [`Reporter`] folds each finished pass into the shared sum and
//! wakes the emitter, and [`zero_non_finite`] keeps a NaN or infinite pixel out of that sum.

use super::SharedState;
use crate::{render_core, stream_emit::emitter::PendingDelta};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

/// Sets every pixel of `buffer` with a NaN or infinite channel to black and returns how many it
/// set. One such pixel in a sub-batch would otherwise sit in the sum of every later sample and
/// reach each picture made from it.
fn zero_non_finite(buffer: &mut [Vec3]) -> u64 {
    let mut zeroed = 0;
    for pixel in buffer.iter_mut().filter(|pixel| !pixel.is_finite()) {
        *pixel = Vec3::ZERO;
        zeroed += 1;
    }
    zeroed
}

/// Bundles the shared-state plumbing a calibration/sub-batch result needs to fold in and
/// announce, so `calibrate_hybrid_split` takes one reporting handle, not each piece.
///
/// It is also where the tracer's samples enter the shared sum, so it is where a non-finite
/// pixel is stopped (see [`zero_non_finite`]).
pub(in crate::stream_emit) struct Reporter<'a> {
    pub(super) state: &'a Arc<Mutex<SharedState>>,
    pub(super) progress_tx: &'a mpsc::Sender<()>,
    /// Present only on the synchronous path. No mutex is held during a dispatch.
    local: Option<std::cell::RefCell<PendingDelta>>,
    /// Pixels cleared by [`zero_non_finite`] over the job; the first one is logged.
    non_finite_pixels: AtomicU64,
    /// What the CPU passes not yet folded lost to failed field solves; a CPU kit reports
    /// here and each fold takes it along with its samples.
    pub(in crate::stream_emit) pass_lost: Mutex<FrameSolveReport>,
    /// The state's row counter, which every CPU pass of the job counts its rows on.
    pub(super) rows: Arc<dyn render_core::row_progress::RowSink>,
    /// The state's probe: it is told each share once the share is folded.
    #[cfg(test)]
    probe: Option<Arc<render_core::hybrid::observe::RequestProbe>>,
}

impl<'a> Reporter<'a> {
    pub(in crate::stream_emit) fn new(
        state: &'a Arc<Mutex<SharedState>>,
        progress_tx: &'a mpsc::Sender<()>,
    ) -> Self {
        // One guard for both reads: a second lock inside the struct literal would wait for the
        // first one's guard, which lives until the literal ends.
        let shared = crate::blocks::lock::lock(state);
        let rows = Arc::clone(&shared.rows_done);
        #[cfg(test)]
        let probe = shared.probe.clone();
        drop(shared);
        Self {
            state,
            progress_tx,
            local: None,
            non_finite_pixels: AtomicU64::new(0),
            pass_lost: Mutex::new(FrameSolveReport::default()),
            rows,
            #[cfg(test)]
            probe,
        }
    }

    /// Whether the request asks for the CPU twin in place of its GPU (tests only).
    #[cfg(test)]
    pub(super) fn host_double(&self) -> bool {
        self.probe.as_ref().is_some_and(|probe| probe.host_double)
    }

    /// Production has no twin.
    #[cfg(not(test))]
    pub(super) const fn host_double(&self) -> bool {
        let _ = self;
        false
    }

    /// Tells the probe about shares that have just been folded.
    #[cfg(test)]
    pub(in crate::stream_emit) fn observe(
        &self,
        ranges: &[render_core::hybrid::observe::EngineRange],
    ) {
        if let Some(probe) = &self.probe {
            probe.note(ranges);
        }
    }

    /// Observes one folded single-engine pass. The CPU tracer counts its rows on [`Self::rows`]
    /// and the GPU does not, so `rows_before` tells which engine traced it.
    #[cfg(test)]
    fn observe_pass(&self, (first, count): (u32, u32), rows_before: u64) {
        use render_core::hybrid::observe::{Engine, EngineRange};

        let engine = if self.rows.rows() > rows_before {
            Engine::Cpu
        } else {
            Engine::Gpu
        };
        self.observe(&[EngineRange::new(engine, first, count)]);
    }

    /// A reporter for a synchronous run: its single pending frame stays local to it, and the
    /// caller moves it into `state` at the end (see `trace_range_inner`).
    pub(in crate::stream_emit) fn synchronous(
        state: &'a Arc<Mutex<SharedState>>,
        progress_tx: &'a mpsc::Sender<()>,
    ) -> Self {
        Self {
            local: Some(std::cell::RefCell::new(PendingDelta::new(0))),
            ..Self::new(state, progress_tx)
        }
    }

    /// Moves a synchronous reporter's pending frame into `state` (see [`Self::synchronous`]).
    pub(in crate::stream_emit) fn finish_synchronous(self) {
        let local = self.local.expect("a synchronous reporter").into_inner();
        crate::blocks::lock::lock(self.state).pending_delta = local;
    }

    /// How many non-finite pixels this job's sub-batches held.
    #[cfg(test)]
    pub(in crate::stream_emit) fn non_finite_pixels(&self) -> u64 {
        self.non_finite_pixels.load(Ordering::Relaxed)
    }

    /// Publishes the per-engine sample counts the hybrid sub-batches have reached (`engines`
    /// is the running total, so it replaces the last one).
    #[cfg(all(test, feature = "gpu"))]
    pub(super) fn record_engines(&self, engines: render_core::hybrid::EngineSamples<u64>) {
        crate::blocks::lock::lock(self.state).engines = engines;
    }

    /// The synchronous sum is the destination. A streamed pass traces into `pass`, a frame
    /// of the tracer's own because the emitter can drain the shared delta at any time, and
    /// hands that frame over once it is finished (see [`Self::fold_and_notify`]: when nothing
    /// is pending the delta takes the very buffer, with no copy).
    pub(in crate::stream_emit) fn single_pass(
        &self,
        (first, count): (u32, u32),
        produced: &mut u32,
        pass: &mut Vec<Vec3>,
        pixels: usize,
        trace: impl FnOnce(render_core::Frame<'_>) -> bool,
    ) -> bool {
        #[cfg(test)]
        let rows_before = render_core::row_progress::RowSink::rows(&*self.rows);
        let Some(local) = &self.local else {
            pass.clear();
            pass.resize(pixels, Vec3::ZERO);
            if !trace(render_core::Frame::Fresh(pass)) {
                return false;
            }
            self.fold_and_notify(first, count, pass, produced);
            #[cfg(test)]
            self.observe_pass((first, count), rows_before);
            return true;
        };
        let done = local.borrow_mut().extend(first, count, |sum, has_prefix| {
            if has_prefix {
                return trace(render_core::Frame::Prefix {
                    sum,
                    filter: &mut |pass| self.filter_pass(first, count, pass),
                });
            }
            sum.resize(pixels, Vec3::ZERO);
            if !trace(render_core::Frame::Fresh(sum)) {
                return false;
            }
            self.filter_pass(first, count, sum);
            true
        });
        if done {
            local.borrow_mut().add_lost(self.take_pass_lost());
            *produced += count;
            crate::blocks::lock::lock(self.state).samples_done = *produced;
            #[cfg(test)]
            self.observe_pass((first, count), rows_before);
        }
        done
    }

    /// Takes what the passes since the last fold lost.
    pub(super) fn take_pass_lost(&self) -> FrameSolveReport {
        std::mem::take(&mut *crate::blocks::lock::lock(&self.pass_lost))
    }

    fn filter_pass(&self, first_sample: u32, consumed: u32, contribution: &mut [Vec3]) {
        let zeroed = zero_non_finite(contribution);
        if zeroed > 0 {
            let before = self.non_finite_pixels.fetch_add(zeroed, Ordering::Relaxed);
            if before == 0 {
                tracing::warn!(
                    "pleochroma-worker: the tracer produced {zeroed} pixel(s) with a non-finite \
                     channel in samples {first_sample}..{}; they were set to black",
                    first_sample + consumed
                );
            }
        }
    }

    /// A hybrid dispatch must hold both partial results until both engines succeed.
    /// Its first complete frame (including a calibration) becomes the synchronous sum.
    pub(in crate::stream_emit) fn fold_owned(
        &self,
        first: u32,
        count: u32,
        frame: &mut Vec<Vec3>,
        produced: &mut u32,
    ) {
        if let Some(local) = &self.local
            && *produced == 0
        {
            self.filter_pass(first, count, frame);
            let mut local = local.borrow_mut();
            local.adopt(first, count, std::mem::take(frame));
            local.add_lost(self.take_pass_lost());
            drop(local);
            *produced = count;
            crate::blocks::lock::lock(self.state).samples_done = count;
        } else {
            self.fold_and_notify(first, count, frame, produced);
        }
    }

    /// Folds `contribution` (the `consumed` samples starting at `first_sample`) into
    /// `state.pending_delta`, advances `*produced` and wakes the emitter.
    ///
    /// On the streamed path a delta with nothing pending takes `contribution`'s buffer itself
    /// (the vector then holds the delta's stale buffer, which the next pass overwrites); only
    /// a delta that already holds samples sums the two.
    ///
    /// A pixel of `contribution` that is NaN or infinite is set to black first and counted; the
    /// job logs the first one it sees, once. `PendingDelta` relies on this and only asserts it.
    ///
    /// The running total is not kept here; the emitter builds it (see [`SharedState`]).
    pub(in crate::stream_emit) fn fold_and_notify(
        &self,
        first_sample: u32,
        consumed: u32,
        contribution: &mut Vec<Vec3>,
        produced: &mut u32,
    ) {
        self.filter_pass(first_sample, consumed, contribution);
        if let Some(local) = &self.local {
            let mut local = local.borrow_mut();
            local.add(first_sample, consumed, contribution);
            local.add_lost(self.take_pass_lost());
            drop(local);
            *produced += consumed;
            crate::blocks::lock::lock(self.state).samples_done = *produced;
            return;
        }
        let lost = self.take_pass_lost();
        let mut guard = crate::blocks::lock::lock(self.state);
        guard
            .pending_delta
            .add_owned(first_sample, consumed, contribution);
        guard.pending_delta.add_lost(lost);
        *produced += consumed;
        guard.samples_done = *produced;
        drop(guard);
        let _ = self.progress_tx.send(());
    }
}
