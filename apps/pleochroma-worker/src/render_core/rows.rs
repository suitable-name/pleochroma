//! CPU rows are committed on the dispatching thread. A synchronous pass can be
//! abandoned even after its last row was sent. Keep the exact old bits of changed
//! rows in the workers' returned allocations until the whole pass succeeds.

use super::{
    Frame,
    row_progress::{self, RowCount},
};
use crate::blocks::thread_start::{ScopedThreadStarter, SystemThreads};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::sync_channel,
    },
    thread,
};

pub(super) struct Rows<'a, 'frame> {
    frame: &'a mut Frame<'frame>,
    width: usize,
    undo: Vec<(usize, Vec<Vec3>)>,
    committed: bool,
    /// The request's row counter; every committed row counts on it (see [`row_progress`]).
    sink: RowCount<'a>,
    /// What the rows of the kept-thread pass lost to failed field solves.
    pub(super) lost: FrameSolveReport,
}

impl Drop for Rows<'_, '_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        match self.frame {
            Frame::Fresh(buffer) => buffer.fill(Vec3::ZERO),
            Frame::Prefix { sum, .. } => {
                for (offset, old) in &self.undo {
                    sum[*offset..*offset + old.len()].copy_from_slice(old);
                }
            }
        }
    }
}

impl<'a, 'frame> Rows<'a, 'frame> {
    pub(super) fn run(
        frame: &'a mut Frame<'frame>,
        width: usize,
        sink: RowCount<'a>,
        work: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        #[cfg(test)]
        super::dispatch::record_target(frame.buffer());
        let mut rows = Self {
            frame,
            width,
            undo: Vec::new(),
            committed: false,
            sink,
            lost: FrameSolveReport::default(),
        };
        rows.committed = work(&mut rows);
        rows.committed
    }

    /// Counts one committed row on the request's counter.
    pub(super) fn note_row(&self) {
        row_progress::note_row(self.sink);
    }

    pub(super) fn height(&self) -> usize {
        self.frame.buffer().len() / self.width.max(1)
    }

    /// The caller gives each row exactly once. Filter before changing any pixel.
    /// No fallible operation or progress callback runs between the add and the
    /// journal entry. Unchanged rows require no entry, even if rounding hid a change.
    pub(super) fn add(&mut self, y: usize, mut row: Vec<Vec3>) {
        assert_eq!(row.len(), self.width);
        let start = y * self.width;
        let end = start + self.width;
        match self.frame {
            Frame::Fresh(buffer) => {
                for (pixel, value) in buffer[start..end].iter_mut().zip(row) {
                    *pixel += value;
                }
            }
            Frame::Prefix { sum, filter } => {
                filter(&mut row);
                let mut changed = false;
                for (pixel, value) in sum[start..end].iter_mut().zip(&mut row) {
                    let before = *pixel;
                    *pixel += *value;
                    *value = before;
                    changed |=
                        before.to_array().map(f32::to_bits) != pixel.to_array().map(f32::to_bits);
                }
                if changed {
                    self.undo.push((start, row));
                }
            }
        }
    }

    /// Fallback without a kept pool, and the Whitted CPU path. The receiver lives
    /// inside the scope so unwinding disconnects blocked senders before they join.
    pub(super) fn scoped(
        &mut self,
        count: usize,
        cancel: &AtomicBool,
        trace: impl Fn(usize, &mut [Vec3]) + Sync,
    ) -> bool {
        self.scoped_with(&SystemThreads, count, cancel, trace)
    }

