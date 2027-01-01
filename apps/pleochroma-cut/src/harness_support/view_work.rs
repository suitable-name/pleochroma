//! Tracks work as it passes between the Solid preview workers and the window.

use std::sync::{Mutex, MutexGuard, PoisonError};

static WORK: Mutex<[usize; 3]> = Mutex::new([0; 3]);

fn lock() -> MutexGuard<'static, [usize; 3]> {
    WORK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One job being planned, drawn or handed to the window.
#[must_use = "keep the token alive while the work is in flight"]
pub struct ViewWork(usize);

impl ViewWork {
    fn new(index: usize) -> Self {
        lock()[index] += 1;
        Self(index)
    }

    pub fn planning() -> Self {
        Self::new(0)
    }

    pub fn drawing() -> Self {
        Self::new(1)
    }

    pub fn landing() -> Self {
        Self::new(2)
    }
}

impl Drop for ViewWork {
    fn drop(&mut self) {
        lock()[self.0] -= 1;
    }
}

/// Counts of plans, draws and deliveries that are in flight.
#[must_use]
pub fn working() -> (usize, usize, usize) {
    (*lock()).into()
}

/// Observes both gates while workers cannot acquire or release a work token.
/// A worker may post a request during this snapshot, but its source token stays live until
/// the snapshot ends. A new worker cannot clear a gate before it acquires a token.
#[cfg(any(test, feature = "ui-harness"))]
pub(super) fn with_queue(
    inspect: impl FnOnce() -> Option<&'static str>,
) -> (Option<&'static str>, [usize; 3]) {
    let work = lock();
    (inspect(), *work)
}

/// The facts needed to decide whether the Solid view is up to date.
#[derive(Clone, Copy, Default)]
pub struct ViewFacts {
    pub window: bool,
    pub queued: Option<&'static str>,
    pub planning: usize,
    pub drawing: usize,
    pub landing: usize,
    pub own_design: bool,
    pub planned: Option<u64>,
    pub live: Option<u64>,
}

/// Returns the first reason the Solid view has more work left.
#[must_use]
pub fn unsettled_reason(facts: &ViewFacts) -> Option<String> {
    if !facts.window {
        return Some("there is no window".into());
    }
    if let Some(job) = facts.queued {
        return Some(format!("a {job} job is queued"));
    }
    for (count, reason) in [
        (facts.planning, "the plan worker is working"),
        (facts.drawing, "the render worker is working"),
        (facts.landing, "a frame is about to land"),
    ] {
        if count > 0 {
            return Some(reason.into());
        }
    }

    if facts.own_design && let Some(live) = facts.live && facts.planned < Some(live) {
        let planned = facts.planned.map_or_else(|| "none".into(), |number| number.to_string());
        return Some(format!("the picture shows generation {planned}, the design is at {live}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_frame_keeps_the_view_unsettled() {
        let base = ViewFacts {
            window: true,
            own_design: true,
            planned: Some(5),
            live: Some(5),
            ..ViewFacts::default()
        };
        let cases = [
            (base, None),
            (ViewFacts { window: false, ..base }, Some("there is no window")),
            (ViewFacts { queued: Some("plan"), ..base }, Some("a plan job is queued")),
            (ViewFacts { planning: 1, ..base }, Some("the plan worker is working")),
            (ViewFacts { drawing: 2, ..base }, Some("the render worker is working")),
            (ViewFacts { landing: 1, ..base }, Some("a frame is about to land")),
            (ViewFacts { queued: Some("render"), planning: 1, drawing: 2, landing: 1, ..base }, Some("a render job is queued")),
            (ViewFacts { planning: 1, drawing: 2, landing: 1, ..base }, Some("the plan worker is working")),
            (ViewFacts { drawing: 2, landing: 1, ..base }, Some("the render worker is working")),
            (ViewFacts { planned: Some(4), ..base }, Some("the picture shows generation 4, the design is at 5")),
            (ViewFacts { planned: None, ..base }, Some("the picture shows generation none, the design is at 5")),
            (ViewFacts { planned: Some(6), ..base }, None),
            (ViewFacts { planned: Some(4), own_design: false, ..base }, None),
            (ViewFacts { live: None, ..base }, None),
            (ViewFacts {
                window: false,
                queued: Some("plan"),
                planning: 1,
                drawing: 2,
                landing: 1,
                planned: Some(4),
                ..base
            }, Some("there is no window")),
        ];
        for (facts, expected) in cases {
            assert_eq!(unsettled_reason(&facts).as_deref(), expected);
        }

        // Other Solid preview worker tests can run concurrently in a harness build.
        #[cfg(not(feature = "ui-harness"))]
        check_work_tokens();

        let (queued, _) = with_queue(|| {
            // Queue observation and token transition share a lock. A handoff may post to
            // another gate here, but it cannot retire its token before the returned counts.
            assert!(WORK.try_lock().is_err());
            Some("render")
        });
        assert_eq!(queued, Some("render"));
    }

    #[cfg(not(feature = "ui-harness"))]
    fn check_work_tokens() {
        use std::panic::catch_unwind;

        let constructors: [fn() -> ViewWork; 3] =
            [ViewWork::planning, ViewWork::drawing, ViewWork::landing];
        let counts = || <[_; 3]>::from(working());
        for (index, take) in constructors.into_iter().enumerate() {
            let first = take();
            let second = take();
            let mut expected = [0; 3];
            expected[index] = 2;
            assert_eq!(counts(), expected);
            drop(first);
            expected[index] -= 1;
            assert_eq!(counts(), expected);
            assert!(catch_unwind(move || {
                let _held = second;
                panic!("unwind through the work token");
            }).is_err());
            assert_eq!(counts(), [0; 3]);
        }
    }
}
