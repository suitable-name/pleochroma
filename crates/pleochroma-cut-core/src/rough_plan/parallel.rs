//! Scoped threads for the stages of the shaped and the block planner that split their work.
//!
//! A stage cut into jobs runs them on scoped threads and hands the results back in job
//! order, so the output never depends on the lane count or on thread timing. Progress
//! events from the lanes reach the caller's `on_progress` on the calling thread; when it
//! returns `false` a shared flag stops every lane at its next report. A single job runs on
//! the calling thread and spawns nothing, so a lane count of one is also the path for
//! targets without threads.

use std::{
    fmt, io,
    ops::Range,
    panic,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use crate::rough_plan::PlanProgress;

/// Stack size of a lane thread in bytes. Generous, since layout trees are built on it.
const LANE_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Where a lane reports progress; returns `false` once the plan is cancelled.
pub type Report<'a> = dyn FnMut(PlanProgress) -> bool + 'a;

/// Why [`run_lanes`] has no results.
#[derive(Debug)]
pub enum LaneError {
    /// `on_progress` cancelled, or a job gave up.
    Cancelled,
    /// The operating system could not start a lane thread. The lanes already running were stopped,
    /// and `on_progress` was told [`PlanProgress::LaneSpawnFailed`] once, so a caller that only
    /// keeps the `Option` of the plan still learns it was not a cancel.
    Spawn(io::Error),
}

impl fmt::Display for LaneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("the plan was cancelled"),
            Self::Spawn(error) => write!(f, "a planner thread could not be started: {error}"),
        }
    }
}

impl std::error::Error for LaneError {}

/// What every lane thread runs first, set once by the application (see [`set_lane_start`]).
static LANE_START: OnceLock<fn()> = OnceLock::new();

/// Registers `hook`, which every lane thread of [`run_lanes`] and [`run_lanes_dynamic`] calls
/// first.
///
/// An application lowers the planner threads' priority with it. Only the first call
/// counts; a later one changes nothing. The calling thread of an inline run is not a lane and
/// does not call it.
pub fn set_lane_start(hook: fn()) {
    let _ = LANE_START.set(hook);
}

/// Runs the registered lane hook, if any.
fn lane_start() {
    if let Some(hook) = LANE_START.get() {
        hook();
    }
}

#[cfg(test)]
thread_local! {
    /// The first lane index the tests make "fail to start" on this thread; `None` refuses none.
    static SPAWN_LIMIT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Makes the operating system refuse every lane from index `first` on, on this thread only
/// (`None` refuses none): the spawner seam of the tests.
#[cfg(test)]
pub fn refuse_lanes_from(first: Option<usize>) {
    SPAWN_LIMIT.set(first);
}

/// The error a refused lane gives, as the operating system would.
#[cfg(test)]
fn spawn_refused(lane: usize) -> Option<io::Error> {
    SPAWN_LIMIT
        .get()
        .filter(|limit| lane >= *limit)
        .map(|_| io::Error::other("the test refused this lane"))
}

/// The error a refused lane gives: the operating system's, never decided here outside the tests.
#[cfg(not(test))]
const fn spawn_refused(_lane: usize) -> Option<io::Error> {
    None
}

/// Sets the shared stop flag when the lane that holds it unwinds, so the other lanes end at
/// their next report instead of finishing every job they have left.
struct StopOnPanic<'a>(&'a AtomicBool);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

/// `len` items split into at most `lanes` consecutive ranges of near-equal size, none
/// empty.
#[must_use]
pub fn even_chunks(len: usize, lanes: usize) -> Vec<Range<usize>> {
    let lanes = lanes.clamp(1, len.max(1));
    let size = len.div_ceil(lanes);
    (0..lanes)
        .map(|lane| (lane * size)..((lane + 1) * size).min(len))
        .filter(|chunk| chunk.start < chunk.end)
        .collect()
}

