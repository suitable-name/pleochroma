//! Render jobs: the still pictures queued in this browser, and the queue that renders them.
//!
//! The rules are `pleochroma_web_core::still_queue`'s; this module is the page's loop around
//! them (load, plan, commit in one transaction, apply) and the run of the queue.
//!
//! - Every action is a step, and steps run one after another: a command is planned on the
//!   state its turn finds, and nothing is shown as done before its transaction has completed.
//! - One tab renders the queue: it holds the tab lock [`LOCK`] from Start Queue until nothing
//!   runs. Another tab lists the jobs, says who renders them and reads the list again when the
//!   lock is free.
//! - A job renders from its stored scene and map alone ([`super::still_run`],
//!   `Borrower::RenderJob`), so the live view may change meanwhile. A result is committed as
//!   Done before the file is handed to the browser; nothing is downloaded by a reload.

mod actions;
mod add;
mod edit;
mod lesson;
mod load_view;
mod view;

use std::{cell::RefCell, collections::VecDeque, future::Future, rc::Rc, time::Duration};

use pleochroma_render_jobs::{
    rows::LiveProgress,
    run::{FailureKind, JobOutcome, JobProgress},
    state::{JobCommand, JobState},
};
use pleochroma_web_core::{
    render_lease::Borrower,
    still_queue::{
        commit::{Commit, Conflict},
        plan::{Command, Refusal, Situation},
        queue::StillQueue,
        record::{StillMeta, StillScene},
    },
};
use slint::ComponentHandle;

use super::still_run::{self, RunError, RunEvent, RunMap, StillOutput};
use crate::{
    AppWindow, StillJobsModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::guide,
    platform::{self, locks},
    storage::{
        LocalFuture,
        still_jobs::{self, CommitFailure},
    },
};
use pleochroma_editor::guide::viewing_events as events;

/// The tab lock of the queue's renderer.
const LOCK: &str = "pleochroma-still-queue";
/// What the page says when a render worker stopped under a job.
const WORKER_STOPPED: &str = "A render worker stopped. Restart the workers and use Restart to \
                              render the job again.";
/// What a tab says when another one renders.
const ELSEWHERE: &str = "Another tab is rendering the queue.";
/// How often a command of the run itself is planned again after another tab changed the list.
const RETRIES: usize = 3;

/// The page's queue.
type Jobs = Rc<RefCell<State>>;
/// One action, not yet started.
type Step = LocalFuture<'static, ()>;

/// The job this page renders.
struct Active {
    id: i64,
    attempt: u32,
    file_name: String,
    /// The run ended or was stopped; only its bookkeeping is left.
    ending: bool,
}

/// Another tab's hold on the tab lock, as this page knows it.
#[derive(Default)]
struct OtherTab {
    /// Another tab holds the lock.
    renders: bool,
    /// A wait for that tab is pending.
    watched: bool,
}

/// The steps waiting their turn and the pump that runs them.
#[derive(Default)]
struct Steps {
    queued: VecDeque<Step>,
    /// The pump runs.
    pumping: bool,
    /// A step that starts the next job is queued.
    begin_pending: bool,
}

#[derive(Default)]
struct State {
    queue: StillQueue,
    /// The tab lock, while this page renders.
    held: Option<locks::Held>,
    other_tab: OtherTab,
    active: Option<Active>,
    live: Option<LiveProgress>,
    load_error: Option<String>,
    steps: Steps,
    menu: actions::Menu,
    lesson: lesson::Credit,
}

/// Why a command did not happen.
enum CommitError {
    Refused(Refusal),
    Conflict,
    Storage(String),
}

/// Queues `step` behind the running one.
fn push(jobs: &Jobs, step: impl Future<Output = ()> + 'static) {
    let start = {
        let mut state = jobs.borrow_mut();
        state.steps.queued.push_back(Box::pin(step));
        !std::mem::replace(&mut state.steps.pumping, true)
    };
    if start {
        let jobs = Rc::clone(jobs);
        platform::spawn_local(async move {
            loop {
                let next = jobs.borrow_mut().steps.queued.pop_front();
                let Some(step) = next else {
                    break;
                };
                step.await;
            }
            jobs.borrow_mut().steps.pumping = false;
        });
    }
}

