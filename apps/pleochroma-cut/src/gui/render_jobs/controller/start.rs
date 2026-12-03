//! Starting a job and following it to its end: the claim on the row, the render thread, the
//! progress ticks and the final write.
//!
//! These are methods of [`JobController`], kept apart from the window's commands. The
//! re-entrancy rule of the parent module holds here as well: no `RefCell` borrow is held across
//! a Slint property write, a toast or a database call.

use super::{
    ELSEWHERE_NOTE, JobController, Running, UiSink, after_finish, next_job, unix_now,
    with_controller,
};
use crate::{
    ActivityModel,
    bridge::render_thread::RenderContext,
    gui::{render_jobs::convert::vault_state, show_toast},
};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobOutcome, JobProgress, RenderJobFile, codec,
};
use pleochroma_vault::{db::sqlite::RenderJobState, model::render_job::RenderJobMeta};
use slint::ComponentHandle;
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use super::super::{
    execute::{ExecContext, execute_job_catching},
    rows::LiveProgress,
};

impl JobController {
    /// Starts the first waiting job. Returns whether one is now running. A job that cannot
    /// be started is marked Failed and the next one is tried. A job another window holds stays
    /// as it is and the next waiting one is tried.
    pub(super) fn start_next(&self) -> bool {
        let attempts = self.load_metas().len() + 1;
        let mut held_elsewhere: Vec<i64> = Vec::new();
        for _ in 0..attempts {
            let mut metas = self.load_metas();
            metas.retain(|meta| !held_elsewhere.contains(&meta.job_id));
            let Some(id) = next_job(&metas) else {
                return false;
            };
            if self.start_job(id) {
                return true;
            }
            if self.elsewhere.borrow().contains(&id) {
                held_elsewhere.push(id);
            }
        }
        false
    }

    fn fail_before_start(&self, id: i64, label: &str, message: &str) {
        let result =
            self.db()
                .set_render_job_state(id, RenderJobState::Failed, Some(message), unix_now());
        self.checked("The render job list could not be updated", result);
        let name = if label.is_empty() {
            "A render job".to_string()
        } else {
            format!("Render job \"{label}\"")
        };
        self.toast(&format!("{name} failed: {message}"), "error");
    }