/// Runs `work` once per job and returns the results in job order; [`LaneError::Cancelled`] when
/// a job gave up or `on_progress` cancelled.
///
/// With more than one job every job gets its own scoped thread, all started before any is
/// joined. A job reports through the callback it is given: the event travels to
/// `on_progress`, which runs on the calling thread, and the callback returns `false` once
/// `on_progress` has cancelled. A single job runs on the calling thread with `on_progress`
/// itself. A panic in a job stops the other lanes at their next report and is re-raised on
/// the calling thread. When the operating system cannot start a thread, the lanes already
/// running are stopped, `on_progress` gets [`PlanProgress::LaneSpawnFailed`] once, and the result
/// is [`LaneError::Spawn`], which is not a cancel.
pub fn run_lanes<J, T, F>(
    jobs: Vec<J>,
    work: F,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Result<Vec<T>, LaneError>
where
    J: Send,
    T: Send,
    F: Fn(J, &mut Report<'_>) -> Option<T> + Sync,
{
    if jobs.len() <= 1 {
        return jobs
            .into_iter()
            .map(|job| work(job, &mut *on_progress))
            .collect::<Option<Vec<T>>>()
            .ok_or(LaneError::Cancelled);
    }
    let stop = AtomicBool::new(false);
    let (sender, receiver) = mpsc::channel::<PlanProgress>();
    thread::scope(|scope| {
        let work = &work;
        let stop = &stop;
        let mut handles = Vec::new();
        let mut spawn_error: Option<io::Error> = None;
        for (lane, job) in jobs.into_iter().enumerate() {
            let sender = sender.clone();
            let spawned = spawn_refused(lane).map_or_else(
                || {
                    thread::Builder::new()
                        .name(format!("rough-plan-lane-{lane}"))
                        .stack_size(LANE_STACK_BYTES)
                        .spawn_scoped(scope, move || {
                            lane_start();
                            let _guard = StopOnPanic(stop);
                            let mut report = |event: PlanProgress| {
                                !stop.load(Ordering::Relaxed) && sender.send(event).is_ok()
                            };
                            work(job, &mut report)
                        })
                },
                Err,
            );
            match spawned {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    stop.store(true, Ordering::Relaxed);
                    spawn_error = Some(error);
                    break;
                }
            }
        }
        drop(sender);

        // The channel closes when the last lane ends, also by a panic.
        let mut cancelled = false;
        for event in receiver {
            if !cancelled && !on_progress(event) {
                cancelled = true;
                stop.store(true, Ordering::Relaxed);
            }
        }
        let results: Vec<Option<T>> = handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|payload| panic::resume_unwind(payload))
            })
            .collect();
        if cancelled {
            return Err(LaneError::Cancelled);
        }
        if let Some(error) = spawn_error {
            // The answer is ignored: the plan ends either way.
            let _ = on_progress(PlanProgress::LaneSpawnFailed);
            return Err(LaneError::Spawn(error));
        }
        results
            .into_iter()
            .collect::<Option<Vec<T>>>()
            .ok_or(LaneError::Cancelled)
    })
}

/// Refinement needs permission before starting a layout. Other events report progress
/// asynchronously so frequent updates inside a job do not stall its lane.
struct LaneEvent {
    progress: PlanProgress,
    decision: Option<mpsc::Sender<bool>>,
}

fn report_dynamic(sender: &mpsc::Sender<LaneEvent>, progress: PlanProgress) -> bool {
    if matches!(progress, PlanProgress::Refine) {
        let (decision, reply) = mpsc::channel();
        sender
            .send(LaneEvent {
                progress,
                decision: Some(decision),
            })
            .is_ok()
            && reply.recv().unwrap_or(false)
    } else {
        sender
            .send(LaneEvent {
                progress,
                decision: None,
            })
            .is_ok()
    }
}

