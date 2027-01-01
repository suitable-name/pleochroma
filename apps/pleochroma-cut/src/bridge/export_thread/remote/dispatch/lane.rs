//! [`run_remote_lane`]: the remote lane's own claim/dispatch/merge loop for the whole
//! concurrent phase, what it does after each request and its consecutive-failure backoff.

use super::{
    super::{
        capability::{RemoteCapability, exceeds_pixel_cap},
        rate::{UNMEASURED_RATE, remote_claim_samples},
    },
    progress::RemoteProgress,
    run_batch::{BatchEnd, RemoteBatchOutcome, run_remote_batch},
};
use crate::bridge::{
    export_thread::{
        batch::{LaneStop, SharedLanes},
        sample_cursor::SampleCursor,
    },
    remote::frame_accumulator::remote_accumulator,
};
use pleochroma_dispatch::SampleRange;
use pleochroma_net::{SceneState, client::Accumulator};
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

/// Consecutive failed chunks before [`run_remote_lane`] pauses remote.
///
/// A single dropped connection is a transient blip; pausing on it would waste remote capacity.
pub(super) const MAX_CONSECUTIVE_REMOTE_FAILURES: u32 = 2;

/// The first pause once remote has failed [`MAX_CONSECUTIVE_REMOTE_FAILURES`] chunks in a row.
/// Each further consecutive failure doubles it, up to [`REMOTE_RETRY_BACKOFF_MAX`].
pub(super) const REMOTE_RETRY_BACKOFF_INITIAL: Duration = Duration::from_secs(15);
pub(super) const REMOTE_RETRY_BACKOFF_MAX: Duration = Duration::from_secs(120);

/// Pause length after `consecutive_failures` failed chunks in a row, once that count has
/// reached [`MAX_CONSECUTIVE_REMOTE_FAILURES`]: 15 s, 30 s, 60 s, then 120 s.
///
/// A failure never writes remote off while a local lane runs: it is offered work again when
/// the pause ends, and local keeps claiming during the pause, so only remote's share is
/// lost. Without a local lane the pauses come before the next attempt.
pub(in crate::bridge::export_thread::remote) fn remote_retry_backoff(
    consecutive_failures: u32,
) -> Duration {
    let doublings = consecutive_failures.saturating_sub(MAX_CONSECUTIVE_REMOTE_FAILURES);
    let scaled = REMOTE_RETRY_BACKOFF_INITIAL.saturating_mul(1u32 << doublings.min(8));
    scaled.min(REMOTE_RETRY_BACKOFF_MAX)
}

