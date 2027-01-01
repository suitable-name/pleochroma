//! Scenario: the "relative to stone" tick of a zoned library material is not dropped without a
//! question.

use super::{EDITOR, apply, open_editor, press_in, save_material, template};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{MainWindow, ViewportModel, harness_routes::control::Control, harness_support};
use pleochroma_cut_core::{
    material::pattern::{PatternAxis, TemplateId, template as pattern_template},
    rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
};
use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialZoningRow};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// The zoned library material.
const NAME: &str = "Zoned Probe";
/// The check box of the Color Pattern section.
const TICK: &str = "Zone Geometry Relative to Stone Size";

/// Stores zones in millimeters, without a pattern, for the library material [`NAME`].
fn store_zones() -> Result<(), String> {
    let mut pattern = pattern_template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[520.0, 40.0, 0.2]]);
    }
    let zones = pattern
        .to_stored_zoned()
        .map_err(|error| error.to_string())?
        .ok_or("the pattern has no zones")?;
    let db = Database::new(harness_support::database_path().to_str())
        .map_err(|error| format!("{error:#}"))?;
    db.save_material_zoning(&MaterialZoningRow {
        material_name: NAME.to_owned(),
        zoned_json: encode_zoned(&zones).map_err(|error| error.to_string())?,
        relative_to_stone: false,
        version: ZONING_FORMAT_VERSION,
    })
    .map_err(|error| format!("{error:#}"))
}

/// Clicks the check box, scrolled into view first.
fn press_tick(ctx: &mut Ctx<'_>) -> bool {
    let tick = Control::named(TICK).role(AccessibleRole::Checkbox);
    let reached = driving::scroll_to(ctx.app, EDITOR, tick);
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return false;
    }
    let controls = ctx.app.main_view().controls();
    let found = controls
        .iter()
        .find(|control| control.role == AccessibleRole::Checkbox && control.label == TICK);
    if let Some(control) = found {
        control.handle.invoke_accessible_default_action();
        pump(500);
    }
    ctx.expect(found.is_some(), "control-missing", "no zone check box")
}

fn escape(ctx: &mut Ctx<'_>) {
    ctx.press("Escape");
    pump(300);
}

/// Fails if Escape closes the editor on a ticked box without a question.
pub(super) fn a_ticked_zone_setting_asks_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui): Option<MainWindow> = template(ctx) else {
        return;
    };
    let saved = save_material(&ui, NAME, 1.62);
    let stored = store_zones();
    if !ctx.expect(
        saved && stored.is_ok() && apply(&ui, NAME),
        "zoned-tick-setup",
        format!("saved {saved}, zones {stored:?}"),
    ) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    if !open_editor(ctx, &ui) || !press_tick(ctx) {
        return;
    }
    escape(ctx);
    ctx.expect(
        viewport.get_material_editor_open() && ctx.app.main_view().has("Discard"),
        "zoned-tick-asks",
        "Escape dropped the ticked box without a question",
    );
    // The question lies over the editor, which has a Cancel of its own.
    let kept = press_in(ctx, "ConfirmActionDialog", "Cancel").is_some_and(|credit| {
        let open = viewport.get_material_editor_open();
        credit.judge(open);
        open
    });
    ctx.expect(kept, "zoned-tick-keeps", "Cancel did not keep the editor");
    if !press_tick(ctx) {
        return;
    }
    escape(ctx);
    ctx.expect(
        !viewport.get_material_editor_open(),
        "zoned-tick-clean",
        "the unticked box still asks",
    );
    ctx.check_health("zone tick in the material editor");
}
