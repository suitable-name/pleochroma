//! The render queue's controller: starts jobs one at a time, follows them, and applies the
//! Jobs window's commands.
//!
//! One job renders at a time, on its own thread, through the shared executor
//! ([`super::execute::execute_job_catching`]). Everything else happens on the UI thread. The
//! controller lives in a thread-local ([`with_controller`]), and the render thread reaches it
//! only through `Weak::upgrade_in_event_loop`.
//!
//! **Re-entrancy rule.** A `RefCell` borrow is never held across anything that can re-enter:
//! a Slint property write, a toast, a database call or a picker. Every method copies what it
//! needs out of `state`, `live` and `metas`, drops the borrow, and only then touches the
//! outside. The pure decisions ([`after_finish`], [`next_job`]) are free functions so they
//! are tested without a window.

use super::{
    convert::vault_state,
    rows::{LiveProgress, queue_view},
    view::session::{EndReason, active_job, end},
    wiring,
};
use crate::{
    MainWindow, RenderJobsModel,
    bridge::render_thread::RenderContext,
    gui::{external_links::open_local_path, show_toast},
    settings::SettingsPersister,
};
use pleochroma_render_jobs::{
    ComputeChoice, JobProgress, JobSink,
    order::{moved, moved_to_front},
    state::{APP_CLOSING_NOTE, CommandEffect, JobCommand, JobState, StopReason, command_effect},
};
use pleochroma_vault::{
    db::sqlite::{Database, RenderJobClaim, RenderJobState},
    model::render_job::RenderJobMeta,
};
use slint::{ComponentHandle, Weak};
use std::{
    cell::RefCell,
    fmt::Display,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How often a running job's progress reaches the window, at most.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// The close guard's sentence while a job renders.
const WORK_AT_RISK: &str = "A render job is running. It stops now and waits in the queue as Paused; a tilt video keeps its finished frames.";

/// The row's words for a job another Pleochroma window renders.
const ELSEWHERE_NOTE: &str = "Another Pleochroma window is rendering this job";

/// Whole seconds since the Unix epoch.
pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

mod bulk;
mod facts;
mod plan;
mod start;
mod stop_after;

pub use plan::{after_finish, next_job};
// Used by the tests of the Jobs window's rows.
#[cfg(test)]
pub(super) use bulk::{BulkOutcome, apply_bulk_compute};
use facts::{FactsCache, read_facts};

/// The job that renders now.
struct Running {
    job_id: i64,
    /// Set to stop the render at the next sample batch (still) or frame (video).
    cancel: Arc<AtomicBool>,
    /// Why it is being stopped, once the person asked.
    stop: Option<StopReason>,
    /// Its chip in the status strip.
    activity_id: i32,
    frames_total: u32,
    /// Whether this run holds a live-viewport pause (`export_active_count`): false for a
    /// Remote-only job, which traces nothing on this computer.
    pausing: bool,
    /// The hold on the job's row: while it lives, no other Pleochroma window can start the
    /// job or pause it as a leftover. Released with the run, after the run's final write.
    _claim: RenderJobClaim,
}

struct ControllerState {
    queue_running: bool,
    /// Stop After This Job: the queue starts nothing once the running job ends.
    stop_after_current: bool,
    current: Option<Running>,
    /// The last progress note shown as a toast, so a repeated note is shown once.
    last_note: Option<String>,
}

/// Owns the queue: what runs, and the rows the window shows.
pub struct JobController {
    pub(super) ui: Weak<MainWindow>,
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    settings_store: Arc<SettingsPersister>,
    state: RefCell<ControllerState>,
    live: RefCell<Option<LiveProgress>>,
    /// The database rows as last read, so a progress tick rebuilds the window without a query.
    metas: RefCell<Vec<RenderJobMeta>>,
    /// Where each job computes and whether it is Ray-Traced, read once per job id.
    facts: RefCell<FactsCache>,
    /// The waiting jobs another Pleochroma window holds (a start was refused): their rows say
    /// so, and the queue passes them by.
    elsewhere: RefCell<Vec<i64>>,
}

thread_local! {
    /// The one controller of the app session (UI thread only).
    static CONTROLLER: RefCell<Option<Rc<JobController>>> = const { RefCell::new(None) };
}

/// Makes `controller` the session's controller.
pub(super) fn install(controller: Rc<JobController>) {
    CONTROLLER.with(|cell| *cell.borrow_mut() = Some(controller));
}

/// Forgets the controller a previous main window installed (its database, render context and
/// settings writer). See `gui::window_release`.
pub fn release_window_state() {
    let old = CONTROLLER.with(|cell| cell.borrow_mut().take());
    drop(old);
}

/// Names this module's holder in `out` while it is still set. See
/// `gui::window_release::live_holders`.
#[cfg(feature = "ui-harness")]
pub fn note_holders(out: &mut Vec<&'static str>) {
    if CONTROLLER.with(|cell| cell.borrow().is_some()) {
        out.push("render_jobs::controller CONTROLLER (vault, render context)");
    }
}

/// Runs `f` with the controller, or returns `None` when there is none (not set up yet, or
/// called off the UI thread). The controller is cloned out first, so `f` may call
/// `with_controller` again.
pub fn with_controller<R>(f: impl FnOnce(&JobController) -> R) -> Option<R> {
    let controller = CONTROLLER.with(|cell| cell.borrow().clone())?;
    Some(f(&controller))
}

/// The close guard's sentence while a job renders, else `None`.
pub fn work_at_risk() -> Option<String> {
    with_controller(JobController::is_running)
        .filter(|running| *running)
        .map(|_| WORK_AT_RISK.to_string())
}

/// Whether job `id` is the one that renders now.
pub(in crate::gui) fn is_running(id: i64) -> bool {
    with_controller(|controller| {
        controller
            .state
            .borrow()
            .current
            .as_ref()
            .is_some_and(|run| run.job_id == id)
    })
    .unwrap_or(false)
}

/// A save, a copy or a bulk change touched job `id`: drops its cached facts and shows the rows
/// again.
pub(in crate::gui) fn job_changed(_ui: &MainWindow, id: i64) {
    let _ = with_controller(|controller| {
        controller.facts.borrow_mut().forget(id);
        controller.refresh();
    });
}

/// Stops the running job because the app is closing. It is written as Paused at once, as
/// the event loop will not deliver the run's own ending.
pub fn stop_for_app_close() {
    let _ = with_controller(JobController::close_running);
}

impl JobController {
    pub(super) const fn new(
        ui: Weak<MainWindow>,
        db: Arc<Mutex<Database>>,
        render_ctx: Arc<Mutex<RenderContext>>,
        settings_store: Arc<SettingsPersister>,
    ) -> Self {
        Self {
            ui,
            db,
            render_ctx,
            settings_store,
            state: RefCell::new(ControllerState {
                queue_running: false,
                stop_after_current: false,
                current: None,
                last_note: None,
            }),
            live: RefCell::new(None),
            metas: RefCell::new(Vec::new()),
            facts: RefCell::new(FactsCache::new()),
            elsewhere: RefCell::new(Vec::new()),
        }
    }

    fn db(&self) -> MutexGuard<'_, Database> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_running(&self) -> bool {
        self.state.borrow().current.is_some()
    }

    /// The jobs from the database, or the last ones read when the database does not answer.
    fn load_metas(&self) -> Vec<RenderJobMeta> {
        let read = self.db().list_render_jobs();
        match read {
            Ok(metas) => metas,
            Err(error) => {
                tracing::warn!("The render job list could not be read: {error}");
                self.metas.borrow().clone()
            }
        }
    }

    fn toast(&self, message: &str, kind: &str) {
        if let Some(ui) = self.ui.upgrade() {
            show_toast(&ui, message, kind);
        }
    }

    /// Tells the person about a failed database write, and says whether it worked.
    fn checked<T, E: Display>(&self, what: &str, result: Result<T, E>) -> bool {
        match result {
            Ok(_) => true,
            Err(error) => {
                self.toast(&format!("{what}: {error}"), "error");
                false
            }
        }
    }

    // ---- What the window shows -------------------------------------------------------

    /// Reads the jobs again and shows them.
    pub fn refresh(&self) {
        let metas = self.load_metas();
        let unfinished = metas
            .iter()
            .filter(|meta| JobState::parse(&meta.state).is_none_or(|state| !state.is_terminal()))
            .count();
        self.sync_facts(&metas);
        // A refused start is remembered while the job still waits or runs.
        self.elsewhere.borrow_mut().retain(|id| {
            metas.iter().any(|meta| {
                meta.job_id == *id
                    && matches!(
                        JobState::parse(&meta.state),
                        Some(JobState::Queued | JobState::Running)
                    )
            })
        });
        *self.metas.borrow_mut() = metas;
        self.end_view_of_unlisted_job();
        self.apply_view();
        if let Some(ui) = self.ui.upgrade() {
            let worker = self.settings_store.snapshot().settings.remote_worker();
            wiring::publish_script_facts(&ui, unfinished, worker.as_ref());
        }
    }

    /// Ends the view of a render job that is no longer listed.
    ///
    /// One hook for every way a job goes: Delete, Clear Finished, an unknown-state row and the
    /// start-up prune all end in a refresh whose list lacks the job.
    fn end_view_of_unlisted_job(&self) {
        let Some(id) = active_job() else {
            return;
        };
        let listed = self.metas.borrow().iter().any(|meta| meta.job_id == id);
        if listed {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            end(&ui, EndReason::JobDeleted);
        }
    }

    /// Drops the cached facts of jobs that are no longer listed and reads the ones of new jobs
    /// (one `get_render_job` each, outside every borrow). Showing the rows never decodes a
    /// snapshot.
    fn sync_facts(&self, metas: &[RenderJobMeta]) {
        let listed: Vec<i64> = metas.iter().map(|meta| meta.job_id).collect();
        let missing = self.facts.borrow_mut().retain_listed(&listed);
        for id in missing {
            let read = self.db().get_render_job(id);
            match read {
                Ok(Some(row)) => {
                    let facts = read_facts(&row.snapshot);
                    self.facts.borrow_mut().insert(id, facts);
                }
                // Deleted since the list was read, or the database did not answer: ask again
                // at the next refresh.
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!("Render job {id} could not be read for its row: {error}");
                }
            }
        }
    }

    /// Shows the rows, the queue line and the chip from what is cached.
    fn apply_view(&self) {
        let (view, job_running) = {
            let metas = self.metas.borrow();
            let live = self.live.borrow();
            let state = self.state.borrow();
            let facts = self.facts.borrow();
            let mut view = queue_view(&metas, state.queue_running, live.as_ref(), facts.map());
            for row in &mut view.rows {
                if self.elsewhere.borrow().contains(&i64::from(row.id)) {
                    ELSEWHERE_NOTE.clone_into(&mut row.progress_text);
                }
            }
            (view, state.current.is_some())
        };
        if let Some(ui) = self.ui.upgrade() {
            wiring::publish(&ui, &view);
            // The queue's input to `ExportRunModel.running`: one export at a time.
            ui.global::<RenderJobsModel>().set_job_running(job_running);
            ui.global::<RenderJobsModel>()
                .set_stop_after_current(self.state.borrow().stop_after_current);
        }
    }

    // Starting a job and following it to its end (`start_next`, `on_progress`, `on_frame`,
    // `on_finished`) lives in `start`.

    // ---- The window's commands -------------------------------------------------------

    /// A row button: applies what the state machine says the command does.
    pub fn command(&self, id: i64, command: JobCommand) {
        if id <= 0 {
            return;
        }
        let metas = self.load_metas();
        let Some(meta) = metas.iter().find(|meta| meta.job_id == id) else {
            self.refresh();
            return;
        };
        let Some(state) = JobState::parse(&meta.state) else {
            // A state this version does not know: only Delete is offered.
            if command == JobCommand::Delete {
                let result = self.db().delete_render_job(id);
                self.checked("The render job could not be deleted", result);
            }
            self.refresh();
            return;
        };
        let now = unix_now();
        match command_effect(state, command) {
            CommandEffect::SetState {
                state: new_state,
                reset_progress,
            } => {
                let result = if reset_progress {
                    self.db().reset_render_job(id, now)
                } else {
                    self.db()
                        .set_render_job_state(id, vault_state(new_state), None, now)
                };
                self.checked("The render job could not be updated", result);
            }
            CommandEffect::StopRunning(reason) => self.stop_running(id, reason),
            CommandEffect::Delete => {
                let result = self.db().delete_render_job(id);
                self.checked("The render job could not be deleted", result);
            }
            CommandEffect::MoveToFront { requeue } => {
                let ids: Vec<i64> = metas.iter().map(|meta| meta.job_id).collect();
                let result = self.db().reorder_render_jobs(&moved_to_front(&ids, id));
                if self.checked("The render jobs could not be reordered", result) && requeue {
                    let result =
                        self.db()
                            .set_render_job_state(id, RenderJobState::Queued, None, now);
                    self.checked("The render job could not be updated", result);
                }
            }
            CommandEffect::Move(by) => {
                let ids: Vec<i64> = metas.iter().map(|meta| meta.job_id).collect();
                let result = self.db().reorder_render_jobs(&moved(&ids, id, by));
                self.checked("The render jobs could not be reordered", result);
            }
            CommandEffect::Refused(message) => self.toast(message, "info"),
        }
        self.refresh();
    }

    /// Asks the running job `id` to stop for `reason`. A row the database calls running but
    /// that nothing renders (a stale row) is written as stopped directly.
    fn stop_running(&self, id: i64, reason: StopReason) {
        let signalled = {
            let mut state = self.state.borrow_mut();
            match state.current.as_mut() {
                Some(run) if run.job_id == id => {
                    run.stop = Some(reason);
                    run.cancel.store(true, Ordering::Relaxed);
                    true
                }
                _ => false,
            }
        };
        if !signalled {
            let word = if reason == StopReason::Cancel {
                RenderJobState::Cancelled
            } else {
                RenderJobState::Paused
            };
            let result = self.db().set_render_job_state(id, word, None, unix_now());
            self.checked("The render job could not be updated", result);
        }
    }

    /// The header's Compute menu: stores `index` (0 Local Only, 1 Remote Only, 2 Local +
    /// Remote) in every waiting, paused and failed job. It never changes a job's state, and the
    /// toast counts what was skipped.
    pub fn set_waiting_compute(&self, index: i32) {
        let Some(choice) = bulk::choice_of_index(index) else {
            return;
        };
        let worker = self.settings_store.snapshot().settings.remote_worker();
        if choice != ComputeChoice::Local && worker.is_none() {
            self.toast("Set up a remote worker in Settings first.", "info");
            return;
        }
        let metas = self.load_metas();
        let running = self.state.borrow().current.as_ref().map(|run| run.job_id);
        let outcome = {
            let db = self.db();
            bulk::apply_bulk_compute(&db, &metas, choice, running)
        };
        {
            let mut facts = self.facts.borrow_mut();
            for id in &outcome.written {
                facts.set_compute(*id, choice);
            }
        }
        let clean = outcome.ray_local + outcome.had_started + outcome.refused == 0;
        let kind = if outcome.set() > 0 && clean {
            "success"
        } else {
            "info"
        };
        self.toast(&bulk::bulk_message(choice, &outcome), kind);
        self.refresh();
    }

    /// Start Queue: render the waiting jobs from the top down.
    pub fn start_queue(&self) {
        let waiting = self
            .load_metas()
            .iter()
            .any(|meta| JobState::parse(&meta.state) == Some(JobState::Queued));
        if !waiting {
            self.toast("There are no waiting jobs.", "info");
            self.refresh();
            return;
        }
        // One export at a time: a still export or a video from a dialog holds the machine.
        let direct_export = self
            .ui
            .upgrade()
            .is_some_and(|ui| crate::gui::export_run::ExportActivity::read(&ui).direct());
        if direct_export {
            self.toast(crate::gui::export_run::BUSY_MESSAGE, "info");
            self.refresh();
            return;
        }
        let stopping = {
            let state = self.state.borrow();
            state.current.as_ref().is_some_and(|run| run.stop.is_some())
        };
        if stopping {
            self.toast(
                "The running job is still stopping. Try again in a moment.",
                "info",
            );
            return;
        }
        let rendering = {
            let mut state = self.state.borrow_mut();
            state.queue_running = true;
            state.stop_after_current = false;
            state.current.is_some()
        };
        if !rendering && !self.start_next() {
            self.state.borrow_mut().queue_running = false;
        }
        self.refresh();
    }

    /// Pause Queue: stop the running job (it waits as Paused) and start nothing more.
    pub fn pause_queue(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.queue_running = false;
            state.stop_after_current = false;
            if let Some(run) = state.current.as_mut() {
                run.stop = Some(StopReason::PauseQueue);
                run.cancel.store(true, Ordering::Relaxed);
            }
        }
        self.refresh();
    }

    /// Clear Finished: remove the Done and Cancelled jobs.
    pub fn clear_finished(&self) {
        let result = self.db().delete_finished_render_jobs();
        self.checked("The finished jobs could not be removed", result);
        self.refresh();
    }

    /// Show: open the folder of what job `id` wrote (a video folder opens itself).
    pub fn show_result(&self, id: i64) {
        if id <= 0 {
            return;
        }
        let result_path = self
            .load_metas()
            .into_iter()
            .find(|meta| meta.job_id == id)
            .and_then(|meta| meta.result_path);
        let Some(result_path) = result_path else {
            self.toast("This job has no finished file.", "info");
            return;
        };
        let path = PathBuf::from(result_path);
        let target = if path.is_dir() {
            path
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or(path)
        };
        if let Err(message) = open_local_path(&target) {
            self.toast(&message, "error");
        }
    }

    /// The app is closing: see [`stop_for_app_close`].
    fn close_running(&self) {
        let job_id = {
            let mut state = self.state.borrow_mut();
            state.queue_running = false;
            state.current.as_mut().map(|run| {
                run.stop = Some(StopReason::AppClosing);
                run.cancel.store(true, Ordering::Relaxed);
                run.job_id
            })
        };
        if let Some(id) = job_id {
            let _ = self.db().set_render_job_state(
                id,
                RenderJobState::Paused,
                Some(APP_CLOSING_NOTE),
                unix_now(),
            );
        }
    }
}