/// Sleeps for `total`, returning early with `false` the moment `stop` is raised or
/// `worth_it` says there is no point in waiting any longer. `true` means the full pause
/// elapsed.
pub(in crate::bridge::export_thread::remote) fn pause_remote_lane(
    worth_it: impl Fn() -> bool,
    stop: LaneStop<'_>,
    total: Duration,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < total {
        if stop.raised() || !worth_it() {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Whether a pause of the remote lane can still be followed by work.
///
/// Without a local lane the lane itself holds the rest, so an empty pool is no reason to stop.
pub(super) fn pause_is_worth_it(fallback_to_local: bool, cursor: &SampleCursor) -> bool {
    !fallback_to_local || !cursor.shared_pool_exhausted()
}

/// [`run_remote_lane`]'s result once its claim loop has permanently ended.
pub(in crate::bridge::export_thread) struct RemoteLaneOutcome {
    /// Why the render must fail: a panic of this lane, whose sums may be incomplete, or,
    /// without a local lane, a refusal, a picture too large to send, or
    /// `REMOTE_ONLY_ATTEMPTS` failures in a row. With a local lane every other fault only
    /// returns samples to it.
    pub(in crate::bridge::export_thread) fatal: Option<String>,
    /// The lane's best throughput estimate (samples/sec) when its claim loop ended. A
    /// multi-frame render passes it on as `AccumulationCarry::remote_rate`, so the next
    /// frame's lane starts from it instead of calibrating again.
    pub(in crate::bridge::export_thread) final_rate: Option<f64>,
    /// The coordinator as it is now, when it changed during the lane.
    pub(in crate::bridge::export_thread) capability: Option<RemoteCapability>,
}

/// What one remote lane needs to know about its worker and its job, beside the state it
/// shares with the local loop ([`SharedLanes`]).
#[derive(Clone, Copy)]
pub(in crate::bridge::export_thread) struct RemoteLaneJob<'a> {
    /// The worker's capability: where to connect and how big a request may be.
    pub(in crate::bridge::export_thread) capability: &'a RemoteCapability,
    /// The scene as it is sent to the worker.
    pub(in crate::bridge::export_thread) scene_state: &'a SceneState,
    /// Where the lane merges its finished chunks and posts its notes.
    pub(in crate::bridge::export_thread) progress: &'a RemoteProgress,
    /// Output width in pixels.
    pub(in crate::bridge::export_thread) width: u32,
    /// Output height in pixels.
    pub(in crate::bridge::export_thread) height: u32,
    /// The lane's starting throughput estimate (samples/sec).
    pub(in crate::bridge::export_thread) initial_rate: f64,
    /// `true` only for `Both`: whether a short chunk's remainder goes back to local, or
    /// the lane keeps it and sends it again (`RemoteOnly`).
    pub(in crate::bridge::export_thread) fallback_to_local: bool,
}

/// Runs the remote lane for the whole concurrent phase: claims a chunk sized from the current
/// rate estimate and the share of what is left (see [`remote_claim_samples`]), dispatches it via
/// [`run_remote_batch`], merges
/// the completed prefix into `job.progress`, and repeats until the cursor is empty, the export
/// is cancelled or the other lane failed it, the coordinator refuses the picture, or it fails
/// too often in a row (`RemoteOnly`).
///
/// # One `Accumulator` for all chunks
///
/// Each request empties it, so a chunk is added to `job.progress` before the next one starts.
/// A picture too large to travel is found before any samples are claimed.
///
/// # `fallback_to_local` and `remote_lane_done`
///
/// `job.fallback_to_local` is `true` only for `Both`. It decides whether a short chunk's
/// remainder goes back to local through `cursor.return_to_local`, or stays with the lane,
/// which sends it again (`RemoteOnly`): `REMOTE_ONLY_ATTEMPTS` failures in a row or a
/// refusal fail the render.
///
/// `lanes.remote_lane_done` is stored last, after every `return_to_local` call, because
/// `batch::run_local_batches` relies on that order to stop waiting for retries.
pub(in crate::bridge::export_thread) fn run_remote_lane(
    lanes: SharedLanes<'_>,
    job: &RemoteLaneJob<'_>,
) -> RemoteLaneOutcome {
    run_remote_lane_guarded(lanes, || {
        let accumulator = match remote_accumulator(job.width, job.height) {
            Ok(accumulator) => accumulator,
            Err(message) => return unsendable_frame_outcome(job, &message),
        };
        run_remote_lane_claim_loop(
            lanes,
            job,
            |claimed, _rate, capability| {
                dispatch_chunk(job, capability, claimed, lanes.stop, &accumulator)
            },
            |total| {
                pause_remote_lane(
                    || pause_is_worth_it(job.fallback_to_local, lanes.cursor),
                    lanes.stop,
                    total,
                )
            },
        )
    })
}

/// Stores `remote_lane_done` when dropped, so the flag is set on every way out of the lane,
/// a panic included. Without it a panicking claim loop would leave the local loop waiting
/// for a flag that never comes. A panic also abandons the render, before that store.
struct RemoteLaneDoneGuard<'a>(SharedLanes<'a>);

impl Drop for RemoteLaneDoneGuard<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.stop.abandon();
        }
        self.0.remote_lane_done.store(true, Ordering::Release);
    }
}

