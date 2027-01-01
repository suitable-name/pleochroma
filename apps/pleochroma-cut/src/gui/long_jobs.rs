//! The long jobs of the window: what runs, what each holds and how it ends.
//!
//! A job is running while its [`JobTicket`] lives. The ticket holds the status-strip chip with
//! its Cancel, the render hold and the `*_running` flag of the job, so that none of them can be
//! left behind: [`JobTicket::finish`] ends the job at once, and dropping the ticket, also on a
//! worker thread or in a panic, ends it on the next turn of the event loop. Which jobs may run
//! together is the rule of `pleochroma_editor::long_jobs`.
//!
//! The list belongs to the window and is read and written on the UI thread only.

use crate::{
    BatchModel, EditorModel, LibraryModel, LongJobModel, MainWindow, RiBatchModel, SweepModel,
    gui::{
        editor::activity_registry, messages::MessageKind, render::render_hold, show_toast,
        window_local::window_local,
    },
};
use pleochroma_editor::long_jobs::{LongJob, blocking};
use slint::ComponentHandle;
use std::sync::atomic::{AtomicU64, Ordering};

/// The number of the next job. One count for the process, so that a late ticket of an earlier
/// window ends nothing.
static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

window_local! {
    /// The jobs that run, in start order.
    static JOBS: JobList, holds: |_| false;
}

/// A job to start.
pub struct JobSpec {
    /// Which job.
    pub(crate) job: LongJob,
    /// Its row on the status strip, if it has one.
    pub(crate) chip: Option<JobChip>,
}

impl JobSpec {
    /// A job without a row on the status strip.
    pub(crate) const fn plain(job: LongJob) -> Self {
        Self { job, chip: None }
    }

    /// A job listed on the status strip as `label`, whose Cancel calls `cancel`.
    pub(crate) fn with_chip(job: LongJob, label: impl Into<String>, cancel: Box<dyn Fn()>) -> Self {
        Self {
            job,
            chip: Some(JobChip {
                label: label.into(),
                cancel: Some(cancel),
            }),
        }
    }
}

/// The row of a job on the status strip.
pub struct JobChip {
    /// The text of the row.
    pub(crate) label: String,
    /// What its Cancel does; `None` shows no Cancel.
    pub(crate) cancel: Option<Box<dyn Fn()>>,
}

/// The number of one run; it starts at 1 and only grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobId(u64);

impl JobId {
    /// The number itself.
    pub(crate) const fn number(self) -> u64 {
        self.0
    }
}

/// The running state of one job. Keep it where the handle of the run lives.
#[must_use = "dropping the ticket ends the job"]
pub struct JobTicket {
    id: JobId,
    /// The window to tell at the end; `None` once the end is taken care of.
    ui: Option<slint::Weak<MainWindow>>,
}

impl JobTicket {
    /// The number of this run.
    pub(crate) const fn id(&self) -> JobId {
        self.id
    }

    /// A ticket of no window: it names a run, and ending it does nothing.
    #[cfg(test)]
    pub(crate) const fn for_test(number: u64) -> Self {
        Self {
            id: JobId(number),
            ui: None,
        }
    }

    /// Ends the job now.
    pub(crate) fn finish(mut self, ui: &MainWindow) {
        if self.disarm().is_some() {
            end(ui, self.id);
        }
    }

    /// Takes the window out, so that the job is ended once; `None` when it was taken before.
    const fn disarm(&mut self) -> Option<slint::Weak<MainWindow>> {
        self.ui.take()
    }
}

impl Drop for JobTicket {
    fn drop(&mut self) {
        let Some(ui) = self.disarm() else {
            return;
        };
        let id = self.id;
        // Without an event loop there is no window left to update.
        let _ = ui.upgrade_in_event_loop(move |ui| {
            end(&ui, id);
        });
    }
}

/// Starts the job of `spec` unless a running job stands in its way.
///
/// # Errors
///
/// The refusal that names the running job.
pub fn begin(ui: &MainWindow, spec: JobSpec) -> Result<JobTicket, String> {
    if let Some(reason) = refusal(spec.job) {
        return Err(reason);
    }
    Ok(start(ui, spec))
}

/// [`begin`], with a refusal told as an information message.
pub fn begin_or_tell(ui: &MainWindow, spec: JobSpec) -> Option<JobTicket> {
    match begin(ui, spec) {
        Ok(ticket) => Some(ticket),
        Err(reason) => {
            show_toast(ui, &reason, MessageKind::Info);
            None
        }
    }
}

/// Starts the job of `spec` without asking, for work that happens whatever else runs.
pub fn enter(ui: &MainWindow, spec: JobSpec) -> JobTicket {
    start(ui, spec)
}

/// Why `wanted` may not start now, `None` when it may.
pub fn refusal(wanted: LongJob) -> Option<String> {
    JOBS.peek(|list| list.refusal(wanted))
}

/// The jobs that run, in start order.
pub fn running() -> Vec<LongJob> {
    JOBS.peek(JobList::jobs)
}

/// Shows `fraction` on the chip of the run `id`; nothing for an ended run or one without chip.
pub fn progress(id: JobId, fraction: f32) {
    if let Some(chip) = JOBS.peek(|list| list.chip_of(id))
        && let Some(registry) = activity_registry()
    {
        registry.progress(chip, fraction);
    }
}

