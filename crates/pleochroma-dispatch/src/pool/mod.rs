//! [`LanePool`]: N lanes rendering one image epoch against one [`SampleCursor`].
//!
//! The contract (run loop, waiting rule, panic rule, determinism, the retry piles, the
//! progress rule) is written on [`LanePool`], which is what the crate documents.

mod epoch;
mod feed;
mod lane_loop;
#[cfg(test)]
mod tests;

use crate::{CancelToken, ChunkPolicy, Merger, RateModel, SampleCursor, SampleRange, WorkerLane};
use epoch::{Contained, Epoch};
pub use feed::{LaneFeed, RunOver};
use pleochroma_net::SceneState;
use std::{
    fmt,
    num::NonZeroU32,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// The shortest backoff a [`PoolConfig`] keeps: 1 ms. A backoff of zero would make a
/// failing lane retry in a hot loop.
pub const MIN_BACKOFF: Duration = Duration::from_millis(1);

/// The default of [`PoolConfig::max_deferrals`]: 1200 waits of at least one poll interval
/// (25 ms) each, roughly half a minute of a frontier that is not advancing.
pub const DEFAULT_MAX_DEFERRALS: u32 = 1200;

/// The backoff doubles at most this many times: the pause is capped at `backoff_initial`
/// times 2^16 before it is capped at `backoff_max`.
const MAX_DOUBLINGS: u32 = 16;

/// Failure handling and chunk sizing for a [`LanePool`].
///
/// Build one with [`Self::new`] (or take [`Self::EXPORT`] / [`Self::INTERACTIVE`]): it
/// normalises the backoff. A struct literal that leaves the backoff out of order or at
/// zero is normalised the same way when the pause is computed ([`Self::backoff`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolConfig {
    /// How chunks are sized from each lane's rate.
    pub policy: ChunkPolicy,
    /// The number of consecutive failed chunks at which a lane starts pausing between
    /// attempts (`1`: pause after every failure). A single dropped connection is common
    /// enough that retrying at once is often right.
    ///
    /// A failed chunk is one that delivered no samples: a chunk that delivered some
    /// resets the count (the rate model already shrinks the chunks of such a lane).
    pub pause_after_failures: NonZeroU32,
    /// Consecutive failed chunks (see [`Self::pause_after_failures`]) after which a lane
    /// is retired until the end of the run; the next run offers it again. `None` never
    /// retires. Retirement is decided before the pause: a lane that retires does not pause
    /// first.
    pub retire_after_failures: Option<NonZeroU32>,
    /// The first pause; each further consecutive failure doubles it (at most 16 times).
    pub backoff_initial: Duration,
    /// The longest pause.
    pub backoff_max: Duration,
    /// How many times a lane waits for the merge frontier at one frontier, with a chunk
    /// the parked-bytes budget refused, before it gives the chunk back to the cursor. The
    /// give-up is no failure: the lane does not pause and it counts nothing toward
    /// retirement. Each wait lasts at most one poll interval (25 ms). `0` gives the chunk
    /// back at the first refusal.
    pub max_deferrals: u32,
}

/// `n` as a non-zero count (`1` for `0`), for the constants below.
const fn nonzero(n: u32) -> NonZeroU32 {
    match NonZeroU32::new(n) {
        Some(n) => n,
        None => NonZeroU32::MIN,
    }
}

/// The backoff pair a config really uses: `initial` at least [`MIN_BACKOFF`], `max` at
/// least `initial`.
const fn normalised_backoff(initial: Duration, max: Duration) -> (Duration, Duration) {
    let initial = if initial.as_nanos() < MIN_BACKOFF.as_nanos() {
        MIN_BACKOFF
    } else {
        initial
    };
    let max = if max.as_nanos() < initial.as_nanos() {
        initial
    } else {
        max
    };
    (initial, max)
}

impl PoolConfig {
    /// Offline export and tilt video: 22 s chunks, pauses from the 2nd consecutive
    /// failure (15 s doubling to 120 s), retire after 5. The lane retires at its 5th
    /// failure before it would pause, so the pauses a lane takes are 0, 15, 30 and 60 s.
    pub const EXPORT: Self = Self::new(
        ChunkPolicy::EXPORT,
        nonzero(2),
        Some(nonzero(5)),
        Duration::from_secs(15),
        Duration::from_secs(120),
        DEFAULT_MAX_DEFERRALS,
    );