    /// Starts job `id`. Returns whether a render is now running.
    fn start_job(&self, id: i64) -> bool {
        let Some(ui) = self.ui.upgrade() else {
            return false;
        };
        let Some((meta, job)) = self.read_job_for_start(id) else {
            return false;
        };
        let label = meta.label.clone();
        // The claim comes first: a job another window renders is left as it is.
        let claimed = self.db().claim_render_job(id);
        let claim = match claimed {
            Ok(Some(claim)) => claim,
            Ok(None) => {
                self.elsewhere.borrow_mut().push(id);
                self.toast(
                    &format!("Render job \"{label}\": {ELSEWHERE_NOTE}."),
                    "info",
                );
                return false;
            }
            Err(error) => {
                self.checked::<(), _>("The render job could not be started", Err(error));
                return false;
            }
        };
        self.elsewhere.borrow_mut().retain(|held| *held != id);
        let marked = self
            .db()
            .set_render_job_state(id, RenderJobState::Running, None, unix_now());
        if !self.checked("The render job could not be started", marked) {
            return false;
        }

        // Pauses the live viewport like every export, except a Remote-only job (nothing is
        // traced here, so the person keeps working); `on_finished` is the one decrement.
        let pausing = job.compute.target != ComputeChoice::Remote;
        let local_compute = {
            let mut guard = RenderContext::lock(&self.render_ctx);
            if pausing {
                guard.export_active_count += 1;
            }
            guard.local_compute_target
        };
        // Not cancellable from the status strip, whose cancel is handled by the tilt video
        // export. Pause and Cancel are in the Jobs window.
        let activity_id = ui.global::<ActivityModel>().invoke_start_external(
            "render_job".into(),
            label.as_str().into(),
            false,
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let ctx = ExecContext {
            base_dir: Path::new(&job.output)
                .parent()
                .map_or_default(Path::to_path_buf),
            local_compute,
            // Machine configuration, read now and not frozen with the job.
            worker: self.settings_store.snapshot().settings.remote_worker(),
            compute_override: None,
            transfer_override: None,
            contribute_local_override: None,
            output_override: None,
            // A job with no finished frame starts clean (its own earlier frames, if any,
            // are cleared); a paused one goes on where it stopped.
            restart_frames: meta.frames_done == 0,
        };
        {
            let mut state = self.state.borrow_mut();
            state.current = Some(Running {
                job_id: id,
                cancel: Arc::clone(&cancel),
                stop: None,
                activity_id,
                frames_total: meta.frames_total,
                pausing,
                _claim: claim,
            });
            state.last_note = None;
        }
        *self.live.borrow_mut() = None;

        self.spawn_render_thread(id, job, ctx, cancel);
        self.refresh();
        true
    }

    /// Reads job `id` and its frozen scene for a start. A job that cannot be read, decoded or
    /// completed is failed (with a toast) and `None` comes back; a deleted one is just `None`.
    fn read_job_for_start(&self, id: i64) -> Option<(RenderJobMeta, RenderJobFile)> {
        let read = self.db().get_render_job(id);
        let row = match read {
            Ok(Some(row)) => row,
            // Deleted since the list was read.
            Ok(None) => return None,
            Err(error) => {
                self.fail_before_start(id, "", &format!("The job could not be read: {error}"));
                return None;
            }
        };
        let label = row.meta.label.clone();
        let job = match codec::from_text(&row.snapshot) {
            Ok(job) => job,
            Err(error) => {
                self.fail_before_start(id, &label, &error.to_string());
                return None;
            }
        };
        // Format 5 job files hold their color zones. Older rows keep them in a side table, which
        // is moved into the job here. Unreadable zones fail the job rather than render the stone
        // in its base color.
        let job = {
            let mut job = job;
            let attached =
                crate::gui::rough_colour::store::complete_job_zoning(&self.db(), id, &mut job);
            if let Err(error) = attached {
                self.fail_before_start(id, &label, &format!("{error:#}"));
                return None;
            }
            job
        };
        Some((row.meta, job))
    }

    /// Runs the job on its own thread; a thread that cannot be spawned finishes the job as
    /// failed.
    fn spawn_render_thread(
        &self,
        id: i64,
        job: RenderJobFile,
        ctx: ExecContext,
        cancel: Arc<AtomicBool>,
    ) {
        let ui_weak = self.ui.clone();
        let spawned = std::thread::Builder::new()
            .name("render-job".to_string())
            .spawn(move || {
                let mut sink = UiSink {
                    ui: ui_weak.clone(),
                    job_id: id,
                    last_progress: None,
                    #[cfg(feature = "ui-harness")]
                    cancel: Arc::clone(&cancel),
                };
                let outcome = execute_job_catching(&job, &ctx, &cancel, &mut sink);
                // Always delivered: `execute_job_catching` turns a panic into an outcome.
                let _ = ui_weak.upgrade_in_event_loop(move |_| {
                    with_controller(|controller| controller.on_finished(id, &outcome));
                });
            });
        if let Err(error) = spawned {
            self.on_finished(
                id,
                &JobOutcome::Failed {
                    kind: FailureKind::Render,
                    message: format!("The render could not be started: {error}"),
                    frames_done: 0,
                },
            );
        }
    }

    /// A progress tick of job `job_id` (already throttled by the sink).
    pub(super) fn on_progress(&self, job_id: i64, progress: JobProgress) {
        let activity_id = {
            let state = self.state.borrow();
            match &state.current {
                Some(run) if run.job_id == job_id => run.activity_id,
                _ => return,
            }
        };
        let fraction = progress.fraction;
        let note = progress.note.clone();
        *self.live.borrow_mut() = Some(LiveProgress { job_id, progress });
        self.apply_view();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.global::<ActivityModel>()
            .invoke_progress_external(activity_id, fraction);
        if let Some(note) = note {
            let new_note = {
                let mut state = self.state.borrow_mut();
                let new_note = state.last_note.as_deref() != Some(note.as_str());
                state.last_note = Some(note.clone());
                new_note
            };
            if new_note {
                show_toast(&ui, &note, "info");
            }
        }
    }

    /// A video frame of job `job_id` is on disk: keep the count, so a crash resumes there.
    pub(super) fn on_frame(&self, job_id: i64, frames_done: u32) {
        let result = self.db().set_render_job_progress(
            job_id,
            RenderJobState::Running,
            frames_done,
            unix_now(),
        );
        if let Err(error) = result {
            tracing::warn!("The progress of render job {job_id} could not be stored: {error}");
        }
        if let Some(meta) = self
            .metas
            .borrow_mut()
            .iter_mut()
            .find(|meta| meta.job_id == job_id)
        {
            meta.frames_done = frames_done;
        }
    }

    /// A run ended. The single place that releases the live viewport and the status chip.
    fn on_finished(&self, job_id: i64, outcome: &JobOutcome) {
        let (running, queue_running) = {
            let mut state = self.state.borrow_mut();
            // Stop After This Job ends the queue here, whatever this run's outcome.
            let stop_after = std::mem::take(&mut state.stop_after_current);
            state.queue_running &= !stop_after;
            let ours = state
                .current
                .as_ref()
                .is_some_and(|run| run.job_id == job_id);
            let running = if ours { state.current.take() } else { None };
            (running, state.queue_running)
        };
        if running.as_ref().is_none_or(|run| run.pausing) {
            let mut guard = RenderContext::lock(&self.render_ctx);
            guard.export_active_count = guard.export_active_count.saturating_sub(1);
        }
        let label = self
            .metas
            .borrow()
            .iter()
            .find(|meta| meta.job_id == job_id)
            .map_or_default(|meta| meta.label.clone());
        let (stop, frames_total) = running
            .as_ref()
            .map_or((None, 1), |run| (run.stop, run.frames_total));
        if let (Some(run), Some(ui)) = (&running, self.ui.upgrade()) {
            ui.global::<ActivityModel>()
                .invoke_finish_external(run.activity_id);
        }

        let plan = after_finish(outcome, stop, queue_running, frames_total);
        let now = unix_now();
        // The runner's final write lands only while the row still says `running`: after a
        // cancel, a reset or an edit of the row it changes nothing.
        let wrote = {
            let db = self.db();
            db.set_render_job_state_from(
                job_id,
                &[RenderJobState::Running],
                vault_state(plan.new_state),
                plan.error_text.as_deref(),
                now,
            )
            .and_then(|changed| -> anyhow::Result<()> {
                if changed > 0 {
                    db.set_render_job_progress(
                        job_id,
                        vault_state(plan.new_state),
                        plan.frames_done,
                        now,
                    )?;
                    db.set_render_job_result(
                        job_id,
                        vault_state(plan.new_state),
                        plan.result_path.as_deref(),
                        now,
                    )?;
                }
                Ok(())
            })
        };
        self.checked("The render job could not be updated", wrote);
        // The row is written: the hold on it is released.
        drop(running);
        *self.live.borrow_mut() = None;
        self.state.borrow_mut().queue_running = plan.queue_running;

        self.toast_outcome(&label, outcome);

        if plan.start_next && !self.start_next() {
            self.state.borrow_mut().queue_running = false;
            self.toast("All render jobs are done.", "success");
        }
        self.refresh();
    }

    fn toast_outcome(&self, label: &str, outcome: &JobOutcome) {
        match outcome {
            JobOutcome::Done { result, note } => {
                let shown = result.display();
                match note {
                    Some(note) => {
                        self.toast(&format!("Render job finished: {shown}. {note}"), "info");
                    }
                    None => self.toast(&format!("Render job finished: {shown}"), "success"),
                }
            }
            JobOutcome::Failed { message, .. } => {
                self.toast(
                    &format!("Render job \"{label}\" failed: {message}"),
                    "error",
                );
            }
            JobOutcome::Stopped { .. } => {}
        }
    }
}
