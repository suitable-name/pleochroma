//! The Center line of Design Paths under a previewed material.

use crate::{
    scenarios::{
        editor::{Card, show_edit_tab, template_design},
        main_window::{select_render_view, select_top_tab_model},
    },
    support::{Ctx, app::pump},
};
use pleochroma_cut::{EditorModel, PathsModel, SolidPreviewModel, ViewportModel};
use slint::ComponentHandle;
use std::time::Duration;

/// The picture previews Spinel while "Look at This Design" measures the design's own stone: the
/// Center line is not that of the previewed stone, and is shown after "Back to Design".
pub(super) fn center_of_the_measured_material(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 0);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_preview_material_chosen("Spinel".into());
    pump(300);
    let model = ui.global::<PathsModel>();
    pleochroma_cut::gui::harness_show_paths_view(&ui);
    model.invoke_look_at_design();
    pump(300);
    if !ctx.wait_for(
        "the look lands under the previewed material's figures",
        Duration::from_secs(120),
        || model.get_has_sensing() && viewport.get_figures_stone().ends_with(":Spinel"),
    ) {
        return;
    }
    ctx.expect(
        !viewport.get_center_stone().is_empty()
            && viewport.get_center_stone() != viewport.get_figures_stone(),
        "paths-center-preview",
        format!(
            "under the preview the Center line names {:?}, the figures {:?}",
            viewport.get_center_stone(),
            viewport.get_figures_stone()
        ),
    );
    viewport.invoke_preview_back_to_design();
    ctx.wait_for(
        "the Center line is that of the design's own figures",
        Duration::from_secs(120),
        || {
            viewport.get_center_stone() == viewport.get_figures_stone()
                && viewport.get_center_reflection_pct() >= 0.0
        },
    );
    ctx.check_health("Center line of the measured material");
}
