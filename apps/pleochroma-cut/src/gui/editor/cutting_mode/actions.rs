//! The marking actions of cutting mode: a done mark, an index tick, a reset.
//!
//! A press is bound to its step (and a tick to its index) when it is made, its write goes to the
//! library worker ([`super::io`]), and the page changes only when the library answers: what the
//! page shows is what is stored. Each action carries a revision token ([`super::io::Actions`]):
//! one write is in flight at a time, a press that comes meanwhile is kept with its step and runs
//! on that step, and an answer that arrives after the steps were rebuilt, the screen closed or
//! another design opened changes nothing on the page. A refused write shows its reason and puts
//! the stored marks back on the page. A write that never ran (a refused thread, a fault) says so
//! and keeps the marks. A write that takes long is shown on the done button.

use super::{
    Session, action_allowed,
    io::{Done, Intent, Job, Mark, Press, run},
    push, report_marked, show_current, store, with_session,
};
use crate::{
    CuttingModeModel, MainWindow,
    gui::{
        background::{Lost, OrderedWorker, Reply},
        messages::MessageKind,
        show_toast,
    },
};
use pleochroma_editor::cutting_mode::{
    CuttingPlan, CuttingStep,
    progress::{MarkChange, Progress, next_position},
};
use slint::{ComponentHandle, Timer};
use std::{sync::Arc, time::Duration};

/// How long a write may take before the done button says that it saves.
const SLOW_AFTER: Duration = Duration::from_millis(300);

/// Where the page goes once a mark is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Then {
    /// Stays on the step.
    Stay,
    /// Moves on to the next step ("Mark done and next").
    NextStep,
}

/// The step the page lands on once a mark is stored: the next one for [`Then::NextStep`], but only
/// when the page is still on the step the action started on (a step taken while the write was in
/// flight is not moved again); else the step showing now.
pub(super) const fn landing(
    then: Then,
    started_at: usize,
    now: usize,
    next: Option<usize>,
) -> usize {
    match (then, next) {
        (Then::NextStep, Some(next)) if started_at == now => next,
        _ => now,
    }
}

/// Binds `intent` to the step at `position` of `plan`, and a chip to its index: `None` for a
/// position or a chip that is not there. A reset binds always.
fn bind(intent: Intent, plan: &CuttingPlan, position: usize) -> Option<Press> {
    let step = plan.steps.get(position);
    let mark = match intent {
        Intent::Reset => return Some(Press::Reset),
        Intent::ToggleDone => Mark::ToggleDone,
        Intent::MarkDoneNext => Mark::DoneAndNext,
        Intent::Chip(chip) => Mark::Index(step?.indices.get(chip)?.key.clone()),
    };
    Some(Press::Mark {
        step: step?.key.clone(),
        mark,
    })
}

/// The mark changes `mark` asks for on `step`, and where the page goes afterwards. An index the
/// step does not have changes nothing. Pure: the step and the marks are given.
pub(super) fn decide(
    mark: &Mark,
    step: &CuttingStep,
    progress: &Progress,
) -> (Vec<MarkChange>, Then) {
    match mark {
        Mark::ToggleDone => (progress.toggle_done(step), Then::Stay),
        Mark::DoneAndNext => (progress.mark_done(step), Then::NextStep),
        Mark::Index(key) => {
            let chip = step.indices.iter().position(|index| index.key == *key);
            (
                chip.map_or_else(Vec::new, |chip| progress.toggle_chip(step, chip)),
                Then::Stay,
            )
        }
    }
}

/// One mark in flight.
struct Pending {
    token: u64,
    uuid: String,
    changes: Vec<MarkChange>,
    then: Then,
    /// The position of the step the press was made on.
    started_at: usize,
    /// How many steps were done then (the tutorial hears only of a rise).
    before: usize,
}

/// What the window does for a press.
enum Started {
    /// A write is in flight: the press waits.
    Kept,
    /// Store these changes.
    Store(Pending),
    /// Nothing to store (a finished step marked done again): the page only moves on.
    Move(Pending),
    /// Remove every mark of this design.
    Clear { token: u64, uuid: String },
    /// The steps or the step are gone.
    Nothing,
}

