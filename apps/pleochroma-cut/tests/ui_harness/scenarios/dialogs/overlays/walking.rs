//! How one overlay is driven: opening it on its normal route, closing it with every way it has
//! and checking where the keyboard goes afterwards.

use super::Overlay;
use super::super::press_last;
use crate::support::{Ctx, HarnessApp, app::pump};
use pleochroma_cut::{CommandPaletteModel, harness_support};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};

/// Opens `overlay` and expects its flag; a failure also closes whatever half-opened.
pub(in crate::scenarios) fn open_overlay(ctx: &mut Ctx<'_>, overlay: &Overlay) -> bool {
    let ui = ctx.app.ui().clone_strong();
    if (overlay.is_open)(&ui) {
        // The app opened it on its own (the start-up scan offers to make missing preview
        // images). A dialog that is already up never takes the keyboard again when the opener
        // sets its flag once more, so start from closed.
        (overlay.force_close)(&ui);
        pump(200);
    }
    if let Err(why) = (overlay.open)(&ui) {
        (overlay.force_close)(&ui);
        return ctx.expect(false, "overlay-opens", format!("{}: {why}", overlay.name));
    }
    pump(250);
    let open = (overlay.is_open)(&ui);
    if !open {
        (overlay.force_close)(&ui);
    }
    ctx.expect(
        open,
        "overlay-opens",
        format!(
            "{}: its open flag is false after the normal open route",
            overlay.name
        ),
    )
}

/// After a close attempt: the flag is false, and the keyboard is back on the main scope (a
/// following Ctrl+K opens the command palette).
fn settle_closed(ctx: &mut Ctx<'_>, overlay: &Overlay, how: &str) -> bool {
    pump(150);
    let ui = ctx.app.ui().clone_strong();
    let closed = !(overlay.is_open)(&ui);
    ctx.expect(
        closed,
        "overlay-closes",
        format!("{}: still open after closing it with {how}", overlay.name),
    );
    if !closed {
        (overlay.force_close)(&ui);
        pump(200);
    }
    ctx.expect(
        harness_support::keyboard_holder(ui.window()) != pleochroma_cut::KeyboardHolder::Nothing,
        "keyboard-held",
        format!("{}: no keyboard holder after closing with {how}", overlay.name),
    );
    ctx.press("Ctrl+K");
    let palette = ui.global::<CommandPaletteModel>().get_open();
    ctx.expect(
        palette,
        "focus-returns",
        format!(
            "{}: after closing it with {how}, Ctrl+K did not open the command palette (the keyboard is not back on the main window)",
            overlay.name
        ),
    );
    ui.global::<CommandPaletteModel>().invoke_close_palette();
    pump(150);
    ctx.check_health(&format!("{} closed with {how}", overlay.name));
    closed
}

/// A pointer press and release on the backdrop in the window's bottom-left corner, which no dialog
/// card reaches (a card is centred and at least 16 px from every edge). Not the top-left corner:
/// the window's menu bar (drawn by Slint where there is no native one) sits above all content in
/// the top 40 px, so a click there lands on its first menu item.
pub(in crate::scenarios) fn click_backdrop(app: &HarnessApp) {
    let window = app.ui().window();
    let size = window.size().to_logical(window.scale_factor());
    let at = LogicalPosition::new(6.0, size.height - 6.0);
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(150);
}

/// Opens, sweeps, closes with Esc; opens again and closes with the close button (or, for an
/// overlay without one, with a click outside its card).
pub(in super::super) fn run_overlay(ctx: &mut Ctx<'_>, overlay: &Overlay) {
    if open_overlay(ctx, overlay) {
        ctx.sweep_main_at_sizes(overlay.name);
        ctx.press("Escape");
        settle_closed(ctx, overlay, "Esc");
    }
    if overlay.close_buttons.is_empty() {
        // No close button exists: the other close route is a click on the backdrop.
        if open_overlay(ctx, overlay) {
            click_backdrop(ctx.app);
            settle_closed(ctx, overlay, "a click outside its card");
        }
        return;
    }
    if open_overlay(ctx, overlay) {
        match press_last(ctx.app, overlay.close_buttons) {
            Ok((_, close)) => close.judge(settle_closed(ctx, overlay, "its close button")),
            Err(why) => {
                ctx.expect(
                    false,
                    "overlay-close-button",
                    format!("{}: {why}", overlay.name),
                );
                (overlay.force_close)(ctx.app.ui());
                pump(150);
            }
        }
    }
}

pub(in super::super) fn run_overlays(ctx: &mut Ctx<'_>, overlays: &[Overlay]) {
    for overlay in overlays {
        run_overlay(ctx, overlay);
    }
}