/// The time now, milliseconds since the Unix epoch.
fn now_ms() -> i64 {
    // A clock reading, floored at zero (`from_secs_f64` takes a non-negative, finite value).
    let millis = Duration::from_secs_f64((platform::epoch_ms() / 1000.0).max(0.0)).as_millis();
    i64::try_from(millis).unwrap_or(i64::MAX)
}

/// Says why a command did not happen.
fn report(ctx: &Ctx, error: &CommitError) {
    let (kind, text) = match error {
        CommitError::Refused(refusal) => (MessageKind::Info, refusal.to_string()),
        CommitError::Conflict => (MessageKind::Warning, Conflict.to_string()),
        CommitError::Storage(reason) => (
            MessageKind::Error,
            format!("The change could not be saved: {reason}"),
        ),
    };
    show_message(ctx, kind, &text);
}

/// Plans `command`, commits it and takes it over.
fn commit<'a>(
    ctx: &'a Ctx,
    jobs: &'a Jobs,
    command: Command,
) -> LocalFuture<'a, Result<Commit, CommitError>> {
    Box::pin(async move {
        let commit = {
            let state = jobs.borrow();
            let situation = Situation {
                now_ms: now_ms(),
                owned_elsewhere: state.other_tab.renders,
            };
            state.queue.plan(command, situation)
        }
        .map_err(CommitError::Refused)?;
        if !commit.writes_nothing() {
            match still_jobs::run(commit.clone()).await {
                Ok(()) => {}
                Err(CommitFailure::Conflict) => {
                    refresh(ctx, jobs).await;
                    return Err(CommitError::Conflict);
                }
                Err(CommitFailure::Failed(reason)) => {
                    jobs.borrow_mut().queue.commit_failed(&commit, &reason);
                    settle(ctx, jobs);
                    return Err(CommitError::Storage(reason));
                }
            }
        }
        jobs.borrow_mut().queue.apply(&commit);
        stop_if_asked(ctx, jobs, &commit);
        settle(ctx, jobs);
        Ok(commit)
    })
}

/// [`commit`] for the run's own bookkeeping, planned again when another tab changed the list.
fn commit_retrying<'a>(
    ctx: &'a Ctx,
    jobs: &'a Jobs,
    command: Command,
) -> LocalFuture<'a, Result<Commit, CommitError>> {
    Box::pin(async move {
        for _ in 1..RETRIES {
            match commit(ctx, jobs, command.clone()).await {
                Err(CommitError::Conflict) => {}
                other => return other,
            }
        }
        commit(ctx, jobs, command).await
    })
}

/// Ends the render the commit asks to stop.
fn stop_if_asked(ctx: &Ctx, jobs: &Jobs, commit: &Commit) {
    let Some((id, _)) = commit.stop else {
        return;
    };
    let stopped = jobs
        .borrow_mut()
        .active
        .as_mut()
        .filter(|active| active.id == id && !active.ending)
        .map(|active| {
            active.ending = true;
            active.attempt
        });
    if let Some(attempt) = stopped {
        still_run::cancel(ctx, Borrower::RenderJob);
        push(jobs, stopped_run(ctx.clone(), Rc::clone(jobs), id, attempt));
    }
}

/// Gives the lock back when the queue has nothing to run, starts the next job when it has,
/// and shows the list.
fn settle(ctx: &Ctx, jobs: &Jobs) {
    let begin = {
        let mut state = jobs.borrow_mut();
        let busy = state.active.is_some()
            || state
                .queue
                .rows()
                .iter()
                .any(|row| row.job_state() == JobState::Running);
        if busy {
            false
        } else if state.queue.is_running() {
            let begin = state.held.is_some() && !state.steps.begin_pending;
            state.steps.begin_pending |= begin;
            begin
        } else {
            state.held = None;
            false
        }
    };
    view::publish(ctx, jobs);
    if begin {
        push(jobs, begin_next(ctx.clone(), Rc::clone(jobs)));
    }
}

