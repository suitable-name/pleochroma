//! [`RateModel`]: one lane's throughput estimate, and [`ChunkPolicy`]: how a chunk is
//! sized from it.
//!
//! The contract (calibration, the single definition of the rules, staggered lanes) is
//! written on [`RateModel`] and [`ChunkPolicy`], which is what the crate documents.

use std::time::Duration;

#[cfg(test)]
mod tests;

/// Weight of a new measurement in the moving average: 0.3 new, 0.7 old, the same
/// blend the hybrid CPU/GPU split uses.
const DEFAULT_SMOOTHING: f64 = 0.3;

/// The first-chunk factor of a [`RateModel::staggered`] lane: half a chunk, so two lanes
/// of one worker end up half a chunk apart.
const STAGGER_SCALE: f64 = 0.5;

/// The worker's per-request cap: a chunk sent to a worker must never be larger, or the
/// worker rejects the whole request.
///
/// The single definition; the worker's request validation re-exports it as
/// `MAX_SAMPLES_PER_REQUEST`, so this is the one number a request's sample count is held to;
/// the test `the_chunk_ceiling_is_the_workers_request_ceiling` pins its value.
pub const DEFAULT_MAX_CHUNK_SAMPLES: u32 = 65_536;

/// The shortest span [`marginal_rate`] accepts: 50 ms.
///
/// Two progress reports that arrive back to back (microseconds apart) say nothing about
/// throughput, and a rate computed from them would be adopted outright by an
/// uncalibrated lane.
pub const MIN_RATE_SPAN: Duration = Duration::from_millis(50);

/// Throughput in samples per second: `delta_samples` traced over `elapsed`. `None`
/// when nothing was traced or the span is shorter than [`MIN_RATE_SPAN`], so a
/// degenerate measurement never reaches a [`RateModel`].
///
/// Every lane that measures a rate between two progress reports uses this one function.
#[must_use]
pub fn marginal_rate(delta_samples: u32, elapsed: Duration) -> Option<f64> {
    if elapsed < MIN_RATE_SPAN {
        return None;
    }
    rate_over(delta_samples, elapsed)
}

/// `delta_samples` over `elapsed`, without the minimum span: for the wall time of a whole
/// chunk, which is a real measurement however short it was. `None` for no samples or a
/// zero span.
fn rate_over(delta_samples: u32, elapsed: Duration) -> Option<f64> {
    if delta_samples == 0 {
        return None;
    }
    let secs = elapsed.as_secs_f64();
    if secs <= 0.0 {
        return None;
    }
    Some(f64::from(delta_samples) / secs)
}

/// How chunks are sized for a [`crate::LanePool`] run.
///
/// # One definition of the rules
///
/// [`marginal_rate`], [`ChunkPolicy`] and its presets are the single definitions of the
/// rate and sizing rules. Their users are the pool ([`crate::LanePool`]), the worker's
/// lane that measures a request's progress ([`marginal_rate`]), and the desktop: its export
/// and live-view lanes use the presets and re-export [`DEFAULT_MAX_CHUNK_SAMPLES`] as their
/// own ceilings, and its sizing of live-view chunks and its rate measurement use the same
/// functions ([`Self::samples_for_rate`], [`Self::tail_aware_samples`], [`marginal_rate`],
/// [`RateModel`]) instead of a copy of the rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkPolicy {
    /// Target wall-clock duration of one chunk. Long enough that per-request overhead
    /// (handshake, upload, the final transfer) is negligible against it; short enough
    /// that a slow lane never holds the tail of the image hostage while every other
    /// lane idles.
    pub target: Duration,
    /// Floor for a rate-sized chunk: a zero, tiny or non-finite rate must not collapse
    /// the chunk to something overhead dominates.
    pub min_samples: u32,
    /// Ceiling for any chunk ([`DEFAULT_MAX_CHUNK_SAMPLES`] for remote workers).
    pub max_samples: u32,
    /// Size of an uncalibrated lane's first chunk (see "Initial guess" on [`RateModel`]).
    pub calibration_samples: u32,
}

