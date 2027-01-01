//! Start and follow render jobs. The render thread owns its claim and writes progress and
//! results even if its window closes before the final callback is delivered.

use super::{
    super::tray_notice::{TrayDrop, job_named},
    JobController, Running, after_finish,
    claim_handoff::{ClaimHandoff, retire_unlaunched_on},
    next_job,
    ownership::{ClaimedRow, RunOwner, claim_row, store_outcome},
    progress_gate::ProgressGate,
    sink::{UiSink, run_update},
    unix_now,
};
use crate::{
    ActivityModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Lost, guarded},
        messages::MessageKind,
        show_toast,
        thread_start::{refusal_sentence, start_view_worker},
    },
};
use pleochroma_editor::guide::viewing_events::RENDER_QUEUE_STARTED;
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobOutcome, JobProgress, RenderJobFile, codec, rows::LiveProgress,
    state::StopReason,
};
use pleochroma_vault::db::sqlite::{Database, ExpectedRow, RenderJobEnd, RenderJobState};
use slint::{ComponentHandle, Weak};
use std::{
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

use super::super::execute::{ExecContext, execute_job_catching};

fn finish_or_say<T>(finish: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    guarded("render-job", finish)
        .map_err(|text| anyhow::anyhow!("the end of the job could not be stored ({text})"))?
}

/// The owned render and its final write live on the window's tracked worker. The event loop
/// only observes the result.
pub(super) fn start_render_worker(
    ui: Weak<MainWindow>,
    owner: Arc<RunOwner>,
    render: impl FnOnce(&AtomicBool, &mut UiSink) -> JobOutcome + Send + 'static,
) -> std::io::Result<()> {
    start_view_worker("render-job", move || {
        let _writing = crate::gui::export_run::writing();
        let mut sink = UiSink {
            ui: ui.clone(),
            owner: Arc::clone(&owner),
            gate: ProgressGate::default(),
        };
        let outcome = render(&owner.cancel, &mut sink);
        drop(sink);
        let stored = finish_or_say(|| {
            store_outcome(
                || owner.finish(&outcome),
                |tries| {
                    if tries == 1 {
                        let update = run_update(&owner, JobController::on_outcome_waiting);
                        let _ = ui.upgrade_in_event_loop(move |_| update());
                    }
                    owner.wait_for_library()
                },
            )
        });
        if let Err(error) = &stored {
            tracing::warn!("Render job {} could not be updated: {error:#}", owner.id);
        }
        let update = run_update(&owner, move |controller, owner| {
            controller.on_finished(owner, &outcome, stored);
        });
        let _ = ui.upgrade_in_event_loop(move |_| update());
    })
}

/// A job that is claimed, marked as running and ready for its thread.
pub(super) struct Started {
    pub(super) owner: Arc<RunOwner>,
    pub(super) job: RenderJobFile,
    /// A tray option the job's lighting does not take, left out by the write that started it.
    pub(super) dropped: Option<TrayDrop>,
}

/// What claiming one job gave.
pub(super) enum Claimed {
    Started(Box<Started>),
    /// Another window holds it.
    Held,
    /// It is gone or not waiting.
    NotWaiting,
}

/// Claims job `id` and marks it as running. `library` is what the render thread writes to later.
///
/// A stored job is frozen, so its start does not look at the open design. A job stored with a
/// tray option its lighting does not take is stored again without it in the same write that
/// marks it as running.
///
/// # Errors
///
/// The job cannot be read (it is marked as failed then) or the library refuses a write.
pub(super) fn claim_start(
    db: &Database,
    library: &Arc<Mutex<Database>>,
    id: i64,
) -> anyhow::Result<Claimed> {
    let (claim, mut row) = match claim_row(db, id)? {
        ClaimedRow::Acquired(claim, row) => (claim, row),
        ClaimedRow::Missing => return Ok(Claimed::NotWaiting),
        ClaimedRow::Held => return Ok(Claimed::Held),
    };
    if row.meta.state != RenderJobState::Queued {
        return Ok(Claimed::NotWaiting);
    }
    let job = codec::from_text_with_notes(&row.snapshot)
        .map_err(anyhow::Error::from)
        .and_then(|(mut job, notes)| {
            // Taken before the zones are completed: the row's own text, without the options.
            let cleaned = TrayDrop::of(notes)
                .map(|dropped| codec::to_text(&job).map(|text| (dropped, text, job.format)))
                .transpose()?;
            crate::gui::rough_colour::store::complete_job_zoning(db, id, &mut job)?;
            Ok((job, cleaned))
        });
    let (job, cleaned) = match job {
        Ok(read) => read,
        Err(error) => {
            let message = error.to_string();
            let end = RenderJobEnd {
                state: RenderJobState::Failed,
                frames_done: row.meta.frames_done,
                error: Some(&message),
                result: None,
            };
            let expected = ExpectedRow::from_meta(&row.meta);
            let wrote = db.end_render_job_run(id, &expected, &end, unix_now())?;
            anyhow::ensure!(
                wrote,
                "The job changed before its start error could be recorded"
            );
            return Err(error);
        }
    };
    let dropped = cleaned.map(|(dropped, text, format)| {
        row.snapshot = text;
        row.snapshot_version = format;
        dropped
    });
    let owner = RunOwner::new(db, Arc::clone(library), claim, *row)?;
    Ok(Claimed::Started(Box::new(Started {
        owner: Arc::new(owner),
        job,
        dropped,
    })))
}

/// What the look for the next job gave.
#[derive(Default)]
pub(super) struct NextStart {
    pub(super) started: Option<Box<Started>>,
    /// The waiting jobs another window holds: id and label.
    pub(super) held: Vec<(i64, String)>,
    /// The jobs that could not be started: label and why.
    pub(super) failed: Vec<(String, String)>,
    /// Why the queue could not be read at all.
    pub(super) unread: Option<String>,
}

/// Lists the queue once and tries the waiting jobs in list order until one starts.
pub(super) fn claim_next(
    db: &Database,
    library: &Arc<Mutex<Database>>,
    handoff: &ClaimHandoff,
) -> NextStart {
    let mut next = NextStart::default();
    if handoff.closed() {
        return next;
    }
    let mut metas = match db.list_render_jobs() {
        Ok(metas) => metas,
        Err(error) => {
            next.unread = Some(error.to_string());
            return next;
        }
    };
    while !handoff.closed() && let Some(id) = next_job(&metas)
    {
        let label = metas
            .iter()
            .find(|meta| meta.job_id == id)
            .map_or_else(String::new, |meta| meta.label.clone());
        match claim_start(db, library, id) {
            Ok(Claimed::Started(started)) => {
                publish_claim(db, handoff, started);
                break;
            }
            Ok(Claimed::Held) => next.held.push((id, label)),
            Ok(Claimed::NotWaiting) => {}
            Err(error) => next.failed.push((label, format!("{error:#}"))),
        }
        metas.retain(|meta| meta.job_id != id);
    }
    next
}

pub(super) fn publish_claim(db: &Database, handoff: &ClaimHandoff, started: Box<Started>) {
    if let Err(orphan) = handoff.publish(started) {
        retire_unlaunched_on(db, &orphan.owner);
    }
}

/// Who asked for the next job.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AskedBy {
    StartButton,
    Queue,
}

