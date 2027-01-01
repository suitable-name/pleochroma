//! [`LiveLane`]: the live viewport's remote side for one [`LiveEpoch`] -- which chunk
//! to request next, how big, and what to do when one finishes, fails or is abandoned.
//!
//! Pure bookkeeping: no socket, no thread, no Slint. `gui::remote::orchestrator` owns
//! one `LiveLane` per settle and turns each [`ChunkRequest`] it hands out into one
//! `RenderRequest{first_sample, samples}` on the persistent worker connection, feeding
//! the connection's `Done`/`Failed` updates back in. That split is what lets the
//! drag-cancel, failure-reclaim and exact-count behaviour be unit-tested here without a
//! window or a worker (see `tests`).
//!
//! # Chunking
//!
//! Remote claims chunks from the epoch's shared cursor rather than reserving a fixed
//! `[0, N)` up front. Each chunk is sized to about [`LIVE_CHUNK_TARGET_SECS`] of the
//! worker's measured rate ([`ChunkPolicy::LIVE`]), so the first picture of a settle arrives
//! quickly. The next chunk is requested when the previous one's `Done` arrives; a slow worker
//! simply claims less, a fast one more, and nothing is claimed past the epoch's target.
//!
//! The worker idles from the end of one chunk until the next one reaches it: the chunk's
//! radiance travels back, is merged, and the next request travels out. A lane built with
//! [`LiveLane::with_chunk_growth`] (Remote Only, where no local tracer shares the epoch)
//! therefore doubles its chunk duration after every completed rate-sized chunk, up to a cap
//! that depends on the transfer mode ([`grown_chunk_secs`]). A drag still cancels the chunk
//! in flight at once, whatever its size.
//!
//! # Failure
//!
//! A failed chunk (worker error, dropped connection, liveness timeout) keeps its valid
//! prefix from a plain worker (a coordinator exposes its chunk only on verified success) and
//! returns the untraced remainder to the cursor's retry pile: the LOCAL tracer drains it
//! when a local lane exists (`LiveComputeTarget::Both`), and this lane itself claims it
//! again otherwise (`RemoteOnly`, where local is suspended). After
//! [`MAX_CONSECUTIVE_CHUNK_FAILURES`] failures in a row the lane gives up for this
//! epoch; a later settle starts a fresh epoch; when it may do so is decided by the tick
//! (`CoordinatorHealth`).

#[cfg(test)]
mod tests;

use crate::bridge::{
    remote::frame_accumulator::lent_remote_accumulator,
    sample_cursor::{ChunkEnd, LiveEpoch},
};
use pleochroma_dispatch::{ChunkPolicy, marginal_rate};
use pleochroma_net::{client::Accumulator, messages::TransferMode};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Target wall-clock length of one live remote chunk at the worker's measured rate: the
/// first rate-sized chunk of a settle, and every chunk of a lane without growth. The target
/// of [`ChunkPolicy::LIVE`], the one definition of the live view's chunk sizing.
pub const LIVE_CHUNK_TARGET_SECS: f64 = ChunkPolicy::LIVE.target.as_secs_f64();
/// The longest a growing chunk gets when the remote streams its progress while it renders
/// (`TransferMode::LiveProgressive`): the picture updates at the stream cadence anyway, so a
/// long chunk keeps the worker busy without making the view less live.
pub const LIVE_CHUNK_GROWN_SECS_STREAMED: f64 = 30.0;
/// The longest a growing chunk gets under `TransferMode::FinalOnly`, where a chunk's samples
/// reach the picture only when it ends: long enough that the idle gap at each chunk boundary
/// stops dominating, short enough that the picture still changes every few seconds.
pub const LIVE_CHUNK_GROWN_SECS_WHEN_FINISHED: f64 = 8.0;
/// Consecutive chunk failures after which the lane stops claiming for this epoch.
pub const MAX_CONSECUTIVE_CHUNK_FAILURES: u32 = 2;