/// Runs `claim_loop`, abandons the render if it failed, then stores `remote_lane_done`. See
/// "`fallback_to_local` and `remote_lane_done`" on [`run_remote_lane`] for why that store must
/// be the LAST thing the lane does; the guard is created first, so it drops after everything
/// `claim_loop` did.
fn run_remote_lane_guarded(
    lanes: SharedLanes<'_>,
    claim_loop: impl FnOnce() -> RemoteLaneOutcome,
) -> RemoteLaneOutcome {
    let _done = RemoteLaneDoneGuard(lanes);
    let outcome = claim_loop();
    if outcome.fatal.is_some() {
        lanes.stop.abandon();
    }
    outcome
}

/// The lane's outcome from its thread's join result. A lane that panicked fails the export
/// with a message instead of being lost.
pub(in crate::bridge::export_thread) fn outcome_of_join(
    joined: thread::Result<RemoteLaneOutcome>,
) -> RemoteLaneOutcome {
    joined.unwrap_or_else(|_| RemoteLaneOutcome {
        fatal: Some(
            "The part of the export that talks to the coordinator stopped because of an internal \
             error."
                .to_string(),
        ),
        final_rate: None,
        capability: None,
    })
}

/// Runs one assignment and atomically hands off any retained prefix to the merged sums.
fn dispatch_chunk(
    job: &RemoteLaneJob<'_>,
    capability: &RemoteCapability,
    claimed: SampleRange,
    stop: LaneStop<'_>,
    chunk: &Arc<Mutex<Accumulator>>,
) -> RemoteBatchOutcome {
    let outcome = run_remote_batch(
        capability,
        job.scene_state.clone(),
        (claimed.first_sample(), claimed.samples()),
        (job.width, job.height),
        chunk,
        stop,
        &|samples| job.progress.note_running(samples),
    );
    merge_chunk(job.progress, chunk, outcome)
}

/// Adds the accepted samples to the progress. A picture that does not match its count is a
/// failed request of which nothing is accepted.
fn merge_chunk(
    progress: &RemoteProgress,
    chunk: &Mutex<Accumulator>,
    outcome: RemoteBatchOutcome,
) -> RemoteBatchOutcome {
    if progress.finish_chunk(chunk, outcome.accepted) {
        return outcome;
    }
    RemoteBatchOutcome {
        accepted: 0,
        end: BatchEnd::Failed("the pixels did not match the number of samples".to_owned()),
        rate: None,
    }
}

/// Claims from the shared pool until it is exhausted, the render is stopped or
/// [`LaneMemory::settle`] ends the lane. `wait` pauses and answers `false` when the lane
/// is to end instead.
fn run_remote_lane_claim_loop(
    lanes: SharedLanes<'_>,
    job: &RemoteLaneJob<'_>,
    mut dispatch: impl FnMut(SampleRange, f64, &RemoteCapability) -> RemoteBatchOutcome,
    mut wait: impl FnMut(Duration) -> bool,
) -> RemoteLaneOutcome {
    let SharedLanes {
        cursor,
        stop,
        local_rate,
        ..
    } = lanes;
    let mut memory = LaneMemory::new(job);
    let mut fatal = None;

    while !stop.raised() {
        let in_hand = memory.held.map_or(0, SampleRange::samples);
        // Until the local lane has measured itself, it counts as fast as the remote one.
        let beside = job
            .fallback_to_local
            .then(|| local_rate.get().unwrap_or(memory.rate));
        let claim_size = remote_claim_samples(
            memory.rate,
            memory.capability.coordinator,
            cursor.unclaimed().saturating_add(in_hand),
            beside,
        );
        let Some(claimed) = memory.next_range(cursor, claim_size) else {
            break;
        };
        let outcome = dispatch(claimed, memory.rate, &memory.capability);
        match memory.settle(claimed, outcome, cursor, job) {
            Next::Go => {}
            Next::Pause(pause) => {
                if !wait(pause) {
                    break;
                }
            }
            Next::End(message) => {
                fatal = message;
                break;
            }
        }
    }

    memory.give_back(cursor, job.fallback_to_local);
    RemoteLaneOutcome {
        fatal,
        final_rate: (memory.rate > 0.0).then_some(memory.rate),
        capability: memory.changed_capability(),
    }
}