impl ChunkPolicy {
    /// Offline export and tilt video: about 22 s per chunk, a 32-sample floor (below that
    /// a remote round trip costs more than it saves), an 8-sample calibration probe.
    ///
    /// Used by the pool of the worker's coordinator and by the desktop's export lane for a
    /// plain remote worker.
    pub const EXPORT: Self = Self {
        target: Duration::from_secs(22),
        min_samples: 32,
        max_samples: DEFAULT_MAX_CHUNK_SAMPLES,
        calibration_samples: 8,
    };

    /// [`Self::EXPORT`] for a peer that is itself a coordinator: about 90 s per chunk. A
    /// coordinator cuts each request into chunks of its own, so a long request costs the
    /// asking side no responsiveness, and the fixed cost of a request (connection, scene
    /// upload, job set-up, final transfer) is paid once per 90 s instead of once per 22 s.
    ///
    /// Used by the desktop's export lane.
    pub const COORDINATOR_EXPORT: Self = Self {
        target: Duration::from_secs(90),
        ..Self::EXPORT
    };

    /// The desktop's live view: about 1.5 s per chunk, a 2-sample floor (per-request
    /// overhead dominates below that), an 8-sample first chunk. A growing live chunk
    /// uses [`Self::with_target`] for its longer durations.
    pub const LIVE: Self = Self {
        target: Duration::from_millis(1500),
        min_samples: 2,
        max_samples: DEFAULT_MAX_CHUNK_SAMPLES,
        calibration_samples: 8,
    };

    /// Interactive (live-view) requests: about 1.5 s per chunk so progress arrives
    /// often, single-sample floor and calibration.
    pub const INTERACTIVE: Self = Self {
        target: Duration::from_millis(1500),
        min_samples: 1,
        max_samples: DEFAULT_MAX_CHUNK_SAMPLES,
        calibration_samples: 1,
    };

    /// Every chunk (calibration included) is exactly `samples` long, whatever the rate.
    /// The chunk partition of a run is then independent of timing (see
    /// [`crate::Merger`]'s determinism notes). `0` is treated as `1`.
    #[must_use]
    pub const fn fixed(samples: u32) -> Self {
        let samples = if samples == 0 { 1 } else { samples };
        Self {
            target: Duration::ZERO,
            min_samples: samples,
            max_samples: samples,
            calibration_samples: samples,
        }
    }

    /// This policy with another target duration (for a chunk that grows while a view
    /// settles).
    #[must_use]
    pub const fn with_target(self, target: Duration) -> Self {
        Self { target, ..self }
    }

    /// The chunk size for a lane measured at `rate` samples per second: `rate *
    /// target`, rounded, clamped to `[min_samples, max_samples]`; `min_samples` for a
    /// non-finite or non-positive rate. Never `0`.
    #[must_use]
    pub fn samples_for_rate(&self, rate: f64) -> u32 {
        self.clamp_samples(rate * self.target.as_secs_f64())
    }

    /// `samples` multiplied by `scale`, rounded and clamped to `[min_samples,
    /// max_samples]` exactly like [`Self::samples_for_rate`]; `min_samples` for a
    /// non-finite product. Never `0`.
    #[must_use]
    pub(crate) fn scaled_samples(&self, samples: u32, scale: f64) -> u32 {
        self.clamp_samples(f64::from(samples) * scale)
    }

    /// `wanted` rounded to a whole chunk size inside `(min, max)` (see [`Self::bounds`]);
    /// `min` for a non-finite or too-small value, `max` for a too-large one.
    fn clamp_samples(&self, wanted: f64) -> u32 {
        let (min, max) = self.bounds();
        if !wanted.is_finite() || wanted < f64::from(min) {
            return min;
        }
        if wanted >= f64::from(max) {
            return max;
        }
        // `wanted` is finite and inside [min, max) here: a `Duration` of that many seconds
        // is the rounded value's whole part, rounded up from half a second.
        let rounded = Duration::try_from_secs_f64(wanted).map_or(min, |whole| {
            let half_up = u64::from(whole.subsec_nanos() >= 500_000_000);
            u32::try_from(whole.as_secs() + half_up).unwrap_or(max)
        });
        rounded.clamp(min, max)
    }

    /// `(min, max)` with both at least `1` and `min <= max`.
    fn bounds(&self) -> (u32, u32) {
        let max = self.max_samples.max(1);
        (self.min_samples.clamp(1, max), max)
    }