impl JobController {
    /// Starts the first eligible job, unless one renders or is about to.
    pub(super) fn start_next(&self, by: AskedBy) {
        if self.is_running() || self.pending_claim.closed() {
            return;
        }
        self.state.borrow_mut().starting = true;
        let library = Arc::clone(&self.db);
        let handoff = Arc::clone(&self.pending_claim);
        let delivery = Arc::clone(&handoff);
        self.change(
            move |db| claim_next(db, &library, &handoff),
            move |controller, answer| controller.land_claim(&delivery, answer, by),
        );
        self.show();
    }

    pub(super) fn land_claim(
        &self,
        delivery: &Arc<ClaimHandoff>,
        mut answer: Result<NextStart, Lost>,
        by: AskedBy,
    ) {
        if !Arc::ptr_eq(&self.pending_claim, delivery) || delivery.closed() {
            return;
        }
        match &mut answer {
            Ok(next) => next.started = delivery.take_start(),
            Err(_) => {
                if let Some(owner) = delivery.waiting() {
                    self.give_back(owner);
                }
            }
        }
        self.land_next(answer, by);
    }

    /// The look for the next job is over: says what it found and starts its thread.
    pub(super) fn land_next(&self, next: Result<NextStart, Lost>, by: AskedBy) {
        self.state.borrow_mut().starting = false;
        let next = match next {
            Ok(next) => next,
            Err(lost) => {
                self.stop_queue_with(&lost.sentence("The next render job could not be started"));
                return;
            }
        };
        if let Some(error) = next.unread {
            self.stop_queue_with(&format!("The render job list could not be read: {error}"));
            return;
        }
        for (id, label) in &next.held {
            // A job is named when it is first found held, not at every look.
            let told = self.elsewhere.borrow().contains(id);
            if !told {
                self.elsewhere.borrow_mut().push(*id);
                self.toast(
                    &format!(
                        "Job \"{label}\" is held by another Pleochroma window. The queue passes it by."
                    ),
                    MessageKind::Info,
                );
            }
        }
        for (label, error) in &next.failed {
            self.toast(
                &format!("Render job \"{label}\" could not be started: {error}"),
                MessageKind::Error,
            );
        }
        let Some(mut started) = next.started else {
            self.state.borrow_mut().queue_running = false;
            if next.held.is_empty() && next.failed.is_empty() {
                self.say_why_nothing_started(by);
            }
            self.show();
            self.go_on();
            return;
        };
        let id = started.owner.id;
        self.elsewhere.borrow_mut().retain(|held| *held != id);
        if let Some(dropped) = started.dropped.take() {
            let sentence = dropped.sentence(&job_named(&started.owner.label));
            tracing::warn!("{sentence}");
            self.toast(&sentence, MessageKind::Warning);
        }
        if self.pending_claim.closed() {
            return;
        }
        if !self.state.borrow().queue_running {
            self.give_back(started.owner);
            self.show();
            self.go_on();
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            if self.launch(&ui, *started) && by == AskedBy::StartButton {
                self.tell_lesson(RENDER_QUEUE_STARTED);
            }
        } else {
            // A test without a window: the run is current, with no thread behind it.
            #[cfg(test)]
            {
                self.make_current(&started.owner, false);
                self.show();
            }
        }
        self.go_on();
    }

