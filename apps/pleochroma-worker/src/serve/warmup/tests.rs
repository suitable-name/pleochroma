//! Tests of the shader warm-up tracker: the job states, cancel and replacement rules, step
//! classification and the combined `PREPARING` count.

use super::*;

fn built(fresh: bool) -> StepReport {
    StepReport {
        outcome: Outcome::Built,
        fresh,
    }
}

fn report(outcome: Outcome) -> StepReport {
    StepReport {
        outcome,
        fresh: false,
    }
}

#[test]
fn the_job_goes_idle_running_ready() {
    let tracker = Tracker::new();
    assert_eq!(tracker.get().state, ShaderCacheState::Idle);
    let job = tracker.claim().expect("the first job is taken");
    assert!(tracker.claim().is_none(), "one job at a time");
    job.begin(3, false);
    assert_eq!(tracker.get().state, ShaderCacheState::Running);
    let cancel = AtomicBool::new(false);
    let progress = Progress::new(&job);
    let mut seen = Vec::new();
    for index in 0..3 {
        seen.push((index, tracker.get().done));
        progress.record(built(index == 1));
    }
    assert_eq!(
        progress.conclude(&cancel, LoadPhase::default()),
        Ending::Ready
    );
    assert_eq!(seen, vec![(0, 0), (1, 1), (2, 2)]);
    assert_eq!(progress.fresh_steps(), 1);
    let status = tracker.get();
    assert_eq!(
        (status.state, status.done, status.total, status.fresh),
        (ShaderCacheState::Ready, 3, 3, true)
    );
    drop(job);
    assert!(
        tracker.claim().is_some(),
        "a finished job can be started again"
    );
    assert!(!tracker.get().fresh, "a new job starts not fresh");
}

#[test]
fn a_cancel_stops_the_job() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(5, false);
    let cancel = AtomicBool::new(false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(built(false));
    cancel.store(true, Ordering::Release);
    assert_eq!(
        progress.conclude(&cancel, LoadPhase::default()),
        Ending::Stopped
    );
    let status = tracker.get();
    assert_eq!(status.state, ShaderCacheState::Stopped);
    assert_eq!((status.done, status.total), (2, 5));
}

#[test]
fn a_cancel_after_the_last_step_still_ends_ready() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(2, false);
    let cancel = AtomicBool::new(false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(built(true));
    cancel.store(true, Ordering::Release);
    assert_eq!(
        progress.conclude(&cancel, LoadPhase::default()),
        Ending::Ready
    );
    assert_eq!(tracker.get().state, ShaderCacheState::Ready);
}

#[test]
fn a_cancelled_step_is_not_counted_and_a_lost_device_is_unavailable() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(4, false);
    let cancel = AtomicBool::new(false);
    let progress = Progress::new(&job);
    progress.record(report(Outcome::Built));
    progress.record(report(Outcome::Built));
    assert!(!progress.halted());
    progress.record(report(Outcome::Cancelled));
    assert!(progress.halted());
    assert_eq!(
        progress.conclude(&cancel, LoadPhase::default()),
        Ending::Stopped
    );
    assert_eq!(tracker.get().done, 2);
    drop(job);

    let job = tracker.claim().expect("a second job");
    job.begin(4, false);
    let progress = Progress::new(&job);
    progress.record(report(Outcome::Lost));
    progress.record(report(Outcome::Cancelled));
    assert_eq!(
        progress.conclude(&cancel, LoadPhase::default()),
        Ending::Unavailable,
        "the first reason wins"
    );
    assert_eq!(tracker.get().state, ShaderCacheState::Unavailable);
}

/// A step a helper built that the lane declined to load is reported `Done` by the
/// helper, but the warm-up is not ready for the lane: the run ends `Incomplete` (shown as
/// stopped), the declined steps are not counted done, and the state is never `Ready`.
#[test]
fn steps_the_lane_declined_to_load_leave_the_warm_up_not_ready() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(4, false);
    let progress = Progress::new(&job);
    for _ in 0..4 {
        progress.record(built(false));
    }
    let cancel = AtomicBool::new(false);

    let ending = conclude_run(&progress, &cancel, &[1, 3], || false);

    assert_eq!(ending, Ending::Incomplete);
    let status = tracker.get();
    assert_eq!(
        (status.state, status.done, status.total),
        (ShaderCacheState::Stopped, 2, 4)
    );
}

/// No declined step is a ready warm-up, whatever the lane's device is asked.
#[test]
fn a_warm_up_with_no_declined_step_is_ready() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(2, false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(built(false));

    let ending = conclude_run(&progress, &AtomicBool::new(false), &[], || false);

    assert_eq!(ending, Ending::Ready);
    assert_eq!(tracker.get().state, ShaderCacheState::Ready);
}