/// The cap of a growing chunk (see the module doc comment) for a live view whose remote
/// sends its radiance with `mode`.
#[must_use]
pub const fn grown_chunk_secs(mode: TransferMode) -> f64 {
    match mode {
        TransferMode::FinalOnly => LIVE_CHUNK_GROWN_SECS_WHEN_FINISHED,
        TransferMode::LiveProgressive | TransferMode::DisplayOnly => LIVE_CHUNK_GROWN_SECS_STREAMED,
    }
}

/// One chunk to send: a `RenderRequest` covering `[first_sample, first_sample +
/// samples)` whose replies must be applied into `accumulator`.
pub struct ChunkRequest {
    /// The request id the chunk was claimed under.
    pub request_id: u32,
    /// First absolute sample index.
    pub first_sample: u32,
    /// Number of samples.
    pub samples: u32,
    /// The chunk's own fresh accumulator, also registered as the epoch's in-flight
    /// chunk so the display can fold in its streamed progress; not started: the connection
    /// starts it when it sends the request.
    pub accumulator: Arc<Mutex<Accumulator>>,
}

#[cfg(test)]
impl ChunkRequest {
    /// Starts the request on the accumulator, what the connection does.
    pub fn start(&self) {
        self.accumulator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .begin_request_for_range(self.request_id, self.first_sample, self.samples);
    }
}

/// What the caller should do after a failed chunk or an empty `DONE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkVerdict {
    /// Keep going: request the next chunk.
    Continue,
    /// Too many consecutive failures -- stop remote work for this epoch (and show one
    /// status note).
    GaveUp,
}

/// What the `DONE` of the chunk in flight means for the epoch.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoneOutcome {
    /// The traced samples count, all of the range or a prefix of it ([`ChunkEnd::is_complete`]).
    Merged(ChunkEnd),
    /// No sample came: a failed attempt, already counted, with what to do next.
    Empty(ChunkVerdict),
}

/// The lane's life cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaneState {
    /// Claiming and dispatching chunks.
    Active,
    /// Nothing left to claim; the last chunk (if any) finished.
    Exhausted,
    /// Stopped after [`MAX_CONSECUTIVE_CHUNK_FAILURES`] failures in a row.
    GaveUp,
    /// Dropped by a drag/scene change/release -- nothing may be merged any more.
    Abandoned,
}

/// Bookkeeping for the chunk currently on the wire.
struct InFlight {
    request_id: u32,
    dispatched_at: Instant,
    /// `(when, samples_done)` of the first progress report with real progress, the
    /// start point of the steady-state rate measurement (excludes connect/handshake).
    first_progress: Option<(Instant, u32)>,
}

/// Why a lane ended without finishing its work, and whether that was already reported.
#[derive(Default)]
struct LaneEnd {
    reason: Option<String>,
    noted: bool,
}

/// See the module doc comment.
pub struct LiveLane {
    epoch: Arc<LiveEpoch>,
    /// `true` for `LiveComputeTarget::Both`: a failed chunk's remainder is left to the
    /// local tracer, so this lane claims fresh samples only. `false` for `RemoteOnly`: the
    /// lane claims the retry pile of the cursor first and takes its own remainder again.
    local_lane: bool,
    /// "Final picture" live transfer: the remote sends finished
    /// display frames, never radiance, so the epoch is ONE request over the whole
    /// budget (display frames of separate requests would each show only their own
    /// samples) and nothing is merged -- see [`Self::display_only`].
    display_only: bool,
    rate: Option<f64>,
    /// The next rate-sized chunk's duration in seconds: [`LIVE_CHUNK_TARGET_SECS`], doubled
    /// after every completed rate-sized chunk up to [`Self::max_target_secs`].
    target_secs: f64,
    /// The cap of [`Self::target_secs`]: [`LIVE_CHUNK_TARGET_SECS`] (no growth) unless set
    /// by [`Self::with_chunk_growth`].
    max_target_secs: f64,
    coordinator: bool,
    consecutive_failures: u32,
    in_flight: Option<InFlight>,
    state: LaneState,
    /// The target a display-only lane claimed its request for; the last target set, for a
    /// lane that sends full data. `None` before either.
    last_target: Option<u32>,
    /// Why the lane ended for this epoch when that is not the normal end of the work (a frame
    /// that cannot travel as one message), and whether [`Self::take_end_note`] already handed
    /// the reason out.
    end: LaneEnd,
}

