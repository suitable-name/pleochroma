//! The delivery of a preparation: the worker's steps, then the library's marks.
//!
//! Both answers land on the UI thread some time after the design was read. Each is installed
//! only while the open design is still exactly the one it was built for (identity, epoch and
//! revision), so nothing of an earlier design reaches the page, the camera or the resume key of
//! a later one. While the editor state is in use the answer waits and is delivered again.

use super::{
    Loading, Watch, actions, fail,
    gate::{Again, Observed, Verdict, judge, resume_key_for},
    handles, invalidate,
    io::{Done, Job},
    observe, picture,
    preparation::{PrepareFailure, Prepared},
    prepare_steps, push, show_current, try_again_soon, with_session,
};
use crate::{
    CuttingModeModel, MainWindow,
    gui::{background::Lost, messages::MessageKind, show_toast},
};
use slint::{ComponentHandle, Timer};
use std::{sync::Arc, time::Duration};

/// How long an answer waits before it is offered again while the editor state is in use.
const BUSY_RETRY: Duration = Duration::from_millis(20);

/// What an answer built for one design may do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Delivery {
    /// The design is still the one it was built for.
    Install,
    /// It is another one or gone: the answer was dropped and the new design is dealt with.
    Dropped,
    /// It cannot be told now: the answer is offered again.
    Later,
}

/// Judges an answer built for `watch`. A replaced or edited design starts its own preparation
/// here, and a design that went away empties the screen.
fn delivery(ui: &MainWindow, watch: &Watch) -> Delivery {
    let Some((state, _)) = handles() else {
        return Delivery::Dropped;
    };
    let seen = observe(&state);
    #[cfg(feature = "ui-harness")]
    let seen = if crate::harness_support::cutting_design_busy() {
        Observed::Busy
    } else {
        seen
    };
    match judge(Some(watch), &seen) {
        Verdict::Go => Delivery::Install,
        Verdict::Unknown => Delivery::Later,
        Verdict::Stale => {
            if let Observed::Now(now) = seen {
                with_session(|session| {
                    session.resume_key =
                        resume_key_for(Some(watch), &now, session.resume_key.take());
                });
                prepare_steps(ui);
            } else {
                invalidate(ui);
            }
            Delivery::Dropped
        }
    }
}

/// Runs `again` after [`BUSY_RETRY`]. The ticket check of `again` drops it when a newer request
/// came meanwhile, so only the newest one is ever delivered.
fn later(ui: &MainWindow, again: impl FnOnce(&MainWindow) + 'static) {
    let weak = ui.as_weak();
    Timer::single_shot(BUSY_RETRY, move || {
        if let Some(ui) = weak.upgrade() {
            again(&ui);
        }
    });
}

/// The worker's answer: queues the read of the marks, or says why there are no steps.
pub(super) fn prepared(
    ui: &MainWindow,
    ticket: u64,
    watch: Watch,
    answer: Result<Result<Prepared, PrepareFailure>, Lost>,
) {
    let current = with_session(|session| session.ticket == ticket);
    if !current || !ui.global::<CuttingModeModel>().get_open() {
        return;
    }
    // The solve has ended. Before `delivery`, which may start a newer preparation.
    with_session(|session| session.solving = None);
    match delivery(ui, &watch) {
        Delivery::Install => {}
        Delivery::Dropped => return,
        Delivery::Later => {
            later(ui, move |ui| prepared(ui, ticket, watch, answer));
            return;
        }
    }
    let outcome = answer.unwrap_or_else(|lost| {
        Err(PrepareFailure {
            sentence: lost.sentence("The cutting steps could not be prepared"),
            again: Again::Later,
        })
    });
    let prepared = match outcome {
        Ok(prepared) => prepared,
        Err(failure) => {
            end_without_steps(ui, &watch, &failure.sentence, failure.again);
            return;
        }
    };
    // Read and upgrade after any write still queued, before choosing a resume position.
    let plan = Arc::new(prepared.plan);
    let stone = Arc::new(prepared.stone);
    let job = Job::Load {
        uuid: watch.uuid.clone(),
        plan: Arc::downgrade(&plan),
    };
    with_session(|session| session.loading = Some(Loading { watch, plan, stone }));
    actions::submit(ui, job, move |ui, answer| loaded(ui, ticket, answer));
}

