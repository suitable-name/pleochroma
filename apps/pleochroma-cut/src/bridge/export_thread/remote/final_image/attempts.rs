//! The request of a picture that only the coordinator can render, sent again after a failure
//! with the attempts and pauses of the remote lane.

use super::{
    super::dispatch::{
        REMOTE_ONLY_ATTEMPTS, pause_remote_lane, remote_retry_backoff, retry_note,
    },
    FinalPictureOutcome,
};
use crate::bridge::export_thread::batch::LaneStop;
use std::{sync::atomic::AtomicBool, time::Duration};

/// What follows the request of a Remote Only picture.
#[derive(Debug, PartialEq, Eq)]
enum Again {
    /// The outcome stands.
    No,
    /// The request is sent again at once.
    Now,
    /// The request is sent again after the pause.
    After(Duration),
}

/// Only a failure is repeated; `failures` counts them in a row, this one included.
fn again(outcome: &FinalPictureOutcome, failures: u32) -> Again {
    if !matches!(outcome, FinalPictureOutcome::Failed(_)) || failures >= REMOTE_ONLY_ATTEMPTS {
        Again::No
    } else if failures == 1 {
        Again::Now
    } else {
        Again::After(remote_retry_backoff(failures))
    }
}

/// One picture that only the coordinator can render: a request that fails is sent again, as the
/// remote lane sends a chunk again. `told` gets one sentence before each further request.
/// `wait` answers `false` when the render was cancelled.
pub(in crate::bridge::export_thread) fn picture_with_retries(
    mut request: impl FnMut() -> FinalPictureOutcome,
    mut told: impl FnMut(String),
    mut wait: impl FnMut(Duration) -> bool,
) -> FinalPictureOutcome {
    let mut failures = 0;
    loop {
        let outcome = request();
        let FinalPictureOutcome::Failed(message) = &outcome else {
            return outcome;
        };
        failures += 1;
        match again(&outcome, failures) {
            Again::No => {
                return FinalPictureOutcome::Failed(format!(
                    "the coordinator failed {failures} times in a row ({message})"
                ));
            }
            Again::Now => told(format!(
                "The coordinator failed ({message}). The picture is asked for again."
            )),
            Again::After(pause) => {
                told(retry_note(failures, message, pause));
                if !wait(pause) {
                    return FinalPictureOutcome::Cancelled;
                }
            }
        }
    }
}

/// Sleeps for `total`; `false` as soon as `cancel` is raised.
pub(in crate::bridge::export_thread) fn cancellable_pause(
    cancel: &AtomicBool,
    total: Duration,
) -> bool {
    pause_remote_lane(
        || true,
        LaneStop {
            cancel,
            abandoned: &AtomicBool::new(false),
        },
        total,
    )
}