    /// Interactive requests: 1.5 s chunks, a pause after every failure (250 ms, then
    /// 500 ms), retire after 3. The 3rd failure retires the lane before it would pause,
    /// so it pauses twice at most.
    pub const INTERACTIVE: Self = Self::new(
        ChunkPolicy::INTERACTIVE,
        nonzero(1),
        Some(nonzero(3)),
        Duration::from_millis(250),
        Duration::from_secs(2),
        DEFAULT_MAX_DEFERRALS,
    );

    /// A config with the backoff normalised: a zero or too small `backoff_initial` is
    /// raised to [`MIN_BACKOFF`], and `backoff_max` to at least `backoff_initial`.
    #[must_use]
    pub const fn new(
        policy: ChunkPolicy,
        pause_after_failures: NonZeroU32,
        retire_after_failures: Option<NonZeroU32>,
        backoff_initial: Duration,
        backoff_max: Duration,
        max_deferrals: u32,
    ) -> Self {
        let (backoff_initial, backoff_max) = normalised_backoff(backoff_initial, backoff_max);
        Self {
            policy,
            pause_after_failures,
            retire_after_failures,
            backoff_initial,
            backoff_max,
            max_deferrals,
        }
    }

    /// The pause after `consecutive_failures` failed chunks in a row: zero below
    /// [`Self::pause_after_failures`], then `backoff_initial` doubling per further
    /// failure (the doubling stops after 16 steps), capped at `backoff_max`.
    #[must_use]
    pub fn backoff(&self, consecutive_failures: u32) -> Duration {
        let first = self.pause_after_failures.get();
        if consecutive_failures < first {
            return Duration::ZERO;
        }
        let (initial, max) = normalised_backoff(self.backoff_initial, self.backoff_max);
        let doublings = (consecutive_failures - first).min(MAX_DOUBLINGS);
        initial.saturating_mul(1u32 << doublings).min(max)
    }

    /// Whether a lane with `consecutive_failures` failed chunks in a row is retired.
    #[must_use]
    pub fn retires(&self, consecutive_failures: u32) -> bool {
        self.retire_after_failures
            .is_some_and(|limit| consecutive_failures >= limit.get())
    }
}