/// Reads the stores again, keeping the queue's switches.
fn refresh<'a>(ctx: &'a Ctx, jobs: &'a Jobs) -> LocalFuture<'a, ()> {
    Box::pin(async move {
        let holding = jobs.borrow().held.is_some();
        // Taking the lock and giving it straight back says whether another tab has it.
        let elsewhere = !holding && matches!(locks::try_hold(LOCK).await, Ok(None));
        let stored = match still_jobs::load().await {
            Ok(stored) => stored,
            Err(reason) => {
                jobs.borrow_mut().load_error =
                    Some(format!("The job list could not be read: {reason}"));
                view::publish(ctx, jobs);
                return;
            }
        };
        let (mut queue, load) = {
            let state = jobs.borrow();
            StillQueue::load(stored, elsewhere || state.active.is_some())
        };
        // A record the load could not write reads as interrupted all the same.
        if !load.writes_nothing() && still_jobs::run(load.clone()).await.is_ok() {
            queue.apply(&load);
        }
        let watch = {
            let mut state = jobs.borrow_mut();
            let old = &state.queue;
            let switches = Commit {
                running: Some(old.is_running() && !elsewhere),
                stop_after_current: Some(old.stop_after_current()),
                stop: old.stop_requested(),
                delivering: old.delivering(),
                ..Commit::default()
            };
            queue.apply(&switches);
            state.queue = queue;
            state.other_tab.renders = elsewhere;
            state.load_error = None;
            let watch = elsewhere && !state.other_tab.watched;
            state.other_tab.watched |= watch;
            watch
        };
        view::publish(ctx, jobs);
        if watch {
            let (ctx, jobs) = (ctx.clone(), Rc::clone(jobs));
            platform::spawn_local(async move {
                let released = locks::released(LOCK).await;
                jobs.borrow_mut().other_tab.watched = false;
                if released.is_ok() {
                    reload(&ctx, &jobs);
                }
            });
        }
    })
}

/// Queues a [`refresh`].
fn reload(ctx: &Ctx, jobs: &Jobs) {
    let (ctx, own) = (ctx.clone(), Rc::clone(jobs));
    push(jobs, async move { refresh(&ctx, &own).await });
}

/// Start Queue: takes the tab lock, then starts the queue.
fn start_queue(ctx: Ctx, jobs: Jobs) -> LocalFuture<'static, ()> {
    let asked = guide::current_step(&ctx);
    Box::pin(async move {
        if jobs.borrow().held.is_none() {
            match locks::try_hold(LOCK).await {
                Ok(Some(lock)) => jobs.borrow_mut().held = Some(lock),
                Ok(None) => {
                    refresh(&ctx, &jobs).await;
                    show_message(&ctx, MessageKind::Info, ELSEWHERE);
                    return;
                }
                Err(reason) => {
                    let text = format!("The queue could not be started: {reason}");
                    show_message(&ctx, MessageKind::Error, &text);
                    return;
                }
            }
        }
        refresh(&ctx, &jobs).await;
        // The lesson hears of the start from `begin_next`, once a job's run is committed.
        match commit(&ctx, &jobs, Command::StartQueue).await {
            Ok(_) => jobs.borrow_mut().lesson.start_asked(asked),
            Err(error) => {
                report(&ctx, &error);
                settle(&ctx, &jobs);
            }
        }
    })
}

