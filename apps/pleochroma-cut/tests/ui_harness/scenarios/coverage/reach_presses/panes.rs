//! Targeted presses of the Design place's pane switch and side panel.

use super::{
    super::overlay_states::{Base, edit_tab, show_panel},
    FOLD_PANEL, design_settled, end_step, launch, overlays, press_for,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{MINIMUM_SIZE, pump},
};
use pleochroma_cut::{ParametersModel, harness_routes::control::Control};
use slint::ComponentHandle;

/// Whether a component of type `component` is mounted in the main window.
fn on_screen(app: &HarnessApp, component: &str) -> bool {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits(component)
        .find_first()
        .is_some()
}

/// The Design place in a window under 700 px high and too narrow for the side-by-side layout: it
/// shows one pane at a time, and the switch beside the status strip ("3D View" and the side
/// panel's open tab: "Tier Editor", "Stone", "Lighting" or "Render") picks which. Pressed at the
/// minimum window size.
pub(super) fn edit_pane_switch(ctx: &mut Ctx<'_>) {
    let what = "edit pane switch";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let panel = ui.global::<ParametersModel>();
    if !design_settled(ctx, what) {
        return;
    }
    edit_tab(ctx.app);
    ctx.app.set_size(MINIMUM_SIZE.0, MINIMUM_SIZE.1);
    pump(300);
    let picture = |app: &HarnessApp| {
        on_screen(app, "SolidViewportView") && !on_screen(app, "DesignPanel")
    };
    let view_button = Control::named("3D View").kind("KitSegment");
    press_for(ctx, what, view_button, "the 3D view alone", picture);
    press_for(
        ctx,
        what,
        Control::named("Tier Editor").kind("KitSegment"),
        "the tier table alone",
        |app| on_screen(app, "EditorTierTable") && !on_screen(app, "SolidViewportView"),
    );
    // The second segment names the open tab; with the 3D view showing it is the only segment of
    // that name.
    for (tab, label) in (1_i32..).zip(["Stone", "Lighting", "Render"]) {
        show_panel(ctx.app, tab);
        press_for(ctx, what, view_button, "the 3D view alone", picture);
        press_for(
            ctx,
            what,
            Control::named(label).kind("KitSegment"),
            "the side panel alone, on its tab",
            |app| {
                on_screen(app, "ParametersPanel")
                    && !on_screen(app, "SolidViewportView")
                    && panel.get_panel_tab() == tab
            },
        );
    }
    ctx.app.set_size(overlays::TALL.0, overlays::TALL.1);
    pump(300);
    end_step(ctx, "Pane switch at the minimum window size");
}

/// The side panel: the segment bar's four cells show their tab, the fold button folds the panel to
/// its rail, and the rail's four buttons ("Show the tiers", "Show the stone properties", "Show the
/// lighting and environment", "Show the render and output settings") unfold it on their tab.
pub(super) fn side_panel(ctx: &mut Ctx<'_>) {
    let what = "side panel";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let panel = ui.global::<ParametersModel>();
    if !design_settled(ctx, what) {
        return;
    }
    edit_tab(ctx.app);
    for (index, label) in (0_i32..).zip(["Tiers", "Stone", "Lighting", "Render"]) {
        press_for(
            ctx,
            what,
            Control::named(label).kind("KitSegment"),
            "its panel tab shows",
            |_| panel.get_panel_tab() == index,
        );
    }
    let rail = [
        "Show the tiers",
        "Show the stone properties",
        "Show the lighting and environment",
        "Show the render and output settings",
    ];
    for (index, label) in (0_i32..).zip(rail) {
        press_for(
            ctx,
            what,
            Control::named(FOLD_PANEL),
            "the panel folds to its rail",
            |_| !panel.get_open(),
        );
        press_for(
            ctx,
            what,
            Control::named(label),
            "the panel unfolds on its tab",
            |_| panel.get_open() && panel.get_panel_tab() == index,
        );
    }
    end_step(ctx, "Side panel tabs, fold button and rail");
}
