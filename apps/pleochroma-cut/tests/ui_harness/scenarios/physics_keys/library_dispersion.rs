//! The dispersion chip of a view-only library row follows the material on show.

use super::super::{
    color_intent::reveal_in_sidebar,
    editor::{Card, expect_template_replacement},
    vault_held_save::select_saved_row,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, MainWindow, ParametersModel, ViewportModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Whether the library view's Material picker offers the built-in `name`.
fn view_material_offered(ui: &MainWindow, name: &str) -> bool {
    ui.global::<ViewportModel>()
        .get_material_options()
        .iter()
        .any(|option| option.as_str() == name)
}

/// Picks `name` in the library view's Material picker, as the combo box does.
fn show_library_design_as(ui: &MainWindow, name: &str) {
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_library_material_chosen(name.into());
    pump(300);
}

/// The B-G dispersion chips on show, of the two materials the check uses.
fn dispersion_chips(ctx: &Ctx<'_>) -> (bool, bool) {
    let view = ctx.app.main_view();
    (view.has("Dispersion 0.044"), view.has("Dispersion 0.018"))
}

/// Shows the conflicting row view-only and switches the material shown while the facts of the
/// new one are still on their way. The chip must not show the old material's dispersion, neither
/// then nor when an outdated reply lands later; the current reply shows the new figure. Fails
/// when the chip is not tied to the material on show.
pub(super) fn check_library_dispersion_waits(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if !expect_template_replacement(ctx, Card::Last, "unsaved-design") {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    // An unsaved change keeps the next row view-only, and a new design counts as one.
    let dirty = ui.global::<EditorModel>().get_is_dirty();
    if !ctx.expect(
        dirty,
        "unsaved-design",
        "the replacement design is not marked unsaved",
    ) || !select_saved_row(ctx, ui)
        || !ctx.wait_for(
            "the row is shown view-only",
            Duration::from_secs(20),
            || !viewport.get_shows_editor_design(),
        )
    {
        return;
    }
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(300);
    if !ctx.expect(
        view_material_offered(ui, "Diamond") && view_material_offered(ui, "Sapphire"),
        "built-ins-offered",
        "no Diamond or Sapphire to view as",
    ) {
        return;
    }
    show_library_design_as(ui, "Diamond");
    let revealed = reveal_in_sidebar(ctx.app, "Dispersion 0.044");
    let chips = dispersion_chips(ctx);
    ctx.expect(
        revealed && chips == (true, false),
        "diamond-facts",
        format!("chips (0.044, 0.018) {chips:?}, revealed {revealed}"),
    );
    // The switch alone: the facts held are still Diamond's.
    viewport.set_view_material_name("Sapphire".into());
    pump(300);
    let editor = ui.global::<EditorModel>();
    let chips = dispersion_chips(ctx);
    ctx.expect(
        editor.get_gem_name() == "Diamond" && chips == (false, false),
        "old-facts-hidden",
        format!(
            "facts of {:?}, chips (0.044, 0.018) {chips:?}",
            editor.get_gem_name()
        ),
    );
    show_library_design_as(ui, "Sapphire");
    let revealed = reveal_in_sidebar(ctx.app, "Dispersion 0.018");
    let chips = dispersion_chips(ctx);
    ctx.expect(
        revealed && chips == (false, true),
        "current-facts-shown",
        format!("chips (0.044, 0.018) {chips:?}, revealed {revealed}"),
    );
    // A late reply for the material that was replaced.
    editor.set_gem_name("Diamond".into());
    editor.set_gem_dispersion("0.044".into());
    pump(300);
    let chips = dispersion_chips(ctx);
    ctx.expect(
        chips == (false, false),
        "outdated-reply-hidden",
        format!("chips (0.044, 0.018) {chips:?}"),
    );
}
