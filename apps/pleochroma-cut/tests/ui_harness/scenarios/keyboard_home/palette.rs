//! The command palette opened over a dialog and closed again, in the wired window.

use super::focus_is_within;
use crate::{
    scenarios::{
        dialogs::edit_design,
        editor::{Card, show_edit_tab, template_design},
    },
    support::{Ctx, app::pump},
};
use pleochroma_cut::{
    CommandPaletteModel, PreferencesModel,
    harness_support::{editor_design_dump, focus_path},
};
use slint::ComponentHandle;

/// Closing the palette over Preferences gives the keyboard to Preferences: no shortcut reaches
/// the design behind it, and the next Escape closes it.
pub(super) fn the_palette_gives_the_keyboard_back_to_its_dialog(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !edit_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    let palette = ui.global::<CommandPaletteModel>();
    preferences.set_dialog_open(true);
    pump(150);
    palette.invoke_open_palette();
    pump(150);
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !palette.get_open()
            && preferences.get_dialog_open()
            && focus_is_within(&ui, "PreferencesDialog"),
        "keyboard-returns-from-palette",
        format!(
            "after the palette closed the focus is {:?}.",
            focus_path(ui.window())
        ),
    );
    let before = editor_design_dump();
    ctx.press("Ctrl+Z");
    pump(150);
    ctx.expect(
        editor_design_dump() == before,
        "dialog-blocks-undo",
        "Ctrl+Z changed the design behind Preferences.",
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !preferences.get_dialog_open(),
        "preferences-closes-after-palette",
        "Escape did not reach Preferences after the palette closed.",
    );
    preferences.set_dialog_open(false);
}
