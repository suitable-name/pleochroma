//! Background solving for the editor.
//!
//! Every solve of the open design, asked for (button and F5, via [`super::view::refresh_all`])
//! or automatic after an edit, runs `Design::solve` off the UI thread. See the "Never block the
//! UI thread with a solve" section of `gui/editor/mod.rs`.
//!
//! # Why a `window_local!`, not a new `EditorState` field
//!
//! The state this module needs (debounce timer, last solve time, shared preview handles)
//! lives in [`runtime::Runtime`], a `window_local!` singleton that goes with the window. Only
//! UI/event-loop code touches it, the same thread-confinement that lets `EditorState` use
//! `Rc<RefCell<..>>`. Worker threads compute pure `Design` to data conversions and return the
//! result across the event-loop boundary.
//!
//! # One running solve
//!
//! A solve runs on a snapshot: a shared copy of the [`Design`] plus the [`EditorState::generation`]
//! value at dispatch, on a worker where only the newest request counts. What the window
//! waits for is one value ([`run::Running`]) with its ticket. A new design, a new dispatch, an
//! edit that changes the masts, Cancel and the closing window retire it: the worker is told
//! to stop and the chip, the banner and the running state end at once.
//!
//! On completion [`apply::apply_background_solve_result`] checks twice, both times a `u64`
//! comparison: a result whose solve was retired touches nothing, and a result for a design
//! that changed without its solve being retired only ends the running state. A stale result
//! is never applied to a design it does not describe. A result whose masts are still right
//! while the look of the design has changed goes back to the worker with those masts, which
//! builds the panel of the new look.
//!
//! # Layout of this group
//!
//! [`runtime`] holds the window's state. [`scheduling`] decides when an edit is debounced
//! into an auto-solve. [`dispatch`] runs the solve and ticks
//! its banner. [`run`] is the running solve and the ways it ends. [`apply`] applies the
//! result to the UI. [`replan`] is the solid-preview replan handshake. [`tests`] covers all
//! of these.

mod apply;
mod carry;
mod dispatch;
mod replan;
mod run;
mod runtime;
mod scheduling;
#[cfg(test)]
pub(in crate::gui::editor) mod tests;

pub(super) use apply::rebuild_for_the_look;
pub(super) use carry::{carry_masts, carry_over, generation_now};
pub(super) use dispatch::{cancel_solve, dispatch_background_solve, solve_cancellably};
#[cfg(test)]
pub(super) use dispatch::last_known_masts;
pub(super) use run::{retire_solve, running_ticket, solves_the_masts_of};
pub(super) use replan::{design_of_generation, stash_current_design, take_matching_design};
pub(in crate::gui) use runtime::activity;
pub(super) use runtime::{
    arm_pending_adoption, editor_state, file_solved_fields, forget_panel, init,
    note_late_findings, note_panel, panel_is_whole, preview_state, render_ctx, solid_last_solved,
    solved_fields_of_masts, stash_editor_state, take_pending_adoption,
};
#[cfg(test)]
pub(super) use runtime::solved_fields_of;
pub(super) use scheduling::{
    LiveDesign, live_request, on_edit, on_policy_change, preview_may_push_status,
    reset_for_new_design,
};
#[cfg(test)]
pub(super) use apply::landed_redraw;
