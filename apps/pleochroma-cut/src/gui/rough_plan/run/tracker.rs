//! Maps the core's progress events onto the planner window's stage line and progress bar.
//!
//! The parallel stages report from several threads at once, so the tracker counts events
//! instead of trusting the `done` figure of any single one, and the bar never moves back.

use super::Reporter;
use crate::plan_limit::PlanDeadline;
use pleochroma_cut_core::rough_plan::{PlanHint, PlanHooks, PlanPath, PlanProgress};
use pleochroma_editor::rough_planner::progress::{PlanProgress as ProgressState, best_so_far_text};
#[cfg(test)]
use std::{sync::atomic::AtomicU64, time::Duration};
use std::{
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Instant,
};

/// The real sink: throttled pushes to the window through the [`Reporter`].
pub(super) struct Tracker<'a> {
    reporter: &'a Reporter,
    /// Where the planning stages start on the bar (after the scan's share).
    base: f32,
    /// The shared progress state, updated by parallel lanes under the lock.
    progress: Mutex<ProgressState>,
    /// The highest fraction pushed so far, as `f32` bits (non-negative floats order like
    /// their bits), so parallel lanes can never make the bar step back.
    high: AtomicU32,
    /// The scan plan time limit in seconds, `0` for none. It only runs once armed.
    limit_secs: u32,
    /// The deadline, set by [`PlanHooks::arm_deadline`] (a mesh rough only).
    deadline: OnceLock<PlanDeadline>,
    /// Set by the first event that found the deadline passed; every later event is refused.
    stopped: AtomicBool,
    /// Set when the core reported that the system refused a planner thread. The plan ends
    /// then, and the run says why instead of calling it a cancel.
    lane_spawn_failed: AtomicBool,
    /// The clock of the time limit: `Instant::now` in the app, a test's own in a test.
    clock: &'a (dyn Fn() -> Instant + Sync),
}

impl<'a> Tracker<'a> {
    /// A tracker pushing through `reporter`; planning starts at `base` on the bar.
    pub(super) const fn new(reporter: &'a Reporter, base: f32, path: PlanPath) -> Self {
        Self {
            reporter,
            base,
            progress: Mutex::new(ProgressState::new(path)),
            high: AtomicU32::new(0),
            limit_secs: 0,
            deadline: OnceLock::new(),
            stopped: AtomicBool::new(false),
            lane_spawn_failed: AtomicBool::new(false),
            clock: &Instant::now,
        }
    }

    /// The same tracker reading the time of its limit from `clock`.
    pub(super) const fn with_clock(mut self, clock: &'a (dyn Fn() -> Instant + Sync)) -> Self {
        self.clock = clock;
        self
    }

    /// The same tracker with the scan plan time limit `secs` (`0` for none), which starts
    /// to run when the driver arms it.
    pub(super) const fn with_limit(mut self, secs: u32) -> Self {
        self.limit_secs = secs;
        self
    }

    /// The bar position for `within` (`0..=1` of the planning share), never below an
    /// earlier push.
    fn monotone_fraction(&self, within: f32) -> f32 {
        let fraction = (1.0 - self.base).mul_add(within, self.base);
        let bits = fraction.to_bits();
        let previous = self.high.fetch_max(bits, Ordering::Relaxed);
        f32::from_bits(previous.max(bits))
    }
}

impl PlanHooks for Tracker<'_> {
    fn event(&self, event: PlanProgress) -> bool {
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        progress.on_event(&event);
        if progress.lane_spawn_failed() {
            self.lane_spawn_failed.store(true, Ordering::Relaxed);
        }
        let within = progress.fraction();
        let fraction = self.monotone_fraction(within);
        let mut left_secs = None;
        let stage = self.deadline.get().map_or_else(
            || progress.line(None),
            |deadline| {
                let now = (self.clock)();
                if deadline.expired(now) {
                    self.stopped.store(true, Ordering::Relaxed);
                    "Stopping at the time limit...".to_string()
                } else {
                    let remaining = deadline.remaining(now);
                    left_secs = Some(remaining.as_secs_f64());
                    progress.line(left_secs)
                }
            },
        );
        let best = best_so_far_text(
            progress.found_layouts(),
            progress.found_best_carat(),
            left_secs,
        );
        drop(progress);
        self.reporter.set_best_text(best);
        self.reporter.report(&stage, fraction, false);
        !self.reporter.cancelled()
            && !self.stopped.load(Ordering::Relaxed)
            && !self.lane_spawn_failed.load(Ordering::Relaxed)
    }

    fn hint(&self, hint: PlanHint) {
        match hint {
            PlanHint::ResolutionCapped { asked, cells } => {
                // A visible note in the planner window is a new element, not built here.
                tracing::debug!(
                    "Rough planner: the shaped grid {cells:?} has fewer cells than the {asked:?} the rough's size asks for; the DP cuts at multiples of the cell and only the refinement moves a cut off the grid"
                );
            }
            other => {
                self.progress
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .on_hint(&other);
            }
        }
    }

    fn arm_deadline(&self) {
        if let Some(deadline) = PlanDeadline::new((self.clock)(), self.limit_secs) {
            let _ = self.deadline.set(deadline);
        }
    }

    fn should_stop(&self) -> bool {
        if self.reporter.cancelled() || self.stopped.load(Ordering::Relaxed) {
            return true;
        }
        let expired = self
            .deadline
            .get()
            .is_some_and(|deadline| deadline.expired((self.clock)()));
        if expired {
            self.stopped.store(true, Ordering::Relaxed);
        }
        expired
    }

    /// Whether the time limit (and not a cancel) ended the search.
    fn time_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed) && !self.reporter.cancelled()
    }

    /// Whether the system refused to start a planner thread.
    fn lane_spawn_failed(&self) -> bool {
        self.lane_spawn_failed.load(Ordering::Relaxed)
    }
}

