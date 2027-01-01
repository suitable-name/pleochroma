//! Scheduling, cancellation, catalogue and stand-in scene tests for parallel warm-up.
//! The scheduling fixtures run the same lane and helper selection as the GPU path.

use super::*;
use std::sync::atomic::AtomicU32;

fn done(fresh: bool) -> StepResult {
    StepResult {
        outcome: GpuWarmUp::Built,
        fresh,
    }
}

/// What a scheduling test recorded.
#[derive(Default)]
struct Log {
    reports: Mutex<Vec<StepDone>>,
    loaded: Mutex<Vec<usize>>,
}

impl Log {
    fn report(&self, step: StepDone) {
        lock(&self.reports).push(step);
    }

    fn indices(&self) -> Vec<usize> {
        let mut all: Vec<usize> = lock(&self.reports).iter().map(|s| s.index).collect();
        all.sort_unstable();
        all
    }
}

/// Runs the scheduler with devices that finish every step; `helper_opens` says whether the
/// helpers get a device.
fn run_all(count: usize, helpers: usize, helper_opens: bool, cancel: &AtomicBool) -> Log {
    let log = Log::default();
    let lane_step = |_: usize| done(false);
    let lane_load = |index: usize| lock(&log.loaded).push(index);
    let open = || {
        if helper_opens {
            Some(boxed(|_: usize| Some(done(true))))
        } else {
            None
        }
    };
    schedule(
        count,
        helpers,
        cancel,
        &Runners {
            lane_step: &lane_step,
            lane_load: &lane_load,
            open_helper: &open,
        },
        &|step| log.report(step),
    );
    log
}

#[test]
fn every_step_is_reported_exactly_once() {
    for helpers in [0, 1, 3, 8] {
        let log = run_all(40, helpers, true, &AtomicBool::new(false));
        assert_eq!(log.indices(), (0..40).collect::<Vec<_>>(), "{helpers}");
    }
}

#[test]
fn the_first_step_runs_on_the_lane_before_any_helper_starts() {
    let started = AtomicBool::new(false);
    let early = AtomicBool::new(false);
    let log = Log::default();
    let lane_step = |index: usize| {
        if index == 0 {
            started.store(true, Ordering::SeqCst);
        }
        done(false)
    };
    let open = || {
        if !started.load(Ordering::SeqCst) {
            early.store(true, Ordering::SeqCst);
        }
        Some(boxed(|_: usize| Some(done(true))))
    };
    schedule(
        12,
        3,
        &AtomicBool::new(false),
        &Runners {
            lane_step: &lane_step,
            lane_load: &|_| {},
            open_helper: &open,
        },
        &|step| log.report(step),
    );
    assert!(!early.load(Ordering::SeqCst), "a helper started too early");
    let reports = lock(&log.reports);
    assert_eq!(
        reports.first().map(|s| (s.index, s.on_lane)),
        Some((0, true))
    );
}

#[test]
fn a_helper_without_a_device_leaves_every_step_to_the_lane() {
    let log = run_all(10, 3, false, &AtomicBool::new(false));
    assert_eq!(log.indices(), (0..10).collect::<Vec<_>>());
    assert!(lock(&log.reports).iter().all(|s| s.on_lane));
    assert!(lock(&log.loaded).is_empty(), "nothing to load");
}

#[test]
fn the_steps_of_a_helper_that_fails_go_to_the_others() {
    // Every helper opens, then fails at its first step: each hands the step back.
    let log = Log::default();
    let failed = AtomicU32::new(0);
    let lane_step = |_: usize| done(false);
    let open = || {
        Some(boxed(|_: usize| {
            failed.fetch_add(1, Ordering::SeqCst);
            None
        }))
    };
    schedule(
        9,
        2,
        &AtomicBool::new(false),
        &Runners {
            lane_step: &lane_step,
            lane_load: &|_| {},
            open_helper: &open,
        },
        &|step| log.report(step),
    );
    assert_eq!(log.indices(), (0..9).collect::<Vec<_>>());
    assert!(lock(&log.reports).iter().all(|s| s.on_lane));
}

#[test]
fn without_helpers_the_lane_runs_every_step_in_order() {
    let log = run_all(6, 0, true, &AtomicBool::new(false));
    let order: Vec<usize> = lock(&log.reports).iter().map(|s| s.index).collect();
    assert_eq!(order, vec![0, 1, 2, 3, 4, 5]);
    assert!(lock(&log.reports).iter().all(|s| s.on_lane));
}

#[test]
fn threads_and_the_disk_cache_decide_the_helpers() {
    assert_eq!(helper_count(1, true, 40), 0, "one thread is serial");
    assert_eq!(helper_count(0, true, 40), 0);
    assert_eq!(helper_count(4, false, 40), 0, "no disk cache, no helpers");
    assert_eq!(helper_count(4, true, 40), 3);
    assert_eq!(
        helper_count(4, true, 2),
        1,
        "never more than the other steps"
    );
    assert_eq!(helper_count(4, true, 1), 0);
    assert_eq!(helper_count(4, true, 0), 0);
}

#[test]
fn a_cancel_stops_new_steps() {
    let cancel = AtomicBool::new(true);
    assert_eq!(run_all(10, 2, true, &cancel).indices(), [] as [usize; 0]);

    // Cancelled after the third step, serially: no fourth step starts.
    let cancel = AtomicBool::new(false);
    let log = Log::default();
    let ran = AtomicU32::new(0);
    let lane_step = |_: usize| {
        if ran.fetch_add(1, Ordering::SeqCst) == 2 {
            cancel.store(true, Ordering::SeqCst);
        }
        done(false)
    };
    schedule(
        10,
        0,
        &cancel,
        &Runners {
            lane_step: &lane_step,
            lane_load: &|index| lock(&log.loaded).push(index),
            open_helper: &|| None,
        },
        &|step| log.report(step),
    );
    assert_eq!(log.indices(), vec![0, 1, 2]);
}