/// Something that happened during a [`LanePool`] run. `lane` is the index
/// [`LanePool::add_lane`] returned.
///
/// Events are delivered on the lane threads, concurrently, in no global order. A lane ends
/// with exactly one of [`Self::LaneFinished`], [`Self::LaneRetired`] and
/// [`Self::LaneRemoved`] or [`Self::LaneYielded`] (the events that end a lane carry its
/// share); nothing is delivered for a lane after its ending event.
///
/// # The events of one lane
///
/// `lane` is the index [`LanePool::add_lane`] returned for a registered lane, and for a
/// lane a [`LaneFeed`] returned, `first_index + i` for the `i`th lane of that call. The
/// events of one lane come from that lane's own thread, in order: [`Self::LaneStarted`]
/// once, then per chunk the lane's [`Self::ChunkMerged`] (delivered after the merge, after
/// [`WorkerLane::chunk_merged`] and before the lane's next
/// [`WorkerLane::render_chunk`] call), [`Self::ChunkDeferred`], [`Self::ChunkError`] and
/// [`Self::LaneFailed`], and last the one ending event. A producer that keeps per-lane
/// state between `render_chunk` and the merge can rely on that order; the lane's
/// [`WorkerLane::chunk_merged`] is the place that sees the merged buffer itself.
///
/// The one lane that never gets [`Self::LaneStarted`] is a lane whose thread the system
/// refused to start: it never ran, and its [`Self::LaneFailed`] and [`Self::LaneRetired`]
/// are the only events it gets.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PoolEvent {
    /// The lane's thread started claiming work.
    LaneStarted {
        /// The lane.
        lane: usize,
    },
    /// A chunk's traced prefix was merged: progress.
    ChunkMerged {
        /// The lane.
        lane: usize,
        /// The chunk as claimed.
        range: SampleRange,
        /// How many of its samples were traced and merged (a prefix).
        done: u32,
        /// The exact merged total across all lanes after this chunk.
        total_done: u32,
        /// The run's target sample count.
        target: u32,
    },
    /// A finished chunk was refused because the merger's parked-bytes budget is full; the
    /// lane keeps it and offers it again once the frontier moves (see the progress rule
    /// of [`LanePool`]). Sent for a lane's first wait at a frontier and then after
    /// every `DEFERRAL_LOG_EVERY` waits (50), so a stalled frontier is visible. After
    /// [`PoolConfig::max_deferrals`] waits in a row at one frontier the lane gives the
    /// chunk back to the cursor and traces another range: that is no failure, so no
    /// [`PoolEvent::LaneFailed`] follows and nothing counts toward retirement.
    ChunkDeferred {
        /// The lane.
        lane: usize,
        /// The chunk as claimed.
        range: SampleRange,
        /// The merge frontier the chunk is waiting on.
        frontier: u32,
        /// Samples merged or parked so far across all lanes.
        total_done: u32,
        /// Consecutive waits of this lane at this frontier, this one included.
        deferrals: u32,
    },
    /// A lane reported an error with a chunk and the error is no failure of the lane's
    /// own schedule: either the chunk was merged completely (a worker lane whose
    /// connection broke right after the last frame, say; it counts as done and is no
    /// evidence of the lane's throughput), or the chunk ended short and the lane is lost
    /// ([`WorkerLane::lost`]) and removed, in which case this event comes just before
    /// [`Self::LaneRemoved`], which carries no text of its own.
    ChunkError {
        /// The lane.
        lane: usize,
        /// The chunk as claimed.
        range: SampleRange,
        /// How many of its samples were merged (all of them, unless the lane was lost
        /// in this chunk).
        done: u32,
        /// The lane's own error text.
        error: String,
    },
    /// A chunk ended short; its untraced tail went back to the cursor.
    LaneFailed {
        /// The lane.
        lane: usize,
        /// Why (the lane's own error text, or a pool-side reason; for a lane that panicked
        /// the panic message).
        error: String,
        /// The tail returned to the cursor for any lane.
        returned: SampleRange,
        /// Failed chunks in a row (chunks that delivered no samples), this one included;
        /// `0` for a chunk that delivered samples before it ended, which resets the count.
        consecutive_failures: u32,
        /// The pause the lane now takes (zero: it retries at once); `None` when it is being
        /// retired instead.
        pause: Option<Duration>,
    },
    /// The lane failed too often in a row and takes no more work this run (the next run
    /// offers it again). Ends the lane.
    LaneRetired {
        /// The lane.
        lane: usize,
        /// Failed chunks in a row.
        consecutive_failures: u32,
        /// Chunks it merged at least one sample from.
        chunks: u32,
        /// Samples it contributed.
        samples: u32,
    },
    /// The lane's resource is gone for good ([`WorkerLane::lost`]) and other lanes carry
    /// on: it left the epoch without a backoff or retirement. Whatever chunk it had
    /// in flight is already back on the cursor. Ends the lane.
    LaneRemoved {
        /// The lane.
        lane: usize,
        /// Chunks it merged at least one sample from.
        chunks: u32,
        /// Samples it contributed.
        samples: u32,
    },
    /// The lane gave its resource up between two chunks because its owner asked it to
    /// ([`WorkerLane::should_yield`]) and other lanes carry on. Not a failure: no chunk is in
    /// flight, nothing counts toward retirement, and the lane's samples stay merged. Ends the
    /// lane.
    LaneYielded {
        /// The lane.
        lane: usize,
        /// Chunks it merged at least one sample from.
        chunks: u32,
        /// Samples it contributed.
        samples: u32,
    },
    /// The lane stopped normally: nothing left to claim, or cancelled. Ends the lane.
    LaneFinished {
        /// The lane.
        lane: usize,
        /// Chunks it merged at least one sample from.
        chunks: u32,
        /// Samples it contributed.
        samples: u32,
    },
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
#[non_exhaustive]
pub enum PoolStatus {
    /// Every sample of the range was traced exactly once.
    Complete,
    /// The cancel token was raised; `missing` samples were not traced.
    Cancelled {
        /// Samples of the range not merged.
        missing: u32,
    },
    /// Every lane retired (or there were none) with `missing` samples untraced. A
    /// coordinator reports this to the viewer as a lost job.
    LanesExhausted {
        /// Samples of the range not merged.
        missing: u32,
    },
    /// The merge refused a chunk for good (it overlapped merged samples, lay outside the
    /// merger's range, or the merger panicked). The run was cancelled (the cancel token it
    /// was given is raised) and nothing was retried; the buffer holds what was merged
    /// until then. A coordinator reports this as an internal error.
    MergeFailed {
        /// What went wrong, for the log.
        error: String,
    },
    /// A lane gave a reason no retry can fix ([`WorkerLane::fatal`]: its backend refused the
    /// job itself, so every other backend would refuse it the same way). The run was
    /// cancelled like a failed merge and nothing was retried; the buffer holds what was
    /// merged until then. A coordinator reports it as the refusal of the job, not as a
    /// failure of its own merge.
    LaneRefused {
        /// The lane's own reason, for the log.
        error: String,
    },
}

