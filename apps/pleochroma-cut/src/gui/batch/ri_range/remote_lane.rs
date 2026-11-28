//! The RI range batch's remote dispatchers and their failure policy, split from `engine.rs` (which
//! keeps the resolve, the store and the local lanes).
//!
//! `AppSettings::remote_batch_lanes` dispatchers run [`run_remote_lane`] at once over the batch's
//! one shared queue (`gui::batch::remote_dispatch`), each keeping one design's trace in flight on
//! the remote. A design is one request and one reply, never split between dispatchers. It is
//! either stored with the worker's range, handed to the local lanes (`return_to_local`), or
//! counted failed.
//!
//! Every remote shortfall is logged. Consecutive failures of the remote itself (no connection, a
//! refused handshake, a bad reply, a lost worker, a timeout) back off (1, 2, 4, 8 s) and the fifth
//! in a row parks the dispatcher for two minutes with one toast
//! ([`crate::gui::batch::remote_backoff`], as the preview batch does). The wait happens BEFORE a
//! design is claimed, so a failing remote never holds work hostage and, without a local lane to
//! take it (`RemoteOnly`), never pauses at all. A build the handshake refuses (one from before the
//! request existed) is just such a failing remote: its designs are traced locally.
//!
//! An error reply that refuses one design (`NO_RENDER_CAPACITY` of a coordinator whose workers are
//! all busy, which is over as soon as one is idle; `VALIDATION_FAILED`, an invalid request;
//! `TRACE_PANIC`, `UNSUPPORTED_REQUEST`; see
//! `super::remote::is_per_design_refusal`) is a [`RemoteStep::Refused`]. It hands the design to
//! the local lanes and is logged, but it neither advances the backoff nor shows the toast: the
//! remote answered, so it is not failing.

use super::engine::{
    LaneShared, Outcome, RemoteStep, account_outcome, panic_message, process_remote_entry,
    push_progress, update_remote,
};
use crate::{
    MainWindow,
    gui::batch::{
        remote_backoff::{REMOTE_WAIT_SLICE, RemoteBackoff, wait_unless},
        remote_dispatch::{DispatcherGroup, RemoteStatus},
    },
    settings::WorkerSettings,
};
use slint::Weak;
use std::{
    panic::{self, AssertUnwindSafe},
    sync::atomic::Ordering,
    time::Instant,
};
use tracing::{info, warn};

/// The toast shown once, when a dispatcher starts sitting a failing remote out.
const SIT_OUT_TOAST: &str = "Remote worker is failing every RI range request -- remote lane \
                             paused, computing locally (see pleochroma-cut.log)";

/// If the remote is in a backoff or sit-out window, waits it out -- before the caller claims
/// anything. Returns early on Cancel, and as soon as the shared pool is empty (the local lanes
/// took the rest), so a sit-out can never hold a finished batch open.
fn wait_out_failures(shared: &LaneShared<'_>, backoff: &RemoteBackoff) {
    let Some(delay) = backoff.wait_needed(Instant::now()) else {
        return;
    };
    wait_unless(delay, REMOTE_WAIT_SLICE, || {
        shared.cancel.load(Ordering::Relaxed) || shared.queue.shared_is_empty()
    });
}

/// Dispatches one claimed design to the remote.
///
/// A panic anywhere in the attempt counts as a shortfall of this one design. The design counts as
/// in flight on the remote from the moment its title is known (it resolved and is about to be
/// sent) until the attempt ends. A design that never resolved was never sent, so it never counts.
fn dispatch_design(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    worker: Option<&WorkerSettings>,
    entry_id: i64,
) -> RemoteStep {
    let mut on_remote = false;
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        process_remote_entry(shared.ctx, worker, entry_id, shared.cancel, |title| {
            on_remote = true;
            update_remote(shared.progress, |remote| remote.item_started(title));
            push_progress(ui_weak, shared);
        })
    }));
    if on_remote {
        update_remote(shared.progress, RemoteStatus::item_ended);
    }
    result.unwrap_or_else(|payload| {
        warn!(
            "Remote RI range dispatch panicked for entry {entry_id}: {}",
            panic_message(&*payload)
        );
        RemoteStep::Shortfall("the dispatch panicked".to_string())
    })
}

/// Records a remote shortfall: logs it, advances the backoff and shows the sit-out toast the
/// first time any dispatcher of the batch starts sitting the remote out (`fallback_to_local`
/// only: with no local lane to take the work, pausing would just idle the batch).
fn note_shortfall(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    backoff: &mut RemoteBackoff,
    entry_id: i64,
    why: &str,
    fallback_to_local: bool,
) {
    let retry_in = backoff.record_failure(Instant::now());
    warn!(
        entry_id,
        consecutive = backoff.consecutive_failures(),
        ?retry_in,
        "RI range remote lane: design not traced remotely ({why}); handed to the local lanes"
    );
    if fallback_to_local
        && backoff.sitting_out()
        && !shared.sit_out_toasted.swap(true, Ordering::Relaxed)
    {
        let _ = ui_weak.upgrade_in_event_loop(|ui| {
            crate::gui::show_toast(&ui, SIT_OUT_TOAST, "warning");
        });
    }
}

