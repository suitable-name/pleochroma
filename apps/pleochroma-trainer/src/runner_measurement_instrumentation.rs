//! Test-profile-only observations of the live rollout coordinator.

use super::measurement::spread;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

#[derive(Default)]
pub(super) struct RolloutSamples {
    batches: BTreeMap<usize, usize>,
    dispatch_to_worker_secs: Vec<f64>,
}

thread_local! {
    static ACTIVE: RefCell<Option<RolloutSamples>> = const { RefCell::new(None) };
}

struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            active.borrow_mut().take();
        });
    }
}

pub(super) fn capture<T>(collect: impl FnOnce() -> T) -> (T, RolloutSamples) {
    ACTIVE.with(|active| {
        assert!(
            active
                .borrow_mut()
                .replace(RolloutSamples::default())
                .is_none()
        );
    });
    let _guard = Guard;
    let result = collect();
    let samples = ACTIVE.with(|active| active.borrow_mut().take().unwrap());
    (result, samples)
}

pub(in crate::runner) fn policy_batch(rows: usize) {
    ACTIVE.with(|active| {
        if let Some(samples) = &mut *active.borrow_mut() {
            *samples.batches.entry(rows).or_default() += 1;
        }
    });
}

pub(in crate::runner) fn dispatch_start() -> Option<Instant> {
    ACTIVE.with(|active| active.borrow().is_some().then(Instant::now))
}

pub(in crate::runner) fn dispatch_wait(secs: Option<f64>) {
    if let Some(secs) = secs {
        ACTIVE.with(|active| {
            active
                .borrow_mut()
                .as_mut()
                .unwrap()
                .dispatch_to_worker_secs
                .push(secs);
        });
    }
}

impl RolloutSamples {
    pub(super) fn report(&self, steps: usize, streaming: bool) -> Value {
        assert_eq!(
            self.batches
                .iter()
                .map(|(rows, count)| rows * count)
                .sum::<usize>(),
            steps,
            "policy batches must account for all sampled rollout rows"
        );
        let queue = if streaming {
            assert_eq!(self.dispatch_to_worker_secs.len(), steps);
            spread(&self.dispatch_to_worker_secs)
        } else {
            assert_eq!(self.dispatch_to_worker_secs, [] as [f64; 0]);
            Value::Null
        };
        json!({
            "policy_rollout_rows_per_forward_histogram": self.batches,
            "step_dispatch_to_worker_seconds": queue,
            "step_dispatch_to_worker_scope": if streaming {
                "includes bounded send and dequeue; excludes inner stage and device queues"
            } else {
                "unavailable on staged PPO path"
            },
        })
    }
}
