//! The unsaved-changes guard: a Save / Discard / Cancel dialog in front of every action that
//! would replace a design with unsaved edits (New Design, Open, drop).
//!
//! The dialog is `ui/components/confirm_dialog.slint`; it replaces the browser's blocking
//! `window.confirm`.
//!
//! # Flow
//!
//! [`confirm_discard`] applies typed text first; it runs its continuation at once when there
//! is nothing to lose, neither an unsaved change nor a filled form, otherwise it opens the
//! dialog and keeps the continuation until the user chooses. A question about a filled form
//! alone has no Save button.
//!
//! - **Discard** runs it.
//! - **Cancel** (also Escape, the close button and a click on the backdrop) drops it.
//! - **Save** downloads the design as a `.psdd` file, exactly like File > Save design
//!   (the save may first have to solve the design, so it is asynchronous), and runs the
//!   continuation once the save has marked the design saved
//!   ([`design_saved`], called by `crate::io::save`). A save that fails leaves the design
//!   unsaved, so the continuation never runs; it is dropped after [`SAVE_WAIT`], or when
//!   the design changes before the save finishes.
//!
//! A second [`confirm_discard`] while a dialog is open replaces the first one's
//! continuation (the older request is cancelled).

use crate::{
    AppWindow, ConfirmModel, DesignSettingsModel, InspectorModel,
    app::{
        Ctx,
        state::{DesignState, WebApp},
    },
    io,
};
use pleochroma_web_core::typed_forms::{FormState, Unapplied, unsaved_message};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, time::Duration};

/// How long a "Save, then continue" waits for the save to finish before giving up.
const SAVE_WAIT: Duration = Duration::from_secs(60);

/// What to do once the user has decided.
type Continuation = Box<dyn FnOnce()>;

/// A continuation waiting for its Save to finish.
struct AfterSave {
    /// The design generation the Save was started for.
    generation: u64,
    on_proceed: Continuation,
}

thread_local! {
    /// The continuation behind the open dialog.
    static DIALOG: RefCell<Option<Continuation>> = const { RefCell::new(None) };
    /// The continuation waiting for a Save started from the dialog.
    static AFTER_SAVE: RefCell<Option<AfterSave>> = const { RefCell::new(None) };
    /// Drops [`AFTER_SAVE`] after [`SAVE_WAIT`].
    static SAVE_TIMEOUT: Timer = Timer::default();
}

/// The name of the design to lose when there are unsaved changes, `None` when there is
/// nothing to lose.
#[must_use]
fn unsaved_design_name(app: &WebApp) -> Option<String> {
    app.design
        .as_ref()
        .filter(|design| design.session.is_dirty())
        .map(DesignState::display_name)
}

/// The forms that are filled in and wait for their own button.
fn unapplied(ui: &AppWindow) -> Unapplied {
    let inspector = ui.global::<InspectorModel>();
    let flat = FormState {
        loaded: inspector.get_loaded_tier_index(),
        dirty: inspector.get_form_dirty(),
    };
    let concave = FormState {
        loaded: inspector.get_loaded_concave_index(),
        dirty: inspector.get_concave_mode() && inspector.get_concave_dirty(),
    };
    let settings = ui.global::<DesignSettingsModel>();
    Unapplied {
        preform: inspector.get_preform_pending(),
        // A flat draft survives behind the concave form, so both are asked.
        new_tier: flat.new_tier_started() || concave.new_tier_started(),
        schedule: settings.get_gear_pending() || settings.get_symmetry_pending(),
    }
}

/// Whether a filled form would be lost with the design.
#[must_use]
pub fn form_waits(ctx: &Ctx) -> bool {
    ctx.ui
        .upgrade()
        .is_some_and(|ui| unapplied(&ui).sentence().is_some())
}