/// Starts the first waiting job.
fn begin_next(ctx: Ctx, jobs: Jobs) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        // Only the run that Start Queue itself begins counts; the ones that follow do not.
        let (ready, asked) = {
            let mut state = jobs.borrow_mut();
            state.steps.begin_pending = false;
            let ready =
                state.held.is_some() && state.queue.is_running() && state.active.is_none();
            (ready, state.lesson.take_start())
        };
        if !ready {
            return settle(&ctx, &jobs);
        }
        refresh(&ctx, &jobs).await;
        match commit_retrying(&ctx, &jobs, Command::BeginNext).await {
            Ok(commit) => {
                if let Some((id, attempt)) = commit.started {
                    guide::raise_for(&ctx, asked, events::RENDER_QUEUE_STARTED);
                    start_job(&ctx, &jobs, id, attempt).await;
                }
            }
            Err(error) => {
                report(&ctx, &error);
                jobs.borrow_mut().queue.apply(&Commit {
                    running: Some(false),
                    ..Commit::default()
                });
                settle(&ctx, &jobs);
            }
        }
    })
}

/// The stored scene of the job `row` and its map, checked against each other.
fn load_job(row: &StillMeta) -> LocalFuture<'_, Result<(StillScene, RunMap), String>> {
    Box::pin(async move {
        let text = still_jobs::read_scene(row.id)
            .await?
            .ok_or_else(|| "The job's scene is missing.".to_owned())?;
        let scene = StillScene::decode(&text).map_err(|unread| unread.to_string())?;
        let map = match &scene.map {
            Some(map) => still_jobs::read_map(map.sha256.clone()).await?,
            None => None,
        };
        scene.validate(map.as_deref())?;
        if (scene.spec.width, scene.spec.height) != (row.width, row.height) {
            return Err("The stored scene does not match the job.".to_owned());
        }
        Ok((scene, map.map_or(RunMap::Live, RunMap::Stored)))
    })
}

/// Renders job `id`, whose run `attempt` is committed.
fn start_job<'a>(ctx: &'a Ctx, jobs: &'a Jobs, id: i64, attempt: u32) -> LocalFuture<'a, ()> {
    Box::pin(async move {
        let Some(row) = jobs.borrow().queue.row(id).cloned() else {
            return;
        };
        {
            let mut state = jobs.borrow_mut();
            state.live = None;
            state.active = Some(Active {
                id,
                attempt,
                file_name: row.file_name.clone(),
                ending: false,
            });
        }
        let (scene, map) = match load_job(&row).await {
            Ok(loaded) => loaded,
            Err(reason) => {
                let failed = Err(RunError::Failed(reason));
                return finish_run(ctx.clone(), Rc::clone(jobs), id, attempt, failed).await;
            }
        };
        let own = Rc::clone(jobs);
        let on_event = Rc::new(move |ctx: &Ctx, event: RunEvent| match event {
            RunEvent::Progress { fraction, .. } => {
                own.borrow_mut().live = Some(LiveProgress {
                    job_id: id,
                    progress: JobProgress {
                        frames_done: 0,
                        frames_total: 1,
                        fraction,
                        eta_secs: None,
                        stage: None,
                        note: None,
                    },
                });
                view::publish(ctx, &own);
            }
            RunEvent::Finished(result) => {
                if let Some(active) = own.borrow_mut().active.as_mut() {
                    active.ending = true;
                }
                let step = finish_run(ctx.clone(), Rc::clone(&own), id, attempt, result);
                push(&own, step);
            }
        });
        if still_run::start(ctx, Borrower::RenderJob, scene, map, on_event).is_err() {
            let failed = Err(RunError::Failed("The renderer is busy.".to_owned()));
            return finish_run(ctx.clone(), Rc::clone(jobs), id, attempt, failed).await;
        }
        view::publish(ctx, jobs);
    })
}

/// Forgets the run, then lets the queue go on.
fn end_run(ctx: &Ctx, jobs: &Jobs) {
    {
        let mut state = jobs.borrow_mut();
        state.active = None;
        state.live = None;
    }
    settle(ctx, jobs);
}

/// Records that run `attempt` of job `id` stopped when asked to.
fn stopped_run(ctx: Ctx, jobs: Jobs, id: i64, attempt: u32) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        let outcome = JobOutcome::Stopped {
            frames_done: Some(0),
        };
        let finish = Command::Finish {
            id,
            attempt,
            outcome,
        };
        if let Err(error) = commit_retrying(&ctx, &jobs, finish).await {
            report(&ctx, &error);
        }
        end_run(&ctx, &jobs);
    })
}

