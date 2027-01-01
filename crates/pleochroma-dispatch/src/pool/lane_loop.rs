//! One lane's claim / trace / merge / settle loop for a [`super::LanePool`] run.

use super::{
    LaneSlot, PoolEvent,
    epoch::{Claim, Epoch, Wake},
};
use crate::{ChunkResult, MergeError, RateModel, SampleRange, WorkerLane};
use glam::Vec3;
use pleochroma_net::messages::LostLight;
use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

/// What one chunk attempt amounted to after validation and merging.
struct Traced {
    /// Samples merged: the valid prefix, or `0` when the result was discarded.
    done: u32,
    /// The lane's own rate measurement, if it reported a usable one (finite and positive).
    rate: Option<f64>,
    error: Option<String>,
    elapsed: Duration,
}

impl Traced {
    /// A chunk of which nothing was merged, for `error`.
    const fn nothing(error: String, elapsed: Duration) -> Self {
        Self {
            done: 0,
            rate: None,
            error: Some(error),
            elapsed,
        }
    }
}

/// A traced and validated chunk that is still to be merged.
struct Chunk {
    done: u32,
    sum: Vec<Vec3>,
    lost: LostLight,
    rate: Option<f64>,
    error: Option<String>,
    elapsed: Duration,
}

/// What rendering one chunk left to do.
enum Render {
    /// Merge it.
    Ready(Chunk),
    /// Nothing to merge: the chunk is settled as it is.
    Settled(Traced),
}

/// How the merge of a chunk ended.
enum Merged {
    Traced(Traced),
    /// The highest waiter gives up its chunk to trace the missing frontier.
    GaveUp,
    /// The wait limit expired. Return the range without counting a lane failure.
    Expired,
}

/// How a lane's loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaneExit {
    /// Nothing left to claim, or cancelled; the lane is still counted in the roster.
    Finished,
    /// The lane already counted itself out of the roster (removal or retirement).
    Left,
}

/// What one lane contributed so far, for the event that ends it.
#[derive(Debug, Clone, Copy, Default)]
struct Share {
    chunks: u32,
    samples: u32,
}

impl Share {
    const fn add(&mut self, done: u32) {
        self.chunks = self.chunks.saturating_add(1);
        self.samples = self.samples.saturating_add(done);
    }
}

/// A lane reports its first wait at a frontier and then every this many.
pub(super) const DEFERRAL_LOG_EVERY: u32 = 50;

/// A chunk's run of consecutive waits at one frontier.
#[derive(Debug, Default)]
struct DeferralRun {
    frontier: u32,
    count: u32,
}

impl DeferralRun {
    /// Records a wait at `frontier` and returns the run length, this one included; a
    /// different frontier starts a new run.
    const fn note(&mut self, frontier: u32) -> u32 {
        if self.count == 0 || self.frontier != frontier {
            self.frontier = frontier;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        self.count
    }
}

/// Whether the `count`th wait of a run is one to report.
const fn report_deferral(count: u32) -> bool {
    count == 1 || count.is_multiple_of(DEFERRAL_LOG_EVERY)
}

/// What a lane does after a failed chunk.
enum AfterFailure {
    Retry,
    Stop,
    /// The lane is retired and has already counted itself out of the roster.
    Retired,
}

/// The panic message of a caught panic, for the event text.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic without a text".to_owned())
}

/// Whether `lane`'s resource is gone for good and another lane is left to carry on, in
/// which case the lane has counted itself out of the roster. Its unfinished chunk, if it
/// holds one, is for the caller to hand back.
///
/// [`WorkerLane::lost`] is caller code: a lane whose `lost` panics counts as lost.
fn lost_and_removed(epoch: &Epoch<'_>, lane: &dyn WorkerLane) -> bool {
    let lost = catch_unwind(AssertUnwindSafe(|| lane.lost())).unwrap_or(true);
    lost && epoch.roster.leave_unless_last()
}

/// The reason `lane` gives for a failure no retry can fix, if it gives one.
///
/// [`WorkerLane::fatal`] is caller code: a lane whose `fatal` panics gives no reason.
fn fatal_of(lane: &dyn WorkerLane) -> Option<String> {
    catch_unwind(AssertUnwindSafe(|| lane.fatal()))
        .ok()
        .flatten()
}