/// [`LanePool::run_into_fed`] was handed a [`Merger`] built for a different image or range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergerMismatch {
    /// `scene.width * scene.height`.
    pub expected_pixels: usize,
    /// The range of the run.
    pub expected_range: SampleRange,
    /// The merger's pixel count.
    pub merger_pixels: usize,
    /// The range the merger was built for.
    pub merger_range: SampleRange,
    /// Samples the merger already held (a fresh merger holds none).
    pub merger_samples: u32,
}

impl fmt::Display for MergerMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "merger built for {} px over samples [{}, {}) holding {} samples, run needs a \
             fresh one for {} px over [{}, {})",
            self.merger_pixels,
            self.merger_range.first_sample(),
            self.merger_range.end(),
            self.merger_samples,
            self.expected_pixels,
            self.expected_range.first_sample(),
            self.expected_range.end()
        )
    }
}

impl std::error::Error for MergerMismatch {}

/// Why [`LanePool::run_into_fed`] refused to start a run: nothing was rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunRefused {
    /// The merger was built for a different image or range (see [`MergerMismatch`]).
    MergerMismatch(MergerMismatch),
    /// The pixel count of the image does not fit `usize`: it cannot be addressed.
    ImageTooLarge {
        /// The scene's width.
        width: u32,
        /// The scene's height.
        height: u32,
    },
}

impl From<MergerMismatch> for RunRefused {
    fn from(mismatch: MergerMismatch) -> Self {
        Self::MergerMismatch(mismatch)
    }
}

impl fmt::Display for RunRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MergerMismatch(mismatch) => mismatch.fmt(f),
            Self::ImageTooLarge { width, height } => write!(
                f,
                "an image of {width} x {height} pixels is too large to address"
            ),
        }
    }
}

impl std::error::Error for RunRefused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::MergerMismatch(mismatch) => Some(mismatch),
            Self::ImageTooLarge { .. } => None,
        }
    }
}

/// One registered lane and its rate model, which persists across runs.
struct LaneSlot {
    lane: Arc<dyn WorkerLane>,
    rate: Mutex<RateModel>,
    /// Whether the lane has left the roster of the current run (retired, removed or
    /// finished): the sum of the lanes' rates skips it. Cleared at the start of a run.
    left: AtomicBool,
}

impl LaneSlot {
    fn new(lane: Arc<dyn WorkerLane>, rate: RateModel) -> Self {
        Self {
            lane,
            rate: Mutex::new(rate),
            left: AtomicBool::new(false),
        }
    }

    fn has_left(&self) -> bool {
        self.left.load(Ordering::Relaxed)
    }
}