    fn scoped_with(
        &mut self,
        starter: &impl ScopedThreadStarter,
        count: usize,
        cancel: &AtomicBool,
        trace: impl Fn(usize, &mut [Vec3]) + Sync,
    ) -> bool {
        let next = AtomicUsize::new(0);
        let width = self.width;
        let height = self.height();
        thread::scope(|scope| {
            let (send, results) = sync_channel(count);
            let mut has_workers = false;
            // A test's injected solve failure holds on the threads that trace for it.
            #[cfg(test)]
            let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
            for _ in 0..count {
                let (send, next, trace) = (send.clone(), &next, &trace);
                let worker = starter.start_scoped(scope, "trace-row", move || {
                    #[cfg(test)]
                    let _injected =
                        pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
                    while !cancel.load(Ordering::Acquire) {
                        let y = next.fetch_add(1, Ordering::Relaxed);
                        if y >= height {
                            break;
                        }
                        let mut row = vec![Vec3::ZERO; width];
                        trace(y, &mut row);
                        if cancel.load(Ordering::Acquire) || send.send((y, row)).is_err() {
                            break;
                        }
                    }
                });
                match worker {
                    Ok(()) => has_workers = true,
                    Err(error) => tracing::warn!(%error, "a CPU row worker could not start"),
                }
            }
            drop(send);
            if !has_workers {
                // All requests for a worker were refused. Keep the caller responsive
                // to cancellation and use the same journal and progress counter.
                for y in 0..height {
                    if cancel.load(Ordering::Acquire) {
                        return false;
                    }
                    let mut row = vec![Vec3::ZERO; width];
                    trace(y, &mut row);
                    if cancel.load(Ordering::Acquire) {
                        return false;
                    }
                    self.add(y, row);
                    self.note_row();
                }
                return !cancel.load(Ordering::Acquire);
            }
            let mut finished = 0;
            for (y, row) in results {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                self.add(y, row);
                self.note_row();
                finished += 1;
            }
            finished == height && !cancel.load(Ordering::Acquire)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_refusal_keeps_the_worker_and_total_refusal_traces_inline() {
        use crate::blocks::thread_start::RefusingThreads;

        let caller = thread::current().id();
        for refused in [1, 2] {
            let mut sum = [Vec3::ZERO; 8];
            let attempts = RefusingThreads::first(refused);
            let done = Rows::run(&mut Frame::Fresh(&mut sum), 2, None, |rows| {
                rows.scoped_with(&attempts, 2, &AtomicBool::new(false), |_, row| {
                    assert_eq!(thread::current().id() == caller, refused == 2);
                    row.fill(Vec3::ONE);
                })
            });
            assert!(done);
            assert_eq!(sum, [Vec3::ONE; 8]);
        }
    }

    /// A cancel raised while a row is traced stops the worker before it
    /// claims the next one. Fails when the row loop no longer reads `cancel`.
    #[test]
    fn a_cancel_during_a_row_claims_no_further_row() {
        let cancel = AtomicBool::new(false);
        let traced = AtomicUsize::new(0);
        let mut sum = [Vec3::ZERO; 8];
        let done = Rows::run(&mut Frame::Fresh(&mut sum), 2, None, |rows| {
            rows.scoped(1, &cancel, |_, _| {
                traced.fetch_add(1, Ordering::Relaxed);
                cancel.store(true, Ordering::Release);
            })
        });
        assert!(!done);
        assert_eq!(
            traced.load(Ordering::Relaxed),
            1,
            "the other three rows stay untraced"
        );
    }

    /// Every committed row counts on the counter the pass carries, with worker threads
    /// and on the inline fallback, and a pass without one counts nothing. A counter read from a
    /// thread-local would leave a pass silently unwatched when the caller handed no sink on
    /// this thread.
    #[test]
    fn every_committed_row_counts_on_the_counter_the_pass_carries() {
        use super::super::row_progress::RowSink;
        use crate::blocks::thread_start::RefusingThreads;
        use std::sync::atomic::AtomicU64;

        for refused in [0, 2] {
            let counter = AtomicU64::new(0);
            let mut sum = [Vec3::ZERO; 8];
            let attempts = RefusingThreads::first(refused);
            let done = Rows::run(&mut Frame::Fresh(&mut sum), 2, Some(&counter), |rows| {
                rows.scoped_with(&attempts, 2, &AtomicBool::new(false), |_, row| {
                    row.fill(Vec3::ONE);
                })
            });
            assert!(done);
            assert_eq!(
                counter.rows(),
                4,
                "four rows of width two, refused {refused}"
            );
        }
    }

    #[test]
    fn unwinding_restores_signed_zero_and_the_exact_prior_bits() {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let before = [Vec3::new(-0.0, 1.0, 3.0), Vec3::ONE];
        let mut sum = before;
        let mut reached = false;
        let failure = catch_unwind(AssertUnwindSafe(|| {
            let mut frame = Frame::Prefix {
                sum: &mut sum,
                filter: &mut |_| {},
            };
            Rows::run(&mut frame, 1, None, |rows| {
                // In row zero only the sign bit changes. In row one a low bit is lost.
                rows.add(0, vec![Vec3::ZERO]);
                rows.add(1, vec![Vec3::splat(1.0e20)]);
                reached = rows.undo.len() == 2;
                panic!("interrupted after an irreversible floating-point add");
            })
        }));
        assert!(reached && failure.is_err());
        let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
        assert_eq!(sum.map(bits), before.map(bits));
    }

    #[test]
    fn only_changed_rows_retain_the_workers_allocation() {
        let before = [Vec3::splat(1.0e20), Vec3::ONE, Vec3::splat(3.0), Vec3::ONE];
        let mut sum = before;
        let mut filtered = 0;
        let mut frame = Frame::Prefix {
            sum: &mut sum,
            filter: &mut |row| {
                for pixel in row.iter_mut().filter(|v| !v.is_finite()) {
                    *pixel = Vec3::ZERO;
                    filtered += 1;
                }
            },
        };
        let done = Rows::run(&mut frame, 2, None, |rows| {
            // The first addition rounds back to its original value. The second
            // contribution is filtered before it can poison the existing sum.
            rows.add(0, vec![Vec3::ONE, Vec3::splat(f32::NAN)]);
            assert_eq!(rows.undo.capacity(), 0);
            let worker_row = vec![Vec3::splat(2.0), Vec3::ZERO];
            let allocation = worker_row.as_ptr();
            rows.add(1, worker_row);
            assert_eq!(rows.undo.len(), 1);
            assert_eq!(rows.undo[0].1.as_ptr(), allocation);
            assert_eq!(rows.frame.buffer()[2], Vec3::splat(5.0));
            false
        });
        assert!(!done);
        assert_eq!(filtered, 1);
        assert_eq!(sum, before);
    }
}
