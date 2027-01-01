//! The wizard window: created on the first open and hidden, never destroyed, when closed, so its
//! photos and results survive.
//!
//! One thread-local holds it; callbacks reach it through [`on_host`]. No `RefCell` borrow is held
//! across a file dialog or a job: handlers read what they need, drop the borrow, then act.

use super::{actions, context::PlannerLink, picture_jobs::PictureJobs, state::State, view_model};
use crate::{
    RoughColourWindow,
    gui::{
        background,
        messages::{self, MessageKind},
        window_close::Risk,
    },
};
use slint::{CloseRequestResponse, ComponentHandle};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tracing::warn;

/// The next job ticket, process wide.
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

/// The window and its state.
pub struct Host {
    /// The window.
    pub window: RoughColourWindow,
    /// The planner and the locate window, as closures.
    pub link: PlannerLink,
    /// What the wizard remembers.
    pub state: RefCell<State>,
    /// The workers that draw the costly pictures.
    pub pictures: RefCell<PictureJobs>,
}

crate::gui::window_local::window_local! {
    /// The one wizard window of the app session, once it was opened.
    static WIZARD: Option<Rc<Host>>, holds: Option::is_some;
}

/// Runs `f` with the host, or returns `None` when the window does not exist.
pub fn with_host<R>(f: impl FnOnce(&Rc<Host>) -> R) -> Option<R> {
    let host = WIZARD.with(Clone::clone)?;
    Some(f(&host))
}

/// The wizard window when it exists. UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_window() -> Option<RoughColourWindow> {
    with_host(|host| host.window.clone_strong())
}

/// [`with_host`] for callbacks that return nothing.
pub fn on_host(f: impl FnOnce(&Rc<Host>)) {
    let _ = with_host(f);
}

/// Hides the window for good (the planner is closing). A running job is asked to stop first, so
/// a fit does not keep every core busy for a window nobody can see.
pub fn close() {
    if let Some(host) = WIZARD.take() {
        cancel_job(&host);
        let _ = host.window.hide();
    }
}

/// The Rough Planner's plan was saved, renamed or detached: an open wizard takes the plan id
/// and redraws (Accept becomes available for a saved plan). Does nothing when the wizard was never opened.
pub fn plan_saved() {
    on_host(actions::plan_saved);
}

/// The Locate window or the rig editor changed a rig or the alignment: an open wizard takes it
/// or asks.
pub fn locate_changed() {
    on_host(actions::locate_changed);
}

/// What closing the Rough Planner would lose in the wizard.
///
/// An entry when a job is running or a fit has not been accepted (stored with the saved plan),
/// `None` otherwise or when the wizard was never opened.
#[must_use]
pub(in crate::gui) fn work_at_risk() -> Option<Risk> {
    let host = WIZARD.with(Clone::clone)?;
    // A handler that is writing the state right now cannot be read; it counts as holding nothing
    // (the same rule as the planner's own `planner_work_at_risk`).
    let state = host.state.try_borrow().ok()?;
    wizard_risk(
        state.job.is_some(),
        state.fit.as_ref().is_some_and(|fit| !fit.accepted),
        state.unaccepted_edits(),
    )
}

/// What the wizard holds: a running step first, then an open fit, then open edits.
fn wizard_risk(working: bool, fit_waits: bool, edits: bool) -> Option<Risk> {
    if working {
        Some(Risk::Running(
            "The rough color wizard is still working on a step.".to_owned(),
        ))
    } else if fit_waits {
        Some(Risk::Unsaved(
            "The rough color wizard has a fit that was not accepted.".to_owned(),
        ))
    } else if edits {
        // Brush marks and zones live only in the window until a fit is accepted.
        Some(Risk::Unsaved(
            "The rough color wizard has mask or zone edits that were not accepted.".to_owned(),
        ))
    } else {
        None
    }
}

/// Opens the wizard: creates it on the first call, otherwise shows the existing one.
pub fn open(link: &PlannerLink) {
    let Some(host) = with_host(Rc::clone).or_else(|| create(link)) else {
        return;
    };
    actions::refresh_from_planner(&host, None);
    if let Err(error) = crate::gui::window_front::show_in_front(&host.window) {
        warn!("Could not show the rough color window: {error}");
    }
}

