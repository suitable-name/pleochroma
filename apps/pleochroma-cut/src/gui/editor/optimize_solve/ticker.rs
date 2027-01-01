//! The progress ticker of an Optimize run, and the delivery of its one outcome.

use super::{
    OptimizeRunOutcome, OptimizeSolveProgress, StartCell, TICK_INTERVAL, start_for_stage,
    tick_may_paint,
};
use crate::gui::thread_start::start_thread;
use pleochroma_cut_core::optimize::SearchStage;
use slint::{ComponentHandle, Weak};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    },
    thread,
    time::Instant,
};

/// Hands the run's one outcome to its `on_done`.
pub(super) fn finish_run<T, D: FnOnce(&T, OptimizeRunOutcome)>(
    ui: &T,
    on_done: &Mutex<Option<D>>,
    outcome: OptimizeRunOutcome,
) {
    let taken = on_done
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(done) = taken {
        done(ui, outcome);
    }
}

/// What the progress ticker reads and when it stops.
pub(super) struct TickerFeeds {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) done: Arc<AtomicBool>,
    pub(super) stage: Arc<AtomicU8>,
    pub(super) evaluations: Arc<AtomicUsize>,
    pub(super) max_evaluations: Arc<AtomicUsize>,
    pub(super) start: Arc<StartCell>,
}

/// Starts the ticker, which throttles UI redraws. It reads the real evaluation count, never an
/// estimate.
///
/// # Errors
///
/// The system refused the thread.
pub(super) fn spawn_ticker<T, P>(
    ui_weak: Weak<T>,
    feeds: TickerFeeds,
    on_progress: P,
) -> std::io::Result<()>
where
    T: ComponentHandle + 'static,
    P: Fn(&T, OptimizeSolveProgress) + Send + 'static + Clone,
{
    start_thread("optimize-progress", move || {
        let start = Instant::now();
        loop {
            thread::sleep(TICK_INTERVAL);
            if feeds.done.load(Ordering::Relaxed) || feeds.cancel.load(Ordering::Relaxed) {
                break;
            }
            let stage = SearchStage::from_code(feeds.stage.load(Ordering::Relaxed));
            let progress = OptimizeSolveProgress {
                evaluations: feeds.evaluations.load(Ordering::Relaxed),
                max_evaluations: feeds.max_evaluations.load(Ordering::Relaxed),
                stage,
                start: start_for_stage(stage, feeds.start.load()),
                elapsed: start.elapsed(),
            };
            let on_progress = on_progress.clone();
            let cancel_at_delivery = Arc::clone(&feeds.cancel);
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                // A tick queued before a Cancel must not repaint the "Cancelling" status.
                if tick_may_paint(&cancel_at_delivery) {
                    on_progress(&ui, progress);
                }
            });
        }
    })
    .map(|_| ())
}