#[test]
fn a_cancelled_step_is_reported_and_ends_the_run() {
    let log = Log::default();
    let lane_step = |index: usize| StepResult {
        outcome: if index == 2 {
            GpuWarmUp::Cancelled
        } else {
            GpuWarmUp::Built
        },
        fresh: false,
    };
    schedule(
        10,
        0,
        &AtomicBool::new(false),
        &Runners {
            lane_step: &lane_step,
            lane_load: &|_| {},
            open_helper: &|| None,
        },
        &|step| log.report(step),
    );
    assert_eq!(log.indices(), vec![0, 1, 2]);
    assert_eq!(
        lock(&log.reports).last().map(|s| s.outcome),
        Some(GpuWarmUp::Cancelled)
    );
}

#[test]
fn the_lane_loads_exactly_the_steps_the_helpers_built_without_reporting_them_again() {
    let log = run_all(30, 3, true, &AtomicBool::new(false));
    let mut helped: Vec<usize> = lock(&log.reports)
        .iter()
        .filter(|s| !s.on_lane)
        .map(|s| s.index)
        .collect();
    helped.sort_unstable();
    let mut loaded = lock(&log.loaded).clone();
    loaded.sort_unstable();
    assert_eq!(loaded, helped);
    assert_eq!(log.indices(), (0..30).collect::<Vec<_>>(), "reported once");
}

#[test]
fn a_cancel_during_the_load_pass_stops_it() {
    let cancel = AtomicBool::new(false);
    let log = Log::default();
    let lane_step = |_: usize| done(false);
    let open = || Some(boxed(|_: usize| Some(done(true))));
    schedule(
        30,
        3,
        &cancel,
        &Runners {
            lane_step: &lane_step,
            lane_load: &|index| {
                lock(&log.loaded).push(index);
                cancel.store(true, Ordering::SeqCst);
            },
            open_helper: &open,
        },
        &|step| log.report(step),
    );
    assert!(lock(&log.loaded).len() <= 1);
}

#[test]
fn the_thread_count_follows_the_variable_and_the_cores() {
    assert_eq!(threads_for(None, 16), 4, "half the cores, at most 4");
    assert_eq!(threads_for(None, 8), 4);
    assert_eq!(threads_for(None, 6), 3);
    assert_eq!(threads_for(None, 2), 1);
    assert_eq!(threads_for(None, 1), 1, "never below one");
    assert_eq!(threads_for(Some("6"), 2), 6, "the variable wins");
    assert_eq!(threads_for(Some(" 16 "), 2), 16);
    assert_eq!(threads_for(Some("99"), 2), 16, "at most 16");
    assert_eq!(threads_for(Some("0"), 8), 1, "at least 1");
    assert_eq!(threads_for(Some("many"), 8), 4, "not a number: ignored");
    assert_eq!(threads_for(Some(""), 8), 4);
}

#[test]
fn the_catalogue_has_every_class_plain_first_then_on_the_tray() {
    let steps = catalogue_steps(None);
    let classes = GpuBackend::warm_up_materials(None).len();
    assert_eq!(steps.len(), 2 * classes);
    assert!(steps[..classes].iter().all(|s| !s.tray));
    assert!(steps[classes..].iter().all(|s| s.tray));
    for (plain, tray) in steps[..classes].iter().zip(&steps[classes..]) {
        assert_eq!(plain.material.name, tray.material.name);
    }
}

#[test]
fn a_stand_in_scene_without_a_gpu_declines_cleanly() {
    let backend = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    for step in catalogue_steps(None).iter().take(2) {
        let scene = StandInScene::new(step);
        let outcome = scene.warm(&backend, GpuWarmFamilies::default(), &cancel);
        assert!(matches!(outcome, GpuWarmUp::Failed(_)), "{outcome:?}");
    }
}

/// On a backend with no device every step is declined, reported once from the lane,
/// and none counts as a fresh build (a declined step built nothing).
#[test]
fn a_disabled_backend_warms_nothing_in_parallel() {
    let backend = GpuBackend::disabled();
    let steps = catalogue_steps(None);
    let reports = Mutex::new(Vec::new());
    warm_in_parallel(
        &backend,
        &steps,
        GpuWarmFamilies::default(),
        4,
        &AtomicBool::new(false),
        |step| lock(&reports).push(step),
    );
    let reports = lock(&reports);
    assert_eq!(reports.len(), steps.len(), "serial, each reported once");
    assert!(
        reports
            .iter()
            .all(|s| s.on_lane && !s.fresh && matches!(s.outcome, GpuWarmUp::Failed(_))),
        "a declined step is not a fresh build"
    );
    drop(reports);
}

/// What counts as settled, what a helper hands on (a failed step is handed back), and what the
/// lane's load pass lists.
#[test]
fn a_step_is_settled_when_nothing_is_left_to_build() {
    for (outcome, settled, handed_on, listed) in [
        (GpuWarmUp::Built, true, true, false),
        (GpuWarmUp::NotNeeded("x"), true, true, true),
        (GpuWarmUp::Failed("x"), false, false, true),
        (GpuWarmUp::Cancelled, false, true, false),
    ] {
        assert_eq!(outcome.is_settled(), settled, "{outcome:?}");
        let result = StepResult {
            outcome,
            fresh: false,
        };
        assert_eq!(helper_report(result).is_some(), handed_on, "{outcome:?}");
        let loads = LaneLoads::default();
        loads.note(1, outcome);
        assert_eq!(!loads.into_declined().is_empty(), listed, "{outcome:?}");
    }
}