    fn stop_queue_with(&self, message: &str) {
        self.toast(message, MessageKind::Error);
        self.state.borrow_mut().queue_running = false;
        self.show();
        self.go_on();
    }

    fn say_why_nothing_started(&self, by: AskedBy) {
        match by {
            AskedBy::StartButton => {
                self.toast("There are no waiting jobs.", MessageKind::Info);
            }
            AskedBy::Queue => {
                let all_done = {
                    let metas = self.metas.borrow();
                    !metas.is_empty()
                        && metas.iter().all(|meta| meta.state == RenderJobState::Done)
                };
                if all_done {
                    self.toast("All render jobs are done.", MessageKind::Success);
                }
            }
        }
    }

    /// Pause Queue came in between the claim and the start: the job waits as Paused again.
    fn give_back(&self, owner: Arc<RunOwner>) {
        let id = owner.id;
        owner.request_stop(StopReason::PauseQueue);
        // A button kept for the row is done once the row is written.
        self.under_way.borrow_mut().hold(id);
        let returning = Arc::downgrade(&owner);
        self.change(
            move |db| owner.finish_on(db, &JobOutcome::Stopped { frames_done: None }),
            move |controller, answer| {
                const WHAT: &str = "The render job could not be updated";
                if let Some(owner) = returning.upgrade() {
                    controller.pending_claim.clear(&owner);
                }
                controller.under_way.borrow_mut().done(id);
                match answer {
                    Ok(Ok(_)) => {
                        let restarting = controller.state.borrow().queue_running;
                        if restarting {
                            controller.start_next(AskedBy::StartButton);
                        }
                    }
                    Ok(Err(error)) => controller.stop_queue_with(&format!("{WHAT}: {error:#}")),
                    Err(lost) => controller.stop_queue_with(&lost.sentence(WHAT)),
                }
            },
        );
    }