pub(super) fn create(link: &PlannerLink) -> Option<Rc<Host>> {
    let window = match RoughColourWindow::new() {
        Ok(window) => window,
        Err(error) => {
            warn!("Could not create the rough color window: {error}");
            return None;
        }
    };
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    crate::gui::help::wire_help_buttons(&window, &link.main);
    crate::gui::preferences::bind_window_theme(&window);
    wire_close(&window);
    window.set_show_host_picker(crate::gui::zoning_ui::host_picker_visible());
    let pictures = RefCell::new(PictureJobs::new(&window));
    let host = Rc::new(Host {
        window,
        link: link.clone(),
        state: RefCell::new(State::new()),
        pictures,
    });
    actions::wire(&host);
    view_model::push_constants(&host);
    view_model::push_typed(&host);
    let window = &host.window;
    window.set_brush_radius_text(format!("{}", actions::FALLBACK_BRUSH_RADIUS_PX).into());
    WIZARD.set(Some(Rc::clone(&host)));
    Some(host)
}

/// Escape and the title bar hide the window; its photos, marks and texts stay.
fn wire_close(window: &RoughColourWindow) {
    let weak = window.as_weak();
    window.on_close_window(move || {
        if let Some(window) = weak.upgrade() {
            crate::gui::window_front::hide_kept(&window);
        }
    });
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            crate::gui::keyboard_home::hidden(&window);
        }
        CloseRequestResponse::HideWindow
    });
}

// --- Messages and jobs -----------------------------------------------------------------------

/// Shows a status line (clears the error).
pub fn set_status(host: &Host, text: &str) {
    host.window.set_error_text("".into());
    host.window.set_status_text(text.into());
}

/// Shows an error line.
pub fn set_error(host: &Host, text: &str) {
    host.window.set_error_text(text.into());
}

/// Called by a running job to show its progress.
pub fn set_progress(host: &Host, text: &str, fraction: f32) {
    host.window.set_busy_text(text.into());
    host.window.set_progress(fraction);
}

/// What a job's work closure gets to report progress with: a line and a fraction.
pub type ProgressSink = Arc<dyn Fn(String, f32) + Send + Sync>;

/// Runs `work` on a thread of its own and `done` with its result on the UI thread, one step at
/// a time: while one runs, a second one is refused with a message.
///
/// A panic in `work` and a refused thread start reach `done` as an error, and so does a Cancel
/// pressed before the result arrived.
pub fn spawn_job<T: Send + 'static, E: From<String> + Send + 'static>(
    host: &Rc<Host>,
    busy_text: &str,
    work: impl FnOnce(Arc<AtomicBool>, ProgressSink) -> Result<T, E> + Send + 'static,
    done: impl FnOnce(&Rc<Host>, Result<T, E>) + 'static,
) {
    start_job(host, busy_text, false, work, |_, _| {}, done);
}

/// [`spawn_job`] for work that writes something durable (the vault, a folder): `work` checks
/// the cancel flag before it writes, and what it wrote is reported even after a late Cancel.
///
/// `wrote` runs once the write is done, also when the result can no longer be applied.
pub fn spawn_commit_job<T: Send + 'static, E: From<String> + Send + 'static>(
    host: &Rc<Host>,
    busy_text: &str,
    work: impl FnOnce(Arc<AtomicBool>, ProgressSink) -> Result<T, E> + Send + 'static,
    wrote: impl FnOnce(&Rc<Host>, &T) + 'static,
    done: impl FnOnce(&Rc<Host>, Result<T, E>) + 'static,
) {
    start_job(host, busy_text, true, work, wrote, done);
}

/// Starts a job, one step at a time: a second one is refused with a message.
fn start_job<T: Send + 'static, E: From<String> + Send + 'static>(
    host: &Rc<Host>,
    busy_text: &str,
    durable: bool,
    work: impl FnOnce(Arc<AtomicBool>, ProgressSink) -> Result<T, E> + Send + 'static,
    wrote: impl FnOnce(&Rc<Host>, &T) + 'static,
    done: impl FnOnce(&Rc<Host>, Result<T, E>) + 'static,
) {
    let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    // A statement of its own: the borrow ends before the refusal reads the state. A handle drag
    // under way ends here: the job reads the zones as they are now.
    let started = host
        .state
        .borrow_mut()
        .begin_job(ticket, Arc::clone(&cancel));
    if !started {
        refuse_while_busy(host);
        return;
    }
    host.window.set_busy(true);
    host.window.set_busy_text(busy_text.into());
    host.window.set_progress(0.0);
    view_model::push_steps(host);
    // The planner's view offers no handles while the step runs.
    crate::gui::rough_plan::redraw_rough_view();
    let sink_weak = host.window.as_weak();
    let sink: ProgressSink = Arc::new(move |text, fraction| {
        let _ = sink_weak.upgrade_in_event_loop(move |_| {
            on_host(|host| {
                if progress_allowed(&host.state.borrow(), ticket) {
                    set_progress(host, &text, fraction);
                }
            });
        });
    });
    background::run_in_background(
        "rough-color-job",
        &host.window,
        move || work(cancel, sink),
        move |_, answer| {
            let value = answer
                .unwrap_or_else(|lost| Err(E::from(lost.sentence("The step did not finish"))));
            on_host(|host| deliver(host, ticket, durable, value, wrote, done));
        },
    );
}

