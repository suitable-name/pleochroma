//! The analysis thread's loop: take a job, run the shared solve handler, store the result
//! if the job is still the newest of its kind.

use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};

use pleochroma::{
    color::metrics::{MetricsCache, SweepProgress},
    renderer::env_map::EnvironmentMap,
};
use pleochroma_web_core::solve::{
    MetricsParams, SolveHooks, SolveResponse, TiltParams, run_metrics_with_geometry,
    run_tilt_with_geometry, sweep_fraction, sweep_status,
};

use super::{Kind, MetricsReading, Shared, TILT_POINTS, TiltReading, inputs::HDR_ID};

/// How often a running sweep tells the UI about its progress.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// What a job measures.
pub(super) enum Params {
    /// The five metrics, with the HDR map they are scored under (if any).
    Metrics(Box<MetricsParams>, Option<Arc<EnvironmentMap>>),
    /// The tilt sweep.
    Tilt(Box<TiltParams>),
}

impl Params {
    /// Metrics inputs.
    pub(super) fn metrics(params: MetricsParams, hdr: Option<Arc<EnvironmentMap>>) -> Self {
        Self::Metrics(Box::new(params), hdr)
    }

    /// Tilt inputs.
    pub(super) fn tilt(params: TiltParams) -> Self {
        Self::Tilt(Box::new(params))
    }
}

/// One queued measurement.
pub(super) struct Job {
    pub(super) tools: Vec<pleochroma::geometry::tool::ToolPrimitive>,
    pub(super) policy: Arc<crate::compute_policy::ComputePolicy>,
    pub(super) kind: Kind,
    /// The generation `enqueue` got for it; the job is stale once a newer one exists.
    pub(super) generation: u64,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) params: Params,
}

/// How a job ended.
pub(super) enum Outcome {
    Metrics(MetricsReading),
    Tilt(TiltReading),
    Cancelled,
    Failed(String),
    /// The view could not be measured; the numbers of an earlier one go.
    Unavailable(&'static str),
}

/// The thread body: runs jobs until the channel closes.
pub(super) fn run_loop(shared: &Shared, receiver: &Receiver<Job>) {
    let mut cache: Option<MetricsCache> = None;
    for job in receiver {
        // A newer request (or a cancel) made this one obsolete while it waited.
        if job.cancel.load(Ordering::Relaxed)
            || !shared.generation(job.kind).is_current(job.generation)
        {
            continue;
        }
        let permit = job.policy.acquire(&|| job.cancel.load(Ordering::Relaxed));
        let Some(permit) = permit else {
            finish(shared, &job, Outcome::Cancelled);
            continue;
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| run(shared, &job, &mut cache)))
            .unwrap_or_else(|_| {
                Outcome::Failed("The measurement stopped unexpectedly.".to_owned())
            });
        drop(permit);
        let outcome = if job.cancel.load(Ordering::Relaxed) {
            Outcome::Cancelled
        } else {
            outcome
        };
        finish(shared, &job, outcome);
    }
}

/// Runs `job` to its outcome.
pub(super) fn run(shared: &Shared, job: &Job, cache: &mut Option<MetricsCache>) -> Outcome {
    match &job.params {
        Params::Metrics(params, hdr) => {
            let held = hdr.as_deref().map(|map| (HDR_ID, map));
            metrics_outcome(run_metrics_with_geometry(cache, params, held, &job.tools))
        }
        Params::Tilt(params) => run_sweep(shared, job, params),
    }
}

/// The outcome of a metrics answer. A view without figures carries placeholders, which
/// never become a reading.
pub(super) fn metrics_outcome(response: SolveResponse) -> Outcome {
    match response {
        SolveResponse::Metrics(data) => data
            .measurement
            .absence_text()
            .map_or_else(|| Outcome::Metrics(data.into()), Outcome::Unavailable),
        SolveResponse::AnalysisFailed { message, .. } => Outcome::Failed(message),
        _ => Outcome::Failed("The measurement gave an unexpected answer.".to_owned()),
    }
}

