//! "Measure the Pattern": the rock stack of one trial, and of the Baseline it is read against,
//! traced on demand under the Grading tray.
//!
//! It never runs by itself: the button in the Trials detail starts it, for the selected trial
//! only (about 33 units, and as many again once per Baseline and material). One thread does
//! the work and the UI thread's timer polls it; the thread never calls back, like
//! [`super::rescore`]. The material is resolved as the re-score resolves it, so the pattern
//! figures and the trial's other figures describe one stone.

use crate::gui::{
    background::PolledJob, editor::material_lookup::StoneMaterial, long_jobs::JobTicket,
};
use pleochroma::{color::metrics::PatternFigures, geometry::meet_solver::SolvedTier};
use pleochroma_cut_core::Design;
use pleochroma_editor::trials::{BaselinePattern, MeasuredPattern, NoPattern, measured_pattern};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

/// A design to trace, with its masts when they are at hand.
pub(super) struct Subject {
    pub design: Design,
    /// Its solved masts; without them the design is solved on the thread.
    pub solved: Option<Vec<SolvedTier>>,
}

/// The Baseline a run reads the trial against.
pub(super) enum BaselineJob {
    /// Nothing to trace: no Baseline, one that gives no stone, or figures of an earlier run.
    Known(Option<Box<PatternFigures>>),
    /// Its design, to be traced.
    Trace(Box<Subject>),
}

/// Everything a run reads, owned so it can move to the worker thread.
pub(super) struct Job {
    /// The trial's number: the figures are filed under it.
    pub number: u32,
    /// The trial's design.
    pub trial: Subject,
    /// The Baseline the trial is read against.
    pub baseline: BaselineJob,
    /// The material of the design now, resolved against the catalogue by the caller (an
    /// unusable one is refused there, with a message).
    pub material: StoneMaterial,
}

/// A running job, seen from the UI thread. Dropping it stops the job.
pub(super) struct Run {
    number: u32,
    /// The trial's figures, or why it has none (the detail then says so).
    pub(super) job: PolledJob<Result<MeasuredPattern, NoPattern>>,
    /// Says that the run is under way, until it is dropped with the run; `None` in a test,
    /// which has no window.
    pub(super) ticket: Option<JobTicket>,
}

impl Run {
    /// The trial's number this run measures.
    #[must_use]
    pub(super) const fn number(&self) -> u32 {
        self.number
    }
}

/// Starts `job` on a worker thread.
///
/// # Errors
///
/// The operating system refused the thread.
pub(super) fn start(job: Job) -> io::Result<Run> {
    let number = job.number;
    let job = PolledJob::start("trials-pattern", 1, move |control| {
        run(&job, control.flag())
    })?;
    Ok(Run {
        number,
        job,
        ticket: None,
    })
}

/// Traces the trial, then the Baseline.
fn run(job: &Job, cancel: &AtomicBool) -> Result<MeasuredPattern, NoPattern> {
    let baseline = match &job.baseline {
        BaselineJob::Known(figures) => BaselinePattern::Known(figures.as_deref()),
        BaselineJob::Trace(subject) => {
            BaselinePattern::Trace(&subject.design, subject.solved.as_deref())
        }
    };
    measured_pattern(
        (&job.trial.design, job.trial.solved.as_deref()),
        baseline,
        &job.material,
        &|| cancel.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
impl Run {
    /// A run of trial `number` that has ended with `result`, for the hub's tests.
    pub(super) fn finished(number: u32, result: &Result<MeasuredPattern, NoPattern>) -> Self {
        let result = *result;
        let mut job = PolledJob::start("trials-pattern", 1, move |_| result)
            .expect("the thread starts");
        job.wait();
        Self {
            number,
            job,
            ticket: None,
        }
    }
}
