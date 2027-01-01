//! The CPU tracer threads of one request, started once and kept for every sub-batch.
//!
//! A request traces its range in sub-batches of about 100 ms. The tracer used to start its
//! threads again for each CPU pass; [`RowPool`] starts them when the request's loop starts
//! ([`super::prepared::with_cpu_kit`]) and hands them one pass after another. The threads are
//! scoped, so they borrow the request's [`super::RowTracer`] (scene, camera, environment, zone
//! kernels), and named `row-pool-N`.
//!
//! # A pass
//!
//! The dispatching thread (the caller of [`RowPool::run`]) takes the CPU permits, then queues one
//! claim job per permitted thread. Each thread claims rows of the pass with `claim_row`, traces a
//! row into a buffer of its own and sends it back; the dispatching thread adds the row into the
//! pass's buffer. Every pixel is therefore the same `buffer + sum of its samples` as in the
//! per-call threads, whatever thread traced the row. `cancel` is polled by the dispatching
//! thread, which raises the pass's own stop flag the threads read between rows.

use super::{RowTracer, SampleSpan, claim_row, rows::Rows};
use crate::blocks::thread_start::spawn_scoped_named;
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel},
    },
    thread::Scope,
    time::Duration,
};

/// How long the dispatching thread waits for a row before it looks at `cancel` again.
const POLL: Duration = Duration::from_millis(5);

/// One pass over a frame, shared by the threads that trace it.
struct Pass {
    span: SampleSpan,
    height: usize,
    next_row: AtomicUsize,
    /// Raised by the dispatching thread when the pass's `cancel` is up.
    stop: AtomicBool,
    /// Raised by a thread that saw `stop` before its row: the buffer is then incomplete.
    abandoned: AtomicBool,
}

/// What a thread sends the dispatching thread.
enum Msg {
    /// The traced samples of row `y` (a zero row plus this pass's sums), with what the row lost
    /// to failed field solves.
    Row(usize, Vec<Vec3>, FrameSolveReport),
    /// The thread has no more rows to claim in this pass.
    Finished,
}

/// One claim job: the pass and where to send its rows.
struct Job {
    pass: Arc<Pass>,
    done: SyncSender<Msg>,
}

/// The kept threads of one request. Dropping it ends them (the scope joins them).
pub struct RowPool {
    jobs: Option<Sender<Job>>,
    /// How many threads started, for the tests and the one-per-request guarantee.
    started: usize,
}

impl RowPool {
    /// Starts up to `workers` named threads in `scope`, all reading `tracer`. A thread the
    /// system refuses is skipped; with none started [`Self::run`] returns `None` and the caller
    /// traces with threads of its own.
    pub(super) fn start<'scope, 'env>(
        scope: &'scope Scope<'scope, 'env>,
        tracer: &'scope RowTracer<'env>,
        workers: usize,
    ) -> Self {
        let (jobs, queue) = channel::<Job>();
        let queue = Arc::new(Mutex::new(queue));
        let mut started = 0;
        // A test's injected solve failure holds on the threads that trace for it.
        #[cfg(test)]
        let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
        for index in 0..workers {
            let queue = Arc::clone(&queue);
            let spawned: io::Result<_> =
                spawn_scoped_named(scope, &format!("row-pool-{index}"), move || {
                    #[cfg(test)]
                    let _injected =
                        pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
                    work(tracer, &queue);
                });
            match spawned {
                Ok(_) => started += 1,
                Err(error) => {
                    tracing::warn!(%error, "pleochroma-worker: a CPU tracer thread did not start");
                    break;
                }
            }
        }
        Self {
            jobs: Some(jobs),
            started,
        }
    }

    /// How many threads this pool started.
    #[cfg(test)]
    pub(crate) const fn threads_started(&self) -> usize {
        self.started
    }