    fn make_current(&self, owner: &Arc<RunOwner>, pausing: bool) {
        self.state.borrow_mut().current = Some(Running {
            owner: Arc::clone(owner),
            activity_id: None,
            pausing,
            result_waits: false,
        });
        self.pending_claim.clear(owner);
        *self.live.borrow_mut() = None;
    }

    /// Starts the thread of a claimed job; `false` when it could not be started.
    fn launch(&self, ui: &MainWindow, started: Started) -> bool {
        let Started { owner, job, .. } = started;
        // A Remote-only job traces nothing here and leaves the viewport running.
        let pausing = job.compute.target != ComputeChoice::Remote;
        let local_compute = {
            let mut guard = RenderContext::lock(&self.render_ctx);
            if pausing {
                guard.export_active_count += 1;
            }
            guard.local_compute_target
        };
        self.make_current(&owner, pausing);

        // Pause and Cancel belong to the Jobs window.
        let activity_id = ui.global::<ActivityModel>().invoke_start_external(
            "render_job".into(),
            owner.label.as_str().into(),
            false,
        );
        if let Some(run) = &mut self.state.borrow_mut().current {
            run.activity_id = Some(activity_id);
        }
        let ctx = ExecContext {
            base_dir: Path::new(&job.output)
                .parent()
                .map_or_default(Path::to_path_buf),
            local_compute,
            worker: self.settings_store.snapshot().settings.remote_worker(),
            compute_override: None,
            transfer_override: None,
            contribute_local_override: None,
            output_override: Some(job.output.as_str().into()),
            restart_frames: false,
        };
        let spawned =
            start_render_worker(self.ui.clone(), Arc::clone(&owner), move |cancel, sink| {
                execute_job_catching(&job, &ctx, cancel, sink)
            });
        if let Err(error) = spawned {
            self.store_refused_start(
                owner,
                refusal_sentence("The render could not be started", &error),
            );
            return false;
        }
        self.show();
        true
    }

    /// Writes the failure of a run whose thread did not start, then ends it.
    fn store_refused_start(&self, owner: Arc<RunOwner>, message: String) {
        let failed = JobOutcome::Failed {
            kind: FailureKind::Render,
            message,
            frames_done: None,
        };
        let completion = Arc::downgrade(&owner);
        let written = failed.clone();
        self.change(
            move |db| owner.finish_on(db, &written),
            move |controller, answer| {
                let Some(owner) = completion.upgrade() else {
                    return;
                };
                let stored = answer.unwrap_or_else(|lost| {
                    Err(anyhow::anyhow!(
                        lost.sentence("The job list could not be written")
                    ))
                });
                controller.on_finished(&owner, &failed, stored);
            },
        );
    }

    /// A progress tick of the current run (already throttled by the sink).
    pub(super) fn on_progress(&self, owner: &RunOwner, progress: JobProgress) {
        let activity_id = {
            let state = self.state.borrow();
            match &state.current {
                Some(run) if std::ptr::eq(run.owner.as_ref(), owner) => run.activity_id,
                _ => return,
            }
        };
        let fraction = progress.fraction;
        let note = progress.note.clone();
        *self.live.borrow_mut() = Some(LiveProgress {
            job_id: owner.id,
            progress,
        });
        self.apply_view();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Some(activity_id) = activity_id {
            ui.global::<ActivityModel>()
                .invoke_progress_external(activity_id, fraction);
        }
        if let Some(note) = note {
            show_toast(&ui, &note, MessageKind::Info);
        }
    }

    /// The run stored a frame count. Reflect it in the view's cached metadata only for that run.
    pub(super) fn on_frame(&self, owner: &RunOwner, frames_done: u32) {
        let current = self
            .state
            .borrow()
            .current
            .as_ref()
            .is_some_and(|run| std::ptr::eq(run.owner.as_ref(), owner));
        if current
            && let Some(meta) = self
                .metas
                .borrow_mut()
                .iter_mut()
                .find(|meta| meta.job_id == owner.id)
        {
            meta.frames_done = meta.frames_done.max(frames_done);
        }
    }