/// Forwards a running job's progress to the UI thread: progress at most four times a
/// second, every finished frame.
struct UiSink {
    ui: Weak<MainWindow>,
    job_id: i64,
    last_progress: Option<Instant>,
    /// The job's stop flag, which ends the harness's hold (`harness_support::hold_render_jobs`).
    #[cfg(feature = "ui-harness")]
    cancel: Arc<AtomicBool>,
}

#[cfg(feature = "ui-harness")]
impl UiSink {
    /// After a tick that shows progress (`fraction` above 0 and below 1): waits, between two
    /// sample batches, while the harness holds render jobs and the job is not told to stop.
    /// Pause, Cancel and closing the app set the stop flag, so they end the wait.
    fn hold_after(&self, fraction: f32) {
        if fraction <= 0.0 || fraction >= 1.0 {
            return;
        }
        while crate::harness_support::render_jobs_held() && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl JobSink for UiSink {
    fn progress(&mut self, progress: &JobProgress) {
        let now = Instant::now();
        // The last tick and a note are never dropped.
        let urgent = progress.fraction >= 1.0 || progress.note.is_some();
        let too_soon = self
            .last_progress
            .is_some_and(|at| now.duration_since(at) < PROGRESS_INTERVAL);
        if too_soon && !urgent {
            return;
        }
        self.last_progress = Some(now);
        let job_id = self.job_id;
        let progress = progress.clone();
        // The tick is sent before the harness's hold, so the window shows the first progress.
        #[cfg(feature = "ui-harness")]
        let fraction = progress.fraction;
        let _ = self.ui.upgrade_in_event_loop(move |_| {
            with_controller(|controller| controller.on_progress(job_id, progress));
        });
        #[cfg(feature = "ui-harness")]
        self.hold_after(fraction);
    }

    fn frame_finished(&mut self, frames_done: u32, _frames_total: u32) {
        let job_id = self.job_id;
        let _ = self.ui.upgrade_in_event_loop(move |_| {
            with_controller(|controller| controller.on_frame(job_id, frames_done));
        });
    }
}