/// N lanes rendering one image epoch against one [`SampleCursor`], merging into one
/// [`Merger`].
///
/// Lanes and their rate models persist across runs, so a caller rendering many images of
/// one scene (a tilt video, successive coordinator jobs) calibrates each lane once.
///
/// A run takes `&mut self`: two runs of one pool cannot overlap (each lane is asked for
/// one chunk at a time), and the lanes a fed run added are moved into the pool when the
/// run ends.
///
/// # One run
///
/// [`Self::run_into_fed`] spawns one named scoped thread per lane
/// (`dispatch-lane-<index>`). Each lane loops:
///
/// 1. size a chunk from its own [`RateModel`] under the pool's [`ChunkPolicy`]
///    (a calibration chunk while uncalibrated; the tail of the run from the samples not
///    claimed yet);
/// 2. claim it from the epoch's cursor ([`SampleCursor::claim_any`]: a failed lane's
///    returned remainder first, lowest range first, fresh samples after);
/// 3. trace it with [`WorkerLane::render_chunk`];
/// 4. merge the valid prefix into the [`Merger`] and fold the measurement into its rate
///    model; the merger lends the accepted buffer to [`WorkerLane::chunk_merged`] before
///    it keeps it, and then [`PoolEvent::ChunkMerged`] is delivered;
/// 5. on a short chunk: requeue the untraced tail for any lane. A chunk that delivered
///    nothing counts as a failure in a row, backs the lane off, and retires it after
///    [`PoolConfig::retire_after_failures`]; a chunk that delivered samples resets that
///    count.
///
/// # The waiting rule
///
/// A lane with nothing to claim waits while any other lane still has a chunk in flight
/// (that chunk could fail and come back, and an idle lane takes over its tail); claims and
/// in-flight bookkeeping share one lock, so no lane can conclude "all done" between
/// another lane's claim and its bookkeeping. The run ends when every lane has exited:
/// all samples traced exactly once ([`PoolStatus::Complete`]), cancelled
/// ([`PoolStatus::Cancelled`]), or every lane retired with samples left
/// ([`PoolStatus::LanesExhausted`]).
///
/// # Panics in caller code
///
/// A lane that panics inside `render_chunk` is treated as a failed chunk with nothing
/// traced, and the panic message is part of the [`PoolEvent::LaneFailed`] text; the panic
/// does not take the pool down. The other caller code the pool runs is just as
/// contained: a panic in the `events` observer or in [`WorkerLane::chunk_merged`] is
/// caught (and reported once per run on stderr) and the run goes on, and a panic in
/// [`WorkerLane::lost`] counts as the lane being lost. A thread the system refuses to
/// spawn is a lane failure ([`PoolEvent::LaneFailed`] then [`PoolEvent::LaneRetired`]),
/// not a panic.
///
/// A merge that can never succeed (a chunk overlapping merged samples, a range outside
/// the merger's range, a panic inside the merger) is not a lane fault: retrying would
/// fail the same way. It cancels the run, which ends as [`PoolStatus::MergeFailed`].
///
/// # Determinism
///
/// The merger folds chunks in ascending `first_sample` order whichever lane traced them
/// and whenever they finished, so for a given partition of the range into chunks, and
/// given the own sum of each chunk, the merged buffer is bit-identical. Two things are
/// not: the partition itself (a timed [`ChunkPolicy`] cuts the range from measured rates;
/// [`ChunkPolicy::fixed`] makes it timing independent), and the sum of a chunk, which
/// depends on the backend that traced it: with lanes on different backends, which lane
/// traced which chunk changes the bits. A lane that joins late changes only which lane
/// traced which chunk.
///
/// # The retry pile
///
/// The pool runs every lane against one cursor and returns the untraced tail of a short
/// chunk with [`SampleCursor::requeue`], the pile [`SampleCursor::claim_any`] drains
/// before it hands out fresh samples, lowest range first, so the range at the merge
/// frontier is always the next one claimed. (The cursor's other pile,
/// [`SampleCursor::return_to_local`], belongs to the single-remote model of the desktop
/// and is never touched by a pool.) A failing lane cannot loop forever on its own range:
/// it backs off and is retired after a bounded number of failures in a row.
///
/// # A full parked-bytes budget
///
/// When the merger's [`ParkedBudget`](crate::ParkedBudget) refuses a finished chunk (a
/// stalled frontier chunk lets the others pile up), the lane keeps the chunk it traced,
/// waits for the merge frontier to move and offers the same buffer again: the chunk is
/// never traced twice for that. A worker lane's frame is already part of the job's memory
/// budget, so keeping the chunk costs no extra memory.
///
/// Progress rule: with kept chunks every lane could be waiting while the frontier range
/// lies unclaimed on the requeued pile, so when no lane is tracing and the frontier did
/// not move, the waiting lane that holds the highest range gives its chunk up (the range
/// goes back to the pile) and traces the frontier range, which the pile hands out first.
/// That is the first of two cases in which a traced chunk is thrown away. In the second,
/// a lane that waited [`PoolConfig::max_deferrals`] times at one frontier without any
/// progress gives the chunk back the same way, without a failure and without a step
/// toward retirement; a lane that merged a chunk (it delivered samples) starts its
/// streak again.
///
/// # Lanes joining and leaving a running epoch
///
/// [`Self::run_into_fed`] also polls a [`LaneFeed`] on a thread of its own and starts
/// every lane it returns at once, against the same cursor and merger. A lane whose
/// resource is gone for good ([`WorkerLane::lost`]) is removed ([`PoolEvent::LaneRemoved`])
/// as soon as its chunk is settled, its untraced tail already requeued, unless it is the
/// last lane running: the last one keeps going through the failure schedule, and only an
/// empty roster with samples left ends the run as [`PoolStatus::LanesExhausted`]. A lane
/// offered after the last lane has left is dropped unused. A lane that is lost while it
/// waits for a chunk to claim is removed before the chunk is handed to it.
///
/// # The merger of a run
///
/// The merger of a run is fresh and spans the run's range or a longer one that starts at
/// the same sample: the run traces its own range only, and the caller adds the rest of
/// the merger's range itself afterwards (a share traced elsewhere).
///
/// # How a lane ends
///
/// Every lane ends with exactly one of [`PoolEvent::LaneFinished`] (nothing left to
/// claim, or cancelled), [`PoolEvent::LaneRetired`] (too many failures in a row) or
/// [`PoolEvent::LaneRemoved`] (lost) or [`PoolEvent::LaneYielded`] (asked to give its
/// resource up between chunks, see [`WorkerLane::should_yield`]). All four carry `chunks` and `samples`, so every
/// lane reports its share exactly once. Retirement lasts one run: a later run on the
/// same pool offers the lane again.
pub struct LanePool {
    config: PoolConfig,
    /// A lane's position is its index.
    lanes: Vec<Arc<LaneSlot>>,
}

