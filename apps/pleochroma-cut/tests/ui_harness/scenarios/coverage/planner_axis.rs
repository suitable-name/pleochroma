//! The Rough Planner states of the Crystal Axis for `windows_reach.rs`.
//!
//! A sapphire rough with its crystal axis set (the axis panel's fields and the Orientation Rule
//! editor appear only then), and a planned layout whose first stone is locked (the stone rows,
//! their menu and the note under them appear only for a planned layout of a rough with an axis).
//!
//! Each function takes the planner's model right after the window opened and the materials were
//! listed; the pass over the window (the overlay engine with `smoke::COMMON_DENY`) follows it.

use super::windows_reach::{press_to_show, run_plan};
use crate::support::{HarnessApp, SecondaryWindow, app::pump, reach};
use pleochroma_cut::{RoughPlanModel, harness_routes::control::Control};
use pleochroma_editor::rough_planner::axis::stone::ACTION_LOCK;
use slint::Model;
use std::time::Duration;

/// The list position of the sapphire (else any corundum) in the planner's material list; `None`
/// when there is none.
fn choose_sapphire(model: &RoughPlanModel<'_>) -> Option<i32> {
    let names: Vec<String> = model.get_materials().iter().map(String::from).collect();
    let wanted = |text: &str| {
        names
            .iter()
            .position(|name| name.to_lowercase().contains(text))
    };
    let index = wanted("sapphire").or_else(|| wanted("corundum"))?;
    Some(i32::try_from(index).unwrap_or(0))
}

/// The rough's crystal axis set, with its sentence, note and the Orientation Rule editor showing.
///
/// A 40 x 30 x 25 mm sapphire block for the whole library, at most two designs per layout, gets
/// its axis by Fit to Crystal Length and typed values, so a plan started afterwards is oriented
/// by it.
///
/// # Errors
///
/// The sapphire is missing, offers no axis, or the axis does not take.
pub(in crate::scenarios) fn axis_set(model: &RoughPlanModel<'_>) -> Result<(), String> {
    let sapphire =
        choose_sapphire(model).ok_or("the planner lists no sapphire and no corundum")?;
    model.set_material_index(sapphire);
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.set_max_designs(2);
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    pump(250);
    reach(
        "the rough offers a crystal axis",
        Duration::from_secs(10),
        || model.get_axis_available(),
    )?;
    model.invoke_axis_fit_length();
    reach("the crystal axis is set", Duration::from_secs(10), || {
        model.get_axis_set()
    })?;
    model.invoke_axis_edit(0, "25".into());
    pump(200);
    model.invoke_axis_edit(1, "30".into());
    // The axis panel is the second step of the left column: a closed step builds no controls.
    model.set_open_step(1);
    pump(300);
    Ok(())
}

/// The block planned with the axis set, the best layout and its first design selected: the
/// design card menu's "Orientation Rule..." entry is enabled only then. The name of that design.
///
/// # Errors
///
/// The axis could not be set, or the plan gave no layout.
pub(in crate::scenarios) fn design_selected_with_axis(model: &RoughPlanModel<'_>) -> Result<String, String> {
    axis_set(model)?;
    run_plan(model)?;
    let group = model
        .get_results()
        .row_data(0)
        .and_then(|layout| layout.groups.row_data(0))
        .ok_or("the plan's first layout names no design")?;
    model.invoke_select_result(0);
    model.invoke_select_group(0, 0);
    reach("the planned design is selected for its orientation rule", Duration::from_secs(5), || {
        model.get_selected_result() == 0 && model.get_design_rule_entry() == group.entry_id
    })?;
    Ok(group.name.to_string())
}

/// The block planned with the axis set, the best layout selected and its first stone locked: the
/// row says "Locked", and the next plan would cut the rest of the rough around it.
pub(super) fn stone_locked(app: &HarnessApp, model: &RoughPlanModel<'_>) -> Result<(), String> {
    axis_set(model)?;
    run_plan(model)?;
    model.invoke_select_result(0);
    // A selected design row enables the design card menu's "Orientation Rule..." entry.
    model.invoke_select_group(0, 0);
    pump(200);
    reach(
        "the selected layout lists its stones",
        Duration::from_secs(10),
        || model.get_stone_rows().row_count() > 0,
    )?;
    let stone = model
        .get_stone_rows()
        .row_data(0)
        .ok_or("the selected layout lists no stone to lock")?
        .stone;
    model.invoke_stone_action(stone, ACTION_LOCK, "".into());
    reach("the first stone is locked", Duration::from_secs(10), || {
        model
            .get_stone_rows()
            .row_data(0)
            .is_some_and(|row| row.locked)
    })?;
    // The stone rows sit in the layout's "Stones" fold, which is closed until it is pressed.
    press_to_show(
        app,
        SecondaryWindow::RoughPlanner,
        Control::named("Stones and the Crystal Axis"),
        "Unlock",
    )
}