    /// Sends each completed row to the caller's transaction. No pool returns
    /// `None` before writing. On cancellation the transaction clears a fresh
    /// destination or restores the previous prefix when it drops.
    pub(super) fn run(
        &self,
        span: SampleSpan,
        threads: usize,
        rows: &mut Rows<'_, '_>,
        cancel: &AtomicBool,
    ) -> Option<bool> {
        let jobs = self.jobs.as_ref().filter(|_| self.started > 0)?;
        let claimers = threads.clamp(1, self.started);
        let pass = Arc::new(Pass {
            span,
            height: rows.height(),
            next_row: AtomicUsize::new(0),
            stop: AtomicBool::new(cancel.load(Ordering::Acquire)),
            abandoned: AtomicBool::new(false),
        });
        // Bound queued row storage. A collector panic drops the receiver, releasing
        // every blocked sender before the request's scope joins its workers.
        let (done, results) = sync_channel(claimers);
        for _ in 0..claimers {
            let job = Job {
                pass: Arc::clone(&pass),
                done: done.clone(),
            };
            if jobs.send(job).is_err() {
                // The threads are gone (nothing was queued for this job): no row was traced.
                return None;
            }
        }
        drop(done);
        collect(&results, claimers, rows, (&pass, cancel));
        // Cancellation can arrive while collecting rows already queued by the last
        // claimer. In that case no new claim sees the stop bit, but the pass must still
        // be discarded before it can extend the synchronous prefix.
        Some(!pass.abandoned.load(Ordering::Relaxed) && !cancel.load(Ordering::Acquire))
    }
}

impl Drop for RowPool {
    fn drop(&mut self) {
        // Closing the queue ends the threads' loops.
        self.jobs = None;
    }
}