/// Whether `lane`'s owner wants its resource back and another lane is left to carry on, in
/// which case the lane has counted itself out of the roster.
///
/// [`WorkerLane::should_yield`] is caller code: a lane whose `should_yield` panics does not
/// yield. A run that is cancelled or has nothing left to claim ends the lane anyway.
fn yields(epoch: &Epoch<'_>, lane: &dyn WorkerLane) -> bool {
    if epoch.cancel.is_cancelled() {
        return false;
    }
    let asked = catch_unwind(AssertUnwindSafe(|| lane.should_yield())).unwrap_or(false);
    asked && epoch.roster.leave_unless_last()
}

/// Announces that the lane yielded its resource and leaves: no chunk is held, and nothing
/// counts toward retirement.
fn give_up_lane(epoch: &Epoch<'_>, index: usize, slot: &LaneSlot, share: Share) -> LaneExit {
    slot.left.store(true, Ordering::Relaxed);
    epoch.emit(PoolEvent::LaneYielded {
        lane: index,
        chunks: share.chunks,
        samples: share.samples,
    });
    LaneExit::Left
}

/// Announces that the lane was removed and leaves.
fn leave(epoch: &Epoch<'_>, index: usize, slot: &LaneSlot, share: Share) -> LaneExit {
    slot.left.store(true, Ordering::Relaxed);
    epoch.emit(PoolEvent::LaneRemoved {
        lane: index,
        chunks: share.chunks,
        samples: share.samples,
    });
    LaneExit::Left
}

/// Report a lane's error on a completed chunk or before removing the lane.
fn report_chunk_error(epoch: &Epoch<'_>, lane: usize, range: SampleRange, traced: Traced) {
    if let Some(error) = traced.error {
        epoch.emit(PoolEvent::ChunkError {
            lane,
            range,
            done: traced.done,
            error,
        });
    }
}

/// Runs lane `index` until nothing is left, the run is cancelled, or the lane is
/// retired or removed. See [`super::LanePool`] for the loop.
pub(super) fn run_lane(epoch: &Epoch<'_>, index: usize, slot: &LaneSlot) -> LaneExit {
    let lane: &dyn WorkerLane = &*slot.lane;
    epoch.emit(PoolEvent::LaneStarted { lane: index });
    let mut failures = 0u32;
    let mut share = Share::default();
    let mut retry = None;
    loop {
        let mut claim = if let Some(claim) = retry.take() {
            claim
        } else {
            if lost_and_removed(epoch, lane) {
                return leave(epoch, index, slot, share);
            }
            let Some(claim) = epoch.claim_sized(&slot.rate) else {
                break;
            };
            claim
        };
        if epoch.cancel.is_cancelled() {
            break;
        }
        // The lane may have been lost while it waited for the claim: no chunk for it.
        if lost_and_removed(epoch, lane) {
            claim.settle(0);
            return leave(epoch, index, slot, share);
        }
        let range = claim.range();
        let traced = match trace_chunk(epoch, index, lane, &mut claim) {
            Merged::Traced(traced) => traced,
            Merged::GaveUp => {
                retry = claim.exchange(epoch.want(&slot.rate));
                continue;
            }
            Merged::Expired => {
                claim.settle(0);
                continue;
            }
        };
        if traced.done > 0 {
            share.add(traced.done);
        }
        observe_rate(&slot.rate, range, &traced);
        if traced.done == range.samples() {
            claim.settle(traced.done);
            failures = 0;
            report_chunk_error(epoch, index, range, traced);
            if yields(epoch, lane) {
                return give_up_lane(epoch, index, slot, share);
            }
            continue;
        }
        // Whether a lost lane leaves is decided while its short chunk is still in flight:
        // every other lane with nothing to claim waits on that chunk and so is still in the
        // roster. Settled first, the requeued tail could be traced by another lane that then
        // finishes and leaves, and the lost lane would count itself the last one.
        let fatal = fatal_of(lane);
        let removed =
            fatal.is_none() && !epoch.cancel.is_cancelled() && lost_and_removed(epoch, lane);
        claim.settle(traced.done);
        if let Some(error) = fatal {
            epoch.fail_lane(error);
            break;
        }
        if removed {
            // `LaneRemoved` carries no error text: the lane's own words about the chunk
            // it was lost in go out as a `ChunkError` first.
            report_chunk_error(epoch, index, range, traced);
            return leave(epoch, index, slot, share);
        }
        if epoch.cancel.is_cancelled() {
            break;
        }
        // A chunk that delivered samples resets the streak: only chunks without progress
        // count as failures in a row.
        failures = if traced.done > 0 {
            0
        } else {
            failures.saturating_add(1)
        };
        match after_failure(epoch, index, slot, range, &traced, failures, share) {
            AfterFailure::Retry => {}
            AfterFailure::Stop => break,
            AfterFailure::Retired => return LaneExit::Left,
        }
    }
    epoch.emit(PoolEvent::LaneFinished {
        lane: index,
        chunks: share.chunks,
        samples: share.samples,
    });
    LaneExit::Finished
}

