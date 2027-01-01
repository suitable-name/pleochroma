//! Background work on the rough's mesh: reading a scan, Fit to weight, and adding or removing
//! an inclusion.
//!
//! All of them rebuild a mesh (the hull, the watertight check and the search tree of up to
//! `MAX_MESH_TRIANGLES` triangles), which takes seconds for a real scan. They run on a thread
//! of their own ([`spawn`]) and only the result is applied on the UI thread, as the saved-plan
//! tasks are (`saved::spawn_task`). While one runs the window shows what is going on and
//! locks the base picker, Fit to weight and Plan.
//!
//! One job runs at a time: a second start is refused with a reason. Every started job answers
//! its caller once, with the value or with a [`JobEnd`]. A job has a ticket, and its result
//! counts only while the window waits for that ticket: a reset ([`cancel`]), the opening of a
//! saved plan or a closed window ends it as [`JobEnd::RoughReplaced`].

use super::host::{Host, on_owner};
use crate::{RoughPlanModel, gui::background::{run_in_background, settled}};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// The next ticket. Process-wide, so a result of a closed planner window never matches a
/// ticket of a new one.
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

/// Shown when something that needs the finished mesh is asked for while a mesh job runs.
pub(super) const BUSY_MESSAGE: &str =
    "The rough is still being read or changed. Wait for it to finish first.";

/// Why a result that arrives while a plan runs is not used: the model must not change under a
/// run.
const PLAN_STARTED_MESSAGE: &str = "A plan started meanwhile, so the rough was not changed. Do it again when the plan has finished.";

/// Why the result of a job whose rough is gone is not used.
const ROUGH_REPLACED_MESSAGE: &str = "The rough was replaced meanwhile, so nothing was added.";

/// How a mesh job ended without a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum JobEnd {
    /// The work failed or could not run; the sentence says why.
    Failed(String),
    /// Another rough took the place of the one the job worked on.
    RoughReplaced,
}

impl JobEnd {
    /// The sentence that says why there is no result.
    #[must_use]
    pub(super) const fn sentence(&self) -> &str {
        match self {
            Self::Failed(message) => message.as_str(),
            Self::RoughReplaced => ROUGH_REPLACED_MESSAGE,
        }
    }
}

/// Which mesh job the window is waiting for, if any.
#[derive(Debug, Default)]
pub(super) struct MeshJobs {
    /// The ticket of the job whose result is still wanted.
    current: Option<u64>,
}

impl MeshJobs {
    /// Starts a job: the ticket it must present with its result, or `None` while another job
    /// runs.
    pub(super) fn begin(&mut self) -> Option<u64> {
        if self.current.is_some() {
            return None;
        }
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        self.current = Some(ticket);
        Some(ticket)
    }

    /// Whether the result of job `ticket` is still wanted. Answers `true` once: the job is
    /// finished then, and the window is not busy any more.
    pub(super) fn finish(&mut self, ticket: u64) -> bool {
        if self.current == Some(ticket) {
            self.current = None;
            true
        } else {
            false
        }
    }

    /// Drops the job that is running, if any, so that its result is ignored. Returns
    /// whether there was one.
    pub(super) const fn cancel(&mut self) -> bool {
        self.current.take().is_some()
    }

    /// Whether a job is running.
    #[must_use]
    pub(super) const fn is_busy(&self) -> bool {
        self.current.is_some()
    }
}

/// Shows what the background mesh job is doing (`Some`), or that none runs (`None`).
fn show_busy(host: &Host, text: Option<&str>) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_mesh_busy_text(text.unwrap_or_default().into());
    model.set_mesh_busy(text.is_some());
    // A job starts without a count and ends without one; a read that counts its triangles
    // reports the fraction in between (see `view::scan_read_started`).
    model.set_scan_progress(-1.0);
}

/// Gives up the mesh job that is running, if any: its result will be dropped and the window
/// is not busy any more. Called when something else replaces the model (New, opening a
/// saved plan).
pub(super) fn cancel(host: &Host) {
    let was_running = host.session.borrow_mut().mesh_jobs.cancel();
    if was_running {
        show_busy(host, None);
    }
}

/// Whether a mesh job is running.
pub(super) fn is_busy(host: &Host) -> bool {
    host.session.borrow().mesh_jobs.is_busy()
}