    /// The first chunk of an uncalibrated lane, clamped to `[1, max_samples]`.
    #[must_use]
    pub fn first_chunk_samples(&self) -> u32 {
        self.calibration_samples.clamp(1, self.bounds().1)
    }

    /// Tail-aware, share-aware chunk size for a lane measured at `rate`, given the
    /// samples of the run not claimed yet, `remaining` (the pool passes
    /// [`crate::SampleCursor::unclaimed`]: what other lanes hold in flight is already
    /// theirs and not counted), and `sum_rates`, the sum of the current rate (guess or
    /// estimate) of every lane still on the roster:
    ///
    /// ```text
    /// want = min(rate * target_secs, ceil(remaining * rate / sum_rates))
    /// ```
    ///
    /// clamped to `[min_samples, max_samples]` exactly like [`Self::samples_for_rate`].
    /// The first term is the plain target-duration chunk; the second is this lane's
    /// proportional share of what is left. Taking the smaller keeps ordinary sizing
    /// unchanged while samples are plentiful (the share term is then far larger) and
    /// only shrinks the last few chunks of a run. Without it a slow lane could claim an
    /// oversized slice of a small tail and leave a fast lane idle, waiting for a chunk in
    /// flight, while that chunk runs.
    ///
    /// Falls back to plain [`Self::samples_for_rate`] when `remaining` is `0` or
    /// `sum_rates` is non-finite/non-positive (a single lane's `sum_rates` is its own
    /// `rate`, so this only ever changes anything once `remaining` gets small relative
    /// to that lane's own target-duration chunk -- exactly the run's tail).
    #[must_use]
    pub fn tail_aware_samples(&self, rate: f64, remaining: u32, sum_rates: f64) -> u32 {
        let by_target = self.samples_for_rate(rate);
        if remaining == 0 || !sum_rates.is_finite() || sum_rates <= 0.0 {
            return by_target;
        }
        let share = (f64::from(remaining) * rate / sum_rates).ceil();
        if !share.is_finite() {
            return by_target;
        }
        let (min, max) = self.bounds();
        let share_samples = if share <= 0.0 {
            min
        } else if share >= f64::from(max) {
            max
        } else {
            // `share` is a whole number in (0, max) here (it was `ceil`ed), so the whole
            // seconds of a `Duration` of that length are its value; any fraction would be
            // cut off, never rounded up.
            let truncated = Duration::try_from_secs_f64(share)
                .map_or(min, |whole| u32::try_from(whole.as_secs()).unwrap_or(max));
            truncated.clamp(min, max)
        };
        by_target.min(share_samples).max(min)
    }
}

/// One lane's throughput estimate in samples per second.
///
/// # Calibration
///
/// 1. **Initial guess.** A lane that has never been measured starts from a guess and
///    is handed a small calibration chunk ([`ChunkPolicy::calibration_samples`]) rather
///    than a chunk sized from the guess, so a wildly wrong guess costs one short chunk.
/// 2. **First-chunk calibration.** The first valid measurement replaces the guess
///    outright; a guess is not evidence worth averaging with.
/// 3. **Blending.** Every later measurement is folded in with an exponential moving
///    average (weight 0.3 on the new sample), so drift and load changes are followed
///    without one noisy chunk swinging the next chunk's size.
///
/// A measurement is the lane's own reported marginal rate when it has one (a remote
/// worker's rate between its first and last progress report that advanced the count,
/// which excludes connection setup, the final frame's encode and upload, and the merge;
/// a chunk with fewer than two such reports reports its first-progress-to-done rate),
/// otherwise `done / wall time` of the whole chunk.
///
/// # Staggered lanes
///
/// Two lanes backed by the same worker would otherwise start together with equal
/// chunks, finish together and upload their frames together, leaving the worker's GPU
/// idle during the shared upload. A model built with [`RateModel::staggered`] carries a
/// one-shot scale ([`RateModel::take_first_chunk_scale`]) that the pool applies to the
/// lane's first calibrated chunk only, so that lane starts half a chunk out of phase:
/// one lane renders while the other uploads, for the rest of the run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateModel {
    /// Used until the first measurement.
    guess: f64,
    /// `None` until calibrated.
    estimate: Option<f64>,
    /// A one-shot factor for the lane's first calibrated chunk (see "Staggered lanes"
    /// above); `None` once taken, and for every model not built by
    /// [`Self::staggered`].
    first_chunk_scale: Option<f64>,
}