    /// The render is done, but the library is busy: the run keeps its outcome and tries again.
    pub(super) fn on_outcome_waiting(&self, owner: &RunOwner) {
        let label = {
            let mut state = self.state.borrow_mut();
            let Some(run) = state
                .current
                .as_mut()
                .filter(|run| std::ptr::eq(run.owner.as_ref(), owner))
            else {
                return;
            };
            if run.result_waits {
                return;
            }
            run.result_waits = true;
            self.release_picture(run);
            run.owner.label.clone()
        };
        self.toast(
            &format!(
                "Job \"{label}\" is rendered. The library is busy, so the job stays listed as running until its result can be stored."
            ),
            MessageKind::Warning,
        );
    }

    /// Gives the live picture back to a run that holds its pause.
    fn release_picture(&self, run: &mut Running) {
        if !run.pausing {
            return;
        }
        run.pausing = false;
        let mut guard = RenderContext::lock(&self.render_ctx);
        guard.export_active_count = guard.export_active_count.saturating_sub(1);
    }

    /// Follow a finished worker on the UI thread after its guarded database write.
    pub(super) fn on_finished(
        &self,
        owner: &RunOwner,
        outcome: &JobOutcome,
        stored: anyhow::Result<bool>,
    ) {
        let (mut run, queue_running) = {
            let mut state = self.state.borrow_mut();
            let ours = state
                .current
                .as_ref()
                .is_some_and(|run| std::ptr::eq(run.owner.as_ref(), owner));
            if !ours {
                return;
            }
            let Some(run) = state.current.take() else {
                return;
            };
            let stop_after = std::mem::take(&mut state.stop_after_current);
            (run, state.queue_running && !stop_after)
        };
        self.release_picture(&mut run);
        let stop = run.owner.stop_request();
        let plan = after_finish(outcome, stop, queue_running, owner.frames_total());
        *self.live.borrow_mut() = None;
        self.state.borrow_mut().queue_running = plan.queue_running && matches!(stored, Ok(true));
        if let (Some(activity_id), Some(ui)) = (run.activity_id, self.ui.upgrade()) {
            ui.global::<ActivityModel>()
                .invoke_finish_external(activity_id);
        }
        match stored {
            Ok(true) => self.toast_outcome(&owner.label, outcome),
            Ok(false) if stop.closing() => {}
            Ok(false) => self.toast(
                "The render job changed before its result could be recorded.",
                MessageKind::Info,
            ),
            Err(error) => self.toast(
                &unstored_text(&owner.label, outcome, &error),
                MessageKind::Error,
            ),
        }
        let queue_running = self.state.borrow().queue_running;
        if queue_running {
            self.start_next(AskedBy::Queue);
        } else {
            self.refresh();
        }
    }

    fn toast_outcome(&self, label: &str, outcome: &JobOutcome) {
        match outcome {
            JobOutcome::Done { result, note } => {
                let shown = result.display();
                match note {
                    Some(note) => {
                        self.toast(&format!("Render job finished: {shown}. {note}"), MessageKind::Info);
                    }
                    None => self.toast(&format!("Render job finished: {shown}"), MessageKind::Success),
                }
            }
            JobOutcome::Failed { message, .. } => {
                self.toast(
                    &format!("Render job \"{label}\" failed: {message}"),
                    MessageKind::Error,
                );
            }
            JobOutcome::Stopped { .. } => {}
        }
    }
}

/// The message of an ending whose row cannot be written.
pub(super) fn unstored_text(label: &str, outcome: &JobOutcome, error: &anyhow::Error) -> String {
    match outcome {
        JobOutcome::Done { result, .. } => format!(
            "Job \"{label}\" was saved as {}, but the job list could not be updated: {error:#}",
            result.display()
        ),
        _ => format!("Job \"{label}\" ended, but the job list could not be updated: {error:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::finish_or_say;

    #[test]
    fn a_render_job_reports_a_panic_when_storing_its_end() {
        assert_eq!(finish_or_say(|| Ok(1)).expect("stored"), 1);
        let busy = finish_or_say::<u8>(|| Err(anyhow::anyhow!("busy"))).expect_err("busy");
        assert_eq!(busy.to_string(), "busy");
        let panic = finish_or_say::<u8>(|| panic!("boom")).expect_err("storage panicked");
        assert_eq!(panic.to_string(), "the end of the job could not be stored (boom)");
    }
}