/// The number of failures in a row that end a Remote Only lane, or the request of a Remote
/// Only picture.
pub(in crate::bridge::export_thread::remote) const REMOTE_ONLY_ATTEMPTS: u32 = 5;

/// What the cutter reads before a pause of `pause` that follows `failures` failures in a row.
pub(in crate::bridge::export_thread::remote) fn retry_note(
    failures: u32,
    message: &str,
    pause: Duration,
) -> String {
    format!(
        "The coordinator failed {failures} times in a row ({message}). Trying again in {} \
         seconds.",
        pause.as_secs()
    )
}

/// The changes of the coordinator's kind in a row that are no failure.
const FREE_BACKEND_CHANGES: u32 = 2;

/// What the lane remembers between two requests.
struct LaneMemory {
    /// The coordinator as the next request is shaped for it.
    capability: RemoteCapability,
    /// Whether `capability` differs from the one the lane started with.
    changed: bool,
    /// Changes of the coordinator's kind since the last finished chunk.
    changes: u32,
    /// The speed estimate in samples per second.
    rate: f64,
    /// Failures since the last finished chunk.
    failures: u32,
    /// Samples the lane took from the pool and still has to send.
    held: Option<SampleRange>,
}

/// What the lane does next. `End(Some(..))` fails the render.
#[derive(Debug, PartialEq)]
enum Next {
    Go,
    Pause(Duration),
    End(Option<String>),
}

impl LaneMemory {
    fn new(job: &RemoteLaneJob<'_>) -> Self {
        Self {
            capability: job.capability.clone(),
            changed: false,
            changes: 0,
            rate: job.initial_rate,
            failures: 0,
            held: None,
        }
    }

    fn changed_capability(&self) -> Option<RemoteCapability> {
        self.changed.then(|| self.capability.clone())
    }

    /// At most `want` samples from the front of what is held, else from the pool.
    fn next_range(&mut self, cursor: &SampleCursor, want: u32) -> Option<SampleRange> {
        let Some(held) = self.held else {
            return cursor.claim(want);
        };
        let count = want.min(held.samples());
        let front = SampleRange::new(held.first_sample(), count);
        let tail = held.after_prefix(count);
        self.held = (!tail.is_empty()).then_some(tail);
        front
    }

    /// Keeps `rest`. What is held already begins where `rest` ends, because the lane works
    /// through a range from the front.
    fn hold(&mut self, rest: SampleRange) {
        if rest.is_empty() {
            return;
        }
        self.held = self.held.map_or(Some(rest), |held| {
            SampleRange::new(rest.first_sample(), rest.samples() + held.samples())
        });
    }

    /// Hands what is held to the local lane, if there is one.
    fn give_back(&mut self, cursor: &SampleCursor, fallback_to_local: bool) {
        if fallback_to_local && let Some(held) = self.held.take() {
            cursor.return_to_local(held);
        }
    }

    /// What follows the request for `claimed` that ended with `outcome`.
    fn settle(
        &mut self,
        claimed: SampleRange,
        outcome: RemoteBatchOutcome,
        cursor: &SampleCursor,
        job: &RemoteLaneJob<'_>,
    ) -> Next {
        if let Some(measured) = outcome.rate {
            self.rate = measured;
        }
        let rest = claimed.after_prefix(outcome.accepted);
        let message = match outcome.end {
            BatchEnd::Complete => {
                self.failures = 0;
                self.changes = 0;
                return Next::Go;
            }
            BatchEnd::UserCancelled => return Next::End(None),
            BatchEnd::Refused(reason) => return self.refused(rest, &reason, job),
            BatchEnd::BackendChanged(found) => return self.adopt(*found, rest, cursor, job),
            BatchEnd::RemoteAborted => "it stopped the render without being asked".to_owned(),
            BatchEnd::Failed(message) => message,
        };
        self.failed(rest, &message, cursor, job)
    }