/// Drain all claimers even after cancellation so the next pass can reuse the pool.
fn collect(
    results: &Receiver<Msg>,
    claimers: usize,
    rows: &mut Rows<'_, '_>,
    (pass, cancel): (&Pass, &AtomicBool),
) {
    let mut finished = 0;
    while finished < claimers {
        match results.recv_timeout(POLL) {
            Ok(Msg::Row(y, row, lost)) => {
                if !cancel.load(Ordering::Acquire) {
                    rows.lost.merge(lost);
                    rows.add(y, row);
                    rows.note_row();
                }
            }
            Ok(Msg::Finished) => finished += 1,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if cancel.load(Ordering::Acquire) {
            pass.stop.store(true, Ordering::Release);
        }
    }
    assert!(
        finished == claimers,
        "a CPU tracer thread of the row pool ended in the middle of a pass"
    );
}

/// A pool thread: takes claim jobs until the queue is closed.
fn work(tracer: &RowTracer<'_>, queue: &Mutex<Receiver<Job>>) {
    let width = tracer.width();
    loop {
        let job = crate::blocks::lock::lock(queue).recv();
        let Ok(Job { pass, done }) = job else {
            break;
        };
        while let Some(y) = claim_row(&pass.stop, &pass.next_row, pass.height, &pass.abandoned) {
            let mut row = vec![Vec3::ZERO; width];
            let lost = tracer.trace_row(&mut row, y, pass.span);
            if done.send(Msg::Row(y, row, lost)).is_err() {
                break;
            }
        }
        let _ = done.send(Msg::Finished);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            prepared::{self, with_cpu_kit},
            scene_camera, trace_into, trace_prepared_timed,
        },
        *,
    };
    use crate::{
        assets::TrayRef,
        render_core::row_progress::{self, RowSink},
        test_support::scene,
    };

    /// A request that traces several sub-batches builds the zone kernels once and
    /// starts its pool threads once, not once per sub-batch, and the pooled passes add exactly
    /// the sums the per-call threads add.
    #[test]
    fn a_request_starts_its_threads_and_builds_its_zones_once_for_all_its_sub_batches() {
        let scene = scene(16, 12);
        let never = AtomicBool::new(false);
        let camera = scene_camera(&scene).expect("the test scene's camera is valid");
        let hdr_map = crate::assets::resolved_hdr_map(&scene);
        let environment =
            crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
        let zones_before = prepared::zones_built_on_this_thread();
        let (started, pooled) = with_cpu_kit(&scene, TrayRef::default(), 3, None, |kit| {
            let mut sum = vec![Vec3::ZERO; 16 * 12];
            for batch in 0..4 {
                let traced = trace_prepared_timed(
                    kit,
                    SampleSpan::new(batch * 2, 2),
                    3,
                    &camera,
                    environment,
                    &mut sum,
                    &never,
                );
                assert!(traced.done);
            }
            (kit.threads_started(), sum)
        })
        .expect("the test scene's camera is valid");
        assert_eq!(
            prepared::zones_built_on_this_thread() - zones_before,
            1,
            "the zone kernels are built once per request"
        );
        assert_eq!(
            started,
            Some(super::super::effective_thread_count(3).max(1)),
            "the threads start once per request, not once per sub-batch"
        );
        let mut plain = vec![Vec3::ZERO; 16 * 12];
        for batch in 0..4 {
            assert!(trace_into(
                &scene,
                SampleSpan::new(batch * 2, 2),
                3,
                &camera,
                environment,
                &mut plain,
                &never,
            ));
        }
        assert_eq!(pooled, plain, "bit for bit the per-call threads' sums");
        assert!(
            include_str!("mod.rs")
                .contains(".and_then(|pool| pool.run(range, num_threads, rows, cancel))"),
            "a pass of a pooled kit goes to the kept threads"
        );
    }

    /// A collector panic must release blocked producers even when the queue is
    /// full. The same worker must process the next pass without stale rows.
    #[test]
    fn a_pool_can_trace_again_after_its_collector_unwinds() {
        use crate::render_core::Frame;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let scene = scene(4, 16);
        let never = AtomicBool::new(false);
        with_cpu_kit(&scene, TrayRef::default(), 1, None, |kit| {
            let pool = kit.pool().expect("a path-traced scene");
            let mut sum = vec![Vec3::ZERO; 64];
            let mut run = |sink: row_progress::RowCount<'_>| {
                Rows::run(&mut Frame::Fresh(&mut sum), 4, sink, |rows| {
                    pool.run(SampleSpan::new(0, 1), 1, rows, &never)
                        .expect("a worker")
                })
            };
            let failing = row_progress::OnRow::new(|| panic!("collector failure"));
            let failed = catch_unwind(AssertUnwindSafe(|| run(Some(&failing))));
            assert!(failed.is_err());
            assert!(run(None));
            let expected = crate::render_core::trace_samples(&scene, 0, 1, 1);
            assert_eq!(sum, expected);
        })
        .unwrap();
    }

    /// A pooled pass counts each committed row on the counter its kit carries, and a
    /// kit without one counts nothing; no thread-local sink is read.
    #[test]
    fn a_pooled_pass_counts_its_rows_on_the_counter_its_kit_carries() {
        let scene = scene(16, 12);
        let never = AtomicBool::new(false);
        let camera = scene_camera(&scene).expect("the test scene's camera is valid");
        let hdr_map = crate::assets::resolved_hdr_map(&scene);
        let environment =
            crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
        let counter = std::sync::atomic::AtomicU64::new(0);
        for carried in [Some(&counter as &dyn RowSink), None] {
            with_cpu_kit(&scene, TrayRef::default(), 2, carried, |kit| {
                let mut sum = vec![Vec3::ZERO; 16 * 12];
                let span = SampleSpan::new(0, 1);
                assert!(
                    trace_prepared_timed(kit, span, 2, &camera, environment, &mut sum, &never).done
                );
            })
            .expect("the test scene's camera is valid");
        }
        assert_eq!(counter.rows(), 12, "twelve rows of the one counted pass");
    }

    /// A pass whose `cancel` is up is abandoned and reports it, as the per-call threads do, and
    /// leaves the buffer all zero, whatever it held.
    #[test]
    fn a_pooled_pass_with_cancel_up_is_abandoned() {
        let scene = scene(16, 12);
        let cancelled = AtomicBool::new(true);
        let camera = scene_camera(&scene).expect("the test scene's camera is valid");
        let hdr_map = crate::assets::resolved_hdr_map(&scene);
        let environment =
            crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
        let (done, sum) = with_cpu_kit(&scene, TrayRef::default(), 2, None, |kit| {
            let mut sum = vec![Vec3::ONE; 16 * 12];
            let done = trace_prepared_timed(
                kit,
                SampleSpan::new(0, 2),
                2,
                &camera,
                environment,
                &mut sum,
                &cancelled,
            )
            .done;
            (done, sum)
        })
        .expect("the test scene's camera is valid");
        assert!(!done);
        assert!(
            sum.iter().all(|pixel| *pixel == Vec3::ZERO),
            "the cancelled pooled pass left rows in the buffer"
        );
    }
}
