//! New inputs and "Add": the update worker, its result back on the UI thread, and the commit as one
//! undo step.

use std::sync::{Arc, atomic::Ordering};

use pleochroma_editor::{
    HistoryDesignId,
    variants::{ReplacementRefusal, ReplacementSource, replacement_edit},
};
use slint::ComponentHandle;

use super::{
    open::{design_unchanged, install_verdict},
    types::{
        BUSY_TEXT, Command, Inputs, Ready, STALE_TEXT, STATUS_UPDATING, UpdateJob, Verdict,
    },
    window::{SERIAL, SESSION, Services, close_session, push_outcome, read_inputs, services},
    worker::UpdateWorker,
};
use crate::{
    MainWindow, PathBuilderModel,
    gui::{
        editor::callbacks::tier_actions::history::{HistoryMove, refresh_after_renumbering_move},
        messages::MessageKind,
        show_toast,
    },
};

/// Builds the inputs the window holds now, unless that was already done.
pub(super) fn start_update(ui: &MainWindow) {
    let Some(services) = services() else {
        return;
    };
    let model = ui.global::<PathBuilderModel>();
    let wanted = read_inputs(&model);
    let job = SESSION.with_mut(|slot| {
        let session = slot.as_mut()?;
        if session.shown == wanted {
            return None;
        }
        let previous = std::mem::replace(&mut session.shown, wanted.clone());
        Some((
            UpdateJob {
                base: Arc::clone(&session.base),
                choices: Arc::clone(&session.choices),
                command: session.command,
                tier: session.tier,
                wanted,
                previous,
            },
            session.design_id.clone(),
        ))
    });
    let Some((job, design_id)) = job else {
        return;
    };
    if !design_unchanged(ui, &services, &design_id) {
        return;
    }
    model.set_builder_status(STATUS_UPDATING);
    let serial = SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    // The window's one worker takes the newest request only.
    let posted = SESSION.with_mut(|slot| {
        let session = slot.as_mut()?;
        Some(
            session
                .worker
                .get_or_insert_with(|| UpdateWorker::new(ui.as_weak()))
                .post(serial, job),
        )
    });
    if posted != Some(true) {
        close_session(ui, true);
        show_toast(ui, "The command could not start. Try again.", MessageKind::Error);
    }
}

/// A worker's stone for new inputs, back on the UI thread.
pub(super) fn finish_update(ui: &MainWindow, serial: u64, outcome: super::types::Outcome) {
    if SERIAL.load(Ordering::SeqCst) != serial {
        return;
    }
    let Some(services) = services() else {
        return;
    };
    let design_id = SESSION.with(|cell| cell.as_ref().map(|held| held.design_id.clone()));
    let Some(design_id) = design_id else {
        return;
    };
    if !design_unchanged(ui, &services, &design_id) {
        return;
    }
    push_outcome(&ui.global::<PathBuilderModel>(), &outcome);
    // The session is taken out while the preview is asked for, so no borrow of it is held across a call
    // that can reach Slint.
    let Some(mut session) = SESSION.take() else {
        return;
    };
    if outcome.reset {
        session.shown = outcome.inputs.clone();
    }
    let ready = matches!(outcome.verdict, Verdict::Ready(_));
    let finished_inputs = outcome.inputs.clone();
    install_verdict(ui, &mut session, outcome);
    let held_now = read_inputs(&ui.global::<PathBuilderModel>());
    let command = session.command;
    let press = add_still_applies(&mut session.wants_apply, ready, &finished_inputs, &held_now);
    SESSION.set(Some(session));
    match press {
        PressOutcome::Commit => apply_now(ui),
        PressOutcome::Dropped => show_toast(ui, &dropped_text(command), MessageKind::Info),
        PressOutcome::None | PressOutcome::Refused => {}
    }
}

/// What became of a waiting press of "Add" when a build landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PressOutcome {
    /// No press was waiting.
    None,
    /// The stone is ready and was built for the very inputs the press was made on: cut it.
    Commit,
    /// A press was waiting and the finished stone cannot be cut, whatever inputs the press was
    /// made on; its reason stands in the window.
    Refused,
    /// The stone is ready, but the press was made on other inputs than the finished or the held
    /// ones, so nothing is cut.
    Dropped,
}

