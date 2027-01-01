//! A live axis edit holds off the arrival of a planned stone whose color is being written.

use super::{
    adopted_material_is_marked, color_asked_for_in, land_over_a_held_library,
    open_listed_color_plan, stones_arrived, vault_rows,
};
use crate::{scenarios::dialogs::close_preview_offer, support::Ctx};
use pleochroma_cut::{CrystalAxisModel, EditorModel, LibraryModel, MainWindow, SettingsModel, harness_support};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

const HOST: &str = "Amethyst";
const REFUSAL: &str = "Finish the active design edit, then try again.";

fn seed_and_open(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughPlannerWindow> {
    let launched = ctx.relaunch_seeded("relaunch with an axis-bearing design and a color plan", |profile| {
        if !profile.contains(&harness_support::database_path()) {
            return Err("the library lies outside the scenario profile".into());
        }
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.material.name = Some(HOST.into());
        let native = design_to_string(&design, None, &DesignExtras::default())
            .map_err(|why| why.to_string())?;
        harness_support::seed_library_native(&[("axis_for_hand_off.psdd", &native)])?;
        harness_support::seed_rough_color_plan(&[])?;
        Ok(())
    });
    if !launched {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.wait_for("the native fixture is listed", Duration::from_secs(10), || {
        ui.global::<LibraryModel>().get_diagram_list().row_count() == 1
    }) {
        return None;
    }
    let closed = close_preview_offer(ctx.app);
    if !ctx.expect(closed.is_ok(), "preview-offer", format!("{closed:?}")) {
        return None;
    }
    open_listed_color_plan(ctx)
}

/// A granted Rust gesture, whose cleanup cancels the real draft even on an early return.
struct AxisDrag<'a>(&'a MainWindow);

impl Drop for AxisDrag<'_> {
    fn drop(&mut self) {
        self.0.global::<CrystalAxisModel>().invoke_drag_cancel();
    }
}

fn hold_axis<'a>(ctx: &mut Ctx<'_>, ui: &'a MainWindow) -> Option<AxisDrag<'a>> {
    let axis = ui.global::<CrystalAxisModel>();
    let settings = ui.global::<SettingsModel>();
    axis.set_show_axis(true);
    axis.invoke_overlay_changed();
    if !ctx.wait_for("the reopened Amethyst design offers its real axis handle", Duration::from_secs(8), || {
        settings.get_c_axis_override_available()
            && axis.get_overlay_visible()
            && harness_support::solved_masts_match_design()
            && axis.invoke_hit_test(axis.get_axis_tip_x(), axis.get_axis_tip_y()) == 0
    }) {
        return None;
    }
    let before = (settings.get_c_axis_tilt_deg(), settings.get_c_axis_azimuth_deg());
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    axis.invoke_drag_begin(0, tip.0, tip.1);
    let hold = AxisDrag(ui);
    axis.invoke_drag_move(tip.0 + 30.0, tip.1 + 20.0);
    let after = (settings.get_c_axis_tilt_deg(), settings.get_c_axis_azimuth_deg());
    let moved = (after.0 - before.0).abs() > 0.1 || (after.1 - before.1).abs() > 0.1;
    ctx.expect(
        axis.get_dragging() && moved && ui.global::<EditorModel>().get_live_effect_edit_pending(),
        "hand-off-active-edit",
        format!("the granted handle turns and queues a real edit: {before:?} to {after:?}"),
    ).then_some(hold)
}

fn full_vault() -> Result<String, rusqlite::Error> {
    vault_rows([
        "SELECT * FROM custom_gem_materials ORDER BY name",
        "SELECT * FROM material_zoning ORDER BY material_name",
    ])
}

pub(super) fn a_drag_at_the_end_of_the_write_keeps_the_stone_out(ctx: &mut Ctx<'_>) {
    let Some(planner) = seed_and_open(ctx) else {
        return;
    };
    let Some((ui, _planner)) = color_asked_for_in(ctx, planner, adopted_material_is_marked) else {
        return;
    };
    let before_vault = match full_vault() {
        Ok(vault) => vault,
        Err(why) => {
            ctx.expect(false, "hand-off-vault-before", why.to_string());
            return;
        }
    };
    let Some(hold) = land_over_a_held_library(ctx, &ui) else {
        return;
    };
    let design = harness_support::editor_design_dump();
    let revision = harness_support::design_revision();
    let events = stones_arrived();
    let mark = harness_support::message_mark();
    let Some(drag) = hold_axis(ctx, &ui) else {
        return;
    };
    if !ctx.expect(
        hold.still_held() && design.is_some() && harness_support::design_revision() == revision,
        "hand-off-drag-during-write",
        "the live drag did not stay uncommitted with the library still held",
    ) {
        return;
    }
    drop(hold);
    let refused = ctx.wait_for("stone-refused", Duration::from_secs(60), || {
        harness_support::message_after(mark, "warning", REFUSAL)
            .is_some_and(|message| message.text == REFUSAL && message.window == "MainWindow")
    });
    if !refused {
        return;
    }
    let axis = ui.global::<CrystalAxisModel>();
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        axis.get_dragging() && editor.get_live_effect_edit_pending()
            && harness_support::editor_design_dump() == design && stones_arrived() == events,
        "refused-stone-changes-nothing", "the stone or pending edit changed the open design",
    );
    ctx.expect_message(mark, "warning", REFUSAL);
    drop(drag);
    if !ctx.wait_for("the cancelled axis draft and adoption are both restored", Duration::from_secs(60), || {
        !axis.get_dragging() && !editor.get_live_effect_edit_pending()
            && full_vault().is_ok_and(|after| after == before_vault)
    }) {
        return;
    }
    ctx.expect(
        harness_support::editor_design_dump() == design
            && harness_support::design_revision() == revision
            && stones_arrived() == events,
        "hand-off-after-cancel", "the cancelled drag or refused adoption left a design edit",
    );
}
