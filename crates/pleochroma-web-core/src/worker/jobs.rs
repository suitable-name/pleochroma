//! The Worker's solve jobs: what a running job may call ([`JobEnv`]), the cancel watch
//! every progress hook polls, the one progress throttle ([`ReportGate`]), and the runners
//! of the solve and Deep Solve jobs.

use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use pleochroma::{color::metrics::SweepProgress, geometry::meet_solver::SolveProgress};
use pleochroma_cut_core::optimize::SearchStage;
use pleochroma_editor::optimize_view::optimize_progress_status;

use super::{CANCEL_POLL_INTERVAL_MS, CancelProbe};
use crate::{
    protocol::FromWorker,
    solve::{
        DeepSolveParams, JobProgress, ProgressReport, SolveHooks, SolveRequest, SolveResponse,
        deep_progress_status, design_from_toml, handle_solve_with, run_deep_solve, sweep_fraction,
        sweep_status,
    },
};

/// How often a running job's progress reaches the page at most (a stage change is always
/// reported): a search reports after every tier decision, far more often than a status
/// line can be read.
pub(super) const PROGRESS_INTERVAL_MS: f64 = 200.0;

/// What a running job may call besides its own computation.
pub(super) struct JobEnv<'a> {
    pub(super) now_ms: &'a dyn Fn() -> f64,
    pub(super) emit: &'a dyn Fn(FromWorker),
    /// The cancel URL the page named for this job, if any.
    pub(super) watch: Option<&'a str>,
    /// Asks what the URL says.
    pub(super) probe: &'a dyn Fn(&str) -> CancelProbe,
    /// The Worker's cancel mark (`WorkerHandler::cancel_mark`).
    pub(super) mark: &'a AtomicU64,
}

/// The URL a [`crate::protocol::ToWorker::WatchCancel`] named for `job_id`, consuming the
/// pending one (a watch never outlives the next job, whichever job that is).
pub(super) fn take_watch(pending: &mut Option<(u64, String)>, job_id: u64) -> Option<String> {
    pending
        .take()
        .and_then(|(watched, url)| (watched == job_id).then_some(url))
}

/// Throttled polling of a job's cancel URL, with the Worker's message-cancel mark as a
/// second, cheaper source.
///
/// A small state machine: the URL is asked at most once per [`CANCEL_POLL_INTERVAL_MS`];
/// [`CancelProbe::Live`] changes nothing, [`CancelProbe::Revoked`] is a cancel, and
/// [`CancelProbe::Unavailable`] retires the URL for the rest of the job (the probe
/// cannot run here, so asking again would only cost time) -- the watch then answers from
/// the message mark alone.
pub(super) struct CancelWatch<'a> {
    url: Option<&'a str>,
    probe: &'a dyn Fn(&str) -> CancelProbe,
    /// `(mark, job_id)`: the job is cancelled once `job_id < mark`.
    message: Option<(&'a AtomicU64, u64)>,
    last_ms: Cell<f64>,
    /// `false` once the probe reported [`CancelProbe::Unavailable`].
    probe_works: Cell<bool>,
}