fn end_job(host: &Rc<Host>) {
    host.state.borrow_mut().job = None;
    host.window.set_busy(false);
    host.window.set_busy_text("".into());
    host.window.set_progress(0.0);
    // The step pills drop the sentence of the step that has ended.
    view_model::push_steps(host);
    crate::gui::rough_plan::redraw_rough_view();
}

pub(super) fn deliver<T, E: From<String>>(
    host: &Rc<Host>,
    ticket: u64,
    durable: bool,
    value: Result<T, E>,
    wrote: impl FnOnce(&Rc<Host>, &T),
    done: impl FnOnce(&Rc<Host>, Result<T, E>),
) {
    let delivery = delivery(&host.state.borrow(), ticket, durable);
    match delivery {
        Delivery::Superseded => {}
        // A job whose inputs changed meanwhile is retired here: its result is dropped and the
        // window says so, instead of writing it over the new rig, plan or views.
        Delivery::Retired => {
            end_job(host);
            if durable && let Ok(value) = &value {
                wrote(host, value);
            }
            if durable && value.is_ok() {
                set_error(
                    host,
                    "The rig, plan or photos changed after this step had already written its result.",
                );
            } else {
                set_error(
                    host,
                    "The rig, plan or photos changed while this step was running, so its result was dropped. Run the step again.",
                );
            }
            view_model::push_steps(host);
            actions::window_free(host);
        }
        Delivery::Cancelled => {
            end_job(host);
            done(host, Err(E::from("Cancelled.".to_owned())));
            view_model::push_steps(host);
            actions::window_free(host);
        }
        Delivery::Apply => {
            end_job(host);
            if durable && let Ok(value) = &value {
                wrote(host, value);
            }
            done(host, value);
            view_model::push_steps(host);
            actions::window_free(host);
        }
    }
}

/// What happens to the result of a finished job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// The result is applied.
    Apply,
    /// The job was cancelled: its result is not applied.
    Cancelled,
    /// The job's inputs changed: its result is dropped with a message.
    Retired,
    /// The state does not know the job of this result (no job, or another one): the result is
    /// dropped silently.
    Superseded,
}

/// What becomes of the result of job `ticket`.
///
/// `durable` marks work that already wrote: a Cancel after the write does not hide it.
#[must_use]
pub fn delivery(state: &State, ticket: u64, durable: bool) -> Delivery {
    match &state.job {
        Some(job) if job.ticket == ticket => {
            if job.epoch != state.input_epoch {
                Delivery::Retired
            } else if !durable && job.cancel.load(Ordering::Relaxed) {
                Delivery::Cancelled
            } else {
                Delivery::Apply
            }
        }
        _ => Delivery::Superseded,
    }
}

/// Whether job `ticket` may still report progress.
///
/// It is the running job, not cancelled, and the inputs are the ones it started against, so a
/// superseded or retired job cannot overwrite the busy text and progress of the current one.
#[must_use]
pub fn progress_allowed(state: &State, ticket: u64) -> bool {
    delivery(state, ticket, false) == Delivery::Apply
}

/// What the window says to an edit while a step runs.
pub const STEP_RUNNING: &str =
    "A step is still running. Wait for it or press Cancel, then change this.";

/// Why an edit of the marks, zones, brush or windows must not be applied now, or `None`: a
/// step is running on them, so its result would be paired with different inputs.
#[must_use]
pub fn edit_refusal(state: &State) -> Option<&'static str> {
    state.job.as_ref().map(|_| STEP_RUNNING)
}

/// Says in the wizard's window that a step is running. Returns whether one is.
pub fn refuse_while_busy(host: &Host) -> bool {
    let refusal = edit_refusal(&host.state.borrow());
    let Some(message) = refusal else {
        return false;
    };
    messages::tell_in(&host.window, message, MessageKind::Warning);
    true
}

/// Raises the cancel flag of the running job.
pub fn cancel_job(host: &Rc<Host>) {
    if let Some(job) = &host.state.borrow().job {
        job.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests;