/// Why a job may not start now, or `None` when it may.
fn start_refusal(running: bool, busy: bool) -> Option<String> {
    if running {
        Some(LongJob::RoughPlan.refusal())
    } else if busy {
        Some(BUSY_MESSAGE.to_owned())
    } else {
        None
    }
}

/// What the caller of a finished job is handed: the value only while the job is still wanted
/// and no plan runs.
fn end_of<T>(wanted: bool, running: bool, value: Result<T, String>) -> Result<T, JobEnd> {
    if !wanted {
        return Err(JobEnd::RoughReplaced);
    }
    if running {
        return Err(JobEnd::Failed(PLAN_STARTED_MESSAGE.to_owned()));
    }
    value.map_err(JobEnd::Failed)
}

/// Runs `work` on a worker thread, then `done` with its end on the UI thread. The window shows
/// `busy_text` until then. `done` is called exactly once for a started job; a panic in `work`
/// and a thread the system refuses reach it as [`JobEnd::Failed`].
///
/// # Errors
///
/// Returns why nothing was started: a plan or another mesh job runs. `done` is dropped then,
/// and the running job is not touched.
pub(super) fn spawn<T: Send + 'static>(
    host: &Rc<Host>,
    busy_text: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(&Rc<Host>, Result<T, JobEnd>) + 'static,
) -> Result<(), String> {
    let running = host.window.global::<RoughPlanModel>().get_running();
    if let Some(refusal) = start_refusal(running, is_busy(host)) {
        return Err(refusal);
    }
    let Some(ticket) = host.session.borrow_mut().mesh_jobs.begin() else {
        return Err(BUSY_MESSAGE.to_owned());
    };
    show_busy(host, Some(busy_text));
    let owner = host.owner.clone();
    run_in_background(
        "rough-mesh",
        &host.window,
        work,
        move |_window, answer| on_owner(&owner, |host| {
            deliver(host, ticket, settled(answer, "The mesh job stopped"), done);
        }),
    );
    Ok(())
}