/// Folds a settled chunk into the lane's rate model. A short chunk's wall time is
/// dominated by however it failed (a liveness timeout, a refused connection), and a
/// complete chunk that carries an error is no clean sample either, so only a complete
/// chunk without an error -- or the lane's own steady-state measurement -- is evidence
/// of its throughput.
fn observe_rate(rate: &Mutex<RateModel>, range: SampleRange, traced: &Traced) {
    let clean = traced.done == range.samples() && traced.error.is_none();
    if traced.rate.is_none() && !clean {
        return;
    }
    rate.lock().unwrap_or_else(PoisonError::into_inner).observe(
        traced.done,
        traced.elapsed,
        traced.rate,
    );
}

/// Traces the claimed range on `lane`, validates the result and merges its prefix. A panic
/// in the lane or in the merge, an over-long `done`, or a buffer the merger refuses all
/// count as a chunk with nothing traced; a full parked budget makes the lane keep the
/// chunk and wait for the frontier (see the progress rule of [`super::LanePool`]). A merge that
/// can never succeed (an overlap, a range outside the merger's range, a panic inside the
/// merger) ends the whole run through [`Epoch::fail_run`]: tracing the range again would
/// only fail again.
///
/// The merged prefix is recorded on `claim` as soon as the merger accepted it.
fn trace_chunk(
    epoch: &Epoch<'_>,
    index: usize,
    lane: &dyn WorkerLane,
    claim: &mut Claim<'_>,
) -> Merged {
    match render(epoch, lane, claim.range()) {
        Render::Settled(traced) => Merged::Traced(traced),
        Render::Ready(chunk) => merge_chunk(epoch, (index, lane), claim, chunk),
    }
}

/// Traces `range` on `lane` and checks the result.
fn render(epoch: &Epoch<'_>, lane: &dyn WorkerLane, range: SampleRange) -> Render {
    let started = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| {
        lane.render_chunk(epoch.scene, range, epoch.cancel)
    }))
    .unwrap_or_else(|payload| {
        ChunkResult::failed(format!(
            "lane panicked while rendering a chunk: {}",
            panic_message(&*payload)
        ))
    });
    let elapsed = started.elapsed();
    let discarded = |error: String| Render::Settled(Traced::nothing(error, elapsed));
    let ChunkResult {
        sum,
        done,
        rate,
        error,
        lost,
    } = result;
    if done > range.samples() {
        return discarded(format!(
            "lane reported {done} samples for a {}-sample chunk; result discarded",
            range.samples()
        ));
    }
    if done == 0 {
        return Render::Settled(Traced {
            done: 0,
            rate: None,
            error,
            elapsed,
        });
    }
    if sum.len() != epoch.pixels {
        return discarded(format!(
            "lane returned {} pixels for a {}-pixel image; result discarded",
            sum.len(),
            epoch.pixels
        ));
    }
    if !lost.fits(u64::try_from(epoch.pixels).unwrap_or(u64::MAX)) {
        return discarded(format!(
            "lane reported {} failed solves in {} pixels of a {}-pixel image; result discarded",
            lost.solves, lost.pixels, epoch.pixels
        ));
    }
    Render::Ready(Chunk {
        done,
        sum,
        lost,
        // A rate that is not a number or not positive is no measurement.
        rate: rate.filter(|rate| rate.is_finite() && *rate > 0.0),
        error,
        elapsed,
    })
}

