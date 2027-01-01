//! The Surface Finish of a tier, in the inspector's Tier tab.

use crate::{
    SurfaceModel,
    harness_effects::route_rules::grade_row,
    harness_routes::{
        control::Control,
        cutting,
        operator::{Operator, Pause},
        slider::drag_to,
        scroll::{self, Area},
        solving::{open_inspector_tab, pick_in_open_list},
        table::Step,
    },
};
use pleochroma_cut_core::SurfaceGrade;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The inspector's Surface Finish list.
const GRADE_LIST: &str = "Surface Finish Grade of This Tier";

/// Selects the tier `name` and shows its form.
fn show_tier(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    cutting::select_tier(op, name)?;
    open_inspector_tab(op, 0)
}

/// Picks the grade `grade` for the tier `name` in its Surface Finish list.
fn set_grade(op: &mut dyn Operator, name: &str, grade: SurfaceGrade) -> Result<(), String> {
    show_tier(op, name)?;
    let ui = op.ui();
    let model = ui.global::<SurfaceModel>();
    let names: Vec<String> = model
        .get_grade_names()
        .iter()
        .map(|entry| entry.to_string())
        .collect();
    let row = grade_row(&names, grade)?;
    let list = Control::named(GRADE_LIST)
        .role(AccessibleRole::Combobox)
        .inside_component("SurfaceFinishSection");
    let previous = model.get_tier_grade();
    if previous == row {
        return Ok(());
    }
    scroll::press(op, list, Area::Inspector(None))?;
    op.pause(Pause::Menu)?;
    let choices = Control::component("ListItem");
    if !op.shows(choices) {
        return Err("the Surface Finish list did not open".to_owned());
    }
    pick_in_open_list(op, previous, row)?;
    op.wait_for("the Surface Finish list did not take the grade", &mut || {
        model.get_tier_grade() == row
    })?;
    op.credit("SurfaceModel.grade_chosen");
    op.pause(Pause::Result)
}

/// Gives the pavilion the Ground (Fine) grade, which has no scratch direction, and back.
pub(in crate::harness_routes) fn ground_and_back(
    op: &mut dyn Operator,
    _: Step<'_>,
) -> Result<(), String> {
    const KEPT: &str = "Ground (Fine) kept the boxes for the scratch direction";
    let custom_angle = Control::named("Custom Scratch Angle").role(AccessibleRole::Checkbox);
    set_grade(op, "Pavilion Main", SurfaceGrade::GroundFine)?;
    let ui = op.ui();
    let model = ui.global::<SurfaceModel>();
    op.wait_for(KEPT, &mut || !model.get_directional())?;
    if op.shows(custom_angle) || op.shows(Control::named("No Sweep")) {
        return Err(KEPT.to_owned());
    }
    op.pause(Pause::Result)?;
    set_grade(op, "Pavilion Main", SurfaceGrade::Prepolish)?;
    scroll::reveal(op, custom_angle, Area::Inspector(None))?;
    Ok(())
}

pub(super) fn crown_commercial(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    set_grade(op, "Crown Main", SurfaceGrade::Commercial)
}

pub(super) fn crown_prepolish(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    set_grade(op, "Crown Main", SurfaceGrade::Prepolish)
}

pub(super) fn crown_ideal(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    set_grade(op, "Crown Main", SurfaceGrade::Ideal)
}

pub(super) fn pavilion_prepolish(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    set_grade(op, "Pavilion Main", SurfaceGrade::Prepolish)
}

/// Ticks Custom Angle for the Pavilion Main and drags the Angle slider it shows.
pub(super) fn pavilion_custom_angle(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_tier(op, "Pavilion Main")?;
    let ui = op.ui();
    let model = ui.global::<SurfaceModel>();
    if !model.get_use_angle() {
        scroll::press(
            op,
            Control::named("Custom Scratch Angle").role(AccessibleRole::Checkbox),
            Area::Inspector(None),
        )?;
        op.wait_for("Custom Angle was not ticked", &mut || model.get_use_angle())?;
        op.pause(Pause::Result)?;
    }
    let before = model.get_angle_deg();
    let slider = Control::named("Scratch Angle in Degrees").role(AccessibleRole::Slider);
    scroll::reveal(op, slider, Area::Inspector(None))?;
    // The far side of the middle, so that the scratches visibly turn.
    drag_to(op, slider, if before < 90.0 { 0.75 } else { 0.25 })?;
    op.wait_for("the Angle drag did not change the angle", &mut || {
        (model.get_angle_deg() - before).abs() > 1.0
    })?;
    op.credit("SurfaceModel.controls_changed");
    op.pause(Pause::Result)
}