/// [`run_lanes`] on at most `lanes` threads that pull their jobs from a shared counter.
///
/// Same contract as [`run_lanes`]: results in job order whatever the timing, events forwarded
/// to `on_progress` on the calling thread, a shared flag that stops every lane once it has
/// cancelled, a panic re-raised on the calling thread. Instead of one thread per job,
/// `min(lanes, jobs)` threads each take the next unstarted job index from an atomic counter,
/// so the jobs start in ascending order (put the heavy ones first) and a lane that finishes
/// early takes more. A job that gives up (`None`) stops the other lanes too and the result is
/// `None`. A lane the operating system cannot start only means fewer lanes; when not one starts,
/// `on_progress` gets [`PlanProgress::LaneSpawnFailed`] once and the result is `None`.
/// `lanes <= 1` or a single job runs inline like [`run_lanes`].
pub fn run_lanes_dynamic<J, T, F>(
    jobs: Vec<J>,
    lanes: usize,
    work: F,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<T>>
where
    J: Send,
    T: Send,
    F: Fn(J, &mut Report<'_>) -> Option<T> + Sync,
{
    if lanes <= 1 || jobs.len() <= 1 {
        return jobs
            .into_iter()
            .map(|job| work(job, &mut *on_progress))
            .collect();
    }
    let count = jobs.len();
    let threads = lanes.min(count);
    let slots: Vec<Mutex<Option<J>>> = jobs.into_iter().map(|job| Mutex::new(Some(job))).collect();
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (sender, receiver) = mpsc::channel::<LaneEvent>();
    thread::scope(|scope| {
        let work = &work;
        let stop = &stop;
        let next = &next;
        let slots = &slots;
        let mut handles = Vec::new();
        for lane in 0..threads {
            let sender = sender.clone();
            let lane_body = move || {
                lane_start();
                let _guard = StopOnPanic(stop);
                let mut report = |event: PlanProgress| {
                    !stop.load(Ordering::Relaxed) && report_dynamic(&sender, event)
                };
                let mut done: Vec<(usize, T)> = Vec::new();
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= count {
                        break;
                    }
                    let job = slots[index]
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .take()
                        .expect("every job index is handed out once");
                    if let Some(result) = work(job, &mut report) {
                        done.push((index, result));
                    } else {
                        stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                done
            };
            let spawned = spawn_refused(lane).map_or_else(
                || {
                    thread::Builder::new()
                        .name(format!("rough-plan-lane-{lane}"))
                        .stack_size(LANE_STACK_BYTES)
                        .spawn_scoped(scope, lane_body)
                },
                Err,
            );
            // A lane that could not start only means fewer lanes: the others take its jobs.
            if let Ok(handle) = spawned {
                handles.push(handle);
            }
        }
        drop(sender);
        if handles.is_empty() {
            // Not one lane started: the plan cannot run, which is not a cancel.
            let _ = on_progress(PlanProgress::LaneSpawnFailed);
            return None;
        }

        // The channel closes when the last lane ends, also by a panic.
        let mut cancelled = false;
        for event in receiver {
            if !cancelled && !on_progress(event.progress) {
                cancelled = true;
                stop.store(true, Ordering::Relaxed);
            }
            if let Some(decision) = event.decision {
                let _ = decision.send(!cancelled && !stop.load(Ordering::Relaxed));
            }
        }
        let mut results: Vec<(usize, T)> = Vec::with_capacity(count);
        for handle in handles {
            match handle.join() {
                Ok(done) => results.extend(done),
                Err(payload) => panic::resume_unwind(payload),
            }
        }
        if cancelled || results.len() != count {
            return None;
        }
        results.sort_unstable_by_key(|&(index, _)| index);
        Some(results.into_iter().map(|(_, result)| result).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_chunks_tile_the_items_without_gaps_or_empty_parts() {
        for len in [0, 1, 2, 5, 7, 12, 100] {
            for lanes in [1, 2, 3, 8, 200] {
                let chunks = even_chunks(len, lanes);
                assert!(chunks.len() <= lanes.max(1));
                let mut cursor = 0;
                for chunk in &chunks {
                    assert_eq!(chunk.start, cursor, "len {len}, lanes {lanes}");
                    assert!(chunk.end > chunk.start);
                    cursor = chunk.end;
                }
                assert_eq!(cursor, len, "len {len}, lanes {lanes}");
            }
        }
    }

    #[test]
    fn run_lanes_returns_the_results_in_job_order_whatever_the_thread_timing() {
        let jobs: Vec<u64> = (0..8).collect();
        let results = run_lanes(
            jobs,
            |job, _report| {
                // The early jobs take longest, so they finish last.
                thread::sleep(std::time::Duration::from_millis((8 - job) * 3));
                Some(job * job)
            },
            &mut |_| true,
        );
        assert_eq!(results.ok(), Some(vec![0, 1, 4, 9, 16, 25, 36, 49]));
    }

    #[test]
    fn run_lanes_forwards_every_event_to_the_calling_thread() {
        let caller = thread::current().id();
        let mut seen = 0;
        let results = run_lanes(
            vec![0_usize, 1, 2],
            |job, report| {
                for _ in 0..5 {
                    if !report(PlanProgress::Pareto) {
                        return None;
                    }
                }
                Some(job)
            },
            &mut |_| {
                assert_eq!(thread::current().id(), caller);
                seen += 1;
                true
            },
        );
        assert_eq!(results.ok(), Some(vec![0, 1, 2]));
        assert_eq!(seen, 15);
    }

    #[test]
    fn a_cancel_from_the_callback_stops_every_lane_and_gives_none() {
        let results = run_lanes(
            vec![0_usize, 1, 2],
            |_job, report| {
                // Runs until the callback's cancel reaches this lane.
                while report(PlanProgress::Pareto) {}
                None::<usize>
            },
            &mut |_| false,
        );
        assert!(matches!(results, Err(LaneError::Cancelled)));
    }

    #[test]
    fn a_single_job_runs_inline_with_the_callback_itself() {
        let caller = thread::current().id();
        let results = run_lanes(
            vec![7_usize],
            |job, report| {
                assert_eq!(thread::current().id(), caller);
                assert!(
                    !report(PlanProgress::Pareto),
                    "the callback's false is passed on"
                );
                Some(job)
            },
            &mut |_| false,
        );
        assert_eq!(results.ok(), Some(vec![7]));
    }

    #[test]
    fn run_lanes_dynamic_returns_the_results_in_job_order_for_any_lane_count() {
        for lanes in [1, 3, 8, 20] {
            let jobs: Vec<u64> = (0..12).collect();
            let results = run_lanes_dynamic(
                jobs,
                lanes,
                |job, _report| {
                    // The early jobs take longest, so they finish last.
                    thread::sleep(std::time::Duration::from_millis((12 - job) * 2));
                    Some(job * job)
                },
                &mut |_| true,
            );
            let want: Vec<u64> = (0..12).map(|job| job * job).collect();
            assert_eq!(results, Some(want), "lanes {lanes}");
        }
    }

    #[test]
    fn run_lanes_dynamic_hands_the_jobs_out_in_ascending_order_to_at_most_lanes_threads() {
        let started = Mutex::new(Vec::new());
        let threads = Mutex::new(Vec::new());
        let results = run_lanes_dynamic(
            (0..30_usize).collect(),
            3,
            |job, _report| {
                started.lock().unwrap().push(job);
                threads.lock().unwrap().push(thread::current().id());
                thread::sleep(std::time::Duration::from_millis(1));
                Some(job)
            },
            &mut |_| true,
        );
        assert_eq!(results, Some((0..30).collect::<Vec<_>>()));
        let threads = threads.into_inner().unwrap();
        let distinct = threads
            .iter()
            .enumerate()
            .filter(|(i, id)| !threads[..*i].contains(id))
            .count();
        assert!(distinct <= 3);
        assert!(!threads.contains(&thread::current().id()));
        assert_eq!(started.into_inner().unwrap().len(), 30);
    }

    #[test]
    fn run_lanes_dynamic_forwards_every_event_to_the_calling_thread() {
        let caller = thread::current().id();
        for lanes in [2, 8] {
            let mut seen = 0;
            let results = run_lanes_dynamic(
                (0..6_usize).collect(),
                lanes,
                |job, report| {
                    for _ in 0..5 {
                        if !report(PlanProgress::Pareto) {
                            return None;
                        }
                    }
                    Some(job)
                },
                &mut |_| {
                    assert_eq!(thread::current().id(), caller);
                    seen += 1;
                    true
                },
            );
            assert_eq!(results, Some((0..6).collect::<Vec<_>>()), "lanes {lanes}");
            assert_eq!(seen, 30, "lanes {lanes}");
        }
    }

    #[test]
    fn a_cancel_stops_every_dynamic_lane_and_gives_none() {
        for lanes in [2, 5] {
            let results = run_lanes_dynamic(
                (0..9_usize).collect(),
                lanes,
                |_job, report| {
                    // Runs until the callback's cancel reaches this lane.
                    while report(PlanProgress::Pareto) {}
                    None::<usize>
                },
                &mut |_| false,
            );
            assert_eq!(results, None, "lanes {lanes}");
        }
    }

    #[test]
    fn a_single_dynamic_job_or_lane_runs_inline() {
        let caller = thread::current().id();
        for (jobs, lanes) in [(vec![7_usize], 4), (vec![1, 2, 3], 1)] {
            let want = jobs.clone();
            let results = run_lanes_dynamic(
                jobs,
                lanes,
                |job, _report| {
                    assert_eq!(thread::current().id(), caller);
                    Some(job)
                },
                &mut |_| true,
            );
            assert_eq!(results, Some(want));
        }
    }

    #[test]
    #[should_panic(expected = "job failed")]
    fn a_panic_in_a_dynamic_job_reaches_the_caller() {
        let _ = run_lanes_dynamic(
            vec![0_usize, 1, 2, 3],
            3,
            |job, _report| {
                assert!(job != 1, "job failed");
                Some(job)
            },
            &mut |_| true,
        );
    }

    /// A panic in one lane stops the others at their next report.
    #[test]
    #[should_panic(expected = "job failed")]
    fn a_panic_in_one_lane_stops_the_others() {
        // The other lanes run until their report says stop; without the panic stopping
        // them this test never ends.
        let _ = run_lanes(
            vec![0_usize, 1, 2],
            |job, report| {
                assert!(job != 0, "job failed");
                while report(PlanProgress::Pareto) {}
                None::<usize>
            },
            &mut |_| true,
        );
    }

    /// A panic in one dynamic lane stops the others, as in `run_lanes`.
    #[test]
    #[should_panic(expected = "job failed")]
    fn a_panic_in_one_dynamic_lane_stops_the_others() {
        // The other lanes run until their report says stop; without the panic stopping
        // them this test never ends.
        let _ = run_lanes_dynamic(
            vec![0_usize, 1, 2],
            3,
            |job, report| {
                assert!(job != 0, "job failed");
                while report(PlanProgress::Pareto) {}
                None::<usize>
            },
            &mut |_| true,
        );
    }

    /// A lane the operating system cannot start stops the lanes already running and
    /// the result is a spawn error, not the cancel a `None` stood for; the library does not
    /// panic, and `on_progress` hears of the failure once.
    #[test]
    fn a_failed_spawn_stops_the_running_lanes_and_is_not_a_cancel() {
        refuse_lanes_from(Some(1));
        let mut told = 0;
        let results = run_lanes(
            vec![0_usize, 1, 2],
            |_job, report| {
                // Runs until the failed spawn's stop reaches this lane.
                while report(PlanProgress::Pareto) {}
                None::<usize>
            },
            &mut |event| {
                told += usize::from(event == PlanProgress::LaneSpawnFailed);
                true
            },
        );
        refuse_lanes_from(None);
        assert!(
            matches!(results, Err(LaneError::Spawn(_))),
            "a refused thread is a spawn error, got {results:?}"
        );
        assert_eq!(told, 1, "the callback is told once");
    }

    /// When some dynamic lanes cannot start, the others take every job; when none
    /// starts the result is `None` and `on_progress` is told it was a spawn failure.
    #[test]
    fn a_failed_dynamic_spawn_means_fewer_lanes_or_none() {
        let jobs = || (0..6_usize).collect::<Vec<_>>();
        let mut told = 0;
        refuse_lanes_from(Some(1));
        let fewer = run_lanes_dynamic(jobs(), 3, |job, _report| Some(job), &mut |event| {
            told += usize::from(event == PlanProgress::LaneSpawnFailed);
            true
        });
        assert_eq!(told, 0, "fewer lanes is not a failure");
        refuse_lanes_from(Some(0));
        let none = run_lanes_dynamic(jobs(), 3, |job, _report| Some(job), &mut |event| {
            told += usize::from(event == PlanProgress::LaneSpawnFailed);
            true
        });
        refuse_lanes_from(None);
        assert_eq!(fewer, Some(jobs()));
        assert_eq!(none, None);
        assert_eq!(told, 1, "no lane at all is told once");
    }

    /// The hook an application registers with `set_lane_start` runs first on every lane
    /// thread of both runners.
    #[test]
    fn the_lane_start_hook_runs_on_every_lane_thread() {
        static STARTED: AtomicUsize = AtomicUsize::new(0);
        fn count() {
            STARTED.fetch_add(1, Ordering::Relaxed);
        }
        set_lane_start(count);
        assert!(LANE_START.get().is_some(), "the hook is registered");
        let before = STARTED.load(Ordering::Relaxed);
        let fixed = run_lanes(vec![0_usize, 1, 2], |job, _report| Some(job), &mut |_| true);
        let dynamic = run_lanes_dynamic(
            (0..6_usize).collect(),
            3,
            |job, _report| Some(job),
            &mut |_| true,
        );
        assert_eq!(fixed.ok(), Some(vec![0, 1, 2]));
        assert_eq!(dynamic, Some((0..6).collect::<Vec<_>>()));
        // Other tests of this process may run lanes meanwhile: at least the six of these.
        assert!(STARTED.load(Ordering::Relaxed) - before >= 6);
    }

    #[test]
    #[should_panic(expected = "job failed")]
    fn a_panic_in_a_job_reaches_the_caller() {
        let _ = run_lanes(
            vec![0_usize, 1, 2],
            |job, _report| {
                assert!(job != 1, "job failed");
                Some(job)
            },
            &mut |_| true,
        );
    }
}