impl LiveLane {
    /// A lane for `epoch`. `local_lane` says whether a local tracer shares the epoch
    /// (see [`Self::local_lane`]'s field doc).
    #[must_use]
    pub const fn new(epoch: Arc<LiveEpoch>, local_lane: bool) -> Self {
        Self {
            epoch,
            local_lane,
            display_only: false,
            rate: None,
            target_secs: LIVE_CHUNK_TARGET_SECS,
            max_target_secs: LIVE_CHUNK_TARGET_SECS,
            coordinator: false,
            consecutive_failures: 0,
            in_flight: None,
            state: LaneState::Active,
            last_target: None,
            end: LaneEnd {
                reason: None,
                noted: false,
            },
        }
    }

    /// The reason the lane ended (`end_reason`), once: the first call after the lane ended gives
    /// the sentence to show, every later call `None`, so the note appears once per epoch.
    pub fn take_end_note(&mut self) -> Option<String> {
        if self.end.noted {
            return None;
        }
        let reason = self.end.reason.clone()?;
        self.end.noted = true;
        Some(reason)
    }

    /// The sentence that says why the lane ended without finishing its work, or `None`;
    /// [`Self::take_end_note`] hands it to the orchestrator once.
    #[cfg(test)]
    #[must_use]
    pub fn end_reason(&self) -> Option<&str> {
        self.end.reason.as_deref()
    }

    /// Lets the chunk duration double after every completed rate-sized chunk, up to
    /// `max_secs` (see the module doc comment). Meant for a lane no local tracer shares
    /// (`RemoteOnly`): with one, a long remote claim near the end of the epoch would leave the
    /// local tracer with nothing to trace while the remote finishes it.
    #[must_use]
    pub const fn with_chunk_growth(mut self, max_secs: f64) -> Self {
        self.max_target_secs = max_secs.max(LIVE_CHUNK_TARGET_SECS);
        self
    }

    /// Coordinator full-data chunks use `FinalOnly` to verify the whole range in one frame.
    /// Keep their growth consistent with when a complete image can be displayed.
    pub const fn set_coordinator_transfer(&mut self, coordinator: bool) {
        self.coordinator = coordinator;
        self.target_secs = self.target_secs.min(self.growth_limit());
    }

    const fn growth_limit(&self) -> f64 {
        if self.coordinator && !self.display_only {
            self.max_target_secs
                .min(LIVE_CHUNK_GROWN_SECS_WHEN_FINISHED)
        } else {
            self.max_target_secs
        }
    }

    /// A lane for a final-picture epoch: no local lane shares it,
    /// its one chunk claims the whole budget (up to `ChunkPolicy::LIVE.max_samples`, the
    /// per-request limit -- anything beyond stays untraced, local being paused), and a
    /// finished chunk ends the lane without merging anything (the display frames are
    /// the image). A failed chunk is retried whole, like any `RemoteOnly` chunk.
    #[must_use]
    pub const fn display_only(epoch: Arc<LiveEpoch>) -> Self {
        let mut lane = Self::new(epoch, false);
        lane.display_only = true;
        lane
    }

    /// Whether this lane asks for display frames -- see [`Self::display_only`].
    #[must_use]
    pub const fn is_display_only(&self) -> bool {
        self.display_only
    }

    /// The epoch this lane contributes to.
    #[must_use]
    pub const fn epoch(&self) -> &Arc<LiveEpoch> {
        &self.epoch
    }