/// Queues `job` on the library worker, which starts on first use. `done` runs on the window
/// thread with the answer, or with why there is none; without the handles (the window is being
/// released) nothing is queued and `done` is not called.
pub(super) fn submit(
    ui: &MainWindow,
    job: Job,
    done: impl FnOnce(&MainWindow, Result<Done, Lost>) + 'static,
) {
    with_session(|session| {
        let Some(db) = session.handles.as_ref().map(|h| Arc::clone(&h.db)) else {
            return;
        };
        // `submit` never runs `done` itself, so the borrow of the session is safe here.
        session
            .worker
            .get_or_insert_with(|| OrderedWorker::new("cutting-mode-progress"))
            .submit(Reply::expect(ui, done), move || {
                #[cfg(feature = "ui-harness")]
                if matches!(job, Job::Load { .. }) {
                    crate::harness_support::wait_cutting_load_gate();
                }
                run(&db, &job, store::unix_now())
            });
    });
}

/// A press: binds it to the step showing, then runs it. Without steps it only says why.
pub(super) fn press(ui: &MainWindow, intent: Intent) {
    let bound = with_session(|session| {
        session
            .plan
            .as_ref()
            .map(|plan| bind(intent, plan, session.position))
    });
    match bound {
        Some(Some(press)) => run_press(ui, press),
        Some(None) => {}
        None => {
            action_allowed(ui);
        }
    }
}

/// Runs a bound press: now, or kept while a write is in flight. It runs only while the open design
/// is the one the steps were built from; the page follows once the library stored the marks.
fn run_press(ui: &MainWindow, press: Press) {
    if with_session(|session| session.actions.is_idle()) && !action_allowed(ui) {
        run_queued(ui);
        return;
    }
    match with_session(|session| start(session, press)) {
        Started::Kept => {}
        Started::Store(pending) => {
            let job = Job::Save {
                uuid: pending.uuid.clone(),
                changes: pending.changes.clone(),
            };
            let token = pending.token;
            submit(ui, job, move |ui, answer| marked(ui, &pending, answer));
            tell_when_slow(ui, token);
        }
        Started::Move(pending) => {
            land(ui, &pending);
            with_session(|session| session.actions.complete(pending.token));
            run_queued(ui);
        }
        Started::Clear { token, uuid } => {
            let named = uuid.clone();
            submit(ui, Job::Clear { uuid }, move |ui, answer| {
                cleared(ui, token, &named, answer);
            });
            tell_when_slow(ui, token);
        }
        Started::Nothing => run_queued(ui),
    }
}

/// Starts the action `press` asks for on its own step, wherever the page is by now.
fn start(session: &mut Session, press: Press) -> Started {
    let Some(token) = session.actions.begin() else {
        session.actions.queue(press);
        return Started::Kept;
    };
    let started = match press {
        Press::Reset => session.watch.as_ref().map(|watch| Started::Clear {
            token,
            uuid: watch.uuid.clone(),
        }),
        Press::Mark { step, mark } => pending_mark(session, token, &step, &mark).map(|pending| {
            if pending.changes.is_empty() {
                Started::Move(pending)
            } else {
                Started::Store(pending)
            }
        }),
    };
    started.unwrap_or_else(|| {
        session.actions.complete(token);
        Started::Nothing
    })
}

/// The action `token` for `mark` on the step with key `key`; `None` when the steps, the design or
/// that step are gone.
fn pending_mark(session: &Session, token: u64, key: &str, mark: &Mark) -> Option<Pending> {
    let plan = session.plan.as_ref()?;
    let uuid = session.watch.as_ref()?.uuid.clone();
    let (started_at, step) = plan
        .steps
        .iter()
        .enumerate()
        .find(|(_, step)| step.key == key)?;
    let (changes, then) = decide(mark, step, &session.progress);
    Some(Pending {
        token,
        uuid,
        changes,
        then,
        started_at,
        before: session.progress.done_count(&plan.steps),
    })
}

/// Says on the done button that it saves, when action `token` is still in flight after
/// [`SLOW_AFTER`].
fn tell_when_slow(ui: &MainWindow, token: u64) {
    let weak = ui.as_weak();
    Timer::single_shot(SLOW_AFTER, move || {
        if let Some(ui) = weak.upgrade()
            && with_session(|session| session.actions.in_flight(token))
        {
            ui.global::<CuttingModeModel>().set_saving(true);
        }
    });
}

