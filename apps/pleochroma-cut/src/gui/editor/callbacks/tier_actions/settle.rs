//! The settle step: what an action applies before it reads or changes the open design.
//!
//! The app holds edits back in three places: wheel nudges for a frame, Stone tab effects for a
//! short pause, and text typed into a field until Enter or until the field loses the keyboard.
//!
//! | Function | What it applies | Who calls it |
//! |---|---|---|
//! | [`drain_pending_edits`] | nudges, effects, typed text | every action the cutter starts; `false` means stop, the reason is on screen |
//! | [`settle_edits`] | the same, without the "busy" message | a caller with words of its own |
//! | [`drain_queued_edits`] | nudges and effects only, without a message | work nobody asked for at this moment, and the commit callback of a typed field |
//! | [`settle_in_place`] | the same as `drain_pending_edits` | a press that means the design on screen; `false` also when the step changed it |
//! | [`discard_typed_edits`], [`discard_then_drain`] | nothing typed: it drops the typed text | the cutter answered "Discard" |
//! | [`unapplied_form`], [`unsaved_question`] | nothing: they read the forms | whoever may lose what is on screen |
//! | [`ask_unsaved`] | nothing: it opens the question | the only opener of the Save/Discard/Cancel question |
//!
//! The order is nudges, effects, the Tier form, the typed drafts. The first that does not
//! settle ends the step.
//!
//! A form with its own Apply or Add button (the Preform sizes, a new tier) is a proposal: it is
//! never settled, only named in the question.

use std::cell::RefCell;

use pleochroma_editor::unapplied;
use slint::ComponentHandle;

use super::{nudge, viewport_material};
use crate::{
    EditorModel, MainWindow, TierCommit, TypedDrafts,
    gui::{editor::state::EditorState, messages::MessageKind, show_toast},
};

/// Shown when an edit is still running and an action cannot start.
pub(in crate::gui) const BUSY_EDIT_TEXT: &str =
    "Finish the active design edit, then try again.";

/// How a settle step ended.
#[derive(PartialEq, Eq, Debug)]
pub(in crate::gui) enum Settled {
    /// Nothing is waiting any more.
    Done,
    /// An edit is running: nothing was applied that could not be, try again.
    Busy,
    /// An edit or a typed text was refused; the reason is on screen.
    Refused,
}

impl Settled {
    /// The answer of the Slint callbacks: `0` done, `1` busy, `2` refused.
    #[must_use]
    pub(in crate::gui::editor) const fn code(&self) -> i32 {
        match self {
            Self::Done => 0,
            Self::Busy => 1,
            Self::Refused => 2,
        }
    }

    /// The inverse of [`Self::code`]; an unknown code reads as busy, so nothing proceeds on a
    /// state this module did not report.
    #[must_use]
    pub(in crate::gui::editor) const fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Done,
            2 => Self::Refused,
            _ => Self::Busy,
        }
    }
}

/// Applies the queued nudges, then the waiting effects.
fn queued_status(ui: &MainWindow) -> Settled {
    if nudge::flush_pending_nudges(ui) {
        viewport_material::flush_pending_effects_commit(ui)
    } else {
        Settled::Busy
    }
}

/// Applies everything that waits, typed text included, and says how it ended.
#[must_use]
pub(in crate::gui) fn settle_edits(ui: &MainWindow) -> Settled {
    match queued_status(ui) {
        Settled::Done => Settled::from_code(ui.global::<TypedDrafts>().invoke_settle()),
        waiting => waiting,
    }
}

/// [`settle_edits`] for an action: says that an edit is still running, and `false` when the
/// action has to stop.
#[must_use]
pub(in crate::gui) fn drain_pending_edits(ui: &MainWindow) -> bool {
    match settle_edits(ui) {
        Settled::Done => true,
        Settled::Refused => false,
        Settled::Busy => {
            show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
            false
        }
    }
}

/// Applies the queued nudges and effects only: never typed text, never a message.
#[must_use]
pub(in crate::gui) fn drain_queued_edits(ui: &MainWindow) -> bool {
    queued_status(ui) == Settled::Done
}

/// Drops what was typed and not applied: the drafts and a saved tier's pending change.
pub(in crate::gui) fn discard_typed_edits(ui: &MainWindow) {
    ui.global::<TypedDrafts>().invoke_discard_all();
}

/// The "Discard" answer: drops the typed text, then applies what was queued. `false` while that
/// cannot be applied; the message is shown.
#[must_use]
pub(in crate::gui) fn discard_then_drain(ui: &MainWindow) -> bool {
    discard_typed_edits(ui);
    if drain_queued_edits(ui) {
        return true;
    }
    show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
    false
}

/// [`drain_pending_edits`] for a press on the stone: `true` only when the step was done and the
/// design is still the one the cutter pressed on.
#[must_use]
pub(in crate::gui::editor) fn settle_in_place(
    ui: &MainWindow,
    state: &RefCell<EditorState>,
) -> bool {
    let generation = || state.try_borrow().ok().map(|st| st.current_generation());
    let Some(before) = generation() else {
        return false;
    };
    drain_pending_edits(ui) && generation() == Some(before)
}

/// The filled form that the settle step leaves alone, as a sentence; `None` without one.
#[must_use]
pub(in crate::gui) fn unapplied_form(ui: &MainWindow) -> Option<&'static str> {
    if ui.global::<EditorModel>().get_preform_edit_pending() {
        Some(unapplied::PREFORM)
    } else if ui.global::<TierCommit>().get_new_form_started() {
        Some(unapplied::NEW_TIER)
    } else {
        None
    }
}

/// The text of the unsaved-changes question, `None` when nothing can be lost. `sentence` says
/// what happens to the unsaved changes of a `dirty` design.
#[must_use]
pub(in crate::gui) fn unsaved_question(
    ui: &MainWindow,
    dirty: bool,
    sentence: &str,
) -> Option<String> {
    question(dirty, unapplied_form(ui), sentence)
}

fn question(dirty: bool, form: Option<&str>, sentence: &str) -> Option<String> {
    match (dirty, form) {
        (true, Some(form)) => Some(format!("{sentence} {form}")),
        (true, None) => Some(sentence.to_owned()),
        (false, form) => form.map(str::to_owned),
    }
}

/// Opens the Save/Discard/Cancel question. `can_save: false` leaves Save out: only a form is at
/// risk, and the design has nothing unsaved.
pub(in crate::gui) fn ask_unsaved(ui: &MainWindow, message: &str, can_save: bool) {
    let model = ui.global::<EditorModel>();
    model.set_unsaved_dialog_message(message.into());
    model.set_unsaved_dialog_can_save(can_save);
    model.set_unsaved_dialog_open(true);
}

#[cfg(test)]
pub(super) mod tests;
