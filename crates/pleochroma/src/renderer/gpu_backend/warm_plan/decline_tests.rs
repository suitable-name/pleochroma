//! The wiring of a declined helper step through the scheduler.

use super::*;
use std::sync::atomic::AtomicU32;

/// A step a helper built reports `Done`, but readiness is the
/// lane's: the quiet load pass keeps the steps the lane declined, ascending, and drops loaded and
/// cancelled ones.
#[test]
fn a_helper_built_step_the_lane_declines_is_not_ready_for_the_lane() {
    let loads = LaneLoads::default();
    loads.note(5, GpuWarmUp::Failed("test: the lane declines"));
    loads.note(2, GpuWarmUp::Built);
    loads.note(1, GpuWarmUp::Failed("test: the lane declines"));
    loads.note(3, GpuWarmUp::Cancelled);
    assert_eq!(loads.into_declined(), vec![1, 5]);
    assert_eq!(LaneLoads::default().into_declined(), [] as [usize; 0]);
}

/// A helper hands a step back only when its device failed it; a finished or cancelled step is
/// reported as it is.
#[test]
fn a_helper_hands_back_a_declined_step_only() {
    let result = |outcome| StepResult {
        outcome,
        fresh: false,
    };
    assert!(helper_report(result(GpuWarmUp::Failed("test: declined"))).is_none());
    assert!(helper_report(result(GpuWarmUp::Built)).is_some());
    assert!(helper_report(result(GpuWarmUp::Cancelled)).is_some());
}

/// A helper whose device declines a step (reported through `helper_report`, as the real
/// helper closure does) hands the step back, and the lane re-runs it: every step is reported
/// once, all from the lane, the lane ran each step exactly once, and a step is fresh only when
/// it finished (`Done`), never when it was declined.
#[test]
fn a_step_a_helper_declined_is_rerun_by_the_lane_and_fresh_only_when_done() {
    const COUNT: usize = 12;
    let lane_runs: Vec<AtomicU32> = (0..COUNT).map(|_| AtomicU32::new(0)).collect();
    let helper_asked = AtomicU32::new(0);
    let handed_back = Mutex::new(Vec::<usize>::new());
    // The lane's device: even steps finish and compile, odd steps decline (as `run_step` makes
    // them: never fresh).
    let lane_step = |index: usize| {
        if index != 0 {
            // Park the lane until the helper has taken a step, so a hand-back always happens.
            let started = std::time::Instant::now();
            while helper_asked.load(Ordering::SeqCst) == 0 {
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(30),
                    "the helper never took a step: the scheduler did not start it"
                );
                std::thread::yield_now();
            }
        }
        lane_runs[index].fetch_add(1, Ordering::SeqCst);
        if index % 2 == 0 {
            StepResult {
                outcome: GpuWarmUp::Built,
                fresh: true,
            }
        } else {
            StepResult {
                outcome: GpuWarmUp::Failed("test: the lane declines"),
                fresh: false,
            }
        }
    };
    // The helper's device declines everything.
    let open = || {
        Some(boxed(|index: usize| {
            handed_back.lock().expect("no panic holds it").push(index);
            helper_asked.fetch_add(1, Ordering::SeqCst);
            helper_report(StepResult {
                outcome: GpuWarmUp::Failed("test: the helper declines"),
                fresh: false,
            })
        }))
    };
    let reports = Mutex::new(Vec::<StepDone>::new());
    schedule(
        COUNT,
        1,
        &AtomicBool::new(false),
        &Runners {
            lane_step: &lane_step,
            lane_load: &|_| {},
            open_helper: &open,
        },
        &|step| lock(&reports).push(step),
    );
    let mut reports = lock(&reports).clone();
    reports.sort_by_key(|s| s.index);
    assert_eq!(
        reports.iter().map(|s| s.index).collect::<Vec<_>>(),
        (0..COUNT).collect::<Vec<_>>(),
        "every step is reported once, including the one the helper declined"
    );
    assert!(
        reports.iter().all(|s| s.on_lane),
        "a declined helper step is never reported from the helper"
    );
    assert_eq!(
        helper_asked.load(Ordering::SeqCst),
        1,
        "the helper took one step, declined it and stopped"
    );
    let handed = handed_back.lock().expect("no panic holds it").clone();
    assert_eq!(handed.len(), 1);
    let handed = handed[0];
    assert!(
        reports.iter().any(|s| s.index == handed && s.on_lane),
        "the handed-back step {handed} was reported from the lane"
    );
    assert_eq!(
        lane_runs[handed].load(Ordering::SeqCst),
        1,
        "and the lane ran it"
    );
    for (index, runs) in lane_runs.iter().enumerate() {
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "the lane ran step {index} once"
        );
    }
    for report in &reports {
        assert_eq!(
            report.fresh,
            report.outcome == GpuWarmUp::Built,
            "step {} is fresh only when it finished",
            report.index
        );
    }
}