impl<'a> CancelWatch<'a> {
    pub(super) fn new(
        url: Option<&'a str>,
        probe: &'a dyn Fn(&str) -> CancelProbe,
        message: Option<(&'a AtomicU64, u64)>,
    ) -> Self {
        Self {
            url,
            probe,
            message,
            last_ms: Cell::new(f64::NEG_INFINITY),
            probe_works: Cell::new(true),
        }
    }

    /// Delays the first look at the URL to one poll interval after `start_ms`.
    pub(super) fn starting_at(self, start_ms: f64) -> Self {
        self.last_ms.set(start_ms);
        self
    }

    /// Whether a [`crate::protocol::ToWorker::Cancel`] named the job.
    fn cancelled_by_message(&self) -> bool {
        self.message
            .is_some_and(|(mark, job_id)| job_id < mark.load(Ordering::Relaxed))
    }

    /// Whether the job is cancelled, at time `now_ms`. Asks the URL at most once per
    /// [`CANCEL_POLL_INTERVAL_MS`]; in between it answers `false` for the URL.
    pub(super) fn cancelled(&self, now_ms: f64) -> bool {
        if self.cancelled_by_message() {
            return true;
        }
        let Some(url) = self.url.filter(|_| self.probe_works.get()) else {
            return false;
        };
        if now_ms - self.last_ms.get() < CANCEL_POLL_INTERVAL_MS {
            return false;
        }
        self.last_ms.set(now_ms);
        match (self.probe)(url) {
            CancelProbe::Live => false,
            CancelProbe::Revoked => true,
            CancelProbe::Unavailable => {
                self.probe_works.set(false);
                false
            }
        }
    }

    /// [`Self::cancelled`] for a caller with no clock reading of its own: the clock is
    /// read only when the URL could still be asked.
    pub(super) fn cancelled_reading(&self, clock: &dyn Fn() -> f64) -> bool {
        if self.url.is_none() || !self.probe_works.get() {
            return self.cancelled_by_message();
        }
        self.cancelled(clock())
    }
}

/// The one throttle of every progress hook.
pub(super) struct ReportGate<K> {
    last_ms: Cell<f64>,
    last_stage: Cell<Option<K>>,
}

impl<K> ReportGate<K> {
    /// A gate that has passed nothing yet: the first report always passes.
    pub(super) const fn new() -> Self {
        Self {
            last_ms: Cell::new(f64::NEG_INFINITY),
            last_stage: Cell::new(None),
        }
    }

    /// Whether a report of `stage` at `now_ms` passes: true when the stage differs from
    /// the last one passed or [`PROGRESS_INTERVAL_MS`] has passed since the last pass.
    /// A pass remembers `now_ms` and `stage`.
    pub(super) fn pass(&self, now_ms: f64, stage: K) -> bool
    where
        K: Copy + PartialEq,
    {
        let stage_changed = self.last_stage.get() != Some(stage);
        if !stage_changed && now_ms - self.last_ms.get() < PROGRESS_INTERVAL_MS {
            return false;
        }
        self.last_ms.set(now_ms);
        self.last_stage.set(Some(stage));
        true
    }
}

/// The progress hook of an Optimize or Retarget search: polls the job's cancel URL, sets
/// `cancel` when the page gave up, and reports the stage and the evaluation count through
/// `env.emit`, throttled by a [`ReportGate`] on the stage.
fn search_hook<'a>(
    job_id: u64,
    start_ms: f64,
    env: &'a JobEnv<'a>,
    watch: &'a CancelWatch<'a>,
    cancel: &'a AtomicBool,
) -> impl Fn(ProgressReport) + 'a {
    let gate = ReportGate::<SearchStage>::new();
    move |report: ProgressReport| {
        let now = (env.now_ms)();
        if watch.cancelled(now) {
            cancel.store(true, Ordering::Relaxed);
        }
        if !gate.pass(now, report.stage) {
            return;
        }
        let elapsed_secs = pleochroma::cast::f64_to_f32((now - start_ms) / 1000.0);
        let counting = matches!(
            report.stage,
            SearchStage::Screening
                | SearchStage::Rows
                | SearchStage::Coordinate
                | SearchStage::Polish
        );
        let fraction = (counting && report.max_evaluations > 0)
            .then(|| (report.evaluations as f32 / report.max_evaluations as f32).clamp(0.0, 1.0));
        (env.emit)(FromWorker::Progress {
            job_id,
            message: optimize_progress_status(
                report.stage,
                report.evaluations,
                report.max_evaluations,
                // The web runs one start (no `on_start` report to show).
                None,
                elapsed_secs,
            ),
            fraction,
        });
    }
}

