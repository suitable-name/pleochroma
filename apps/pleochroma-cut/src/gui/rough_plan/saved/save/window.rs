//! The window's side of a save: the name row, the replace question, the write and its end.
//!
//! One save runs at a time; `RoughPlanModel.saving` says so from the moment it is prepared until
//! its end, and every end is told.

use super::{
    super::{
        RESULTS_TAB_LAYOUTS, announce,
        list::{refresh_list, source_lost},
        naming::{clean_plan_name, default_plan_name},
        show_error, spawn_task,
        source::{Landed, SaveLanding},
        stone_choices::StoneChoices,
    },
    CommittedSave, PreparedSave, prepare_save, saved_text, snapshot,
};
use crate::{
    RoughPlanModel,
    gui::{
        messages::MessageKind,
        rough_plan::{
            editing,
            host::{Host, answer},
            run::ResultsRevision,
            settle,
        },
    },
    local_time::WallClock,
};
use slint::ComponentHandle;
use std::rc::Rc;

/// What a second press on Save is told.
const SAVE_RUNNING: &str = "A plan is being saved. Wait for it to finish.";

/// What one save is about, from the press on Save to its end.
pub(in super::super) struct SaveAsk {
    /// The cleaned name the plan is saved under.
    pub(in super::super) name: String,
    /// How many results are saved.
    pub(in super::super) count: usize,
    /// How many results were on screen when Save was pressed.
    pub(in super::super) all_rows: usize,
    /// Which results this save is of (see [`confirm_save`]).
    pub(in super::super) revision: ResultsRevision,
    /// The window's stone choices when Save was pressed.
    pub(in super::super) asked: StoneChoices,
    /// The id of this press, which the harness matches the write with.
    #[cfg(feature = "ui-harness")]
    pub(in super::super) action: u64,
}

/// A save that is waiting for the answer to "Replace Saved Plan?": everything it needs,
/// copied when Save was pressed, so the answer saves exactly what was asked for.
pub(in super::super) struct PendingSave {
    ask: SaveAsk,
    /// What the save writes.
    prepared: PreparedSave,
    /// The results on screen when the question appeared.
    shown: ResultsRevision,
}

/// `RoughPlanModel.begin_save`: opens the name row with the default name, and closes the
/// saved list that would cover it.
pub(in super::super) fn begin_save(host: &Rc<Host>, selected_only: bool) {
    let model = host.window.global::<RoughPlanModel>();
    if model.get_running() {
        show_error(host, "Wait for the plan to finish before saving.");
        return;
    }
    if model.get_saving() {
        show_error(host, SAVE_RUNNING);
        return;
    }
    // A field still being typed is applied first; an invalid one says why.
    if let Err(message) = settle::settle_inputs(host) {
        show_error(host, &message);
        return;
    }
    let name = {
        let mut session = host.session.borrow_mut();
        if let Err(message) = snapshot(&session, selected_only) {
            drop(session);
            show_error(host, &message);
            return;
        }
        session.saved.pending_save = None;
        let planned = session
            .run
            .shown
            .plan_model
            .as_ref()
            .unwrap_or(&session.history.model);
        default_plan_name(planned, &session.run.shown.material_name, WallClock::now().seconds())
    };
    model.set_save_selected_only(selected_only);
    show_error(host, "");
    model.set_save_name(name.into());
    model.set_confirm_overwrite_open(false);
    model.set_results_tab(RESULTS_TAB_LAYOUTS);
    model.set_save_name_open(true);
}

/// `RoughPlanModel.confirm_save`: stores the plan under the name in the name row, after
/// asking whether to replace a saved plan that already has that name.
pub(in super::super) fn confirm_save(host: &Rc<Host>) {
    if let Err(message) = settle::settle_inputs(host) {
        show_error(host, &message);
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    if model.get_confirm_overwrite_open() {
        // The question covers the name row; it is answered first.
        return;
    }
    if model.get_saving() {
        show_error(host, SAVE_RUNNING);
        return;
    }
    let name = clean_plan_name(&model.get_save_name());
    if name.is_empty() {
        show_error(host, "Enter a name for the saved plan.");
        return;
    }
    let selected_only = model.get_save_selected_only();
    let taken = {
        let session = host.session.borrow();
        snapshot(&session, selected_only).map(|taken| {
            (
                taken,
                session.run.shown.layouts.len(),
                session.run.revision,
                session.history.overrides.stones.clone(),
            )
        })
    };
    let (taken, all_rows, revision, asked) = match taken {
        Ok(taken) => taken,
        Err(message) => {
            show_error(host, &message);
            return;
        }
    };
    show_error(host, "");
    model.set_save_name_open(false);
    let count = taken.layouts.len();
    let task_name = name.clone();
    let ask = SaveAsk {
        name,
        count,
        all_rows,
        revision,
        asked,
        #[cfg(feature = "ui-harness")]
        action: crate::harness_support::note_save_dispatched(),
    };
    model.set_saving(true);
    spawn_task(
        host,
        "The plan could not be saved",
        move |db| prepare_save(db, &task_name, &taken),
        move |host, result| land_prepared(host, ask, result),
    );
}

/// The staged save is ready, or could not be: asks about the plans it would replace or
/// writes it. An edit made during the preparation stops neither; it stays unsaved.
pub(in super::super) fn land_prepared(
    host: &Rc<Host>,
    ask: SaveAsk,
    result: Result<PreparedSave, String>,
) {
    host.window.global::<RoughPlanModel>().set_saving(false);
    match result {
        Ok(prepared) => {
            let shown = host.session.borrow().run.revision;
            let replacement = prepared.replacement_message();
            let pending = PendingSave {
                ask,
                prepared,
                shown,
            };
            if let Some(message) = replacement {
                ask_to_replace(host, pending, &message);
            } else {
                start_save(host, pending);
            }
        }
        Err(message) => save_failed(host, &ask, &message),
    }
}

/// Puts the name row back with `name` in it (a save that did not happen).
fn reopen_name_row(host: &Host, name: &str) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_save_name(name.into());
    model.set_save_name_open(true);
}