/// Runs the tilt sweep, reporting progress now and then and stopping when cancelled.
fn run_sweep(shared: &Shared, job: &Job, params: &TiltParams) -> Outcome {
    let last = Cell::new(None::<Instant>);
    let on_sweep = |progress: SweepProgress| {
        if job.policy.paused() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        let due = last
            .get()
            .is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL);
        if !due {
            return;
        }
        last.set(Some(Instant::now()));
        let updated = {
            let mut inner = shared.lock();
            match inner.tilt.busy.as_mut() {
                Some(busy) if busy.generation == job.generation => {
                    busy.progress = Some((sweep_fraction(progress), sweep_status(progress)));
                    true
                }
                _ => false,
            }
        };
        if updated {
            shared.notify();
        }
    };
    let hooks = SolveHooks {
        cancel: &job.cancel,
        on_progress: &|_| {},
        on_sweep: &on_sweep,
        ..SolveHooks::quiet(&job.cancel)
    };
    match run_tilt_with_geometry(params, &hooks, &job.tools, Some(1)) {
        SolveResponse::TiltCurves(data) => {
            let well_formed = data.axes.len() == 4
                && data.axes.iter().all(|axis| {
                    [&axis.brilliance, &axis.extinction, &axis.windowing]
                        .iter()
                        .all(|curve| curve.len() == TILT_POINTS)
                });
            if well_formed {
                Outcome::Tilt(TiltReading { axes: data.axes })
            } else {
                Outcome::Failed("The sweep returned malformed curves.".to_owned())
            }
        }
        SolveResponse::Cancelled => Outcome::Cancelled,
        SolveResponse::AnalysisFailed { message, .. } => Outcome::Failed(message),
        _ => Outcome::Failed("The sweep gave an unexpected answer.".to_owned()),
    }
}

/// Stores `outcome` when `job` is still the newest of its kind, then tells the UI.
///
/// An older job's answer, success or failure, changes nothing. A newest answer is stored
/// with the inputs it was asked for, and the views compare those with the app as it stands.
pub(super) fn finish(shared: &Shared, job: &Job, outcome: Outcome) {
    {
        let mut inner = shared.lock();
        let busy = match job.kind {
            Kind::Metrics => inner.metrics.busy.as_ref(),
            Kind::Tilt => inner.tilt.busy.as_ref(),
        };
        if !shared.generation(job.kind).is_current(job.generation)
            || busy.is_none_or(|busy| busy.generation != job.generation)
        {
            return;
        }
        let outcome = if job.cancel.load(Ordering::Relaxed) {
            Outcome::Cancelled
        } else {
            outcome
        };
        match (job.kind, outcome) {
            (Kind::Metrics, Outcome::Metrics(reading)) => {
                if let Some(busy) = inner.metrics.busy.take() {
                    inner.metrics.result = Some((reading, busy.key));
                }
            }
            (Kind::Tilt, Outcome::Tilt(reading)) => {
                if let Some(busy) = inner.tilt.busy.take() {
                    inner.tilt.result = Some((Arc::new(reading), busy.key));
                }
            }
            (Kind::Metrics, Outcome::Failed(message)) => {
                if let Some(busy) = inner.metrics.busy.take() {
                    inner.metrics.error = Some((message, busy.key));
                }
            }
            (Kind::Metrics, Outcome::Unavailable(reason)) => {
                if let Some(busy) = inner.metrics.busy.take() {
                    inner.metrics.result = None;
                    inner.metrics.error = Some((reason.to_owned(), busy.key));
                }
            }
            (Kind::Tilt, Outcome::Failed(message)) => {
                if let Some(busy) = inner.tilt.busy.take() {
                    inner.tilt.error = Some((message, busy.key));
                }
            }
            // A cancelled job whose request is still the newest (nothing replaced it):
            // just stop being busy. Mismatched kinds cannot happen.
            (Kind::Metrics, _) => inner.metrics.busy = None,
            (Kind::Tilt, _) => inner.tilt.busy = None,
        }
    }
    shared.notify();
}