/// A lane device lost during the load phase reports on no step, so `conclude` looks at it
/// once more: the run ends `Unavailable`, even with every step built and none declined, and the
/// device is asked after the steps (the closure runs inside `conclude_run`, not before).
#[test]
fn a_lane_device_lost_after_the_load_phase_makes_the_warm_up_unavailable() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(2, false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(built(false));
    let asked = std::cell::Cell::new(false);

    let ending = conclude_run(&progress, &AtomicBool::new(false), &[], || {
        asked.set(true);
        true
    });

    assert!(asked.get());
    assert_eq!(ending, Ending::Unavailable);
    assert_eq!(tracker.get().state, ShaderCacheState::Unavailable);
}

#[test]
fn steps_reported_from_several_threads_are_all_counted() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(100, false);
    let progress = Progress::new(&job);
    std::thread::scope(|scope| {
        for thread in 0..4_u32 {
            let progress = &progress;
            scope.spawn(move || {
                for step in 0..25_u32 {
                    progress.record(built(step % 5 == thread));
                }
            });
        }
    });
    let cancel = AtomicBool::new(false);
    assert_eq!(
        progress.conclude(&cancel, LoadPhase::default()),
        Ending::Ready
    );
    let status = tracker.get();
    assert_eq!((status.done, status.total), (100, 100));
    assert!(status.fresh);
    assert_eq!(progress.fresh_steps(), 20);
}

#[test]
fn a_finished_step_is_classified() {
    for (outcome, lane_lost, expected) in [
        (GpuWarmUp::Built, false, Outcome::Built),
        (GpuWarmUp::NotNeeded("x"), false, Outcome::Built),
        (GpuWarmUp::Failed("x"), false, Outcome::Failed),
        (GpuWarmUp::Cancelled, false, Outcome::Cancelled),
        (GpuWarmUp::Built, true, Outcome::Lost),
        (GpuWarmUp::Failed("x"), true, Outcome::Lost),
        (GpuWarmUp::Cancelled, true, Outcome::Cancelled),
    ] {
        assert_eq!(
            classify(outcome, lane_lost),
            expected,
            "{outcome:?} {lane_lost}"
        );
    }
}

/// A step the device could not build leaves the warm-up incomplete; the run goes on.
#[test]
fn a_failed_step_leaves_the_warm_up_incomplete() {
    let status_of = |tracker: &Tracker| {
        let status = tracker.get();
        (status.state, status.done, status.total)
    };

    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(3, false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(report(Outcome::Failed));
    assert!(!progress.halted());
    progress.record(built(false));
    let ending = conclude_run(&progress, &AtomicBool::new(false), &[], || false);
    assert_eq!(ending, Ending::Incomplete);
    assert_eq!(status_of(&tracker), (ShaderCacheState::Stopped, 2, 3));

    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(4, false);
    let progress = Progress::new(&job);
    for _ in 0..3 {
        progress.record(built(false));
    }
    progress.record(report(Outcome::Failed));
    let ending = conclude_run(&progress, &AtomicBool::new(false), &[1], || false);
    assert_eq!(ending, Ending::Incomplete);
    assert_eq!(status_of(&tracker), (ShaderCacheState::Stopped, 2, 4));

    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(3, false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(report(Outcome::Failed));
    let ending = conclude_run(&progress, &AtomicBool::new(true), &[], || false);
    assert_eq!(ending, Ending::Stopped);
    assert_eq!(status_of(&tracker), (ShaderCacheState::Stopped, 1, 3));

    // A cancel after the last step was tried left nothing undone.
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    job.begin(2, false);
    let progress = Progress::new(&job);
    progress.record(built(false));
    progress.record(report(Outcome::Failed));
    let ending = conclude_run(&progress, &AtomicBool::new(true), &[], || false);
    assert_eq!(ending, Ending::Incomplete);
}

#[test]
fn a_job_that_unwinds_ends_stopped() {
    let tracker = Tracker::new();
    drop(tracker.claim().expect("a job"));
    assert_eq!(tracker.get().state, ShaderCacheState::Stopped);
    // A finished job keeps its state.
    let job = tracker.claim().expect("a job");
    job.finish(Ending::Ready);
    drop(job);
    assert_eq!(tracker.get().state, ShaderCacheState::Ready);
}

/// A restart in the same process starts a new warm-up while the old, cancelled one
/// is still ending; a job that was not cancelled still keeps the next start out.
#[test]
fn a_cancelled_job_does_not_keep_the_next_start_out() {
    let tracker = Tracker::new();
    let old = tracker.claim().expect("the first job");
    assert!(tracker.claim().is_none(), "a running job is not replaced");
    tracker.cancel_generation(old.generation);
    let new = tracker
        .claim()
        .expect("a cancelled job that is still ending is replaced");
    assert!(new.generation > old.generation);
    assert_eq!(tracker.get().state, ShaderCacheState::Running);
    assert!(tracker.claim().is_none(), "the new job is running now");
}

/// The old job ending (its guard dropping, its late `finish`) never changes the
/// state of the job that replaced it, and a third start is still refused.
#[test]
fn an_old_job_ending_leaves_the_new_jobs_state_alone() {
    let tracker = Tracker::new();
    let old = tracker.claim().expect("the first job");
    tracker.cancel_generation(old.generation);
    let new = tracker.claim().expect("the replacement");
    new.begin(7, false);
    new.bump();
    old.finish(Ending::Stopped);
    old.bump();
    drop(old);
    let status = tracker.get();
    assert_eq!(
        (status.state, status.done, status.total),
        (ShaderCacheState::Running, 1, 7),
        "the replacement keeps running with its own count"
    );
    assert!(tracker.claim().is_none(), "no second job beside it");
    assert_eq!(
        combine(tracker.get(), std::iter::empty()),
        Some((1, 7)),
        "preparing still reports the new job"
    );
    drop(new);
    assert_eq!(tracker.get().state, ShaderCacheState::Stopped);
}

/// A job that replaced another builds only after the older thread has ended.
#[test]
fn a_replacing_job_waits_for_the_older_one_to_end() {
    let tracker = Tracker::new();
    let old = tracker.claim().expect("the first job");
    tracker.cancel_generation(old.generation);
    let new = tracker.claim().expect("the replacement");
    let (turn_tx, turn_rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            new.wait_turn();
            turn_tx.send(()).expect("the test listens");
        });
        assert!(
            turn_rx.try_recv().is_err(),
            "the replacement must not take its turn while the old job lives"
        );
        drop(old);
        turn_rx.recv().expect("the replacement takes its turn");
    });
}