/// Whether `step` counts toward the remote's backoff: only the remote itself falling short does.
/// A refusal of one design (the remote answered) and a settled design never do.
const fn counts_against_remote(step: &RemoteStep) -> bool {
    matches!(step, RemoteStep::Shortfall(_))
}

/// Hands a design the remote did not trace to the local lanes' retry pile (`fallback_to_local`) or
/// counts it failed for good.
fn hand_off(shared: &LaneShared<'_>, entry_id: i64, fallback_to_local: bool) {
    if fallback_to_local {
        // Not tallied yet: a local lane retries this design and tallies it. It never goes
        // back to the shared pool (see `gui::batch::batch_queue`'s module doc).
        shared.queue.return_to_local(entry_id);
    } else {
        // `RemoteOnly`: no local fallback exists, so this failure is final.
        account_outcome(shared, Outcome::Failed);
    }
}

/// Settles a design the remote has dealt with: tallies what is final, and hands a shortfall or a
/// refusal to the local lanes' retry pile (`fallback_to_local`) or counts it failed for good.
fn settle_design(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    backoff: &mut RemoteBackoff,
    entry_id: i64,
    step: RemoteStep,
    fallback_to_local: bool,
) {
    match step {
        RemoteStep::Settled(outcome) => {
            if outcome == Outcome::Computed {
                let failures = backoff.consecutive_failures();
                if failures > 0 {
                    info!(recovered_after = failures, "RI range remote lane recovered");
                }
                backoff.record_success();
            }
            account_outcome(shared, outcome);
        }
        step @ RemoteStep::Shortfall(_) => {
            debug_assert!(counts_against_remote(&step));
            if let RemoteStep::Shortfall(why) = &step {
                note_shortfall(shared, ui_weak, backoff, entry_id, why, fallback_to_local);
            }
            hand_off(shared, entry_id, fallback_to_local);
        }
        RemoteStep::Refused(why) => {
            // No `record_failure`, no toast: the remote answered.
            warn!(
                entry_id,
                "RI range remote lane: design refused by the remote ({why}); handed to the local lanes"
            );
            hand_off(shared, entry_id, fallback_to_local);
        }
    }
}

/// Runs ONE remote dispatcher.
///
/// It claims fresh designs via `WorkQueue::claim_shared` only, never a requeued one (that pile is
/// reserved for the local lanes, see `gui::batch::batch_queue`), until the shared pool is empty or
/// the batch is cancelled. The batch runs `shared.remote_lane_total` of these at once. When the
/// LAST one ends, `dispatchers` raises `remote_lane_done` so the local lanes know no further
/// requeues are coming.
///
/// `worker` is `None` when none is configured (see `process_remote_entry`). `fallback_to_local` is
/// `true` only for `LiveComputeTarget::Both`; under `RemoteOnly` every shortfall is final and
/// tallied `failed`, never silently traced locally.
pub(super) fn run_remote_lane(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    worker: Option<&WorkerSettings>,
    fallback_to_local: bool,
    dispatchers: &DispatcherGroup<'_>,
) {
    // Declared first, so it drops LAST: after every `return_to_local` call below (all inside the
    // loop) and after the final progress push -- see `gui::batch::batch_queue`'s doc comment for
    // why the local lanes' own stop condition depends on that ordering.
    let _counted_out_on_drop = dispatchers.guard();
    update_remote(shared.progress, RemoteStatus::dispatcher_started);
    push_progress(ui_weak, shared);

    let mut backoff = RemoteBackoff::default();
    loop {
        if fallback_to_local {
            wait_out_failures(shared, &backoff);
        }
        if shared.cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(entry_id) = shared.queue.claim_shared() else {
            break;
        };
        let step = dispatch_design(shared, ui_weak, worker, entry_id);
        settle_design(
            shared,
            ui_weak,
            &mut backoff,
            entry_id,
            step,
            fallback_to_local,
        );
        push_progress(ui_weak, shared);
    }

    update_remote(shared.progress, RemoteStatus::dispatcher_ended);
    push_progress(ui_weak, shared);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Per-design refusals never advance the backoff or park the remote, however many come in a
    /// row; the remote itself failing does, and a settled design is no failure.
    #[test]
    fn only_the_remote_failing_counts_toward_the_backoff() {
        let now = Instant::now();
        let mut refused = RemoteBackoff::default();
        let mut failing = RemoteBackoff::default();
        for _ in 0..10 {
            let refusal = RemoteStep::Refused("no idle joined worker".to_string());
            if counts_against_remote(&refusal) {
                refused.record_failure(now);
            }
            let shortfall = RemoteStep::Shortfall("could not connect".to_string());
            if counts_against_remote(&shortfall) {
                failing.record_failure(now);
            }
        }
        assert_eq!(refused.consecutive_failures(), 0);
        assert!(!refused.sitting_out());
        assert!(
            refused.wait_needed(now).is_none(),
            "no wait before the next claim"
        );
        assert!(failing.sitting_out(), "ten failures park the remote");
        assert!(!counts_against_remote(&RemoteStep::Settled(
            Outcome::Computed
        )));
        assert!(!counts_against_remote(&RemoteStep::Settled(
            Outcome::Failed
        )));
    }
}