/// A clock that moves on by `step_secs` with every read; the first read is its start.
#[cfg(test)]
pub(super) fn stepping_clock(step_secs: u64) -> impl Fn() -> Instant + Sync {
    let start = Instant::now();
    let reads = AtomicU64::new(0);
    move || start + Duration::from_secs(step_secs * reads.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Weak;
    use std::sync::{Arc, atomic::AtomicBool};

    fn tracker(path: PlanPath) -> Tracker<'static> {
        let reporter = Box::leak(Box::new(Reporter::new(
            Weak::default(),
            Arc::new(AtomicBool::new(false)),
        )));
        Tracker::new(reporter, 0.0, path)
    }

    /// The core's report that the system refused a planner thread ends the plan (the event
    /// answers `false`) and is remembered, so the run says why instead of calling it a cancel;
    /// an ordinary event leaves the flag alone.
    #[test]
    fn a_refused_planner_thread_stops_the_plan_and_is_remembered() {
        let tracker = tracker(PlanPath::PlainBlock);
        let hooks: &dyn PlanHooks = &tracker;
        assert!(hooks.event(PlanProgress::Pareto));
        assert!(!hooks.lane_spawn_failed());
        assert!(!hooks.event(PlanProgress::LaneSpawnFailed));
        assert!(hooks.lane_spawn_failed());
        assert!(
            !hooks.time_stopped(),
            "it is neither a time stop nor a cancel"
        );
    }

    /// A reporter without a window, stopping when `cancel` is set.
    fn reporter_of(cancel: &Arc<AtomicBool>) -> Reporter {
        Reporter::new(Weak::default(), Arc::clone(cancel))
    }

    #[test]
    fn the_core_hears_of_a_time_stop_and_a_cancel_wins_over_it() {
        let cancel = Arc::new(AtomicBool::new(false));
        let reporter = reporter_of(&cancel);
        let clock = stepping_clock(200);
        let tracker = Tracker::new(&reporter, 0.0, PlanPath::Shaped)
            .with_limit(120)
            .with_clock(&clock);
        let hooks: &dyn PlanHooks = &tracker;
        assert!(!hooks.should_stop());
        assert!(!hooks.time_stopped());
        hooks.arm_deadline();
        assert!(hooks.should_stop());
        assert!(hooks.time_stopped());
        assert!(!hooks.lane_spawn_failed());
        assert!(hooks.should_stop());
        assert!(!hooks.event(PlanProgress::Pareto));
        cancel.store(true, Ordering::Relaxed);
        assert!(hooks.should_stop());
        assert!(!hooks.time_stopped(), "a cancel wins");

        // A limit of 0 arms nothing.
        let cancel = Arc::new(AtomicBool::new(false));
        let reporter = reporter_of(&cancel);
        let clock = stepping_clock(200);
        let tracker = Tracker::new(&reporter, 0.0, PlanPath::Shaped)
            .with_limit(0)
            .with_clock(&clock);
        let hooks: &dyn PlanHooks = &tracker;
        hooks.arm_deadline();
        assert!(!hooks.should_stop());
        assert!(hooks.event(PlanProgress::Pareto));
        assert!(!hooks.time_stopped());

        // A cancel before the deadline was armed.
        let cancel = Arc::new(AtomicBool::new(true));
        let reporter = reporter_of(&cancel);
        let tracker = Tracker::new(&reporter, 0.0, PlanPath::Shaped).with_limit(120);
        let hooks: &dyn PlanHooks = &tracker;
        assert!(hooks.should_stop());
        assert!(!hooks.event(PlanProgress::Pareto));
        assert!(!hooks.time_stopped());
    }

    #[test]
    fn the_line_under_the_bar_and_the_stop_follow_the_clock() {
        let cancel = Arc::new(AtomicBool::new(false));
        let reporter = reporter_of(&cancel);
        let clock = stepping_clock(50);
        let tracker = Tracker::new(&reporter, 0.0, PlanPath::Shaped)
            .with_limit(120)
            .with_clock(&clock);
        let hooks: &dyn PlanHooks = &tracker;
        assert!(hooks.event(PlanProgress::Pareto));
        assert_eq!(reporter.best_text(), "");
        hooks.arm_deadline();
        assert!(hooks.event(PlanProgress::Pareto));
        assert_eq!(reporter.best_text(), "1:10 left");
        hooks.hint(PlanHint::Found {
            layouts: 2,
            best_ct: 6.48,
        });
        assert!(hooks.event(PlanProgress::Pareto));
        assert_eq!(
            reporter.best_text(),
            "2 layouts so far \u{b7} best 6.48 ct \u{b7} 20 s left"
        );
        assert!(!hooks.event(PlanProgress::Pareto));
        assert_eq!(reporter.best_text(), "2 layouts so far \u{b7} best 6.48 ct");
        assert!(hooks.time_stopped());
    }

    #[test]
    fn the_bar_never_steps_back_and_stops_at_the_planning_share() {
        let tracker = tracker(PlanPath::PlainBlock);
        let late = tracker.monotone_fraction(0.9);
        let early = tracker.monotone_fraction(0.2);
        assert!((late - 0.9).abs() < 1e-6);
        assert!((early - late).abs() < 1e-9, "a late lane's report wins");

        let scanned = Tracker {
            base: 0.35,
            ..self::tracker(PlanPath::PlainBlock)
        };
        assert!((scanned.monotone_fraction(0.0) - 0.35).abs() < 1e-6);
        assert!((scanned.monotone_fraction(1.0) - 1.0).abs() < 1e-6);
    }
}