    /// Updates a full-data budget without losing contributions. Returns `true`
    /// when final-picture transfer needs a fresh whole-image request instead:
    /// separate RGBA requests cannot be averaged into a converged image. A final-picture
    /// lane that has not claimed its request yet just takes the new target.
    pub fn set_target_samples(&mut self, target: u32) -> bool {
        if self.display_only {
            // The request on the wire covers one whole image; its target never changes.
            if let Some(claimed) = self.last_target {
                return claimed != target;
            }
            self.epoch.set_target_samples(target);
            return false;
        }
        let changed = self
            .last_target
            .replace(target)
            .is_some_and(|old| old != target);
        self.epoch.set_target_samples(target);
        if changed && self.state == LaneState::Exhausted {
            self.state = LaneState::Active;
        }
        false
    }

    /// The lane's current throughput estimate in samples/second.
    #[cfg(test)]
    #[must_use]
    pub const fn rate(&self) -> Option<f64> {
        self.rate
    }

    /// Whether the lane could dispatch a chunk right now (active, nothing in flight).
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.state == LaneState::Active && self.in_flight.is_none()
    }

    /// Whether the lane has permanently stopped (exhausted, gave up or abandoned) with
    /// nothing in flight.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.state != LaneState::Active && self.in_flight.is_none()
    }

    /// How many samples the next chunk covers, by [`ChunkPolicy::LIVE`]: the whole
    /// per-request ceiling for a display-only lane, the calibration size before any rate
    /// was measured, else the measured rate over the current chunk duration.
    fn chunk_want(&self) -> u32 {
        let policy = ChunkPolicy::LIVE;
        if self.display_only {
            return policy.max_samples;
        }
        let target = Duration::try_from_secs_f64(self.target_secs).unwrap_or(policy.target);
        let policy = policy.with_target(target);
        self.rate.map_or_else(
            || policy.first_chunk_samples(),
            |rate| policy.samples_for_rate(rate),
        )
    }

    /// Claims the next chunk under `request_id`, sized by [`ChunkPolicy::LIVE`]. A
    /// `RemoteOnly` lane claims through the cursor's retry pile first (the tail of its own
    /// failed chunk, in the bounded size), then fresh samples; a lane that shares the epoch
    /// with the local tracer claims fresh samples only, since the retry pile is the tracer's.
    /// Registers a fresh accumulator as the epoch's in-flight chunk. `None` when the lane is not idle or nothing is left to claim (the lane then
    /// becomes exhausted).
    pub fn next_chunk(&mut self, request_id: u32, now: Instant) -> Option<ChunkRequest> {
        if !self.is_idle() {
            return None;
        }
        self.last_target = Some(self.epoch.target_samples());
        let want = self.chunk_want();
        let claimed = if self.local_lane {
            self.epoch.claim_remote(want)
        } else {
            self.epoch.claim_local(want)
        };
        let Some(range) = claimed else {
            self.state = LaneState::Exhausted;
            return None;
        };
        let (first_sample, samples) = (range.first_sample(), range.samples());
        let (width, height) = self.epoch.dimensions();
        // The previous chunk's decoder and buffer are lent on.
        let lent = self.epoch.take_lent().unwrap_or_default();
        let accumulator = match lent_remote_accumulator(width, height, lent) {
            Ok(accumulator) => accumulator,
            Err(message) => {
                // A frame too large to travel as one message cannot be rendered remotely, at
                // any chunk size: the lane ends for this epoch and the claimed samples go back
                // to the cursor's retry pile, so a local tracer still renders every one of them.
                self.epoch.return_to_local(range);
                self.state = LaneState::Exhausted;
                let reason = format!("{message}. It renders on this computer.");
                tracing::warn!("{reason}");
                self.end.reason = Some(reason);
                return None;
            }
        };
        let accumulator = Arc::new(Mutex::new(accumulator));
        self.epoch.begin_chunk(range, Arc::clone(&accumulator));
        self.in_flight = Some(InFlight {
            request_id,
            dispatched_at: now,
            first_progress: None,
        });
        Some(ChunkRequest {
            request_id,
            first_sample,
            samples,
            accumulator,
        })
    }

    /// Records a `Frame`/`Progress` report for the in-flight chunk (rate measurement
    /// only). Ignored for any other request id.
    pub const fn observe_progress(&mut self, request_id: u32, samples_done: u32, now: Instant) {
        if let Some(f) = self.in_flight.as_mut()
            && f.request_id == request_id
            && f.first_progress.is_none()
            && samples_done > 0
        {
            f.first_progress = Some((now, samples_done));
        }
    }

    /// The in-flight chunk `request_id` finished (`Done`, not cancelled): merges it
    /// into the epoch, refreshes the rate estimate and resets the failure streak. A
    /// complete rate-sized chunk also grows the next one (see [`Self::with_chunk_growth`]).
    /// A short `Done` (fewer samples than assigned) still hands its remainder back like
    /// a failure would, without counting as one. A `Done` without any sample is
    /// [`DoneOutcome::Empty`]: it counts as a failed attempt. `None` if `request_id` is
    /// not the chunk in flight.
    #[must_use]
    pub fn chunk_done(&mut self, request_id: u32, now: Instant) -> Option<DoneOutcome> {
        let flight = self.take_in_flight(request_id)?;
        let end = self.epoch.finish_chunk()?;
        if self.display_only {
            // Nothing was summed (display frames carry no radiance): the request is
            // complete as far as this lane is concerned, and it never claims again.
            self.consecutive_failures = 0;
            self.state = LaneState::Exhausted;
            return Some(DoneOutcome::Merged(ChunkEnd {
                done: end.range.samples(),
                ..end
            }));
        }
        // A DONE that merged no sample proved nothing: the range goes
        // back to be claimed again and the attempt draws on the same bounded failure budget as
        // a failed chunk, so a worker answering empty DONEs can never be retried forever.
        if end.traced_nothing() {
            self.hand_back(end);
            return Some(DoneOutcome::Empty(self.count_failure()));
        }
        // The calibration chunk (sized before any rate was known) does not grow the next.
        let sized_by_rate = self.rate.is_some();
        if let Some(measured) = measured_rate(&flight, end.done, now) {
            // A light exponential blend: damps one noisy chunk, still tracks a real
            // change (another job starting on the worker) within a couple of chunks.
            let blended = self
                .rate
                .map_or(measured, |prev| prev.mul_add(0.5, measured * 0.5));
            self.rate = Some(blended);
        }
        if end.is_complete() {
            self.consecutive_failures = 0;
            if sized_by_rate {
                self.target_secs = (self.target_secs * 2.0).min(self.growth_limit());
            }
        } else {
            self.hand_back(end);
        }
        Some(DoneOutcome::Merged(end))
    }

    /// The in-flight chunk `request_id` was cut off by a live-remote suspension (live
    /// rendering paused, or an export/batch job starting -- see
    /// `gui::remote::orchestrator::tick::poll::suspend_live_remote`), confirmed by the
    /// worker's `DONE { cancelled: true }`: merges the chunk's valid prefix into the
    /// epoch and hands back any untraced remainder exactly like [`Self::chunk_done`],
    /// but -- unlike `chunk_done` -- touches neither [`Self::rate`] nor the
    /// consecutive-failure streak, since a worker cut off mid-chunk by a local pause
    /// says nothing about its throughput or reliability. The lane is left `Active` and
    /// idle either way (never `Exhausted`/`GaveUp` from this alone), ready for
    /// `resume_idle_lane` to continue it once allowed again. Not expected to be called
    /// for a [`Self::display_only`] lane -- that kind is abandoned outright on
    /// suspension instead, since its one request cannot be resumed mid-stream. `None`
    /// if `request_id` is not the chunk in flight (already superseded by an
    /// `abandon`).
    pub fn chunk_paused(&mut self, request_id: u32) -> Option<ChunkEnd> {
        self.take_in_flight(request_id)?;
        let end = self.epoch.finish_chunk()?;
        self.hand_back(end);
        Some(end)
    }

    /// The in-flight chunk `request_id` failed (worker error, transport error or
    /// liveness timeout): keeps its valid prefix, hands the remainder back (see the
    /// module doc comment) and decides whether to continue. `None` if `request_id` is
    /// not the chunk in flight.
    pub fn chunk_failed(&mut self, request_id: u32) -> Option<ChunkVerdict> {
        self.take_in_flight(request_id)?;
        if let Some(end) = self.epoch.finish_chunk() {
            self.hand_back(end);
        }
        Some(self.count_failure())
    }

    /// The chunk in flight was refused, not lost: nothing more is asked in this epoch.
    /// Keeps the valid prefix and hands the remainder back like [`Self::chunk_failed`], but
    /// counts no failure. `false` when `request_id` is not the chunk in flight.
    pub fn refuse(&mut self, request_id: u32) -> bool {
        if self.take_in_flight(request_id).is_none() {
            return false;
        }
        if let Some(end) = self.epoch.finish_chunk() {
            self.hand_back(end);
        }
        self.state = LaneState::GaveUp;
        true
    }

    /// Counts one failed attempt against the epoch's budget and decides whether to go on.
    const fn count_failure(&mut self) -> ChunkVerdict {
        self.consecutive_failures += 1;
        if self.consecutive_failures >= MAX_CONSECUTIVE_CHUNK_FAILURES {
            self.state = LaneState::GaveUp;
            return ChunkVerdict::GaveUp;
        }
        ChunkVerdict::Continue
    }

    /// The connection ended with the chunk in flight: its range is claimed again, without the
    /// samples that had arrived. `None` when nothing was in flight, or when the end is on its
    /// way.
    pub fn lose_chunk(&mut self) -> Option<ChunkVerdict> {
        if !self.epoch.has_chunk_streaming() {
            return None;
        }
        self.in_flight.take()?;
        let range = self.epoch.abandon_chunk()?;
        self.epoch.return_to_local(range);
        Some(self.count_failure())
    }

    /// Stops the lane for good WITHOUT merging the in-flight chunk (a drag, a scene
    /// change or any other release made it worthless). Returns the in-flight request
    /// id, which the caller should cancel on the wire.
    pub fn abandon(&mut self) -> Option<u32> {
        self.state = LaneState::Abandoned;
        self.epoch.abandon_chunk();
        self.in_flight.take().map(|f| f.request_id)
    }

    fn take_in_flight(&mut self, request_id: u32) -> Option<InFlight> {
        if self.state == LaneState::Abandoned {
            return None;
        }
        match &self.in_flight {
            Some(f) if f.request_id == request_id => self.in_flight.take(),
            _ => None,
        }
    }

    /// Returns a chunk's untraced tail to the cursor's retry pile (nothing for a chunk that
    /// finished completely): the local tracer drains it when one shares the epoch, else
    /// this lane claims it again ([`Self::next_chunk`]).
    fn hand_back(&self, end: ChunkEnd) {
        self.epoch.return_to_local(end.remainder());
    }
}

