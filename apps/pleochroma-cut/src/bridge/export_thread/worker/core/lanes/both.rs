//! Running the remote and local shares of one export.

use super::{LaneSetup, RemoteLaneJob, SharedLanes, remote, run_local_batches};
use crate::bridge::export_thread::batch::{BatchEnd, LaneStop, StopOnPanic};
use crate::gui::thread_start::{refusal_sentence, start_scoped};
use glam::Vec3;
use std::{io, sync::atomic::Ordering, thread, time::Duration};

/// Runs the remote lane on a thread of its own beside the local one.
pub(super) fn run_both(
    setup: &LaneSetup<'_, '_>,
    shared: SharedLanes<'_>,
    job: &RemoteLaneJob<'_>,
    gpu_frac: &mut Option<f64>,
    (accum, gpu_accum): (&mut [Vec3], Option<&mut [Vec3]>),
    mut on_local_batch: impl FnMut(u32, &[Vec3], Option<&[Vec3]>),
) -> remote::RemoteLaneOutcome {
    thread::scope(|scope| {
        // A panic of the local lane leaves this closure before the scope joins the remote one,
        // which would otherwise trace the whole rest first.
        let _stop = StopOnPanic(shared.stop);
        let remote_thread = start_scoped("export-remote-lane", scope, || {
            remote::run_remote_lane(shared, job)
        })
        .map_err(|error| {
            let (outcome, note) = refused_lane(setup.run_local, &error);
            shared.remote_lane_done.store(true, Ordering::Release);
            if let Some(note) = note {
                setup.ctx.queue_cache_note(&note);
            }
            outcome
        });

        let local_failure = if setup.run_local {
            local_end(
                shared.stop,
                run_local_batches(
                    setup.ctx,
                    shared,
                    |traced| setup.claim_size(traced),
                    gpu_frac,
                    (accum, gpu_accum),
                    on_local_batch,
                ),
            )
        } else {
            // Nothing for the local lane to claim: this thread polls, so that the bar follows
            // the heartbeats and Cancel is seen.
            if let Ok(task) = &remote_thread {
                while !task.is_finished() {
                    on_local_batch(0, accum, gpu_accum.as_deref());
                    if setup.cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
            }
            None
        };

        let mut outcome = match remote_thread {
            Ok(task) => remote::outcome_of_join(task.join()),
            Err(outcome) => outcome,
        };
        // The local refusal is the export's failure unless the remote lane already failed.
        outcome.fatal = outcome.fatal.or(local_failure);
        outcome
    })
}

/// The local lane's failure, if it is one. It stops the remote lane, whose samples nobody needs
/// now.
pub(super) fn local_end(stop: LaneStop<'_>, end: BatchEnd) -> Option<String> {
    let failure = end.failure();
    if failure.is_some() {
        stop.abandon();
    }
    failure
}

/// The outcome and progress note when the remote lane cannot start.
pub(super) fn refused_lane(
    run_local: bool,
    error: &io::Error,
) -> (remote::RemoteLaneOutcome, Option<String>) {
    let sentence = refusal_sentence("The remote lane could not start", error);
    let (fatal, note) = if run_local {
        (None, Some(format!("{sentence} Rendering locally only.")))
    } else {
        (Some(sentence), None)
    };
    (remote::RemoteLaneOutcome { fatal, final_rate: None, capability: None }, note)
}