/// The cutter pressed Cancel on the run `id` and its worker has not stopped yet: the chip says
/// so and loses its Cancel, and the job runs on until its ticket ends.
pub fn stopping(id: JobId) {
    if let Some(chip) = JOBS.peek(|list| list.chip_of(id))
        && let Some(registry) = activity_registry()
    {
        registry.stopping(chip);
    }
}

/// Lists the job, shows its chip, holds the picture and writes the readings.
fn start(ui: &MainWindow, spec: JobSpec) -> JobTicket {
    let id = JobId(NEXT_JOB.fetch_add(1, Ordering::Relaxed));
    let JobSpec { job, chip } = spec;
    let chip = chip.and_then(|chip| {
        activity_registry().map(|registry| registry.start(job.id(), chip.label, chip.cancel))
    });
    JOBS.with_mut(|list| list.start(id, job, chip));
    if render_hold::holds_render(job) {
        render_hold::begin_installed(ui, job);
    }
    push(ui);
    JobTicket {
        id,
        ui: Some(ui.as_weak()),
    }
}

/// The one ending of a job; `false` when nothing was running under `id`.
fn end(ui: &MainWindow, id: JobId) -> bool {
    let Some(ended) = JOBS.with_mut(|list| list.end(id)) else {
        return false;
    };
    tracing::debug!("long job {} ended: {:?}", id.number(), ended.job);
    if let Some(chip) = ended.chip
        && let Some(registry) = activity_registry()
    {
        registry.finish(chip);
    }
    // A newer run of the same job keeps the hold.
    if render_hold::holds_render(ended.job) && !running().contains(&ended.job) {
        render_hold::end_installed(ui, ended.job);
    }
    push(ui);
    true
}

/// Writes what the list says to the properties Slint reads.
fn push(ui: &MainWindow) {
    let readings = Readings::of(&running());
    ui.global::<EditorModel>()
        .set_busy_action(readings.busy_action.into());
    for job in LongJob::ALL.into_iter().filter(|&job| has_flag(job)) {
        write_flag(ui, job, readings.flagged.contains(&job));
    }
    let model = ui.global::<LongJobModel>();
    model.set_generation(model.get_generation().wrapping_add(1));
}

/// Writes the running flag of `job`, for a job that has one.
fn write_flag(ui: &MainWindow, job: LongJob, on: bool) {
    match job {
        LongJob::Solve => ui.global::<EditorModel>().set_solve_running(on),
        LongJob::DeepSolve => ui.global::<EditorModel>().set_deep_solve_running(on),
        LongJob::Optimize => ui.global::<EditorModel>().set_optimize_running(on),
        LongJob::AngleSweep => ui.global::<SweepModel>().set_running(on),
        LongJob::PreviewBatch => ui.global::<BatchModel>().set_preview_batch_running(on),
        LongJob::TiltBatch => ui.global::<BatchModel>().set_tilt_batch_running(on),
        LongJob::RiRangeBatch => ui.global::<RiBatchModel>().set_running(on),
        LongJob::LibraryImport => ui.global::<LibraryModel>().set_import_running(on),
        _ => {}
    }
}

/// Whether `job` has a running flag of its own.
const fn has_flag(job: LongJob) -> bool {
    matches!(
        job,
        LongJob::Solve
            | LongJob::DeepSolve
            | LongJob::Optimize
            | LongJob::AngleSweep
            | LongJob::PreviewBatch
            | LongJob::TiltBatch
            | LongJob::RiRangeBatch
            | LongJob::LibraryImport
    )
}

/// What the running jobs mean for the properties Slint reads.
#[derive(Debug, PartialEq, Eq)]
struct Readings {
    /// The name of the job that blocks a Solve, `""` for none.
    busy_action: &'static str,
    /// The running jobs whose flag is on, in start order.
    flagged: Vec<LongJob>,
}

impl Readings {
    fn of(running: &[LongJob]) -> Self {
        Self {
            busy_action: blocking(LongJob::Solve, running).map_or("", LongJob::name),
            flagged: running.iter().copied().filter(|&job| has_flag(job)).collect(),
        }
    }
}

/// One running job.
struct Running {
    id: JobId,
    job: LongJob,
    /// The id of its row in the activity registry.
    chip: Option<u64>,
}

/// The jobs that run, without a window.
#[derive(Default)]
struct JobList {
    /// In start order.
    entries: Vec<Running>,
}

impl JobList {
    fn start(&mut self, id: JobId, job: LongJob, chip: Option<u64>) {
        self.entries.push(Running { id, job, chip });
    }

    /// Takes the job `id` out; `None` for an unknown id.
    fn end(&mut self, id: JobId) -> Option<Running> {
        let at = self.entries.iter().position(|entry| entry.id == id)?;
        Some(self.entries.remove(at))
    }

    fn chip_of(&self, id: JobId) -> Option<u64> {
        self.entries.iter().find(|entry| entry.id == id)?.chip
    }

    fn jobs(&self) -> Vec<LongJob> {
        self.entries.iter().map(|entry| entry.job).collect()
    }

    fn refusal(&self, wanted: LongJob) -> Option<String> {
        blocking(wanted, &self.jobs()).map(LongJob::refusal)
    }
}

#[cfg(test)]
mod tests;
