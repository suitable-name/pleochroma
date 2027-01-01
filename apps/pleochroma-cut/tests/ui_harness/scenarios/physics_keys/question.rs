//! Scenario: the recipe undo works after the Material Editor's discard question was cancelled.

use pleochroma_cut::{PhysicscolorModel, harness_support};
use slint::{ComponentHandle, Model};

use super::{
    add_first_enabled_by_keys, make_physics_material, open_add_popup, reopen_on_material,
    reveal_in_material_editor, super::color_intent::stone_tab,
};
use crate::support::{Ctx, app::pump};

/// After the discard question was cancelled the dialog has the keyboard again: Ctrl+Z takes
/// one recipe step back and the design's history stays.
pub(super) fn recipe_undo_works_after_a_cancelled_question(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let made = make_physics_material(ctx).is_some();
    if !ctx.expect(
        made,
        "physics-material-saved",
        "the Material Editor did not save a physics material",
    ) || !reopen_on_material(ctx, &ui)
    {
        return;
    }
    let physics = ui.global::<PhysicscolorModel>();
    let hold = harness_support::hold_physics_section();
    if !physics.get_show_physics_section() {
        physics.set_show_physics_section(true);
        pump(150);
    }
    let rows = || physics.get_rows().row_count();
    let start = rows();
    let design = harness_support::editor_design_dump();
    ctx.expect(
        reveal_in_material_editor(ctx.app)
            && open_add_popup(ctx.app)
            && add_first_enabled_by_keys(&ui)
            && rows() == start + 1,
        "recipe-changed",
        format!("the recipe did not get one more row: {} of {start}", rows()),
    );
    ctx.press("Escape");
    pump(200);
    ctx.expect(
        ctx.app.main_view().has("Discard"),
        "discard-asked",
        "Escape did not ask about the changed recipe",
    );
    ctx.press("Escape");
    pump(200);
    ctx.press("Ctrl+Z");
    pump(200);
    ctx.expect(
        rows() == start,
        "recipe-undone",
        format!("Ctrl+Z left {} rows, wanted {start}", rows()),
    );
    ctx.expect(
        harness_support::editor_design_dump() == design,
        "design-unchanged",
        "the recipe undo reached the design",
    );
    drop(hold);
    ctx.check_health("recipe undo after a cancelled question");
}