/// Runs the oldest kept press, if any; once nothing is in flight or waiting, the done button no
/// longer says that it saves.
fn run_queued(ui: &MainWindow) {
    if let Some(press) = with_session(|session| session.actions.take_queued()) {
        run_press(ui, press);
    } else if with_session(|session| session.actions.is_idle()) {
        ui.global::<CuttingModeModel>().set_saving(false);
    }
}

/// The write of action `token` never ran: nothing is stored and nothing is known, so the page
/// keeps its marks. Says `what` failed and why; what waited behind the action in flight is
/// dropped.
fn lost_action(ui: &MainWindow, token: u64, what: &str, lost: &Lost) {
    with_session(|session| {
        if session.actions.complete(token) {
            session.actions.invalidate();
        }
    });
    if with_session(|session| session.actions.is_idle()) {
        ui.global::<CuttingModeModel>().set_saving(false);
    }
    show_toast(ui, &lost.sentence(what), MessageKind::Error);
}

/// The library's answer to a mark.
fn marked(ui: &MainWindow, pending: &Pending, answer: Result<Done, Lost>) {
    let done = match answer {
        Ok(done) => done,
        Err(lost) => {
            lost_action(ui, pending.token, "Your mark could not be saved", &lost);
            return;
        }
    };
    let current = answer_is_current(pending.token, &pending.uuid);
    match done {
        Done::Failed { error, stored } => {
            show_toast(
                ui,
                &format!("Could not save your cutting progress: {error}"),
                MessageKind::Error,
            );
            if current {
                restore(ui, stored);
            }
        }
        // A stale answer changes nothing: the rebuilt steps read the stored marks themselves.
        Done::Saved if current => land(ui, pending),
        _ => {}
    }
    run_queued(ui);
}

/// Whether the answer of action `token` for design `uuid` still describes the screen: the token
/// is the one in flight and the steps are still those of that design.
fn answer_is_current(token: u64, uuid: &str) -> bool {
    let in_flight = with_session(|session| session.actions.complete(token));
    in_flight
        && with_session(|session| {
            session
                .watch
                .as_ref()
                .is_some_and(|watch| watch.uuid == uuid)
        })
}

/// Takes the stored changes into the marks and moves the page on when it still shows the step.
fn apply(session: &mut Session, pending: &Pending) {
    session.progress.apply(&pending.changes);
    let next = session
        .plan
        .as_ref()
        .and_then(|plan| next_position(session.position, plan.steps.len()));
    session.position = landing(pending.then, pending.started_at, session.position, next);
}

/// Applies the stored changes and shows the page.
fn land(ui: &MainWindow, pending: &Pending) {
    with_session(|session| apply(session, pending));
    // Only the rows the marks moved, unless the page changed step or shape.
    let row_only = with_session(|session| {
        session
            .plan
            .as_ref()
            .is_some_and(|plan| push::push_marks(ui, plan, &session.progress, session.position))
    });
    if !row_only {
        show_current(ui);
    }
    report_marked(ui, pending.before);
}

/// After a refused write: the page shows what is stored (when it could be read), not the marks it
/// only assumed.
fn restore(ui: &MainWindow, stored: Result<Progress, String>) {
    if let Ok(progress) = stored {
        with_session(|session| session.progress = progress);
        show_current(ui);
    }
}

/// The library's answer to a reset.
fn cleared(ui: &MainWindow, token: u64, uuid: &str, answer: Result<Done, Lost>) {
    let done = match answer {
        Ok(done) => done,
        Err(lost) => {
            lost_action(ui, token, "Your cutting progress could not be reset", &lost);
            return;
        }
    };
    let current = answer_is_current(token, uuid);
    match done {
        Done::Failed { error, stored } => {
            show_toast(
                ui,
                &format!("Could not reset your cutting progress: {error}"),
                MessageKind::Error,
            );
            if current {
                restore(ui, stored);
            }
        }
        Done::Cleared if current => {
            with_session(|session| {
                session.progress.clear();
                session.position = 0;
            });
            show_current(ui);
            show_toast(ui, "Every mark for this design was removed.", MessageKind::Info);
        }
        _ => {}
    }
    run_queued(ui);
}

#[cfg(test)]
mod tests;