impl RateModel {
    /// An uncalibrated model starting from `initial_guess` samples per second. An
    /// uncalibrated lane's first chunk is [`ChunkPolicy::first_chunk_samples`] long
    /// whatever the guess, but the guess ([`Self::rate`]) is reported and enters the share
    /// of the tail the pool computes for the other lanes ([`ChunkPolicy::tail_aware_samples`]).
    /// A non-finite or negative guess becomes `0.0`, so it cannot poison that sum.
    #[must_use]
    pub const fn new(initial_guess: f64) -> Self {
        Self {
            guess: if initial_guess.is_finite() && initial_guess >= 0.0 {
                initial_guess
            } else {
                0.0
            },
            estimate: None,
            first_chunk_scale: None,
        }
    }

    /// A model already calibrated at `rate` (carried over from an earlier epoch of the
    /// same lane, e.g. the previous tilt-video frame), so no calibration chunk is spent.
    /// A non-finite or non-positive `rate` yields an uncalibrated model instead, whose
    /// guess is `0.0` for a non-finite or negative `rate` (see [`Self::new`]).
    #[must_use]
    pub fn calibrated(rate: f64) -> Self {
        let mut model = Self::new(rate);
        if valid_rate(rate) {
            model.estimate = Some(rate);
        }
        model
    }

    /// [`Self::calibrated`] at `rate`, whose first chunk is only half the size its rate
    /// asks for ([`Self::take_first_chunk_scale`] yields `Some(0.5)` once), so this lane
    /// runs half a chunk out of phase with another lane of the same worker that starts
    /// from [`Self::calibrated`]. An unusable `rate` yields an uncalibrated model with no
    /// scale: there is no calibrated first chunk to halve.
    #[must_use]
    pub fn staggered(rate: f64) -> Self {
        let mut model = Self::calibrated(rate);
        if model.is_calibrated() {
            model.first_chunk_scale = Some(STAGGER_SCALE);
        }
        model
    }

    /// Returns the factor to apply to this lane's first calibrated chunk and clears it,
    /// so every later call yields `None`. Always `None` for a model not built by
    /// [`Self::staggered`].
    pub const fn take_first_chunk_scale(&mut self) -> Option<f64> {
        self.first_chunk_scale.take()
    }

    /// Whether at least one real measurement has replaced the guess.
    #[must_use]
    pub const fn is_calibrated(&self) -> bool {
        self.estimate.is_some()
    }

    /// The current estimate, or the initial guess while uncalibrated.
    #[must_use]
    pub fn rate(&self) -> f64 {
        self.estimate.unwrap_or(self.guess)
    }

    /// The calibrated estimate only (`None` while uncalibrated) -- what a caller
    /// carries into the next epoch with [`Self::calibrated`].
    #[must_use]
    pub const fn estimate(&self) -> Option<f64> {
        self.estimate
    }

    /// Folds in one finished chunk: `done` samples in `elapsed` wall time, with the
    /// lane's own `reported` marginal rate preferred when it is valid. The wall time of a
    /// whole chunk is a real measurement however short it was, so unlike
    /// [`marginal_rate`] this fallback has no minimum span. Returns the measurement used,
    /// or `None` (model unchanged) when there was nothing to measure.
    pub fn observe(&mut self, done: u32, elapsed: Duration, reported: Option<f64>) -> Option<f64> {
        let measured = reported
            .filter(|&rate| valid_rate(rate))
            .or_else(|| rate_over(done, elapsed))
            .filter(|&rate| valid_rate(rate))?;
        self.estimate = Some(self.estimate.map_or(measured, |old| {
            DEFAULT_SMOOTHING.mul_add(measured - old, old)
        }));
        Some(measured)
    }
}

/// A usable throughput: finite and strictly positive.
fn valid_rate(rate: f64) -> bool {
    rate.is_finite() && rate > 0.0
}