/// Whether the finished file is a picture of the job's size.
fn check_size(png: &[u8], row: &StillMeta) -> Result<(), String> {
    let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|error| format!("The finished picture could not be read: {error}"))?;
    if (picture.width(), picture.height()) == (row.width, row.height) {
        Ok(())
    } else {
        Err(format!(
            "The finished picture is {} x {}, not {} x {}.",
            picture.width(),
            picture.height(),
            row.width,
            row.height
        ))
    }
}

/// Records how run `attempt` of job `id` ended and, when it made its picture, hands it over.
fn finish_run(
    ctx: Ctx,
    jobs: Jobs,
    id: i64,
    attempt: u32,
    result: Result<StillOutput, RunError>,
) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        let current = {
            let state = jobs.borrow();
            let file_name = state
                .active
                .as_ref()
                .filter(|active| active.id == id && active.attempt == attempt)
                .map(|active| active.file_name.clone());
            file_name.zip(state.queue.row(id).cloned())
        };
        let Some((file_name, row)) = current else {
            return;
        };
        let checked = result.and_then(|output| {
            check_size(&output.png, &row)
                .map(|()| output)
                .map_err(RunError::Failed)
        });
        match checked {
            Ok(output) => deliver(&ctx, &jobs, (id, attempt), &row, &file_name, &output).await,
            Err(error) => {
                let message = match error {
                    RunError::WorkerStopped => WORKER_STOPPED.to_owned(),
                    RunError::Failed(message) => message,
                };
                let outcome = JobOutcome::Failed {
                    kind: FailureKind::Render,
                    message: message.clone(),
                    frames_done: Some(0),
                };
                let finish = Command::Finish {
                    id,
                    attempt,
                    outcome,
                };
                match commit_retrying(&ctx, &jobs, finish).await {
                    Ok(_) => {
                        let text = format!("{}: {message}", row.label);
                        show_message(&ctx, MessageKind::Error, &text);
                    }
                    Err(error) => report(&ctx, &error),
                }
            }
        }
        end_run(&ctx, &jobs);
    })
}

/// Commits the job as Done, then hands the file to the browser, then records that it was
/// taken.
fn deliver<'a>(
    ctx: &'a Ctx,
    jobs: &'a Jobs,
    (id, attempt): (i64, u32),
    row: &'a StillMeta,
    file_name: &'a str,
    output: &'a StillOutput,
) -> LocalFuture<'a, ()> {
    Box::pin(async move {
        let outcome = JobOutcome::Done {
            result: file_name.into(),
            note: None,
        };
        let finish = Command::Finish {
            id,
            attempt,
            outcome,
        };
        let done = match commit_retrying(ctx, jobs, finish).await {
            Ok(done) => done,
            Err(error) => {
                let reason = match error {
                    CommitError::Refused(refusal) => refusal.to_string(),
                    CommitError::Conflict => Conflict.to_string(),
                    CommitError::Storage(reason) => reason,
                };
                let text = format!(
                    "The finished job could not be saved, so nothing was downloaded: {reason}"
                );
                show_message(ctx, MessageKind::Error, &text);
                return;
            }
        };
        if done.delivering != Some((id, attempt)) {
            return;
        }
        let handed = still_run::deliver_files(file_name, output);
        let record = match &handed {
            Ok(()) => Command::DeliveryConfirmed { id, attempt },
            Err(error) => Command::DeliveryFailed {
                id,
                attempt,
                reason: error.to_string(),
            },
        };
        if let Err(error) = commit_retrying(ctx, jobs, record).await {
            report(ctx, &error);
        }
        match handed {
            Ok(()) => {
                let text = format!("Rendered {} and downloaded {file_name}.", row.label);
                match &output.solve_warning {
                    None => show_message(ctx, MessageKind::Success, &text),
                    Some(warning) => {
                        let text = format!("{text} {warning}.");
                        show_message(ctx, MessageKind::Warning, &text);
                    }
                }
            }
            Err(error) => {
                let text = format!("{}: {error}", row.label);
                show_message(ctx, MessageKind::Error, &text);
            }
        }
    })
}

