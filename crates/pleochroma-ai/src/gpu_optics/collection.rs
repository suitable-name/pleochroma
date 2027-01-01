//! Host-side Fast collection. A live Full request is a barrier for subsequent queue entries.
use std::{
    collections::VecDeque,
    sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError},
    time::{Duration, Instant},
};

const DEFAULT_COALESCE_MICROS: u64 = 250;
const MAX_COALESCE_MICROS: u64 = 10_000;

pub(super) fn coalesce_micros(setting: Option<&str>) -> u64 {
    setting
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(DEFAULT_COALESCE_MICROS, |value| {
            value.min(MAX_COALESCE_MICROS)
        })
}

pub(super) enum Request<T> {
    Fast(T),
    Full(T),
    Cancelled,
}

#[derive(Default)]
pub(super) struct CollectionTiming {
    pub elapsed: Duration,
    pub waited: Duration,
    pub overshoot: Duration,
}

/// A zero timeout inspects only ready work. A positive timeout waits for an arrival or expiry.
pub(super) fn receive<T>(receiver: &Receiver<T>, timeout: Duration) -> Result<T, RecvTimeoutError> {
    if timeout.is_zero() {
        receiver.try_recv().map_err(|error| match error {
            TryRecvError::Empty => RecvTimeoutError::Timeout,
            TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
        })
    } else {
        receiver.recv_timeout(timeout)
    }
}

/// Drains ready work up to the effective batch and inspection limits. Only an empty queue
/// may incur a wait, and only for the remaining window. Completion can overrun that window.
pub(super) fn collect_fast<T>(
    first: T,
    pending: &mut VecDeque<T>,
    capacity: usize,
    window: Duration,
    now: impl Fn() -> Instant,
    mut receive: impl FnMut(Duration) -> Result<T, RecvTimeoutError>,
    mut classify: impl FnMut(T) -> Request<T>,
) -> (Vec<T>, CollectionTiming) {
    let start = now();
    let mut batch = vec![first];
    let mut timing = CollectionTiming::default();
    // Bound cancellations and other inspected requests even while producers refill the queue.
    for _ in 0..capacity {
        if batch.len() >= capacity {
            break;
        }
        let next = match receive(Duration::ZERO) {
            Err(RecvTimeoutError::Timeout) => {
                let wait_start = now();
                let remaining = window.saturating_sub(wait_start.duration_since(start));
                if remaining.is_zero() {
                    break;
                }
                let next = receive(remaining);
                let elapsed = now().duration_since(wait_start);
                timing.waited += elapsed;
                timing.overshoot += elapsed.saturating_sub(remaining);
                next
            }
            next => next,
        };
        let Ok(next) = next else {
            break;
        };
        match classify(next) {
            Request::Fast(candidate) => batch.push(candidate),
            Request::Full(candidate) => {
                pending.push_back(candidate);
                break;
            }
            Request::Cancelled => {}
        }
    }
    timing.elapsed = now().duration_since(start);
    (batch, timing)
}

#[cfg(test)]
#[path = "collection_tests.rs"]
mod tests;