/// Ends a preparation that has no steps: says why, notes it, and tries once more where that can
/// help.
fn end_without_steps(ui: &MainWindow, watch: &Watch, sentence: &str, again: Again) {
    let retry = with_session(|session| {
        session.preparing = false;
        session.loading = None;
        session.gate.note_failure(watch, again);
        again == Again::Later && session.gate.allows(watch)
    });
    fail(ui, sentence);
    if retry {
        try_again_soon(ui);
    }
}

/// The marks of the steps of preparation `ticket` were never read.
fn marks_unread(ui: &MainWindow, ticket: u64, watch: &Watch, lost: &Lost) {
    if !with_session(|session| session.ticket == ticket) {
        return;
    }
    end_without_steps(
        ui,
        watch,
        &lost.sentence("Your cutting progress could not be read"),
        Again::Later,
    );
}

/// The library's answer with the marks of the design the steps were built for: shows the page.
/// An answer that a newer request or the closing screen has overtaken is dropped.
fn loaded(ui: &MainWindow, ticket: u64, answer: Result<Done, Lost>) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_cutting_load_delivered();
    let Some(watch) = with_session(|session| {
        if session.ticket != ticket {
            return None;
        }
        // A write in flight belonged to the steps that were replaced.
        session.actions.invalidate();
        session.loading.as_ref().map(|loading| loading.watch.clone())
    }) else {
        return;
    };
    if !ui.global::<CuttingModeModel>().get_open() {
        return;
    }
    let done = match answer {
        Ok(done) => done,
        Err(lost) => {
            marks_unread(ui, ticket, &watch, &lost);
            return;
        }
    };
    match delivery(ui, &watch) {
        Delivery::Install => {}
        Delivery::Dropped => return,
        Delivery::Later => {
            later(ui, move |ui| loaded(ui, ticket, Ok(done)));
            return;
        }
    }
    let Some(loading) = with_session(|session| {
        session.preparing = false;
        session.loading.take()
    }) else {
        return;
    };
    install(ui, loading, done);
}

/// Puts the steps of `loading` and the marks of `done` on the screen. The caller has judged its
/// watch current.
pub(super) fn install(ui: &MainWindow, loading: Loading, done: Done) {
    let Loading { watch, plan, stone } = loading;
    let plan = Arc::unwrap_or_clone(plan);
    let progress = match done {
        Done::Loaded(Ok(progress)) => progress,
        Done::Failed {
            error,
            stored: Ok(original),
        } => {
            show_toast(
                ui,
                &format!(
                    "Could not update your cutting progress. Your original marks were kept. {error}"
                ),
                MessageKind::Warning,
            );
            original
        }
        Done::Loaded(Err(error)) | Done::Failed { error, .. } => {
            let sentence = format!("Could not load your cutting progress. {error}");
            end_without_steps(ui, &watch, &sentence, Again::Later);
            return;
        }
        Done::Saved | Done::Cleared => return,
    };
    push::push_steps(ui, &plan, &progress);
    with_session(|session| {
        session.gate.reset();
        let kept = session
            .resume_key
            .take()
            .and_then(|key| plan.steps.iter().position(|step| step.key == key));
        session.position = kept.unwrap_or_else(|| progress.resume_position(&plan.steps));
        session.plan = Some(plan);
        session.stone = Some(stone);
        session.drawn_for = None;
        session.progress = progress;
        session.watch = Some(watch);
    });
    let model = ui.global::<CuttingModeModel>();
    model.set_error("".into());
    model.set_busy(false);
    // The stone of an earlier design never stands on a new page.
    picture::blank(ui);
    show_current(ui);
}

#[cfg(test)]
mod tests;
