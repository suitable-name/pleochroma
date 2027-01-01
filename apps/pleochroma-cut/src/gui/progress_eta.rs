//! A rolling, regression-based time-remaining estimator for a long-running progress
//! bar (a still-image export job or a tilt-video frame sweep), plus
//! [`format_eta`] to turn its result into the short string those bars show next to
//! their percentage.
//!
//! # Why regression over a window, not the rate between two observations
//!
//! A job's reported progress is step-like: a fan-out export advances in
//! coordinator-sized chunks, and a tilt video reports once per frame. The rate between
//! the last two observations would swing wildly (near zero just after a chunk lands,
//! high just before the next one). A least-squares line over a rolling window of
//! `(time, fraction_done)` observations averages the steps into a steady rate, which is
//! what a "how much longer" readout needs.
//!
//! # Finished steps, and the three states of the pace
//!
//! Only a finished step (a fraction that rose) is recorded, so the window covers the last
//! steps of a slow job however far apart they lie. From them the pace is one of three states:
//! unknown (too little history), stalled (no rise worth the name, or no step for much longer
//! than one usually takes) or moving.

use std::{
    cmp::Ordering,
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Observations older than this are dropped once the window also has more than
/// [`MAX_OBSERVATIONS`] entries (see [`EtaEstimator::observe`]). It is also the shortest
/// wait without a step that counts as a stall, so that a job with many steps a second is not
/// called stalled after a hiccup.
const MIN_WINDOW: Duration = Duration::from_secs(30);

/// A job is stalled once no step has finished for more than this many usual steps.
const STALL_STEPS: u32 = 3;

/// Cap on the observations kept once [`MIN_WINDOW`] is covered; bounds the cost of the fit.
const MAX_OBSERVATIONS: usize = 64;

/// The shortest observed span [`EtaEstimator::eta`] estimates from. Shorter spans
/// extrapolate noise (two ticks of the same batch) into a wildly wrong slope.
const MIN_SPAN_FOR_ESTIMATE: Duration = Duration::from_secs(5);

/// What the finished steps say about the pace at a given time.
enum Pace {
    /// Fewer than two steps, or too short a span.
    Unknown,
    /// No step for much longer than one usually takes.
    Stalled,
    /// The fitted rate, in fraction per second.
    Moving { per_second: f64 },
}

/// A rolling window of `(time, fraction_done)` observations for one running job,
/// used to fit a least-squares line and read off "how much longer until
/// `fraction_done` reaches 1.0". See this module's own doc comment for why a
/// regression over a window, rather than a single instantaneous rate.
///
/// Feed it with [`observe`](Self::observe), which may be called on every progress tick (an
/// unchanged fraction adds nothing), read
/// [`eta`](Self::eta) whenever the UI needs a fresh estimate, and
/// [`reset`](Self::reset) it when a new, unrelated run starts (a fresh export job or
/// video sweep) -- carrying a previous run's observations into a new one would fit a
/// line across two unrelated rates.
#[derive(Debug, Default, Clone)]
pub struct EtaEstimator {
    observations: VecDeque<(Instant, f64)>,
}

impl EtaEstimator {
    /// Records one finished step, trimming the window afterward.
    ///
    /// A fraction equal to the newest one is not stored. A lower one is another run: the
    /// window starts again with it.
    ///
    /// Keeps at least the last [`MIN_WINDOW`] of history, and at most
    /// [`MAX_OBSERVATIONS`] once that span is covered: a chatty job stays bounded, and
    /// a sparse one keeps enough points to fit a line.
    ///
    /// A non-finite fraction and an observation older than the newest one are refused
    /// (a fit across out-of-order times has no meaning). Storage is hard-capped at
    /// [`MAX_OBSERVATIONS`]: when the whole window lies inside [`MIN_WINDOW`], adjacent
    /// observations are merged pairwise, so the covered time span is kept and only the
    /// resolution drops.
    pub fn observe(&mut self, now: Instant, fraction_done: f64) {
        if !fraction_done.is_finite() {
            return;
        }
        let fraction = fraction_done.clamp(0.0, 1.0);
        if let Some(&(last_time, last_fraction)) = self.observations.back() {
            if now < last_time {
                return;
            }
            match fraction.total_cmp(&last_fraction) {
                Ordering::Equal => return,
                Ordering::Less => self.observations.clear(),
                Ordering::Greater => {}
            }
        }
        self.observations.push_back((now, fraction));
        while self.observations.len() > MAX_OBSERVATIONS {
            let Some(&(oldest, _)) = self.observations.front() else {
                break;
            };
            if now.saturating_duration_since(oldest) <= MIN_WINDOW {
                // Still inside the required 30-second window: keep its span, but
                // halve the resolution so the storage stays bounded.
                self.merge_adjacent();
                break;
            }
            self.observations.pop_front();
        }
    }

    /// Replaces every adjacent pair by its midpoint, except that the first and the last
    /// observation stay exactly where they are.
    ///
    /// Merging the oldest pair each time would drag the oldest entry toward the newer ones on
    /// every merge, so a chatty job would lose its span and with it the estimate. The pinned
    /// ends keep the covered span through any number of merges.
    fn merge_adjacent(&mut self) {
        let mut old = std::mem::take(&mut self.observations);
        let last = old.pop_back();
        let mut merged = VecDeque::with_capacity(old.len() / 2 + 2);
        if let Some(first) = old.pop_front() {
            merged.push_back(first);
        }
        let mut iter = old.into_iter();
        while let Some((first_time, first_value)) = iter.next() {
            match iter.next() {
                Some((second_time, second_value)) => merged.push_back((
                    first_time + second_time.saturating_duration_since(first_time) / 2,
                    f64::midpoint(first_value, second_value),
                )),
                None => merged.push_back((first_time, first_value)),
            }
        }
        merged.extend(last);
        self.observations = merged;
    }

    /// The number of stored observations (bounded by [`MAX_OBSERVATIONS`] plus one).
    #[cfg(test)]
    #[must_use]
    pub fn stored_observations(&self) -> usize {
        self.observations.len()
    }

    /// The remaining time until `fraction_done` reaches 1.0, seen at `now` (the caller may
    /// ask between two steps).
    ///
    /// It is counted from the last finished step at the fitted rate. Between two steps the
    /// estimate counts down by at most one usual step; an overdue step holds it at one step or
    /// more. `None` while the pace is unknown and once the job is stalled: no number is better
    /// than a wrong one.
    #[must_use]
    pub fn eta(&self, now: Instant) -> Option<Duration> {
        let Pace::Moving { per_second } = self.pace(now) else {
            return None;
        };
        let &(last_time, last_fraction) = self.observations.back()?;
        let step = self.mean_step()?;
        let since = now.saturating_duration_since(last_time);
        let left = (1.0 - last_fraction) / per_second - since.min(step).as_secs_f64();
        let left = if since >= step {
            left.max(step.as_secs_f64())
        } else {
            left.max(0.0)
        };
        checked_eta(left)
    }

    /// The progress rate in fraction per second seen at `now`: `None` while the pace is
    /// unknown, 0 once the job is stalled.
    #[must_use]
    pub fn rate(&self, now: Instant) -> Option<f64> {
        match self.pace(now) {
            Pace::Unknown => None,
            Pace::Stalled => Some(0.0),
            Pace::Moving { per_second } => Some(per_second),
        }
    }

    /// The span of the window divided by its steps, `None` below two observations.
    fn mean_step(&self) -> Option<Duration> {
        let &(first_time, _) = self.observations.front()?;
        let &(last_time, _) = self.observations.back()?;
        let steps = u32::try_from(self.observations.len() - 1).ok()?;
        last_time
            .saturating_duration_since(first_time)
            .checked_div(steps)
    }

    /// The least-squares line across the window and what it says at `now`.
    fn pace(&self, now: Instant) -> Pace {
        let (Some(&(first_time, _)), Some(&(last_time, _))) =
            (self.observations.front(), self.observations.back())
        else {
            return Pace::Unknown;
        };
        let span = last_time.duration_since(first_time);
        if self.observations.len() < 2 || span < MIN_SPAN_FOR_ESTIMATE {
            return Pace::Unknown;
        }

        // Two passes over the window, no allocation on a read.
        let point = |&(t, f): &(Instant, f64)| (t.duration_since(first_time).as_secs_f64(), f);
        let count = self.observations.len() as f64;
        let (sum_x, sum_y) = self
            .observations
            .iter()
            .map(point)
            .fold((0.0, 0.0), |(sx, sy), (x, y)| (sx + x, sy + y));
        let mean_x = sum_x / count;
        let mean_y = sum_y / count;

        let mut covariance = 0.0;
        let mut variance = 0.0;
        for (x, y) in self.observations.iter().map(point) {
            let dx = x - mean_x;
            covariance = dx.mul_add(y - mean_y, covariance);
            variance = dx.mul_add(dx, variance);
        }
        if variance <= f64::EPSILON {
            return Pace::Unknown;
        }
        let slope = covariance / variance;
        // Progress that is statistically negligible over the span is a stall, not a rate.
        if !slope.is_finite() || slope * span.as_secs_f64() < MIN_RISE_FOR_ESTIMATE {
            return Pace::Stalled;
        }
        let since = now.saturating_duration_since(last_time);
        let overdue = self.mean_step().is_some_and(|step| {
            since > step.saturating_mul(STALL_STEPS) && since > MIN_WINDOW
        });
        if overdue {
            Pace::Stalled
        } else {
            Pace::Moving { per_second: slope }
        }
    }

    /// Clears every recorded observation -- called when a new, unrelated run starts
    /// (a fresh export job or video sweep begins, or the previous one finished,
    /// failed, or was cancelled), so its history never leaks into the next run's own
    /// estimate. See this struct's own doc comment.
    pub fn reset(&mut self) {
        self.observations.clear();
    }
}

/// The smallest fitted rise (fraction) across the window that counts as progress.
const MIN_RISE_FOR_ESTIMATE: f64 = 1e-6;

/// The longest estimate shown; beyond it the rate is too small to trust.
const MAX_ETA_SECS: f64 = 100.0 * 24.0 * 3600.0;

/// Converts remaining seconds to a [`Duration`] without panicking: `None` for a non-finite,
/// negative or implausibly long (above [`MAX_ETA_SECS`]) value.
fn checked_eta(remaining_secs: f64) -> Option<Duration> {
    if !remaining_secs.is_finite() || remaining_secs > MAX_ETA_SECS {
        return None;
    }
    Duration::try_from_secs_f64(remaining_secs).ok()
}

/// Two estimators for one batch whose designs finish on two engines: the local GPU or CPU and
/// the remote worker.
///
/// Each is fed its own engine's completion count; the remaining time is what is left divided by
/// the two rates added together, so a fast remote that joins late pulls the estimate down.
#[derive(Debug, Default, Clone)]
pub struct SplitEta {
    local: EtaEstimator,
    remote: EtaEstimator,
}

impl SplitEta {
    /// Records the designs `local_done` and `remote_done` finished so far out of `total`.
    pub fn observe(&mut self, now: Instant, local_done: u32, remote_done: u32, total: u32) {
        if total == 0 {
            return;
        }
        self.local
            .observe(now, f64::from(local_done) / f64::from(total));
        self.remote
            .observe(now, f64::from(remote_done) / f64::from(total));
    }

    /// The time left for the `total - completed` designs still open, from the summed rates
    /// seen at `now`.
    ///
    /// An engine that has finished nothing yet adds no rate. An engine that stalled adds no
    /// rate; one that finished designs but has no trustworthy history yet makes the estimate
    /// `None` ("estimating"). `None` also when the summed rate is not positive.
    #[must_use]
    pub fn eta(
        &self,
        now: Instant,
        local_done: u32,
        remote_done: u32,
        completed: u32,
        total: u32,
    ) -> Option<Duration> {
        if total == 0 || completed >= total {
            return None;
        }
        let rate = |estimator: &EtaEstimator, done: u32| {
            if done == 0 {
                Some(0.0)
            } else {
                estimator.rate(now)
            }
        };
        let rate_sum = rate(&self.local, local_done)? + rate(&self.remote, remote_done)?;
        if rate_sum <= 0.0 {
            return None;
        }
        let remaining_fraction = f64::from(total - completed) / f64::from(total);
        let remaining_secs = remaining_fraction / rate_sum;
        checked_eta(remaining_secs)
    }
}

/// Passes on a share only when its whole percent has changed.
#[derive(Debug, Default, Clone, Copy)]
pub struct PercentSteps {
    last: Option<u32>,
}

impl PercentSteps {
    /// The share to show, when its whole percent has changed.
    ///
    /// `share` is limited to 0..=1 and rounded down to a whole percent. A smaller percent is a
    /// change too.
    ///
    /// `None` for a repeated percent and for NaN, which is not remembered.
    pub fn step(&mut self, share: f32) -> Option<f32> {
        if share.is_nan() {
            return None;
        }
        let whole = (share.clamp(0.0, 1.0) * 100.0).floor();
        let percent = pleochroma::cast::f32_to_i32(whole).unsigned_abs();
        if self.last == Some(percent) {
            return None;
        }
        self.last = Some(percent);
        Some(percent as f32 / 100.0)
    }
}

/// Formats an [`EtaEstimator::eta`] result as the short string a progress bar shows.
///
/// It is shown next to the percentage: `""` for `None` (hides the estimate entirely), otherwise
/// `"about 5 s left"` / `"about 2 min left"` / `"about 1 h 20 min left"`, rounded to
/// the coarsest unit that still reads as informative -- never a sub-second reading,
/// and never a bare `"0 s"` for a duration that rounds down to nothing.
#[must_use]
pub fn format_eta(eta: Option<Duration>) -> String {
    let Some(remaining) = eta else {
        return String::new();
    };
    let total_secs = (remaining.as_secs() + u64::from(remaining.subsec_millis() >= 500)).max(1);

    if total_secs < 60 {
        return format!("about {total_secs} s left");
    }
    // Round to whole minutes first, then choose the unit.
    let minutes = total_secs.saturating_add(30) / 60;
    if minutes < 60 {
        return format!("about {minutes} min left");
    }
    let (hours, minutes) = (minutes / 60, minutes % 60);
    if minutes == 0 {
        format!("about {hours} h left")
    } else {
        format!("about {hours} h {minutes} min left")
    }
}

/// The remaining-time text a design-count batch dialog (preview or tilt-curve batch)
/// shows after its "Completed N / M" caption: `""` before the first design finishes
/// and once all are done (the summary line takes over), `"estimating..."` while the
/// estimator has no trustworthy fit yet, otherwise [`format_eta`]'s own wording.
#[must_use]
pub fn batch_eta_label(completed: u32, total: u32, eta: Option<Duration>) -> String {
    if total == 0 || completed >= total {
        return String::new();
    }
    match eta {
        Some(_) => format_eta(eta),
        None => "estimating...".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{EtaEstimator, PercentSteps, SplitEta, batch_eta_label, format_eta};
    use std::time::{Duration, Instant};

    #[test]
    fn a_percent_is_told_once() {
        let mut steps = PercentSteps::default();
        for (share, expected) in [
            (0.0, Some(0.0)),
            (0.004, None),
            (0.0099, None),
            (0.01, Some(0.01)),
            (0.999, Some(0.99)),
            (1.0, Some(1.0)),
            (1.0, None),
            (0.0, Some(0.0)),
            (-1.0, None),
            (7.0, Some(1.0)),
            (f32::NAN, None),
        ] {
            assert_eq!(steps.step(share), expected, "{share}");
        }
    }

    /// Local and remote at 0.01 design fraction per second each add up: 0.5 left at 0.02 per
    /// second is 25 s, where the local rate alone would say 50 s.
    #[test]
    fn split_eta_adds_the_local_and_remote_rates() {
        let start = Instant::now();
        let mut eta = SplitEta::default();
        // Total 1000 designs: 10 per second would be 0.01 fraction; use 10 each per 1 s.
        for t in 0..=9u32 {
            eta.observe(
                start + Duration::from_secs(u64::from(t)),
                10 * t,
                10 * t,
                1000,
            );
        }
        // After 9 s: 90 local + 90 remote = 180 done; 820 left at 20 per second = 41 s.
        let now = start + Duration::from_secs(9);
        let remaining = eta.eta(now, 90, 90, 180, 1000).expect("both rates are known");
        assert!(
            (remaining.as_secs_f64() - 41.0).abs() < 1e-6,
            "expected 41 s, got {remaining:?}"
        );
    }

    #[test]
    fn split_eta_ignores_an_engine_that_finished_nothing_and_waits_for_one_that_did() {
        let start = Instant::now();
        let mut eta = SplitEta::default();
        for t in 0..=9u32 {
            eta.observe(start + Duration::from_secs(u64::from(t)), 10 * t, 0, 1000);
        }
        // Local only: 10 per second, 910 left is 91 s.
        let now = start + Duration::from_secs(9);
        let local_only = eta.eta(now, 90, 0, 90, 1000).expect("local rate alone");
        assert!((local_only.as_secs_f64() - 91.0).abs() < 1e-6);
        // The remote claims a finished design but has no window yet: no estimate.
        let fresh = SplitEta::default();
        assert!(fresh.eta(now, 0, 1, 1, 1000).is_none());
        // Nothing finished anywhere, or everything finished, or nothing to do: no estimate.
        assert!(eta.eta(now, 0, 0, 0, 1000).is_none());
        assert!(eta.eta(now, 500, 500, 1000, 1000).is_none());
        assert!(eta.eta(now, 0, 0, 0, 0).is_none());
    }

    /// Perfectly linear progress (a constant rate the whole way) must produce an
    /// exact ETA: a least-squares fit across points that already lie exactly on one
    /// line reproduces that line's own slope with no error.
    #[test]
    fn linear_progress_gives_exact_eta() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        // 0.05 fraction/second -- reaches 1.0 at t = 20s.
        for t in 0..=9u64 {
            eta.observe(start + Duration::from_secs(t), 0.05 * t as f64);
        }
        let now = start + Duration::from_secs(9);
        let remaining = eta.eta(now).expect("enough history for an estimate");
        // At t=9 the line is at fraction 0.45; 0.55 left at 0.05/s is 11s.
        assert!(
            (remaining.as_secs_f64() - 11.0).abs() < 1e-6,
            "expected ~11s, got {remaining:?}"
        );
    }

    /// A coordinator-style step cadence (a jump every 20 s) must still land within 25% of
    /// the true remaining time once a few steps are observed: the estimator fits a line
    /// across the window instead of reading the latest step's own rate.
    #[test]
    fn step_like_progress_is_within_a_quarter_of_the_truth_after_three_steps() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        // 5 steps of 20s each reach fraction 1.0 at t=100s; a true rate of 0.01/s.
        eta.observe(start, 0.0);
        eta.observe(start + Duration::from_secs(20), 0.2);
        eta.observe(start + Duration::from_secs(40), 0.4);
        eta.observe(start + Duration::from_secs(60), 0.6);
        let now = start + Duration::from_secs(60);
        let remaining = eta.eta(now).expect("enough history after three steps");
        let truth_secs = 40.0; // 100s total - 60s elapsed
        let error = (remaining.as_secs_f64() - truth_secs).abs() / truth_secs;
        assert!(
            error <= 0.25,
            "expected within 25% of {truth_secs}s, got {remaining:?}"
        );
    }

    /// Progress that never advances (the same fraction reported over and over) must
    /// never produce an estimate -- a zero slope has no forward rate to project a
    /// completion time from.
    #[test]
    fn stalled_progress_returns_none() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        for t in 0..=6u64 {
            eta.observe(start + Duration::from_secs(t), 0.3);
        }
        assert!(eta.eta(start + Duration::from_secs(6)).is_none());
    }

    /// [`EtaEstimator::reset`] must drop every prior observation -- confirmed by
    /// re-feeding only a single, too-recent observation afterward and checking the
    /// estimate is still refused for lack of history, exactly as a brand-new
    /// estimator would behave.
    #[test]
    fn reset_clears_prior_history() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        for t in 0..=9u64 {
            eta.observe(start + Duration::from_secs(t), 0.05 * t as f64);
        }
        assert!(eta.eta(start + Duration::from_secs(9)).is_some());

        eta.reset();
        eta.observe(start + Duration::from_secs(9), 0.45);
        assert!(
            eta.eta(start + Duration::from_secs(9)).is_none(),
            "a single observation right after reset must not yet produce an estimate"
        );
    }

    /// A tiny positive slope from almost flat data would give a duration beyond u64 seconds,
    /// on which `Duration::from_secs_f64` panics; it is a stall instead, in both estimators.
    #[test]
    fn nearly_flat_progress_gives_no_estimate_instead_of_panicking() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        for t in 0..=9u64 {
            eta.observe(start + Duration::from_secs(t), 1e-300 * t as f64);
        }
        assert!(eta.eta(start + Duration::from_secs(9)).is_none());
        assert_eq!(eta.rate(start + Duration::from_secs(9)), Some(0.0));
        // A rate whose finish lies beyond any plausible job is refused too.
        let mut slow = EtaEstimator::default();
        for t in 0..=9u64 {
            slow.observe(start + Duration::from_secs(t), 1e-9 * t as f64);
        }
        assert!(slow.eta(start + Duration::from_secs(9)).is_none());
        assert_eq!(slow.rate(start + Duration::from_secs(9)), Some(0.0));
        let mut split = SplitEta::default();
        for t in 0..=9u32 {
            split.observe(start + Duration::from_secs(u64::from(t)), 1, 0, u32::MAX);
        }
        assert!(
            split
                .eta(start + Duration::from_secs(9), 1, 0, 1, u32::MAX)
                .is_none()
        );
    }

    /// A high-rate signal inside the first 30 s stays within the storage cap, keeps its time
    /// span and still yields the steady ETA.
    #[test]
    fn high_rate_observations_stay_bounded_and_keep_the_span() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        for i in 0..10_000u64 {
            let seconds = i as f64 * 0.002; // 20 s in total, 500 events per second
            eta.observe(start + Duration::from_secs_f64(seconds), seconds * 0.01);
        }
        assert!(eta.stored_observations() <= super::MAX_OBSERVATIONS + 1);
        let now = start + Duration::from_secs(20);
        let remaining = eta.eta(now).expect("a steady rate over 20 s");
        assert!(
            (remaining.as_secs_f64() - 80.0).abs() < 1.0,
            "expected about 80 s, got {remaining:?}"
        );
    }

    /// Non-finite and out-of-order observations are refused.
    #[test]
    fn non_finite_and_out_of_order_observations_are_ignored() {
        let start = Instant::now();
        let mut eta = EtaEstimator::default();
        eta.observe(start + Duration::from_secs(5), 0.5);
        eta.observe(start + Duration::from_secs(6), f64::NAN);
        eta.observe(start + Duration::from_secs(1), 0.1);
        assert_eq!(eta.stored_observations(), 1);
    }

    #[test]
    fn batch_eta_label_covers_estimating_known_and_finished() {
        assert_eq!(batch_eta_label(3, 10, None), "estimating...");
        assert_eq!(
            batch_eta_label(3, 10, Some(Duration::from_secs(120))),
            "about 2 min left"
        );
        assert_eq!(batch_eta_label(10, 10, None), "");
        assert_eq!(batch_eta_label(0, 0, None), "");
    }

    #[test]
    fn format_eta_renders_each_bucket() {
        assert_eq!(format_eta(None), "");
        let cases = [
            (0, "about 1 s left"),
            (400, "about 1 s left"),
            (5_000, "about 5 s left"),
            (59_000, "about 59 s left"),
            (59_600, "about 1 min left"),
            (60_000, "about 1 min left"),
            (89_000, "about 1 min left"),
            (90_000, "about 2 min left"),
            (3_569_000, "about 59 min left"),
            (3_570_000, "about 1 h left"),
            (3_599_000, "about 1 h left"),
            (3_600_000, "about 1 h left"),
            (3_689_000, "about 1 h 1 min left"),
            (4_800_000, "about 1 h 20 min left"),
            (7_170_000, "about 2 h left"),
        ];
        for (millis, text) in cases {
            assert_eq!(
                format_eta(Some(Duration::from_millis(millis))),
                text,
                "{millis} ms"
            );
        }
    }
}

#[cfg(test)]
mod pace_tests;
