//! The shared opening rules (`pleochroma_vault::model::design_lighting::opening`), with
//! this app's list of lighting rigs (`super::stored::known_rig`).

pub(super) use pleochroma_vault::model::design_lighting::opening::{
    Lookup, Note, NoteKind, Plan, answer_is_current, decide, first_time_for, note_text,
};

use super::stored::known_rig;
use crate::gui::messages::MessageKind;

pub(super) const fn message_kind(kind: NoteKind) -> MessageKind {
    match kind {
        NoteKind::Info => MessageKind::Info,
        NoteKind::Warning => MessageKind::Warning,
    }
}

/// Reads a stored row's JSON into a [`Lookup`], judging its rig against this build's rigs.
pub(super) fn lookup_from_row(settings_json: Option<&str>) -> Lookup {
    pleochroma_vault::model::design_lighting::opening::lookup_from_row(settings_json, |label| {
        known_rig(label).is_some()
    })
}
