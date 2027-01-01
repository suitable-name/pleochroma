//! The render queue's controller: starts jobs one at a time, follows them, and applies the
//! Jobs window's commands.
//!
//! One job renders at a time, on its own thread, through the shared executor
//! ([`super::execute::execute_job_catching`]). Starts, commands and lists run on the vault
//! desk, rendering on its own thread, and the state is changed on the window thread only. The
//! controller lives in a thread-local ([`with_controller`]), and the render thread reaches it
//! only through `Weak::upgrade_in_event_loop`.
//!
//! **Re-entrancy rule.** A `RefCell` borrow is never held across anything that can re-enter:
//! a Slint property write, a toast, a database call or a picker. Every method copies what it
//! needs out of `state`, `live` and `metas`, drops the borrow, and only then touches the
//! outside. The pure decisions ([`after_finish`], [`next_job`]) are free functions so they
//! are tested without a window.

use crate::gui::{background::Question, messages::MessageKind, window_close::Risk};
use super::{
    convert::job_state,
    rows::queue_view,
    view::update::refresh_can_update,
    wiring,
};
use crate::{
    MainWindow, RenderJobsModel,
    bridge::render_thread::RenderContext,
    gui::{show_toast, tutorial_events::raise},
    settings::{SettingsPersister, model::SET_UP_COORDINATOR},
};
use pleochroma_editor::guide::viewing_events::{RENDER_QUEUE_PAUSED, RENDER_QUEUE_STARTED};
use pleochroma_render_jobs::{
    ComputeChoice,
    rows::{LiveProgress, mark_held_elsewhere},
    state::StopReason,
};
use pleochroma_vault::{db::sqlite::Database, model::render_job::RenderJobMeta};
use slint::{ComponentHandle, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

/// The close guard's sentence while a job renders.
const WORK_AT_RISK: &str = "A render job is running. It stops now and waits in the queue as Paused; a tilt video keeps its finished frames.";
const CANCEL_AT_RISK: &str = "A render job is being cancelled. Closing now ends it; a tilt video keeps its finished frames.";

/// The row's words for a job another Pleochroma window renders.
const ELSEWHERE_NOTE: &str = "Another Pleochroma window is rendering this job";

/// Every claim is an open file, and a system may allow a program about a thousand.
const CLAIMS_AT_ONCE: usize = 64;

/// Whole seconds since the Unix epoch.
pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

mod bulk;
mod claim_handoff;
mod commands;
mod desk;
mod facts;
#[cfg(test)]
mod lesson_tests;
mod ownership;
#[cfg(test)]
mod ownership_tests;
mod plan;
mod progress_gate;
mod sink;
mod start;
#[cfg(test)]
mod start_tests;
mod stop_after;
mod under_way;

pub(super) use ownership::claim_job;
pub use plan::{after_finish, next_job};
// Used by the tests of the Jobs window's rows and of what the queue says.
#[cfg(test)]
pub(super) use bulk::{BulkOutcome, apply_bulk_compute};
use claim_handoff::ClaimHandoff;
use desk::Reads;
use facts::FactsCache;
use ownership::RunOwner;
use sink::PROGRESS_INTERVAL;
use start::AskedBy;
use under_way::UnderWay;

/// The job that renders now.
struct Running {
    owner: Arc<RunOwner>,
    /// Its chip in the status strip.
    activity_id: Option<i32>,
    /// Whether this run holds a live-viewport pause (`export_active_count`).
    pausing: bool,
    /// Whether the person was told that the result waits for the library.
    result_waits: bool,
}

struct ControllerState {
    queue_running: bool,
    /// Stop After This Job: the queue starts nothing once the running job ends.
    stop_after_current: bool,
    /// The next job is being claimed: no other export begins in between.
    starting: bool,
    current: Option<Running>,
}

/// Owns the queue: what runs, and the rows the window shows.
pub struct JobController {
    pub(super) ui: Weak<MainWindow>,
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    settings_store: Arc<SettingsPersister>,
    state: RefCell<ControllerState>,
    pending_claim: Arc<ClaimHandoff>,
    live: RefCell<Option<LiveProgress>>,
    /// The database rows as last read, so a progress tick rebuilds the window without a query.
    metas: RefCell<Vec<RenderJobMeta>>,
    /// Where each job computes and whether it is Ray-Traced, read once per job revision.
    facts: RefCell<FactsCache>,
    /// The waiting jobs another Pleochroma window holds (a start was refused): their rows say
    /// so, and the queue passes them by.
    elsewhere: RefCell<Vec<i64>>,
    /// The row commands that are being done or wait for their turn.
    under_way: RefCell<UnderWay>,
    /// The newest press of Show; an older one opens nothing.
    show_question: Question,
    /// Which answer of a plain read may still be shown.
    reads: Reads,
    /// The next look for abandoned runs.
    watch: slint::Timer,
    /// What this controller told the person, message and type, for the tests (they have no
    /// window).
    #[cfg(test)]
    said: RefCell<Vec<(String, MessageKind)>>,
    /// The lesson events this controller raised, for the tests.
    #[cfg(test)]
    told: RefCell<Vec<&'static str>>,
}

crate::gui::window_local::window_local! {
    /// The one controller of the app session (UI thread only).
    static CONTROLLER: Option<Rc<JobController>>, holds: Option::is_some;
}

/// Makes `controller` the session's controller.
pub(super) fn install(controller: Rc<JobController>) {
    CONTROLLER.set(Some(controller));
}

/// Runs `f` with the controller, or returns `None` when there is none (not set up yet, or
/// called off the UI thread). The controller is cloned out first, so `f` may call
/// `with_controller` again.
pub fn with_controller<R>(f: impl FnOnce(&JobController) -> R) -> Option<R> {
    let controller = CONTROLLER.with(Clone::clone)?;
    Some(f(&controller))
}

/// The close guard's entry while a job renders, else `None`.
pub(in crate::gui) fn work_at_risk() -> Option<Risk> {
    with_controller(JobController::risk_text)
        .flatten()
        .map(|text| Risk::Running(text.to_owned()))
}

/// Whether job `id` is the one that renders now.
pub(in crate::gui) fn is_running(id: i64) -> bool {
    with_controller(|controller| {
        controller
            .state
            .borrow()
            .current
            .as_ref()
            .is_some_and(|run| run.owner.id == id)
    })
    .unwrap_or(false)
}

/// A save, a copy or a bulk change touched job `id`: drops its cached facts and shows the rows
/// again.
pub(in crate::gui) fn job_changed(id: i64) {
    let _ = with_controller(|controller| {
        controller.facts.borrow_mut().forget(id);
        controller.refresh();
    });
}

/// Stops the running job because the app is closing.
///
/// The row is written when the controller is dropped, after the event loop.
pub fn stop_for_app_close() {
    let _ = with_controller(JobController::close_running);
}

impl JobController {
    pub(super) fn new(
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
                starting: false,
                current: None,
            }),
            pending_claim: Arc::new(ClaimHandoff::default()),
            live: RefCell::new(None),
            metas: RefCell::new(Vec::new()),
            facts: RefCell::new(FactsCache::new()),
            elsewhere: RefCell::new(Vec::new()),
            under_way: RefCell::new(UnderWay::default()),
            show_question: Question::default(),
            reads: Reads::default(),
            watch: slint::Timer::default(),
            #[cfg(test)]
            said: RefCell::new(Vec::new()),
            #[cfg(test)]
            told: RefCell::new(Vec::new()),
        }
    }

    /// Whether a job renders or is about to.
    fn is_running(&self) -> bool {
        let state = self.state.borrow();
        state.current.is_some() || state.starting || self.pending_claim.has_waiting()
    }

    fn risk_text(&self) -> Option<&'static str> {
        let state = self.state.borrow();
        match &state.current {
            Some(run) if run.owner.stop_request().cancels() => Some(CANCEL_AT_RISK),
            Some(_) => Some(WORK_AT_RISK),
            None => (state.starting || self.pending_claim.has_waiting()).then_some(WORK_AT_RISK),
        }
    }

    fn toast(&self, message: &str, kind: MessageKind) {
        #[cfg(test)]
        self.said
            .borrow_mut()
            .push((message.to_string(), kind));
        if let Some(ui) = self.ui.upgrade() {
            show_toast(&ui, message, kind);
        }
    }

    /// Tells the running lesson that `event` happened.
    fn tell_lesson(&self, event: &'static str) {
        #[cfg(test)]
        self.told.borrow_mut().push(event);
        if let Some(ui) = self.ui.upgrade() {
            raise(&ui, event);
        }
    }

    // ---- What the window shows -------------------------------------------------------

    /// Shows what is cached, without a look at the library.
    fn show(&self) {
        self.apply_view();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let unfinished = self
            .metas
            .borrow()
            .iter()
            .filter(|meta| !job_state(meta.state).is_terminal())
            .count();
        let worker = self.settings_store.snapshot().settings.remote_worker();
        wiring::publish_script_facts(&ui, unfinished, worker.as_ref());
        self.watch_foreign_runs();
        // What runs is settled here, after the list was taken.
        refresh_can_update(&ui);
    }

    /// Shows the rows, the queue line and the chip from what is cached.
    fn apply_view(&self) {
        let (view, job_running) = {
            let metas = self.metas.borrow();
            let live = self.live.borrow();
            let state = self.state.borrow();
            let facts = self.facts.borrow();
            let mut view = queue_view(&metas, state.queue_running, live.as_ref(), facts.map());
            mark_held_elsewhere(
                &mut view.rows,
                &self.elsewhere.borrow(),
                state.current.as_ref().map(|run| run.owner.id),
                ELSEWHERE_NOTE,
            );
            let under_way = self.under_way.borrow();
            for row in &mut view.rows {
                let words = under_way.words(i64::from(row.id));
                if !words.is_empty() {
                    words.clone_into(&mut row.progress_text);
                }
            }
            (view, state.current.is_some() || state.starting || self.pending_claim.has_waiting())
        };
        if let Some(ui) = self.ui.upgrade() {
            wiring::publish(&ui, &view);
            // The queue's input to `ExportRunModel.running`: one export at a time.
            ui.global::<RenderJobsModel>().set_job_running(job_running);
            let stop_after = self.state.borrow().stop_after_current;
            ui.global::<RenderJobsModel>()
                .set_stop_after_current(stop_after);
        }
    }

    // Starting a job and following it to its end (`start_next`, `on_progress`, `on_frame`,
    // `on_finished`) lives in `start`, the row buttons in `commands`.

    // ---- The window's commands -------------------------------------------------------

    /// The header's Compute menu: stores `index` (0 Local Only, 1 Remote Only, 2 Local +
    /// Remote) in every waiting, paused and failed job. It never changes a job's state, and the
    /// toast counts what was skipped.
    pub fn set_waiting_compute(&self, index: i32) {
        let Some(choice) = bulk::choice_of_index(index) else {
            return;
        };
        let worker = self.settings_store.snapshot().settings.remote_worker();
        if choice != ComputeChoice::Local && worker.is_none() {
            self.toast(SET_UP_COORDINATOR, MessageKind::Info);
            return;
        }
        let metas = self.metas.borrow().clone();
        let running = self.state.borrow().current.as_ref().map(|run| run.owner.id);
        self.change(
            move |db| bulk::apply_bulk_compute(db, &metas, choice, running),
            move |controller, answer| match answer {
                Ok(outcome) => {
                    let kind = bulk::bulk_kind(&outcome);
                    controller.toast(&bulk::bulk_message(choice, &outcome), kind);
                }
                Err(lost) => controller.toast(
                    &lost.sentence("The render job list could not be changed"),
                    MessageKind::Error,
                ),
            },
        );
    }

    /// Start Queue: render the waiting jobs from the top down.
    pub fn start_queue(&self) {
        if self.pending_claim.closed() {
            return;
        }
        // One export at a time: a still export or a video from a dialog holds the machine.
        let direct_export = self
            .ui
            .upgrade()
            .is_some_and(|ui| crate::gui::export_run::ExportActivity::read(&ui).direct());
        if direct_export {
            self.toast(crate::gui::export_run::BUSY_MESSAGE, MessageKind::Info);
            self.refresh();
            return;
        }
        let stopping = {
            let state = self.state.borrow();
            state
                .current
                .as_ref()
                .is_some_and(|run| run.owner.stop_request().is_asked())
        };
        if stopping {
            self.toast(
                "The running job is still stopping. Try again in a moment.",
                MessageKind::Info,
            );
            return;
        }
        let rendering = {
            let mut state = self.state.borrow_mut();
            state.queue_running = true;
            state.stop_after_current = false;
            state.current.is_some()
        };
        if rendering {
            self.tell_lesson(RENDER_QUEUE_STARTED);
            self.show();
        } else {
            self.start_next(AskedBy::StartButton);
        }
    }

    /// Pause Queue: stop the running job (it waits as Paused) and start nothing more.
    pub fn pause_queue(&self) {
        let (was_running, owner) = {
            let mut state = self.state.borrow_mut();
            let was_running = std::mem::take(&mut state.queue_running);
            state.stop_after_current = false;
            let owner = state.current.as_ref().map(|run| Arc::clone(&run.owner));
            (was_running, owner)
        };
        let asked_to_stop = owner.is_some();
        if let Some(owner) = owner {
            owner.request_stop(StopReason::PauseQueue);
        }
        self.show();
        if was_running || asked_to_stop {
            self.tell_lesson(RENDER_QUEUE_PAUSED);
        }
    }

    /// The app is closing: see [`stop_for_app_close`].
    ///
    /// The row is written when the controller is dropped, after the event loop.
    fn close_running(&self) {
        self.pending_claim.close();
        let owner = {
            let mut state = self.state.borrow_mut();
            state.queue_running = false;
            state.current.as_ref().map(|run| Arc::clone(&run.owner))
        };
        if let Some(owner) = owner {
            owner.request_stop(StopReason::AppClosing);
        }
    }
}

impl Drop for JobController {
    fn drop(&mut self) {
        self.close_running();
        if let Some(owner) = self.pending_claim.take_for_close() {
            owner.store_closing_state();
        }
        if let Some(run) = &self.state.get_mut().current {
            run.owner.store_closing_state();
        }
        if self
            .state
            .get_mut()
            .current
            .as_ref()
            .is_some_and(|run| run.pausing)
        {
            let mut guard = RenderContext::lock(&self.render_ctx);
            guard.export_active_count = guard.export_active_count.saturating_sub(1);
        }
    }
}