/// A shutdown waits for the warm-up thread and names it when it does not end.
#[test]
fn waiting_for_a_job_to_end_reports_whether_it_did() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    let generation = job.generation;
    let passed = Instant::now();
    assert!(
        !tracker.wait_ended(generation, passed),
        "a job that lives past the end is reported unfinished"
    );
    drop(job);
    assert!(
        tracker.wait_ended(generation, passed),
        "an ended job is done"
    );
}

/// A start whose thread cannot run puts the state back to idle, for its own job only.
#[test]
fn a_job_that_never_started_goes_back_to_idle() {
    let tracker = Tracker::new();
    let job = tracker.claim().expect("a job");
    let generation = job.generation;
    drop(job);
    tracker.reset_idle(generation);
    assert_eq!(tracker.get().state, ShaderCacheState::Idle);
}

#[test]
fn preparing_adds_the_own_warm_up_and_the_joined_computers() {
    let running = ShaderCacheStatus {
        state: ShaderCacheState::Running,
        done: 3,
        total: 20,
        fresh: true,
    };
    let idle = ShaderCacheStatus::default();
    assert_eq!(combine(idle, std::iter::empty()), None);
    assert_eq!(combine(running, std::iter::empty()), Some((3, 20)));
    assert_eq!(combine(idle, [(1, 10), (2, 5)].into_iter()), Some((3, 15)));
    assert_eq!(
        combine(running, [(1, 10)].into_iter()),
        Some((4, 30)),
        "one combined count, not two events"
    );
    let ready = ShaderCacheStatus {
        state: ShaderCacheState::Ready,
        ..running
    };
    assert_eq!(combine(ready, std::iter::empty()), None);
}

/// Two trackers in one process share nothing, neither the own warm-up nor the joined
/// computers' counts.
#[test]
fn two_trackers_do_not_see_each_others_warm_up_or_remote_counts() {
    let first = Tracker::new();
    let second = Tracker::new();
    let job = first.claim().expect("a job");
    job.begin(10, false);
    first.remote().note(7, 2, 4);
    assert_eq!(first.preparing(), Some((2, 14)), "own 0 of 10 plus 2 of 4");
    assert_eq!(first.state().state, ShaderCacheState::Running);
    assert_eq!(second.state().state, ShaderCacheState::Idle);
    assert_eq!(second.preparing(), None, "the second tracker knows nothing");
    second.remote().note(7, 1, 1);
    first.remote().clear(7);
    assert_eq!(second.preparing(), Some((1, 1)));
    assert_eq!(first.preparing(), Some((0, 10)));
}

/// Tracker built over a registry's counts reads what the registry notes.
#[test]
fn a_tracker_adds_the_counts_it_shares_with_a_registry() {
    let counts = Arc::new(RemotePreparing::default());
    let tracker = Tracker::with_remote(Arc::clone(&counts));
    assert_eq!(tracker.preparing(), None);
    counts.note(3, 5, 9);
    assert_eq!(tracker.preparing(), Some((5, 9)));
    counts.clear(3);
    assert_eq!(tracker.preparing(), None);
}