/// Shows "Replace Saved Plan?" above the name row, which stays open under it.
fn ask_to_replace(host: &Host, pending: PendingSave, message: &str) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_confirm_overwrite_name(pending.ask.name.as_str().into());
    model.set_confirm_overwrite_detail(message.into());
    model.set_save_name(pending.ask.name.as_str().into());
    host.session.borrow_mut().saved.pending_save = Some(pending);
    model.set_save_name_open(true);
    model.set_confirm_overwrite_open(true);
}

/// `RoughPlanModel.confirm_overwrite`: `true` saves over the plan with that name, `false`
/// keeps the name row open (the window selects the name) and saves nothing.
pub(in super::super) fn confirm_overwrite(host: &Rc<Host>, replace: bool) {
    let pending = host.session.borrow_mut().saved.pending_save.take();
    host.window
        .global::<RoughPlanModel>()
        .set_confirm_overwrite_open(false);
    let Some(pending) = pending else {
        return;
    };
    if !replace {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_save_ended(
            pending.ask.action,
            crate::harness_effects::receipts::SaveEnd::Cancelled,
        );
        return;
    }
    // The question was about the content on screen when it appeared.
    let unchanged = host.session.borrow().run.revision == pending.shown;
    if unchanged {
        start_save(host, pending);
    } else {
        let message = "The layouts changed. Press Save again.";
        show_error(host, message);
        #[cfg(feature = "ui-harness")]
        record_save_failure(&pending.ask, message);
    }
}

/// Publishes the staged save after its exact overwrites, if any, were approved.
fn start_save(host: &Rc<Host>, pending: PendingSave) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_save_name_open(false);
    model.set_saving(true);
    let PendingSave { ask, prepared, .. } = pending;
    spawn_task(
        host,
        "The plan could not be saved",
        move |db| prepared.commit(db),
        move |host, result| land_written(host, ask, result),
    );
}

/// The write ended. What was written always reaches the binding of the list it was taken from,
/// and a stored plan that another window deleted leaves the session.
pub(in super::super) fn land_written(
    host: &Rc<Host>,
    ask: SaveAsk,
    result: Result<CommittedSave, String>,
) {
    host.window.global::<RoughPlanModel>().set_saving(false);
    let mut committed = match result {
        Ok(committed) => committed,
        Err(message) => {
            save_failed(host, &ask, &message);
            return;
        }
    };
    #[cfg(feature = "ui-harness")]
    let receipt = crate::harness_support::SavedPlanReceipt {
        action: ask.action,
        plan_id: committed.revision.plan.id,
        name: committed.revision.plan.name.clone(),
        revision: committed.revision.plan.created,
        result_revision: ask.revision.snapshot(),
        payload: committed.revision.plan.payload.clone(),
    };
    refresh_list(host);
    if let Some(id) = committed.lost_source {
        let lost = host.session.borrow_mut().plan_deleted(id);
        if lost {
            source_lost(host);
        }
    }
    let note = committed.note.take();
    let SaveAsk {
        name,
        count,
        all_rows,
        revision,
        asked,
        #[cfg(feature = "ui-harness")]
            action: _,
    } = ask;
    let landed = host.session.borrow_mut().save_landed(SaveLanding {
        revision,
        complete: count == all_rows,
        asked,
        committed,
    });
    match landed {
        Landed::Bound => show_bound(host),
        Landed::SourceLost => source_lost(host),
        Landed::Unchanged => {}
    }
    let (message, kind) = saved_text(count, &name, note.as_deref());
    announce(host, &message, kind);
    crate::gui::tutorial_events::raise_weak(
        &host.main,
        pleochroma_editor::guide::viewing_events::ROUGH_PLAN_SAVED,
    );
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_plan_saved(receipt);
}

/// Pushes what a complete save changed about the layouts to the window.
fn show_bound(host: &Rc<Host>) {
    let banner = host.session.borrow().run.banner();
    host.window
        .global::<RoughPlanModel>()
        .set_loaded_banner(banner.into());
    editing::push_history_flags(host);
    crate::gui::rough_plan::axis::sync(host);
    crate::gui::rough_plan::view::redraw_changed(host);
    crate::gui::rough_plan::colour_link::source_changed(host);
}

/// The save did not happen. While its list is still there and no plan runs, the name row opens
/// again with the reason in the window's error line; else a message card says so.
fn save_failed(host: &Host, ask: &SaveAsk, message: &str) {
    let planning = host.window.global::<RoughPlanModel>().get_running();
    let listed = !planning && host.session.borrow_mut().run.list_of(ask.revision).is_some();
    if listed {
        show_error(host, message);
        reopen_name_row(host, &ask.name);
    } else {
        answer(
            host,
            &format!("\"{}\" was not saved: {message}", ask.name),
            MessageKind::Error,
        );
    }
    #[cfg(feature = "ui-harness")]
    record_save_failure(ask, message);
}

#[cfg(feature = "ui-harness")]
fn record_save_failure(ask: &SaveAsk, message: &str) {
    crate::harness_support::note_save_ended(
        ask.action,
        crate::harness_effects::receipts::SaveEnd::Failed(message.to_owned()),
    );
}
