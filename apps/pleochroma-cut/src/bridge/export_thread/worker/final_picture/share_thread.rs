//! The thread the viewer's share runs on beside the request, and the rates both sides deliver.

use super::super::core::LocalShareEnd;
use crate::{
    bridge::export_thread::remote::{
        self, FinalPictureStamp, record_share_arrival, record_split_rates,
    },
    gui::{
        background::CancelOnDrop,
        thread_start::{refusal_sentence, start_scoped},
    },
};
use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// The coordinator's rate, once its count says that its own `first` samples are done. A count
/// outside `first..=samples` is no measurement: it comes from another computer.
pub(super) fn coordinator_rate(
    remote_done: u32,
    first: u32,
    samples: u32,
    elapsed: Duration,
) -> Option<f64> {
    (first..=samples)
        .contains(&remote_done)
        .then(|| f64::from(first) / elapsed.as_secs_f64().max(1e-9))
}

/// The coordinator's rate after a finished picture: the measured one, else at least its samples
/// over the whole time. That lower bound never lowers the rate known from earlier pictures.
pub(super) fn coordinator_rate_after(
    measured: Option<f64>,
    known: Option<f64>,
    samples: u32,
    elapsed: Duration,
) -> Option<f64> {
    measured.or_else(|| {
        let bound = f64::from(samples) / elapsed.as_secs_f64().max(1e-9);
        Some(known.map_or(bound, |known| known.max(bound)))
    })
}

/// How the share's thread ended.
struct ShareRun {
    /// The time the trace took; `None` when its thread did not start.
    elapsed: Option<Duration>,
    /// The trace ran to its end, or its thread was refused: whether it came in time counts.
    due: bool,
    failure: Option<String>,
}

/// Runs `trace` on a thread beside `request` and records both rates, and whether a share that
/// was due came in time. A measurement that was finished before the picture counts as in time,
/// so a limit under the smallest share does not keep this computer out for good. `viewer` are
/// the reserved samples (`0` for a measurement), `samples` those of the whole picture, and
/// `done` counts what `trace` has finished. `stop` is raised when `request` returns, and also
/// when it panics.
pub(super) fn run_contribution(
    stamp: &FinalPictureStamp,
    (pixels, viewer, samples): (u32, u32, u32),
    done: &AtomicU32,
    stop: CancelOnDrop,
    trace: impl FnOnce() -> LocalShareEnd + Send,
    request: impl FnOnce(
        mpsc::Receiver<(Vec<glam::Vec3>, Duration)>,
    ) -> (remote::FinalPictureOutcome, Option<f64>),
    now: impl Fn() -> Instant + Sync,
) -> (remote::FinalPictureOutcome, Option<String>) {
    let (tx, rx) = mpsc::channel();
    let (outcome, remote_rate, share) = thread::scope(|scope| {
        let local_clock = &now;
        let local = start_scoped("final-picture-share", scope, move || {
            let started = local_clock();
            let end = trace();
            let elapsed = local_clock().saturating_duration_since(started);
            let (due, failure) = match end {
                LocalShareEnd::Done(sum) => {
                    let _ = tx.send((sum, elapsed));
                    (true, None)
                }
                LocalShareEnd::Stopped => (false, None),
                LocalShareEnd::Failed(reason) => (false, Some(reason)),
            };
            ShareRun {
                elapsed: Some(elapsed),
                due,
                failure,
            }
        });
        let (outcome, remote_rate) = request(rx);
        drop(stop); // raises the flag; a panic in `request` does the same while unwinding
        let share = match local {
            Ok(thread) => thread
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(error) => ShareRun {
                elapsed: None,
                due: true,
                failure: Some(refusal_sentence("The local lanes did not start", &error)),
            },
        };
        (outcome, remote_rate, share)
    });
    let picture_finished = matches!(outcome, remote::FinalPictureOutcome::Completed { .. });
    // A failed share delivered nothing, whatever it had counted.
    let finished = if share.failure.is_some() {
        0
    } else {
        done.load(Ordering::Relaxed)
    };
    let local_rate = share
        .elapsed
        .and_then(|elapsed| delivered_rate(finished, elapsed, picture_finished));
    record_split_rates(stamp, pixels, local_rate, remote_rate);
    // A refused measurement has traced nothing, so it says nothing about being in time.
    if share.due
        && (viewer > 0 || share.elapsed.is_some())
        && let remote::FinalPictureOutcome::Completed {
            reclaimed_samples, ..
        } = &outcome
    {
        let late = viewer > 0 && *reclaimed_samples > 0;
        record_share_arrival(stamp, viewer, samples, late);
    }
    (outcome, share.failure)
}

/// What this computer delivered per second: the finished samples over the time they took. Without
/// one it is 0 after a finished picture, and unknown after a request that ended early.
pub(super) fn delivered_rate(done: u32, elapsed: Duration, picture_finished: bool) -> Option<f64> {
    if done == 0 {
        return picture_finished.then_some(0.0);
    }
    (!elapsed.is_zero()).then(|| f64::from(done) / elapsed.as_secs_f64())
}