    /// The coordinator cannot do this picture: the local lane takes the rest, or the
    /// render fails.
    fn refused(&mut self, rest: SampleRange, reason: &str, job: &RemoteLaneJob<'_>) -> Next {
        if !job.fallback_to_local {
            return Next::End(Some(format!(
                "The coordinator cannot render this ({reason})."
            )));
        }
        self.hold(rest);
        job.progress.push_note(format!(
            "The coordinator cannot render this ({reason}). This computer renders the rest."
        ));
        Next::End(None)
    }

    /// Takes over the coordinator as it is now; nothing was sent, so `rest` is sent again.
    fn adopt(
        &mut self,
        found: RemoteCapability,
        rest: SampleRange,
        cursor: &SampleCursor,
        job: &RemoteLaneJob<'_>,
    ) -> Next {
        if exceeds_pixel_cap(job.width, job.height, &found) {
            let reason = format!("it now renders at most {} pixels", found.max_pixels);
            return self.refused(rest, &reason, job);
        }
        self.capability = found;
        self.changed = true;
        self.changes += 1;
        // A speed measured for the other kind says nothing.
        self.rate = UNMEASURED_RATE;
        if self.changes <= FREE_BACKEND_CHANGES {
            self.hold(rest);
            return Next::Go;
        }
        self.failed(rest, "its workers keep changing", cursor, job)
    }

    /// A request that failed and may work another time.
    fn failed(
        &mut self,
        rest: SampleRange,
        message: &str,
        cursor: &SampleCursor,
        job: &RemoteLaneJob<'_>,
    ) -> Next {
        self.failures += 1;
        let failures = self.failures;
        if job.fallback_to_local {
            cursor.return_to_local(rest);
            job.progress.push_note(format!(
                "The coordinator failed ({message}). This computer renders the remaining {} \
                 samples.",
                rest.samples()
            ));
            if failures < MAX_CONSECUTIVE_REMOTE_FAILURES {
                return Next::Go;
            }
            let pause = remote_retry_backoff(failures);
            job.progress.push_note(format!(
                "The coordinator failed {failures} times in a row. It gets work again in {} \
                 seconds; this computer goes on meanwhile.",
                pause.as_secs()
            ));
            return Next::Pause(pause);
        }
        self.hold(rest);
        if failures >= REMOTE_ONLY_ATTEMPTS {
            return Next::End(Some(format!(
                "The coordinator failed {failures} times in a row ({message}). Choose Local + \
                 Remote to let this computer finish such a render."
            )));
        }
        if failures == 1 {
            job.progress.push_note(format!(
                "The coordinator failed ({message}). The samples are sent again."
            ));
            return Next::Go;
        }
        let pause = remote_retry_backoff(failures);
        job.progress
            .push_note(retry_note(failures, message, pause));
        Next::Pause(pause)
    }
}

/// How the lane ends when its frame is too large to travel as one message (see
/// `remote_accumulator`), before any samples are claimed. Under `Both` the lane ends quietly
/// (a note says why); under `RemoteOnly` no local lane exists, so the export fails with the
/// reason.
fn unsendable_frame_outcome(job: &RemoteLaneJob<'_>, message: &str) -> RemoteLaneOutcome {
    let fatal = if job.fallback_to_local {
        job.progress.push_note(format!(
            "The coordinator cannot render this: {message}. This computer renders the picture \
             alone."
        ));
        None
    } else {
        Some(format!("The coordinator cannot render this: {message}."))
    };
    RemoteLaneOutcome {
        fatal,
        final_rate: None,
        capability: None,
    }
}

#[cfg(test)]
mod tests;