/// Judges the waiting press against a finished build and spends it in every case.
pub(super) fn add_still_applies(
    pressed_on: &mut Option<Inputs>,
    ready: bool,
    finished: &Inputs,
    held_now: &Inputs,
) -> PressOutcome {
    let Some(inputs) = pressed_on.take() else {
        return PressOutcome::None;
    };
    if !ready {
        return PressOutcome::Refused;
    }
    if inputs == *finished && inputs == *held_now {
        PressOutcome::Commit
    } else {
        PressOutcome::Dropped
    }
}

/// The message for a press that changed nothing because the inputs moved on.
pub(super) fn dropped_text(command: Command) -> String {
    let button = command.button();
    format!(
        "The numbers changed after you pressed {button}, so nothing was changed. Press {button} \
         again."
    )
}

/// The sentence for a command whose result the design cannot take.
pub(super) fn refusal_words(refusal: &ReplacementRefusal) -> String {
    refusal.sentence(ReplacementSource::TierCommand)
}

/// What pressing "Add" does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    /// The stone of exactly these inputs is built: cut it now.
    Commit,
    /// It is not built yet: the press is remembered for these inputs only.
    Wait,
}

/// The press of "Add" on the inputs `wanted`: `built` holds the inputs of
/// the stone that is ready. A press that has to wait is bound to `wanted`, replacing an older one.
pub(super) fn press_add(
    built: Option<&Inputs>,
    wanted: &Inputs,
    wants_apply: &mut Option<Inputs>,
) -> Press {
    if built == Some(wanted) {
        *wants_apply = None;
        Press::Commit
    } else {
        *wants_apply = Some(wanted.clone());
        Press::Wait
    }
}

/// "Add", "Split" or "Merge": cuts the stone of the inputs now, or as soon as it is built.
pub(super) fn apply_now(ui: &MainWindow) {
    // Settled before the window compares its inputs and its design: a waiting edit moves the
    // design, and `commit` then says that it changed.
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(services) = services() else {
        return;
    };
    let wanted = read_inputs(&ui.global::<PathBuilderModel>());
    let found = SESSION.with_mut(|slot| {
        let session = slot.as_mut()?;
        match press_add(
            session.ready.as_ref().map(|(held, _)| held),
            &wanted,
            &mut session.wants_apply,
        ) {
            Press::Commit => session
                .ready
                .as_ref()
                .map(|(_, ready)| (ready.clone(), session.design_id.clone())),
            Press::Wait => None,
        }
    });
    match found {
        Some((ready, design_id)) => commit(ui, &services, &ready, &design_id),
        None => start_update(ui),
    }
}

/// Puts `ready` in place as one undo step.
fn commit(ui: &MainWindow, services: &Services, ready: &Ready, design_id: &HistoryDesignId) {
    let Ok(mut state) = services.state.try_borrow_mut() else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return;
    };
    if state.current_design_id() != *design_id {
        drop(state);
        close_session(ui, true);
        show_toast(ui, STALE_TEXT, MessageKind::Info);
        return;
    }
    let edit = match replacement_edit(&state.design, &ready.design) {
        Ok(Some(edit)) => edit,
        Ok(None) => {
            drop(state);
            close_session(ui, true);
            show_toast(ui, "The design is already like this.", MessageKind::Info);
            return;
        }
        Err(refusal) => {
            drop(state);
            show_toast(ui, &refusal_words(&refusal), MessageKind::Error);
            return;
        }
    };
    match state
        .session
        .try_apply_mapped(edit, Some(&ready.history_label))
    {
        Ok((change, renumbering)) => {
            // The edit ends the preview, and the refresh draws the real design.
            close_session(ui, false);
            refresh_after_renumbering_move(
                ui,
                &services.render_ctx,
                &services.preview_state,
                &services.solid_last_solved,
                &state,
                &HistoryMove::new(change, renumbering),
            );
            drop(state);
            show_toast(ui, &ready.done_text, MessageKind::Success);
        }
        Err(error) => {
            drop(state);
            let refusal = ReplacementRefusal::Refused(error.to_string());
            show_toast(ui, &refusal_words(&refusal), MessageKind::Error);
        }
    }
}
