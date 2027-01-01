//! The quality tiles that the Simple interface offers, with the real tiles and the real rule.

use super::super::color_intent::{reveal_in_sidebar, stone_tab};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{
    ParametersModel, PreferencesModel, SettingsModel, harness_routes::control::Control,
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// Fails when a tile that Simple offers raises the note about hidden settings.
pub(super) fn the_high_tile_raises_no_advanced_note(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    ui.global::<PreferencesModel>().set_simple_mode(true);
    ui.global::<ParametersModel>().invoke_show_panel(3);
    pump(300);
    let settings = ui.global::<SettingsModel>();
    for (tile, index) in ["Draft", "Balanced", "High"].into_iter().zip(0..) {
        reveal_in_sidebar(ctx.app, tile);
        let control = Control::named(tile).role(AccessibleRole::RadioButton);
        let pressed = driving::press(ctx.app, control);
        pump(400);
        let picked = settings.get_quality_preset_index() == index;
        let note = ctx.app.main_view().has(NOTE);
        let said = pressed.map(|credit| credit.judge(picked && !note));
        ctx.expect(
            picked && !note && said.is_ok(),
            "preset-raises-no-note",
            format!("{tile}: pressed {said:?}, picked {picked}, the note shows {note}"),
        );
    }
    settings.set_quality_preset_index(3);
    settings.set_bounce_index(3);
    pump(300);
    ctx.expect(
        ctx.app.main_view().has(NOTE),
        "custom-bounces-raise-the-note",
        "a custom bounce count raised no note",
    );
    ctx.check_health("the quality tiles");
}