/// A command of a job's row or menu, or of the queue's buttons.
fn run_command(ctx: Ctx, jobs: Jobs, command: Command) -> LocalFuture<'static, ()> {
    let asked = guide::current_step(&ctx);
    Box::pin(async move {
        let pauses_queue = matches!(command, Command::PauseQueue);
        let paused_row = match command {
            Command::Row(id, JobCommand::Pause) => Some(id),
            _ => None,
        };
        let resumed_row = match command {
            Command::Row(id, JobCommand::Resume) => Some(id),
            _ => None,
        };
        // Which job the lesson means is judged on the list as it is before the command.
        let earns = resumed_row.is_some_and(|id| {
            let state = jobs.borrow();
            asked.is_some_and(|asked| state.lesson.may_resume(&state.queue, asked, id))
        });
        match commit(&ctx, &jobs, command).await {
            Ok(done) => {
                // With no job rendering, Pause Queue pauses nothing a lesson could resume.
                if let Some((id, _)) = done.stop.filter(|_| pauses_queue) {
                    lesson::paused(&jobs, asked, id, true);
                    guide::raise_for(&ctx, asked, events::RENDER_QUEUE_PAUSED);
                }
                if let Some(id) = paused_row {
                    lesson::paused(&jobs, asked, id, false);
                }
                if earns {
                    jobs.borrow_mut().lesson.resumed();
                    guide::raise_for(&ctx, asked, events::RENDER_JOB_RESUMED);
                }
            }
            Err(error) => report(&ctx, &error),
        }
    })
}

/// Wires the Jobs window, its chip and Add to Queue, and reads the stored list. Call once at
/// start-up.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let jobs: Jobs = Rc::default();
    let model = ui.global::<StillJobsModel>();
    let (c, j) = (ctx.clone(), Rc::clone(&jobs));
    model.on_add_to_queue(move || {
        if crate::editor::settle_typed(&c) {
            add::add_to_queue(&c, &j);
        }
    });
    let (c, j) = (ctx.clone(), Rc::clone(&jobs));
    model.on_open_window(move || {
        if let Some(ui) = c.ui.upgrade() {
            let model = ui.global::<StillJobsModel>();
            model.set_menu_mode(0);
            model.set_open(true);
        }
        guide::raise(&c, events::RENDER_JOBS_OPENED);
        reload(&c, &j);
    });
    let c = ctx.clone();
    model.on_close_window(move || {
        if let Some(ui) = c.ui.upgrade() {
            let model = ui.global::<StillJobsModel>();
            model.set_menu_mode(0);
            model.set_open(false);
        }
    });
    let (c, j) = (ctx.clone(), Rc::clone(&jobs));
    model.on_start_queue(move || push(&j, start_queue(c.clone(), Rc::clone(&j))));
    let (c, j) = (ctx.clone(), Rc::clone(&jobs));
    model.on_pause_queue(move || {
        push(
            &j,
            run_command(c.clone(), Rc::clone(&j), Command::PauseQueue),
        );
    });
    let (c, j) = (ctx.clone(), Rc::clone(&jobs));
    model.on_toggle_stop_after(move || {
        let on = !j.borrow().queue.stop_after_current();
        let command = Command::StopAfterCurrent(on);
        push(&j, run_command(c.clone(), Rc::clone(&j), command));
    });
    let (c, j) = (ctx.clone(), Rc::clone(&jobs));
    model.on_clear_finished(move || {
        push(
            &j,
            run_command(c.clone(), Rc::clone(&j), Command::ClearFinished),
        );
    });
    actions::wire(ui, ctx, &jobs);
    reload(ctx, &jobs);
}
