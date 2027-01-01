use std::{
    sync::{
        Arc, Barrier,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};

use super::{FailureTracker, decline, lost};
use crate::renderer::gpu_backend::callback_watchdog as watchdog;

#[test]
fn competing_gpu_failures_acknowledge_only_the_observed_generation() {
    let observation = watchdog::supervise(
        concat!(module_path!(), "::failure_schedules_child"),
        "gpu-failure",
        Duration::from_secs(10),
        Duration::from_secs(5),
    );
    assert!(!observation.timed_out, "{observation:?}");
    assert!(observation.status.success(), "{observation:?}");
    assert_eq!(
        observation.events,
        ["60 ordered schedules", "concurrent loss", "loss listeners"]
    );
}

#[test]
#[ignore = "spawned by the failure publication test"]
fn failure_schedules_child() {
    assert_eq!(watchdog::mode().as_deref(), Some("gpu-failure"));
    let mut executed = 0;
    for rank in 0..120 {
        let mut rank = rank;
        let mut steps = [
            Step::First,
            Step::Second,
            Step::Lost,
            Step::Observe,
            Step::Acknowledge,
        ];
        for i in 1..steps.len() {
            steps.swap(i, rank % (i + 1));
            rank /= i + 1;
        }
        let observe = steps.iter().position(|&step| step == Step::Observe);
        let acknowledge = steps.iter().position(|&step| step == Step::Acknowledge);
        if observe < acknowledge {
            run_ordered(steps);
            executed += 1;
        }
    }
    assert_eq!(executed, 60);
    watchdog::report("60 ordered schedules");
    race_acknowledgement_against_loss();
    watchdog::report("concurrent loss");
    listeners_reenter_and_ignore_obsolete_devices();
    watchdog::report("loss listeners");
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    First,
    Second,
    Lost,
    Observe,
    Acknowledge,
}

#[derive(Default)]
enum Reference {
    #[default]
    Healthy,
    Rejected(&'static str),
    Lost(Option<&'static str>),
}

impl Reference {
    fn decline(&mut self, detail: &'static str) {
        if matches!(self, Self::Healthy) {
            *self = Self::Rejected(detail);
        }
    }

    fn lose(&mut self) {
        *self = Self::Lost(match self {
            Self::Rejected(text) => Some(*text),
            _ => None,
        });
    }

    fn expected(&self, generation: u64) -> Option<(u64, super::super::GpuFailure)> {
        let failure = match self {
            Self::Healthy => return None,
            Self::Rejected(text) => decline(text),
            Self::Lost(Some(first)) => lost(&format!("request rejected: {first}; reset")),
            Self::Lost(None) => lost("reset"),
        };
        Some((generation, failure))
    }
}

fn run_ordered(steps: [Step; 5]) {
    let tracker = &FailureTracker::default();
    let mut reference = Reference::default();
    let mut generation = 0;
    let mut observed = None;
    let mut token = None;
    std::thread::scope(|scope| {
        let writers: [_; 3] = std::array::from_fn(|writer| {
            let (start, go) = mpsc::channel::<()>();
            let (done, finish) = mpsc::channel::<()>();
            scope.spawn(move || {
                if go.recv().is_ok() {
                    let failure = match writer {
                        0 => decline("first"),
                        1 => decline("second"),
                        _ => lost("reset"),
                    };
                    tracker.record(failure, writer == 2);
                    done.send(()).expect("acknowledging reader");
                }
            });
            (start, finish)
        });
        for step in steps {
            match step {
                Step::First | Step::Second | Step::Lost => {
                    let writer = match step {
                        Step::First => 0,
                        Step::Second => 1,
                        _ => 2,
                    };
                    let (start, finish) = &writers[writer];
                    start.send(()).expect("scheduled writer");
                    finish.recv().expect("publication completed");
                    match step {
                        Step::First => reference.decline("first"),
                        Step::Second => reference.decline("second"),
                        _ => reference.lose(),
                    }
                    generation += 1;
                }
                Step::Observe => {
                    token = tracker.observe().map(|(generation, _)| generation);
                    observed = matches!(reference, Reference::Rejected(_)).then_some(generation);
                }
                Step::Acknowledge => {
                    let cleared = token.is_some_and(|generation| tracker.acknowledge(generation));
                    let expected =
                        observed == Some(generation) && matches!(reference, Reference::Rejected(_));
                    assert_eq!(cleared, expected, "{steps:?}");
                    if expected {
                        reference = Reference::Healthy;
                    }
                }
            }
            assert_eq!(
                tracker.observe(),
                reference.expected(generation),
                "{steps:?} after {step:?}"
            );
        }
    });
}

fn race_acknowledgement_against_loss() {
    let tracker = FailureTracker::default();
    tracker.record(decline("first"), false);
    let (observed, _) = tracker.observe().expect("first decline");
    let start = Barrier::new(2);
    let cleared = std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            tracker.record(lost("reset"), true);
        });
        start.wait();
        tracker.acknowledge(observed)
    });
    let text = if cleared {
        "reset"
    } else {
        "request rejected: first; reset"
    };
    assert_eq!(tracker.observe(), Some((observed + 1, lost(text))));
    assert!(!tracker.acknowledge(observed + 1));
}

fn listeners_reenter_and_ignore_obsolete_devices() {
    let current = Arc::new(AtomicU32::new(1));
    let notifications = Arc::new(AtomicU32::new(0));
    let old = Arc::new(FailureTracker::default());
    let active = Arc::clone(&current);
    let counts = Arc::clone(&notifications);
    old.on_device_lost(move |_, _| {
        if active.load(Ordering::Acquire) == 1 {
            counts.fetch_add(1, Ordering::Relaxed);
        }
    });
    current.store(2, Ordering::Release);
    old.device_lost(wgpu::DeviceLostReason::Unknown, "obsolete".to_owned());
    assert_eq!(old.failure(), Some(lost("device lost (Unknown): obsolete")));
    assert_eq!(notifications.load(Ordering::Relaxed), 0);

    let tracker = Arc::new(FailureTracker::default());
    let weak = Arc::downgrade(&tracker);
    let counts = Arc::clone(&notifications);
    tracker.on_device_lost(move |_, detail| {
        assert_eq!(detail, "lost");
        let tracker = weak.upgrade().expect("this generation is alive");
        assert_eq!(tracker.failure(), Some(lost("device lost (Unknown): lost")));
        // The listener must be outside both the failure and the subscription locks.
        tracker.on_device_lost(move |_, detail| {
            assert_eq!(detail, "lost");
            counts.fetch_add(1, Ordering::Relaxed);
        });
    });

    let start = Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            tracker.device_lost(wgpu::DeviceLostReason::Unknown, "lost".to_owned());
        });
        start.wait();
        let counts = Arc::clone(&notifications);
        tracker.on_device_lost(move |_, detail| {
            assert_eq!(detail, "lost");
            counts.fetch_add(1, Ordering::Relaxed);
        });
    });
    tracker.device_lost(wgpu::DeviceLostReason::Unknown, "duplicate".to_owned());
    assert_eq!(notifications.load(Ordering::Relaxed), 2);
    tracker.on_device_lost(|_, detail| assert_eq!(detail, "lost"));
}