/// The chunk's steady-state throughput: [`marginal_rate`] from its first real progress report
/// to `now` when there is one with a usable span, else over the whole dispatch (which includes
/// connection latency and so errs slow -- the next chunk corrects it).
///
/// The whole-dispatch fallback is deliberately not [`marginal_rate`]: it has no
/// `MIN_RATE_SPAN` floor, so a fast worker whose calibration chunk ends within that span still
/// gets a rate and the next chunk is sized from it, instead of staying at the calibration size.
/// Only a chunk that traced nothing or took no time at all gives no rate.
fn measured_rate(flight: &InFlight, done: u32, now: Instant) -> Option<f64> {
    let steady = flight.first_progress.and_then(|(t0, s0)| {
        marginal_rate(done.saturating_sub(s0), now.saturating_duration_since(t0))
    });
    if steady.is_some() {
        return steady;
    }
    let span = now.saturating_duration_since(flight.dispatched_at);
    if done == 0 || span.is_zero() {
        return None;
    }
    Some(f64::from(done) / span.as_secs_f64())
}

/// Tests of [`LiveLane::chunk_paused`].
#[cfg(test)]
mod chunk_paused_tests {
    use super::*;
    use crate::bridge::sample_cursor::tests::apply_frame;

    fn t(ms: u64) -> Instant {
        static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *ORIGIN.get_or_init(Instant::now) + Duration::from_millis(ms)
    }

