//! Scenario: the keyboard after "Replace Existing File?" was answered.

use super::{STEP_BOUND, saved_template};
use crate::{
    scenarios::editor::duplicate_first_tier,
    support::{Ctx, app::pump},
};
use pleochroma_cut::{CommandPaletteModel, EditorModel, harness_support};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::ComponentHandle;
use std::fs;

/// Save As over a file that is there, answered with Enter, leaves the keyboard with the window:
/// Ctrl+K opens the command palette.
pub(super) fn the_keyboard_works_after_a_file_was_replaced(ctx: &mut Ctx<'_>) {
    if saved_template(ctx, &format!("replaced.{DESIGN_EXTENSION}")).is_none() {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let existing = ctx.scratch_file(&format!("replaced-over.{DESIGN_EXTENSION}"));
    if !ctx.expect(
        fs::write(&existing, b"old").is_ok(),
        "fixture-file",
        "the file to replace was not written",
    ) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(existing.clone());
    editor.invoke_save_native_as();
    if !ctx.wait_for("the overwrite question opens", STEP_BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return;
    }
    pump(300);
    ctx.press("Return");
    if !ctx.wait_for("the file is replaced", STEP_BOUND, || {
        fs::read(&existing).is_ok_and(|bytes| bytes != b"old") && !editor.get_is_dirty()
    }) {
        return;
    }
    pump(300);
    ctx.press("Ctrl+K");
    pump(150);
    let palette = ui.global::<CommandPaletteModel>();
    ctx.expect(
        palette.get_open(),
        "keyboard-after-replace",
        "Ctrl+K did not open the command palette after the file was replaced.",
    );
    palette.invoke_close_palette();
}