/// Offers `chunk` to the merger until it is merged, refused for good, given up under the
/// progress rule or the run is cancelled.
///
/// The merger lends every accepted chunk to [`WorkerLane::chunk_merged`] before it keeps
/// it, so the lane never has to hold a copy.
fn merge_chunk(
    epoch: &Epoch<'_>,
    (index, lane): (usize, &dyn WorkerLane),
    claim: &mut Claim<'_>,
    chunk: Chunk,
) -> Merged {
    let range = claim.range();
    let Chunk {
        done,
        sum,
        lost,
        rate,
        error,
        elapsed,
    } = chunk;
    let discarded = |error: String| Merged::Traced(Traced::nothing(error, elapsed));
    let mut deferrals = DeferralRun::default();
    let mut observe =
        |merged: &[Vec3]| epoch.contain(|| lane.chunk_merged(range, done, merged, lost));
    let mut attempt = catch_unwind(AssertUnwindSafe(|| {
        epoch
            .merger
            .try_add_observed(range.first_sample(), done, sum, &mut observe)
    }));
    loop {
        let refused = match attempt {
            Ok(Ok(total_done)) => {
                claim.record_merged(done);
                epoch.emit(PoolEvent::ChunkMerged {
                    lane: index,
                    range,
                    done,
                    total_done,
                    target: epoch.target,
                });
                return Merged::Traced(Traced {
                    done,
                    rate,
                    error,
                    elapsed,
                });
            }
            Ok(Err(refused)) => refused,
            Err(payload) => {
                let message = panic_message(&*payload);
                epoch.fail_run(format!("merging a chunk panicked: {message}"));
                return discarded(format!(
                    "merging a chunk panicked ({message}); result discarded"
                ));
            }
        };
        let Some(seen) = refused.deferred_frontier() else {
            if matches!(
                refused.error,
                MergeError::Overlap { .. } | MergeError::OutOfRange { .. }
            ) {
                epoch.fail_run(format!(
                    "the merge refused a chunk for good: {}",
                    refused.error
                ));
            }
            return discarded(format!("chunk discarded: {}", refused.error));
        };
        // A full parked budget is back-pressure from a slow frontier chunk, not a lane
        // fault: keep the chunk and wait for the frontier to move. After
        // `max_deferrals` waits at one frontier the lane gives the chunk back to the
        // cursor (the lane did nothing wrong): no failure, no pause and no step toward
        // retirement, so a slow frontier can never retire the lanes that wait for it.
        let waits = deferrals.note(seen);
        if waits > epoch.config.max_deferrals {
            return Merged::Expired;
        }
        if report_deferral(waits) {
            epoch.emit(PoolEvent::ChunkDeferred {
                lane: index,
                range,
                frontier: seen,
                total_done: epoch.merger.total(),
                deferrals: waits,
            });
        }
        match epoch.wait_for_frontier(seen, range.first_sample()) {
            Wake::GiveUp => return Merged::GaveUp,
            Wake::Cancelled => {
                return discarded(
                    "cancelled while the chunk waited for the merge frontier".to_owned(),
                );
            }
            Wake::Retry => {}
        }
        attempt = catch_unwind(AssertUnwindSafe(|| {
            epoch
                .merger
                .add_refused_observed(range.first_sample(), done, refused, &mut observe)
        }));
    }
}

/// Reports a failed chunk and decides whether the lane retries (after its pause),
/// stops, or is retired. `consecutive_failures` counts chunks without progress; `0` for a
/// chunk that delivered samples.
fn after_failure(
    epoch: &Epoch<'_>,
    index: usize,
    slot: &LaneSlot,
    range: SampleRange,
    traced: &Traced,
    consecutive_failures: u32,
    share: Share,
) -> AfterFailure {
    let returned = range.after_prefix(traced.done);
    let error = traced
        .error
        .clone()
        .unwrap_or_else(|| "chunk ended early".to_owned());
    if epoch.config.retires(consecutive_failures) {
        // Counted out at the decision, before the events: until the lane has left, the
        // roster still counts it, and another lane's removal check would then see two
        // lanes and remove itself, so the run could end with nobody left.
        slot.left.store(true, Ordering::Relaxed);
        epoch.roster.leave();
        epoch.emit(PoolEvent::LaneFailed {
            lane: index,
            error,
            returned,
            consecutive_failures,
            pause: None,
        });
        epoch.emit(PoolEvent::LaneRetired {
            lane: index,
            consecutive_failures,
            chunks: share.chunks,
            samples: share.samples,
        });
        return AfterFailure::Retired;
    }
    let pause = epoch.config.backoff(consecutive_failures);
    epoch.emit(PoolEvent::LaneFailed {
        lane: index,
        error,
        returned,
        consecutive_failures,
        pause: Some(pause),
    });
    if pause.is_zero() || epoch.pause(pause) {
        AfterFailure::Retry
    } else {
        AfterFailure::Stop
    }
}

#[cfg(test)]
mod tests;