/// The UI-thread end of a job: hands `done` the result, or why it is not used.
fn deliver<T>(
    host: &Rc<Host>,
    ticket: u64,
    value: Result<T, String>,
    done: impl FnOnce(&Rc<Host>, Result<T, JobEnd>),
) {
    let wanted = host.session.borrow_mut().mesh_jobs.finish(ticket);
    if wanted {
        show_busy(host, None);
    }
    let running = host.window.global::<RoughPlanModel>().get_running();
    done(host, end_of(wanted, running, value));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
    };
    use std::cell::RefCell;

    #[test]
    fn a_job_is_wanted_until_it_finishes_and_only_once() {
        let mut jobs = MeshJobs::default();
        assert!(!jobs.is_busy());
        let ticket = jobs.begin().expect("free");
        assert!(jobs.is_busy());
        assert!(jobs.finish(ticket), "the job that was waited for");
        assert!(!jobs.is_busy());
        assert!(!jobs.finish(ticket), "its result is not applied twice");
    }

    #[test]
    fn a_second_job_is_refused_while_one_runs() {
        let mut jobs = MeshJobs::default();
        let first = jobs.begin().expect("free");
        assert_eq!(jobs.begin(), None);
        assert!(jobs.finish(first));
        assert!(jobs.begin().is_some_and(|next| next != first));
    }

    #[test]
    fn every_end_of_a_job_has_its_value() {
        let failed = |text: &str| Err(JobEnd::Failed(text.to_owned()));
        let value = |text: &str| Err::<u32, String>(text.to_owned());
        assert_eq!(end_of(true, false, Ok(1)), Ok(1));
        assert_eq!(end_of(true, false, value("x")), failed("x"));
        assert_eq!(end_of(true, true, Ok(1)), failed(PLAN_STARTED_MESSAGE));
        for (running, result) in [(false, Ok(1)), (true, Ok(1)), (false, value("x"))] {
            assert_eq!(end_of(false, running, result), Err(JobEnd::RoughReplaced));
        }
        assert_eq!(JobEnd::Failed("x".to_owned()).sentence(), "x");
        assert_eq!(
            JobEnd::RoughReplaced.sentence(),
            "The rough was replaced meanwhile, so nothing was added."
        );
    }

    #[test]
    fn the_refusal_names_what_runs() {
        let plan = Some(LongJob::RoughPlan.refusal());
        assert_eq!(start_refusal(true, false), plan);
        assert_eq!(start_refusal(true, true), plan);
        assert_eq!(
            start_refusal(false, true).as_deref(),
            Some("The rough is still being read or changed. Wait for it to finish first.")
        );
        assert_eq!(start_refusal(false, false), None);
    }

    type Answers = Rc<RefCell<Vec<Result<u32, JobEnd>>>>;

    fn keep(answers: &Answers) -> impl FnOnce(&Rc<Host>, Result<u32, JobEnd>) + 'static + use<> {
        let answers = Rc::clone(answers);
        move |_, end| answers.borrow_mut().push(end)
    }

    /// Starts a job and gives back its ticket.
    fn start(host: &Rc<Host>, answers: &Answers) -> u64 {
        spawn(host, "Reading the mesh file...", || Ok(1), keep(answers)).expect("free");
        host.session.borrow().mesh_jobs.current.expect("a job")
    }

    #[test]
    fn a_job_answers_its_caller_exactly_once() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            let model = host.window.global::<RoughPlanModel>();
            let answers = Answers::default();
            let others = Answers::default();
            let take = || answers.borrow_mut().drain(..).collect::<Vec<_>>();

            let first = start(&host, &answers);
            assert!(model.get_mesh_busy());
            assert_eq!(model.get_mesh_busy_text(), "Reading the mesh file...");
            assert_eq!(take(), []);

            let second = spawn(&host, "Scaling the mesh...", || Ok(2), keep(&others));
            assert_eq!(second, Err(BUSY_MESSAGE.to_owned()));
            assert_eq!(model.get_mesh_busy_text(), "Reading the mesh file...");

            deliver(&host, first, Ok(1), keep(&answers));
            assert_eq!(take(), [Ok(1)]);
            assert!(!model.get_mesh_busy());

            model.set_running(true);
            let refused = spawn(&host, "Scaling the mesh...", || Ok(2), keep(&others));
            assert_eq!(refused, Err(LongJob::RoughPlan.refusal()));
            assert!(!model.get_mesh_busy());
            model.set_running(false);
            assert_eq!(*others.borrow(), []);

            let cancelled = start(&host, &answers);
            cancel(&host);
            deliver(&host, cancelled, Ok(1), keep(&answers));
            assert_eq!(take(), [Err(JobEnd::RoughReplaced)]);

            let dropped = start(&host, &answers);
            cancel(&host);
            let next = start(&host, &answers);
            deliver(&host, dropped, Ok(1), keep(&answers));
            assert_eq!(take(), [Err(JobEnd::RoughReplaced)]);
            assert!(model.get_mesh_busy(), "the second job goes on");
            deliver(&host, next, Ok(1), keep(&answers));
            assert_eq!(take(), [Ok(1)]);

            let late = start(&host, &answers);
            model.set_running(true);
            deliver(&host, late, Ok(1), keep(&answers));
            assert_eq!(take(), [Err(JobEnd::Failed(PLAN_STARTED_MESSAGE.to_owned()))]);
            assert!(!model.get_mesh_busy());
            assert_eq!(model.get_error_text(), "");
            close_planner_window();
        });
    }

    #[test]
    fn a_cancelled_job_is_dropped_and_the_window_is_not_busy() {
        let mut jobs = MeshJobs::default();
        assert!(!jobs.cancel(), "nothing to cancel");
        let ticket = jobs.begin().expect("free");
        assert!(jobs.cancel());
        assert!(!jobs.is_busy());
        assert!(!jobs.finish(ticket), "a reset or a load dropped the result");
    }

    #[test]
    fn a_ticket_from_another_window_never_matches() {
        // The planner window is created anew after it was closed; its tickets come from the
        // same counter, so a result of the old window cannot be taken for a new job.
        let mut old_window = MeshJobs::default();
        let old = old_window.begin().expect("free");
        let mut new_window = MeshJobs::default();
        let fresh = new_window.begin().expect("free");
        assert!(!new_window.finish(old));
        assert!(new_window.finish(fresh));
    }
}