impl fmt::Debug for LanePool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.lanes.iter().map(|slot| slot.lane.name()).collect();
        f.debug_struct("LanePool")
            .field("config", &self.config)
            .field("lane_count", &self.lanes.len())
            .field("lanes", &names)
            .finish()
    }
}

impl LanePool {
    /// An empty pool.
    #[must_use]
    pub const fn new(config: PoolConfig) -> Self {
        Self {
            config,
            lanes: Vec::new(),
        }
    }

    /// Registers `lane` starting from `rate`, returning its index.
    pub fn add_lane(&mut self, lane: Arc<dyn WorkerLane>, rate: RateModel) -> usize {
        self.lanes.push(Arc::new(LaneSlot::new(lane, rate)));
        self.lanes.len() - 1
    }

    /// The pool's configuration.
    #[must_use]
    pub const fn config(&self) -> &PoolConfig {
        &self.config
    }

    /// How many lanes are registered (those a fed run added included).
    #[must_use]
    pub const fn lane_count(&self) -> usize {
        self.lanes.len()
    }

    /// Lane `lane`'s current rate model.
    #[must_use]
    pub fn rate(&self, lane: usize) -> Option<RateModel> {
        self.lanes
            .get(lane)
            .map(|slot| *slot.rate.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Renders `range` of `scene` with every lane, merging into the caller-owned
    /// `merger`, and polls `feed` while the run is going: every lane it returns joins the
    /// epoch at once (see [`LaneFeed`]) and ends with it. Lanes added this way are
    /// registered in the pool when the run ends, so [`Self::rate`] answers for them too and
    /// a later run offers them again. Without lanes of its own the run still ends as soon
    /// as no lane is running, however long `feed` could still deliver.
    ///
    /// Blocks until the run ends (see [`PoolStatus`]); `events` is called from the lane
    /// threads as things happen. `merger` must be fresh, built with
    /// `Merger::new(width * height, range)`, or over a longer range that starts at the
    /// same sample: the run traces `range` only, and the caller adds the rest of the
    /// merger's range itself afterwards (a share that was traced elsewhere).
    ///
    /// # Errors
    ///
    /// [`RunRefused::MergerMismatch`] when `merger` was built for another size, a range that
    /// does not start where `range` starts or ends before it does, or already holds samples,
    /// and [`RunRefused::ImageTooLarge`] when the pixel count of the image does not fit
    /// `usize`; nothing is rendered then.
    pub fn run_into_fed(
        &mut self,
        scene: &SceneState,
        range: SampleRange,
        merger: &Merger,
        cancel: &CancelToken,
        events: &(dyn Fn(PoolEvent) + Sync),
        feed: Option<&dyn LaneFeed>,
    ) -> Result<PoolStatus, RunRefused> {
        let expected_pixels = pixel_count(scene)?;
        let merger_samples = merger.total();
        if merger.pixel_count() != expected_pixels
            || !covers_from_start(merger.range(), range)
            || merger_samples != 0
        {
            return Err(RunRefused::MergerMismatch(MergerMismatch {
                expected_pixels,
                expected_range: range,
                merger_pixels: merger.pixel_count(),
                merger_range: merger.range(),
                merger_samples,
            }));
        }
        Ok(self.run_unchecked(scene, range, merger, cancel, events, feed))
    }

    fn run_unchecked(
        &mut self,
        scene: &SceneState,
        range: SampleRange,
        merger: &Merger,
        cancel: &CancelToken,
        events: &(dyn Fn(PoolEvent) + Sync),
        feed: Option<&dyn LaneFeed>,
    ) -> PoolStatus {
        let started = self.lanes.len();
        for slot in &self.lanes {
            slot.left.store(false, Ordering::Relaxed);
        }
        let contained = Arc::new(Contained::new());
        let epoch = Epoch {
            scene,
            cursor: SampleCursor::new(range.first_sample(), range.end()),
            merger,
            cancel,
            events,
            config: &self.config,
            target: range.samples(),
            pixels: merger.pixel_count(),
            sched: epoch::Sched::new(),
            lanes: Mutex::new(self.lanes.clone()),
            roster: epoch::Roster::new(started, Arc::clone(&contained)),
            fatal: Mutex::new(None),
            contained,
        };
        if !range.is_empty() {
            let epoch = &epoch;
            thread::scope(|scope| {
                for (index, slot) in self.lanes.iter().enumerate() {
                    feed::spawn_lane(scope, epoch, index, slot);
                }
                if let Some(feed) = feed {
                    // A thread the system refuses leaves the run without late lanes,
                    // which it can finish without.
                    drop(
                        thread::Builder::new()
                            .name("dispatch-feed".to_owned())
                            .spawn_scoped(scope, move || feed::feed_lanes(scope, epoch, feed)),
                    );
                }
            });
        }
        let fatal = epoch.take_fatal();
        self.lanes = epoch
            .lanes
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(status) = fatal {
            return status;
        }
        let missing = range.samples().saturating_sub(merger.total());
        if missing == 0 {
            PoolStatus::Complete
        } else if cancel.is_cancelled() {
            PoolStatus::Cancelled { missing }
        } else {
            PoolStatus::LanesExhausted { missing }
        }
    }
}

/// Whether a merger over `merger` can take a run over `run`: it starts at the same sample
/// and reaches at least as far. The part of the merger's range past the run is the
/// caller's: it adds a share traced elsewhere there once the run is complete.
const fn covers_from_start(merger: SampleRange, run: SampleRange) -> bool {
    merger.first_sample() == run.first_sample() && merger.end() >= run.end()
}

/// `width * height` of `scene`.
///
/// # Errors
///
/// [`RunRefused::ImageTooLarge`] when it does not fit `usize` (a 32-bit target).
fn pixel_count(scene: &SceneState) -> Result<usize, RunRefused> {
    let side = |side: u32| usize::try_from(side).unwrap_or(usize::MAX);
    pixels_or_refusal(side(scene.width), side(scene.height), scene)
}

/// `width * height` of the image `scene` describes, with `width` and `height` as `usize`.
///
/// # Errors
///
/// [`RunRefused::ImageTooLarge`], naming the scene's size, on overflow.
fn pixels_or_refusal(width: usize, height: usize, scene: &SceneState) -> Result<usize, RunRefused> {
    width.checked_mul(height).ok_or(RunRefused::ImageTooLarge {
        width: scene.width,
        height: scene.height,
    })
}