/// Runs `on_ok` when there is nothing to lose, or once the user has chosen to
/// discard (or save) the unsaved changes -- see the module doc comment. No `RefCell`
/// borrow is held while it runs.
pub fn confirm_discard(ctx: &Ctx, on_ok: impl FnOnce() + 'static) {
    // A typed text is a change the question must know of, and its Save writes it.
    if !crate::editor::settle_typed(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let name = unsaved_design_name(&ctx.state.borrow());
    let Some(message) = unsaved_message(name.as_deref(), unapplied(&ui).sentence()) else {
        on_ok();
        return;
    };
    DIALOG.with(|cell| *cell.borrow_mut() = Some(Box::new(on_ok)));
    let model = ui.global::<ConfirmModel>();
    model.set_heading("Unsaved Changes".into());
    model.set_message(message.into());
    // A form alone leaves nothing to save: an empty label hides the button.
    model.set_primary_label(if name.is_some() { "Save" } else { "" }.into());
    model.set_secondary_label("Discard".into());
    model.set_open(true);
}

/// Whether a decision taken in the dialog is still waiting to act: the dialog is on screen,
/// or its Save is landing and the continuation behind it has not run yet.
#[must_use]
pub fn decision_pending() -> bool {
    DIALOG.with(|cell| cell.borrow().is_some()) || AFTER_SAVE.with(|cell| cell.borrow().is_some())
}

/// Opens the dialog with only a confirm button (`ok_label`, no Save) and Cancel; `on_ok`
/// runs when the user confirms and is dropped on Cancel, Escape or a backdrop click. A
/// second dialog request replaces the pending continuation.
pub fn confirm_action(
    ctx: &Ctx,
    heading: &str,
    message: &str,
    ok_label: &str,
    on_ok: impl FnOnce() + 'static,
) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    DIALOG.with(|cell| *cell.borrow_mut() = Some(Box::new(on_ok)));
    let model = ui.global::<ConfirmModel>();
    model.set_heading(heading.into());
    model.set_message(message.into());
    model.set_primary_label("".into());
    model.set_secondary_label(ok_label.into());
    model.set_open(true);
}

/// Called by `crate::io::save` when a save has marked the design saved: continues an
/// action that was waiting for it (see the module doc comment).
pub fn design_saved(ctx: &Ctx) {
    let waiting = AFTER_SAVE.with(|cell| cell.borrow_mut().take());
    let Some(waiting) = waiting else {
        return;
    };
    SAVE_TIMEOUT.with(Timer::stop);
    if ctx.state.borrow().generation() == Some(waiting.generation) {
        (waiting.on_proceed)();
    }
}

fn close_dialog(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<ConfirmModel>().set_open(false);
    }
}

/// The dialog's Save button.
fn save_then_proceed(ctx: &Ctx) {
    close_dialog(ctx);
    let Some(on_proceed) = DIALOG.with(|cell| cell.borrow_mut().take()) else {
        return;
    };
    let Some(generation) = ctx.state.borrow().generation() else {
        on_proceed();
        return;
    };
    AFTER_SAVE.with(|cell| {
        *cell.borrow_mut() = Some(AfterSave {
            generation,
            on_proceed,
        });
    });
    SAVE_TIMEOUT.with(|timer| {
        timer.start(TimerMode::SingleShot, SAVE_WAIT, || {
            AFTER_SAVE.with(|cell| cell.borrow_mut().take());
        });
    });
    io::save::save_design(ctx);
}

/// The dialog's Discard button.
fn discard_and_proceed(ctx: &Ctx) {
    close_dialog(ctx);
    if let Some(on_proceed) = DIALOG.with(|cell| cell.borrow_mut().take()) {
        on_proceed();
    }
}

/// The dialog's Cancel button (and Escape, close, backdrop).
fn cancel(ctx: &Ctx) {
    close_dialog(ctx);
    DIALOG.with(|cell| cell.borrow_mut().take());
}

/// Wires the dialog's three buttons.
pub fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<ConfirmModel>();
    let c = ctx.clone();
    model.on_primary(move || save_then_proceed(&c));
    let c = ctx.clone();
    model.on_secondary(move || discard_and_proceed(&c));
    let c = ctx.clone();
    model.on_cancel(move || cancel(&c));
}
