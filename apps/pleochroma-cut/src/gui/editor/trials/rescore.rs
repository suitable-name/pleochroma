//! "Re-score Trials": scoring the trials whose figures were scored in another material, with
//! other optics, under another Crystal Axis, or not at all, under the material and the axis of
//! the design now.
//!
//! The same scoring as the Baseline strip, the Angle Sweep and Optimize (the Grading tray), so a
//! re-scored trial compares directly with the Baseline. One thread scores the trials one after
//! the other and the UI thread's timer files what has come in ([`Run::drain`]); the thread never
//! calls back (the UI thread owns `Rc`s it cannot reach). The material is resolved by the caller
//! (an unusable one is refused there, with a message) and each figure is filed under the key the
//! caller worked out for the conditions it was scored under ([`Item::filed_under`]).
//!
//! A trial whose scoring panics fails alone ([`Outcome::Failed`]); the others are still scored.

use crate::gui::{
    background::{self, PolledJob},
    editor::material_lookup::StoneMaterial,
    long_jobs::JobTicket,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::sweep::{Cancelled, RowMetrics, ScoreOutcome, SweepOptions, score_design};
use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// One trial to score.
pub(super) struct Item {
    pub number: u32,
    /// The trial's design with the Crystal Axis of the design now: what is scored.
    pub design: Design,
    /// The key the figures are filed under: the material and optics of the design now, the
    /// trial's own effects and the axis it was scored under.
    pub filed_under: String,
    /// Its masts when it has them; without, the scoring solves the design itself.
    pub solved: Option<Vec<SolvedTier>>,
}

/// Everything a run reads, owned so it can move to the worker thread.
pub(super) struct Job {
    pub items: Vec<Item>,
    /// The material of the design now, resolved against the catalogue.
    pub material: StoneMaterial,
}

/// How the scoring of one trial ended.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Outcome {
    /// Its figures.
    Figures(Box<RowMetrics>),
    /// The design gives no stone.
    NoStone,
    /// The scoring panicked.
    Failed,
}

/// One trial's result and the key it is filed under ([`Item::filed_under`]).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Scored {
    pub number: u32,
    pub outcome: Outcome,
    pub filed_under: String,
}

/// A running job, seen from the UI thread. Dropping it stops the job.
pub(super) struct Run {
    pub(super) job: PolledJob<()>,
    pub(super) results: Arc<Mutex<Vec<Scored>>>,
    /// The key of the design when the run started.
    pub(super) asked_under: String,
    /// Says that the run is under way, until it is dropped with the run; `None` in a test,
    /// which has no window.
    pub(super) ticket: Option<JobTicket>,
}

impl Run {
    /// The results that came in since the last call. The thread stores every result before it
    /// ends, so what is drained after [`PolledJob::poll`] saw the end is everything.
    pub(super) fn drain(&self) -> Vec<Scored> {
        std::mem::take(&mut *self.results.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
impl Run {
    /// A run that has ended and holds `results`, for the hub's tests.
    pub(super) fn over(results: Vec<Scored>) -> Self {
        let mut job = PolledJob::start("trials-rescore", 1, |_| ()).expect("the thread starts");
        job.wait();
        Self {
            job,
            results: Arc::new(Mutex::new(results)),
            asked_under: String::new(),
            ticket: None,
        }
    }
}

/// Starts `job` on a worker thread.
///
/// # Errors
///
/// The operating system refused the thread.
pub(super) fn start(job: Job) -> io::Result<Run> {
    let results = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::clone(&results);
    let total = job.items.len();
    let job = PolledJob::start("trials-rescore", total, move |control| {
        #[cfg(feature = "ui-harness")]
        let was_held = crate::harness_support::TRIAL_SCORE_WORKERS.wait();
        run(&job, control.flag(), &shared);
        #[cfg(feature = "ui-harness")]
        if was_held {
            crate::harness_support::note_held_trial_score_finished();
        }
    })?;
    Ok(Run {
        job,
        results,
        asked_under: String::new(),
        ticket: None,
    })
}

/// Scores every item under the Grading tray, storing each result as it is done.
pub(super) fn run(job: &Job, cancel: &AtomicBool, results: &Mutex<Vec<Scored>>) {
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    run_with(&job.items, cancel, results, |item| {
        score_design(
            &item.design,
            item.solved.as_deref(),
            &job.material,
            &options,
            cancel,
        )
    });
}

/// Scores `items` with `score` until the end or a cancel; a panic is the result of its item.
pub(super) fn run_with(
    items: &[Item],
    cancel: &AtomicBool,
    results: &Mutex<Vec<Scored>>,
    score: impl Fn(&Item) -> Result<ScoreOutcome, Cancelled>,
) {
    for item in items {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let outcome = match background::guarded("scoring a trial", || score(item)) {
            Ok(Ok(ScoreOutcome::Scored(scored))) => Outcome::Figures(Box::new(scored.metrics)),
            Ok(Ok(ScoreOutcome::NoStone(_))) => Outcome::NoStone,
            Ok(Err(Cancelled)) => return,
            Err(_) => Outcome::Failed,
        };
        results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Scored {
                number: item.number,
                outcome,
                filed_under: item.filed_under.clone(),
            });
    }
}