/// The progress hook of a tilt sweep: polls the job's cancel URL, sets `cancel` when the
/// page gave up, and reports the axis and its share through `env.emit`, throttled by a
/// [`ReportGate`] on the axis.
fn sweep_hook<'a>(
    job_id: u64,
    env: &'a JobEnv<'a>,
    watch: &'a CancelWatch<'a>,
    cancel: &'a AtomicBool,
) -> impl Fn(SweepProgress) + 'a {
    let gate = ReportGate::new();
    move |progress: SweepProgress| {
        let now = (env.now_ms)();
        if watch.cancelled(now) {
            cancel.store(true, Ordering::Relaxed);
        }
        if !gate.pass(now, progress.axis) {
            return;
        }
        (env.emit)(FromWorker::Progress {
            job_id,
            message: sweep_status(progress),
            fraction: Some(sweep_fraction(progress)),
        });
    }
}

/// The progress hook of every other counted job: polls the job's cancel URL, sets
/// `cancel` when the page gave up, and emits the report as a [`FromWorker::Progress`]
/// through `env.emit`, throttled by a [`ReportGate`] on the stage. The fraction is clamped
/// to `0..=1`.
pub(super) fn job_hook<'a>(
    job_id: u64,
    env: &'a JobEnv<'a>,
    watch: &'a CancelWatch<'a>,
    cancel: &'a AtomicBool,
) -> impl Fn(JobProgress) + 'a {
    let gate = ReportGate::new();
    move |report: JobProgress| {
        let now = (env.now_ms)();
        if watch.cancelled(now) {
            cancel.store(true, Ordering::Relaxed);
        }
        if !gate.pass(now, report.stage) {
            return;
        }
        (env.emit)(FromWorker::Progress {
            job_id,
            message: report.message,
            fraction: report.fraction.map(|f| f.clamp(0.0, 1.0)),
        });
    }
}

/// Runs one Deep Solve job: the verified search with a progress hook that shows the phase
/// and the elapsed time (throttled to [`PROGRESS_INTERVAL_MS`], no fraction). The hook also
/// polls the job's cancel URL.
pub(super) fn run_deep_job(
    job_id: u64,
    design_toml: &str,
    params: &DeepSolveParams,
    start_ms: f64,
    env: &JobEnv<'_>,
) -> SolveResponse {
    let JobEnv {
        now_ms,
        emit,
        watch,
        probe,
        mark,
    } = *env;
    let design = match design_from_toml(design_toml) {
        Ok(design) => design,
        Err(message) => return SolveResponse::InvalidDesign { message },
    };
    let cancel = AtomicBool::new(false);
    let watch = CancelWatch::new(watch, probe, Some((mark, job_id)));
    let last_ms = Cell::new(f64::NEG_INFINITY);
    let on_progress = |progress: SolveProgress| {
        let now = now_ms();
        if watch.cancelled(now) {
            cancel.store(true, Ordering::Relaxed);
        }
        if now - last_ms.get() < PROGRESS_INTERVAL_MS {
            return;
        }
        last_ms.set(now);
        let elapsed_secs = pleochroma::cast::f64_to_f32((now - start_ms) / 1000.0);
        emit(FromWorker::Progress {
            job_id,
            message: deep_progress_status(progress, elapsed_secs),
            fraction: None,
        });
    };
    run_deep_solve(&design, params, &cancel, &on_progress)
}

/// Runs one solve job, turning its search, sweep and counted-job progress into throttled
/// [`FromWorker::Progress`] messages through `env.emit`, and stopping the search when
/// the job's cancel URL says the page gave up.
pub(super) fn run_solve_job(
    job_id: u64,
    design_toml: &str,
    request: &SolveRequest,
    start_ms: f64,
    env: &JobEnv<'_>,
) -> SolveResponse {
    // Set by the progress hooks below, which the search calls between tier decisions.
    let cancel = AtomicBool::new(false);
    let watch = CancelWatch::new(env.watch, env.probe, Some((env.mark, job_id)));
    let on_progress = search_hook(job_id, start_ms, env, &watch, &cancel);
    let on_sweep = sweep_hook(job_id, env, &watch, &cancel);
    let on_job = job_hook(job_id, env, &watch, &cancel);
    handle_solve_with(
        design_toml,
        request,
        &SolveHooks {
            cancel: &cancel,
            on_progress: &on_progress,
            on_sweep: &on_sweep,
            on_job: &on_job,
            now_ms: env.now_ms,
        },
    )
}