    /// A full chunk paused after it actually finished tracing everything still merges
    /// the whole thing, hands back nothing, and reports no remainder.
    #[test]
    fn a_fully_traced_chunk_paused_at_completion_merges_everything() {
        let epoch = Arc::new(LiveEpoch::new(1, 1, 100));
        let mut lane = LiveLane::new(Arc::clone(&epoch), true);
        let chunk = lane.next_chunk(1, t(0)).unwrap();
        chunk.start();
        apply_frame(
            &chunk.accumulator,
            1,
            chunk.first_sample,
            chunk.samples,
            2.0,
        );
        let end = lane.chunk_paused(1).expect("in flight");
        let remainder = end.remainder();
        assert!(remainder.is_empty(), "nothing is left untraced");
        assert_eq!(remainder.first_sample(), chunk.first_sample + chunk.samples);
        assert_eq!(epoch.remote_done(), chunk.samples);
    }

    /// The common case: cancelled mid-chunk. The valid prefix is merged, the untraced
    /// remainder is handed back to the local tracer (`local_lane: true`), and -- unlike
    /// `chunk_failed` -- nothing here counts as a failure: two pauses in a row must
    /// never give up the lane.
    #[test]
    fn a_chunk_paused_mid_flight_merges_the_prefix_and_hands_back_the_remainder() {
        let epoch = Arc::new(LiveEpoch::new(1, 1, 100));
        let mut lane = LiveLane::new(Arc::clone(&epoch), true);
        let chunk = lane.next_chunk(1, t(0)).unwrap();
        assert!(chunk.samples > 1, "need room for a partial trace");
        chunk.start();
        apply_frame(&chunk.accumulator, 1, chunk.first_sample, 1, 3.0);

        let end = lane.chunk_paused(1).expect("in flight");
        assert_eq!(end.done, 1);
        assert_eq!(epoch.remote_done(), 1, "the valid prefix was merged");
        assert!(lane.is_idle(), "left Active and idle, not GaveUp/Exhausted");

        for _ in 0..=MAX_CONSECUTIVE_CHUNK_FAILURES {
            let c = lane.next_chunk(2, t(10)).expect("still claimable");
            assert!(
                lane.chunk_paused(c.request_id).is_some(),
                "repeated pauses must never exhaust the failure budget"
            );
        }
        assert!(
            lane.is_idle(),
            "chunk_paused must never drive the lane to GaveUp"
        );
    }

    /// A stale/superseded request id (already abandoned, or from a different chunk)
    /// merges nothing and reports no chunk in flight.
    #[test]
    fn a_mismatched_request_id_is_a_no_op() {
        let epoch = Arc::new(LiveEpoch::new(1, 1, 100));
        let mut lane = LiveLane::new(Arc::clone(&epoch), true);
        let chunk = lane.next_chunk(1, t(0)).unwrap();
        assert!(lane.chunk_paused(chunk.request_id + 1).is_none());
        // The real in-flight chunk is untouched -- it can still be paused correctly.
        assert!(lane.chunk_paused(chunk.request_id).is_some());
    }
}
