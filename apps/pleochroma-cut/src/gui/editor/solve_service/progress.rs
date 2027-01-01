//! The progress of one request on its way to the window.
//!
//! The worker only leaves the newest report in a slot; the window takes it, at most every
//! [`PROGRESS_THROTTLE`]. Time alone decides when a report is shown, and the last report before
//! a pause is never lost.

use super::{PostLater, SolveProgressReport};
use pleochroma::geometry::meet_solver::SolveProgress;
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// The shortest time between two deliveries to the window.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

/// The newest progress of one request on its way to the window.
pub(super) struct ProgressFeed {
    generation: u64,
    show: Arc<dyn Fn(SolveProgressReport) + Send + Sync>,
    newest: Mutex<Option<SolveProgress>>,
    /// A delivery is on its way, so a report only has to be left in `newest`.
    queued: AtomicBool,
    /// The result is being shown: nothing is delivered any more.
    ended: AtomicBool,
    last: Mutex<Option<Instant>>,
}

/// How long the next delivery has to wait at `now` after the one at `last`.
fn wait_before_next(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |last| {
        PROGRESS_THROTTLE.saturating_sub(now.saturating_duration_since(last))
    })
}

impl ProgressFeed {
    /// A feed for the request of `generation` that hands its reports to `show`.
    pub(super) const fn new(
        generation: u64,
        show: Arc<dyn Fn(SolveProgressReport) + Send + Sync>,
    ) -> Self {
        Self {
            generation,
            show,
            newest: Mutex::new(None),
            queued: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            last: Mutex::new(None),
        }
    }

    /// Leaves `progress` as the newest report, and posts one delivery when none is on its way.
    /// Called on the worker.
    pub(super) fn report(self: &Arc<Self>, progress: SolveProgress, post: &PostLater) {
        *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
        if !self.queued.swap(true, Ordering::SeqCst) {
            let feed = Arc::clone(self);
            post(Box::new(move || feed.arrive(Instant::now())));
        }
    }

    /// Closes the feed. Called on the window thread right before the result is shown, so no
    /// progress follows it.
    pub(super) fn end(&self) {
        self.ended.store(true, Ordering::SeqCst);
    }

    /// Delivers now when the interval since the last delivery has passed, else at its end.
    fn arrive(self: &Arc<Self>, now: Instant) {
        let last = *self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let wait = wait_before_next(last, now);
        if wait.is_zero() {
            self.deliver(now);
        } else {
            let feed = Arc::clone(self);
            slint::Timer::single_shot(wait, move || feed.deliver(Instant::now()));
        }
    }

    /// Hands the newest report to the window, unless the feed has ended.
    fn deliver(&self, now: Instant) {
        // Cleared first: a report that comes from here on posts a delivery of its own.
        self.queued.store(false, Ordering::SeqCst);
        let newest = self
            .newest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(progress) = newest else {
            return;
        };
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
        (self.show)(SolveProgressReport {
            generation: self.generation,
            progress,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::SolvePhase;
    use pleochroma_cut_ui_units::{on_ui_thread, pump};

    /// The closures a feed has posted and that have not run yet.
    type PostedRuns = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

    /// A feed, the closures it posted and the sweeps it showed.
    struct Fixture {
        feed: Arc<ProgressFeed>,
        post: PostLater,
        posted: PostedRuns,
        seen: Arc<Mutex<Vec<u32>>>,
    }

    impl Fixture {
        fn new() -> Self {
            let posted = PostedRuns::default();
            let into = Arc::clone(&posted);
            let post: PostLater = Arc::new(move |run| into.lock().expect("posted").push(run));
            let seen = Arc::new(Mutex::new(Vec::new()));
            let shown = Arc::clone(&seen);
            let feed = Arc::new(ProgressFeed::new(
                3,
                Arc::new(move |report: SolveProgressReport| {
                    shown.lock().expect("seen").push(report.progress.sweep);
                }),
            ));
            Self {
                feed,
                post,
                posted,
                seen,
            }
        }

        fn report(&self, sweep: u32) {
            let progress = SolveProgress {
                phase: SolvePhase::Refine,
                sweep,
                max_sweeps: 60,
                blocks_done: 0,
                blocks_total: 1,
            };
            self.feed.report(progress, &self.post);
        }

        /// Runs what was posted and returns how many closures that were.
        fn run_posted(&self) -> usize {
            let waiting = std::mem::take(&mut *self.posted.lock().expect("posted"));
            let count = waiting.len();
            for run in waiting {
                run();
            }
            count
        }

        fn seen(&self) -> Vec<u32> {
            self.seen.lock().expect("seen").clone()
        }
    }

    #[test]
    fn a_burst_of_reports_becomes_one_delivery_with_the_newest() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            for n in 1..=50 {
                fixture.report(n);
            }
            assert_eq!(fixture.run_posted(), 1);
            assert_eq!(fixture.seen(), [50]);
            fixture.report(51);
            assert_eq!(fixture.posted.lock().expect("posted").len(), 1);
        });
    }

    #[test]
    fn the_wait_is_the_rest_of_the_interval() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let rows = [
            (None, t, ms(0)),
            (Some(t), t, ms(100)),
            (Some(t), t + ms(30), ms(70)),
            (Some(t), t + ms(99), ms(1)),
            (Some(t), t + ms(100), ms(0)),
            (Some(t), t + Duration::from_secs(5), ms(0)),
            (Some(t + Duration::from_secs(1)), t, ms(100)),
        ];
        for (row, (last, now, wait)) in rows.into_iter().enumerate() {
            assert_eq!(wait_before_next(last, now), wait, "row {row}");
        }
    }

    #[test]
    fn a_report_inside_the_interval_comes_at_its_end() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            let t = Instant::now();
            fixture.report(1);
            fixture.feed.arrive(t);
            fixture.report(2);
            fixture.feed.arrive(t + Duration::from_millis(40));
            assert_eq!(fixture.seen(), [1]);
            pump(59);
            assert_eq!(fixture.seen(), [1]);
            let posted = fixture.posted.lock().expect("posted").len();
            fixture.report(3);
            assert_eq!(
                fixture.posted.lock().expect("posted").len(),
                posted,
                "one delivery is still on its way"
            );
            pump(1);
            assert_eq!(fixture.seen(), [1, 3]);
        });
    }

    #[test]
    fn no_progress_follows_the_result() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            fixture.report(1);
            fixture.feed.end();
            fixture.run_posted();
            fixture.report(2);
            fixture.run_posted();
            assert_eq!(fixture.seen(), [] as [u32; 0]);
        });
    }
}
