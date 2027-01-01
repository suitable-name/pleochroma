use std::{
    env,
    ffi::OsStr,
    io::Read,
    panic::panic_any,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::*;
use crate::{
    color::metrics::profile::evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded,
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
};

const WORKERS: usize = 2;
const CHUNK: usize = 4;
const TOTAL: usize = 23;

#[derive(Default)]
pub(super) struct Observation {
    pub(super) parked: usize,
    pub(super) waiting_for_claims: bool,
    pub(super) exited: usize,
    pub(super) joined: usize,
    pub(super) worker_allocations: usize,
}

impl GateShared {
    pub(super) fn wait_for_parked(&self, count: usize) {
        drop(
            self.test_wake
                .wait_while(self.lock(), |state| {
                    state.observation.parked < count || state.next < state.approved
                })
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    fn wait_for_claims(&self) -> MutexGuard<'_, GateState> {
        self.test_wake
            .wait_while(self.lock(), |state| !state.observation.waiting_for_claims)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_for_stop(&self) {
        drop(
            self.wake
                .wait_while(self.lock(), |state| !state.stop)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

fn kill_and_reap(child: &mut Child, case: &str, reason: &str) -> ! {
    let killed = child.kill();
    let reaped = child.wait();
    panic!("{case}: {reason}; kill result: {killed:?}; wait result: {reaped:?}");
}

fn drain_output(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut contents = Vec::new();
        pipe.by_ref()
            .take(64 * 1024)
            .read_to_end(&mut contents)
            .expect("read child test output");
        std::io::copy(&mut pipe, &mut std::io::sink()).expect("drain remaining child test output");
        contents
    })
}

/// How long a supervised child may run. The limit only ends a deadlock: the slowest case
/// computes its figures for several times longer on a loaded machine than on an idle one.
const CHILD_DEADLINE_SECS: u64 = 300;

/// The test harness process is the watchdog. A test exercising the real scope can deadlock
/// even after a timeout in any of its threads, so its deadline must come from outside.
fn supervised(case: &str, run: impl FnOnce()) {
    const CHILD_CASE: &str = "PLEOCHROMA_GATED_POSE_CHILD";
    const COMPLETED: &str = "gated pose child completed assertions";

    if env::var_os(CHILD_CASE).as_deref() == Some(OsStr::new(case)) {
        run();
        println!("{COMPLETED}");
        return;
    }

    let (_, module) = module_path!()
        .split_once("::")
        .expect("unit test module path");
    let full_name = format!("{module}::{case}");
    let mut child = Command::new(env::current_exe().expect("unit test executable"))
        .args(["--exact", &full_name, "--nocapture", "--test-threads=1"])
        .env(CHILD_CASE, case)
        .env("RUST_BACKTRACE", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the gated pose test subprocess");

    let stdout = drain_output(child.stdout.take().expect("piped child stdout"));
    let stderr = drain_output(child.stderr.take().expect("piped child stderr"));
    let deadline = Instant::now() + Duration::from_secs(CHILD_DEADLINE_SECS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(None) => kill_and_reap(
                &mut child,
                case,
                &format!("child exceeded its {CHILD_DEADLINE_SECS}-second deadline"),
            ),
            Err(error) => kill_and_reap(&mut child, case, &error.to_string()),
        }
    };

    let stdout = stdout.join().expect("collect child stdout");
    let stderr = stderr.join().expect("collect child stderr");
    let stdout = String::from_utf8_lossy(&stdout);
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(
        status.success() && stdout.lines().any(|line| line.ends_with(COMPLETED)),
        "{full_name} exited with {status}\nstdout:\n{stdout}\nstderr:\n{stderr}",
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InjectedPanic {
    Approval(usize),
    Evaluation,
}

fn assert_panic(payload: PanicPayload, expected: InjectedPanic) {
    assert_eq!(
        *payload
            .downcast::<InjectedPanic>()
            .expect("the original typed panic payload"),
        expected,
    );
}

fn assert_all_joined(shared: &GateShared, workers: usize) {
    let state = shared.lock();
    assert_eq!(shared.started.load(Ordering::Relaxed), workers);
    assert_eq!(state.observation.exited, workers, "worker exits");
    assert_eq!(state.observation.joined, workers, "explicit worker joins");
    assert_eq!(state.observation.parked, 0);
    assert_eq!(state.active, 0);
}

#[test]
fn public_stepped_profile_propagates_first_step_panic() {
    supervised("public_stepped_profile_propagates_first_step_panic", || {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&[]));
        let material = GemMaterial::diamond();
        let mut asked = 0;
        let panic = catch_unwind(AssertUnwindSafe(|| {
            evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
                stone,
                &material,
                0.0,
                Some(WORKERS),
                &mut || {
                    asked += 1;
                    panic_any(InjectedPanic::Approval(0));
                },
            )
        }))
        .expect_err("the public stepped profile must propagate the callback panic");
        assert_panic(panic, InjectedPanic::Approval(0));
        assert_eq!(asked, 1);
    });
}

#[test]
fn parked_pose_workers_are_joined_after_approval_panics() {
    supervised(
        "parked_pose_workers_are_joined_after_approval_panics",
        || {
            for refuse_at in [0, CHUNK, 3 * CHUNK] {
                let shared = GateShared::default();
                let completed = Mutex::new(Vec::new());
                let mut asked = 0;
                let panic = catch_unwind(AssertUnwindSafe(|| {
                    execute_gated(
                        &shared,
                        TOTAL,
                        WORKERS,
                        CHUNK,
                        &mut |_| {
                            if asked == refuse_at {
                                shared.wait_for_parked(WORKERS);
                                panic_any(InjectedPanic::Approval(asked));
                            }
                            asked += 1;
                            true
                        },
                        &|job| {
                            completed.lock().expect("completion log lock").push(job);
                            [0.0; 3]
                        },
                    )
                }))
                .expect_err("the approval panic must be propagated");
                assert_panic(panic, InjectedPanic::Approval(refuse_at));
                assert_eq!(asked, refuse_at);
                let mut completed = completed.into_inner().expect("completion log");
                completed.sort_unstable();
                assert!(completed.into_iter().eq(0..refuse_at));
                assert!(shared.lock().stop);
                assert_all_joined(&shared, WORKERS);
            }
        },
    );
}

#[test]
fn pose_workers_stop_at_every_chunk_boundary() {
    supervised("pose_workers_stop_at_every_chunk_boundary", || {
        for refuse_at in (0..TOTAL).step_by(CHUNK) {
            let shared = GateShared::default();
            let mut asked = 0;
            let per_thread = execute_gated(
                &shared,
                TOTAL,
                WORKERS,
                CHUNK,
                &mut |_| {
                    asked += 1;
                    if asked <= refuse_at {
                        return true;
                    }
                    shared.wait_for_parked(WORKERS);
                    false
                },
                &|_| [0.0; 3],
            )
            .expect("the workers start");
            assert_eq!(asked, refuse_at + 1);
            let mut completed: Vec<_> = per_thread
                .into_iter()
                .flatten()
                .map(|(job, _)| job)
                .collect();
            completed.sort_unstable();
            assert!(completed.into_iter().eq(0..refuse_at));
            assert!(shared.lock().stop);
            assert_all_joined(&shared, WORKERS);
        }
    });
}

/// A sweep interrupted just before and just after each change of axis and at the last
/// job runs exactly the jobs before the refusal, asks the gate with the axis of each, and
/// publishes no profile; the next sweep is complete. Fails when the gate is asked with
/// `job / 181`, or a stopped sweep hands out axes.
#[test]
fn a_sweep_stops_at_every_axis_boundary() {
    supervised("a_sweep_stops_at_every_axis_boundary", || {
        let axis_of = |job: usize| match job {
            0..=180 => 0,
            181..=360 => 1,
            361..=540 => 2,
            _ => 3,
        };
        for refuse_at in [0, 1, 180, 181, 182, 360, 361, 362, 540, 541, 542, 720] {
            let shared = GateShared::default();
            let mut asked = Vec::new();
            let per_thread = execute_gated(
                &shared,
                721,
                WORKERS,
                1,
                &mut |axis| {
                    asked.push(axis);
                    if asked.len() <= refuse_at {
                        return true;
                    }
                    shared.wait_for_parked(WORKERS);
                    false
                },
                &|job| job,
            )
            .expect("the workers start");
            let mut ran: Vec<usize> = per_thread
                .into_iter()
                .flatten()
                .map(|(job, _)| job)
                .collect();
            ran.sort_unstable();
            assert!(ran.into_iter().eq(0..refuse_at), "refused at {refuse_at}");
            assert!(shared.lock().stop);
            assert!(
                asked.into_iter().eq((0..=refuse_at).map(axis_of)),
                "refused at {refuse_at}"
            );

            for threads in [1, WORKERS] {
                let mut axes = Vec::new();
                let swept =
                    evaluate_axes(None, &[0.0, 45.0, 90.0, 135.0], threads, 1, &mut |axis| {
                        axes.push(axis);
                        axes.len() <= refuse_at
                    })
                    .expect("the workers start");
                assert!(swept.is_none(), "refused at {refuse_at}");
                assert!(
                    axes.into_iter().eq((0..=refuse_at).map(axis_of)),
                    "refused at {refuse_at}, {threads} threads"
                );
                let next =
                    evaluate_axes(None, &[0.0, 45.0, 90.0, 135.0], threads, 1, &mut |_| true)
                        .expect("the workers start")
                        .expect("an approving gate completes");
                assert_eq!(next.len(), 4);
            }
        }
    });
}

#[test]
fn pose_cancellation_finishes_only_in_flight_claims() {
    supervised("pose_cancellation_finishes_only_in_flight_claims", || {
        let shared = GateShared::default();
        let in_flight = std::sync::Barrier::new(WORKERS + 1);
        let mut asked = 0;
        let per_thread = execute_gated(
            &shared,
            TOTAL,
            WORKERS,
            CHUNK,
            &mut |_| {
                asked += 1;
                if asked <= CHUNK {
                    return true;
                }
                in_flight.wait();
                false
            },
            &|job| {
                if job < WORKERS {
                    in_flight.wait();
                    shared.wait_for_stop();
                }
                [0.0; 3]
            },
        )
        .expect("the workers start");
        assert_eq!(asked, CHUNK + 1);
        let mut completed: Vec<_> = per_thread
            .into_iter()
            .flatten()
            .map(|(job, _)| job)
            .collect();
        completed.sort_unstable();
        assert_eq!(completed, [0, 1]);
        assert_all_joined(&shared, WORKERS);
    });
}

#[test]
fn pose_worker_panic_wakes_coordinator_waiting_for_claims() {
    supervised(
        "pose_worker_panic_wakes_coordinator_waiting_for_claims",
        || {
            let shared = GateShared::default();
            let entered = std::sync::Barrier::new(WORKERS);
            let completed = Mutex::new(Vec::new());
            let mut asked = 0;
            let panic = catch_unwind(AssertUnwindSafe(|| {
                execute_gated(
                    &shared,
                    TOTAL,
                    WORKERS,
                    CHUNK,
                    &mut |_| {
                        asked += 1;
                        true
                    },
                    &|job| {
                        entered.wait();
                        if job == 0 {
                            // Hold the real predicate lock at the panic to exercise poison recovery.
                            let _state = shared.wait_for_claims();
                            panic_any(InjectedPanic::Evaluation);
                        }
                        shared.wait_for_stop();
                        completed.lock().expect("completion log lock").push(job);
                        [0.0; 3]
                    },
                )
            }))
            .expect_err("the evaluator panic must be propagated");
            assert_panic(panic, InjectedPanic::Evaluation);
            assert_eq!(asked, 2 * CHUNK);
            assert_eq!(completed.into_inner().expect("completion log"), [1]);
            assert_all_joined(&shared, WORKERS);
        },
    );
}

#[test]
fn pose_worker_panic_survives_a_later_approval_panic() {
    supervised("pose_worker_panic_survives_a_later_approval_panic", || {
        let shared = GateShared::default();
        let second_chunk = std::sync::Barrier::new(2);
        let mut asked = 0;
        let panic = catch_unwind(AssertUnwindSafe(|| {
            execute_gated(
                &shared,
                TOTAL,
                WORKERS,
                CHUNK,
                &mut |_| {
                    if asked == CHUNK {
                        second_chunk.wait();
                        shared.wait_for_stop();
                        panic_any(InjectedPanic::Approval(asked));
                    }
                    asked += 1;
                    true
                },
                &|job| {
                    if job == 0 {
                        second_chunk.wait();
                        panic_any(InjectedPanic::Evaluation);
                    }
                    [0.0; 3]
                },
            )
        }))
        .expect_err("the first panic must be propagated");
        assert_panic(panic, InjectedPanic::Evaluation);
        assert_all_joined(&shared, WORKERS);
    });
}

/// A worker that cannot be spawned is a typed error, never a silent fallback. Whether the
/// first or the second worker fails, no pose is approved or evaluated, the started worker is
/// stopped and joined, and the error reaches the caller.
#[test]
fn a_failed_pose_worker_spawn_is_a_typed_error_with_no_pose_run() {
    supervised(
        "a_failed_pose_worker_spawn_is_a_typed_error_with_no_pose_run",
        || {
            for fail_at in [0, 1] {
                let shared = GateShared {
                    fail_spawn_at: Some(fail_at),
                    ..GateShared::default()
                };
                let mut asked = 0;
                let evaluated = AtomicUsize::new(0);
                let result = execute_gated(
                    &shared,
                    TOTAL,
                    WORKERS,
                    CHUNK,
                    &mut |_| {
                        asked += 1;
                        true
                    },
                    &|job| {
                        evaluated.fetch_add(1, Ordering::Relaxed);
                        job * 3
                    },
                );
                let error = result.expect_err("the spawn failure is reported");
                assert!(
                    error
                        .to_string()
                        .contains("injected partial pose worker startup failure"),
                    "{error}"
                );
                assert_eq!(
                    asked, 0,
                    "no pose is approved (spawn failure at worker {fail_at})"
                );
                assert_eq!(evaluated.load(Ordering::Relaxed), 0, "no pose is evaluated");
                assert!(shared.lock().stop);
                assert!(shared.lock().failure.is_none());
                let state = shared.lock();
                assert_eq!(
                    state.observation.joined, fail_at,
                    "the started worker is joined"
                );
                assert_eq!(state.active, 0);
            }
        },
    );
}

/// What `total` poses may cost the workers together: each holds its results in one vector
/// that starts once and at most doubles up to `total` entries.
const fn worker_budget(total: usize) -> usize {
    WORKERS * (1 + total.next_power_of_two().ilog2() as usize)
}

/// The workers' allocations of one approved sweep of `total` poses through `evaluate`.
fn worker_allocations(total: usize, evaluate: &(impl Fn(usize) -> usize + Sync)) -> usize {
    let shared = GateShared::default();
    let per_thread = execute_gated(&shared, total, WORKERS, CHUNK, &mut |_| true, evaluate)
        .expect("the workers start");
    assert_eq!(
        per_thread.iter().map(Vec::len).sum::<usize>(),
        total,
        "every pose was evaluated"
    );
    let state = shared.lock();
    assert_eq!(state.observation.exited, WORKERS);
    state.observation.worker_allocations
}

/// A gated sweep allocates by worker and by output, not by pose. Fails if the
/// sweep gains a temporary per pose, on a worker or on the calling thread.
#[test]
fn a_gated_sweep_allocates_by_worker_and_output_not_by_pose() {
    use crate::optics::chromophore::solver::cost_tests::AllocationScope;

    // One sweep of `total` poses without geometry: the evaluation itself allocates nothing.
    let calling_thread = |total: usize| {
        let poses = vec![(0.0, 0.0); total];
        let scope = AllocationScope::enter();
        let (readings, (started, claimed)) =
            gated_sweep(None, &poses, WORKERS, CHUNK, &mut |_| true).expect("the workers start");
        let allocations = scope.finish();
        assert_eq!(readings.expect("approved").len(), total);
        assert_eq!(started, WORKERS);
        assert_eq!(claimed.iter().sum::<usize>(), total);
        allocations
    };
    // The first spawn of a process may set up state once.
    calling_thread(CHUNK);
    let few = calling_thread(32);
    let many = calling_thread(512);
    assert_eq!(
        few, many,
        "the calling thread's share is independent of the poses"
    );
    // The scope, the two thread lists, the claim counts and the output, and each spawn.
    assert!(many <= 8 + 8 * WORKERS, "{many}");

    for total in [32, 512] {
        let real = worker_allocations(total, &|job| job);
        assert!(real >= 1, "the workers' result vectors are counted");
        assert!(real <= worker_budget(total), "{total} poses: {real}");
        // Negative control: one extra temporary per pose breaks the budget.
        let padded = worker_allocations(total, &|job| *std::hint::black_box(Box::new(job)));
        assert!(padded >= total, "{padded}");
        assert!(padded > worker_budget(total), "{total} poses: {padded}");
    }

    // A refused gate evaluates nothing past its refusal and stays inside the same budget.
    let shared = GateShared::default();
    let mut asked = 0;
    let per_thread = execute_gated(
        &shared,
        512,
        WORKERS,
        CHUNK,
        &mut |_| {
            asked += 1;
            asked <= CHUNK
        },
        &|job| job,
    )
    .expect("the workers start");
    assert!(per_thread.iter().map(Vec::len).sum::<usize>() <= CHUNK);
    assert!(shared.lock().observation.worker_allocations <= worker_budget(CHUNK));
}

#[test]
fn public_parallel_stepped_profile_matches_serial_curve_bits() {
    supervised(
        "public_parallel_stepped_profile_matches_serial_curve_bits",
        || {
            let planes = StandardGemCuts::standard_round_brilliant();
            let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
            let material = GemMaterial::diamond();
            let sample = |threads| {
                let mut asked = 0;
                let (brilliance, extinction, windowing) =
                    evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
                        stone,
                        &material,
                        31.0,
                        Some(threads),
                        &mut || {
                            asked += 1;
                            true
                        },
                    )
                    .expect("the workers start")
                    .expect("an approving step must complete the profile");
                assert_eq!(asked, EVALUATIONS_PER_AXIS);
                (
                    brilliance.map(f32::to_bits),
                    extinction.map(f32::to_bits),
                    windowing.map(f32::to_bits),
                )
            };
            assert_eq!(sample(WORKERS), sample(1));
        },
    );
}
