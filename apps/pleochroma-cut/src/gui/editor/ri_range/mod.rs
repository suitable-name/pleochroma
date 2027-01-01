//! The traced RI range of the open design: the worker, the Stone tab chip, the Design Settings
//! field and the cutting sheet's wait for the estimate.

mod export_wait;
pub(in crate::gui::editor) mod field;
mod present;
mod worker;

use worker::trace_for;

pub(in crate::gui::editor) use export_wait::{SheetTrace, details_then};
pub(in crate::gui::editor) use worker::{carry_over, note_solved};
pub(in crate::gui) use worker::{
    Admission, DesignKey, Settled, WaitEnd, WaitFor, admission_for, design_changed, design_cleared,
    latest, latest_for, listen_for_saves, release_window_state, setup, when_settled,
};
