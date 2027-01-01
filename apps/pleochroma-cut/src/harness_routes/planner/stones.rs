//! The Rough Planner's crystal axis and the stone rows of a layout (the lesson that overrides
//! one stone's orientation).

use super::{
    PLANNER, STEPS, button, in_planner, model_block, open_planner, open_step, planner, radio,
    results::{LIST, click_design_card},
    wait_shown,
};
use crate::{
    RoughPlanModel,
    harness_effects::route_rules::note_refusal,
    harness_privacy::Said,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        receipt::wait_reported,
        scroll,
        table::Step,
    },
    harness_support,
};
use pleochroma_editor::guide::viewing_events::ROUGH_AXIS_SET;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The reason the lesson gives for the stone it overrides.
const REASON: &str = "avoids the crack";

/// The material of the rough in the lesson.
const MATERIAL: &str = "Sapphire";

/// Opens the choices of the orientation rule with Change and folds them with Done.
pub(in crate::harness_routes) fn read_the_rule(
    op: &mut dyn Operator,
    _: Step<'_>,
) -> Result<(), String> {
    let choice = radio("Material Default");
    open_step(op, 1)?;
    scroll::press(op, button("Change the Orientation Rule"), STEPS)?;
    wait_shown(op, choice, true, "Change did not open the orientation rule")?;
    op.pause(Pause::Result)?;
    scroll::press(op, button("Done with the Orientation Rule"), STEPS)?;
    wait_shown(
        op,
        choice,
        false,
        "Done did not fold the orientation rule away",
    )
}

/// A control of the first stone row.
const fn in_row(label: &str, role: AccessibleRole) -> Control<'_> {
    in_planner(label, role).inside_component("StoneRowItem")
}

/// Where `name` is in the planner's Material list, whose entries read "name (SG gravity)".
fn material_row(names: impl Iterator<Item = slint::SharedString>, name: &str) -> Option<i32> {
    names
        .enumerate()
        .find(|(_, candidate)| {
            candidate.as_str() == name
                || candidate
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with(" (SG "))
        })
        .and_then(|(at, _)| i32::try_from(at).ok())
}

/// Picks `name` in the Material of the Rough list with the keys, as with the list open.
fn choose_material(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    open_step(op, 0)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let materials = model.get_materials();
    let wanted = material_row(materials.iter(), name)
        .ok_or_else(|| format!("{name} is not in the planner's Material list"))?;
    let current = model.get_material_index();
    if current != wanted {
        scroll::press(
            op,
            in_planner("Material of the Rough", AccessibleRole::Combobox),
            STEPS,
        )?;
        op.pause(Pause::Menu)?;
        let key = if wanted > current { "Down" } else { "Up" };
        for _ in 0..wanted.abs_diff(current) {
            op.keys_in(Some(PLANNER), key)?;
        }
        op.keys_in(Some(PLANNER), "Return")?;
    }
    op.wait_for("the Material list did not select the material", &mut || {
        model.get_material_index() == wanted
    })
}

/// Models the lesson's block of Sapphire and marks its crystal axis as known.
pub(super) fn axis_known(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_planner(op)?;
    model_block(op)?;
    choose_material(op, MATERIAL)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    op.wait_for(
        "the material gives the rough no Crystal Axis step",
        &mut || model.get_axis_available(),
    )?;
    open_step(op, 1)?;
    scroll::press(op, radio("Known"), STEPS)?;
    op.wait_for("Known did not give the rough a crystal axis", &mut || {
        model.get_axis_set()
    })?;
    op.credit("RoughPlanModel.axis_make_set");
    op.pause(Pause::Result)
}

/// Finds the axis from the crystal's length.
pub(super) fn axis_set(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_step(op, 1)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    // Find the Axis is a menu: the button opens it and the entry does the fitting.
    scroll::press(op, button("Find the Axis"), STEPS)?;
    op.pause(Pause::Menu)?;
    let before = harness_support::tutorial_event_count(ROUGH_AXIS_SET);
    let note = (model.get_axis_note(), model.get_axis_note_level());
    op.press(button("Fit to Crystal Length"))?;
    wait_reported(
        op,
        ROUGH_AXIS_SET,
        before,
        "Fit to Crystal Length",
        &mut || {
            let now = model.get_axis_note();
            let level = model.get_axis_note_level();
            note_refusal((note.0.as_str(), note.1), (now.as_str(), level))
                .and_then(|text| Said::new("the planner's note", text))
        },
    )?;
    op.credit("RoughPlanModel.axis_fit_length");
    op.pause(Pause::Result)
}

/// Brings up the stone rows of the selected layout: a layout and a design are picked when the
/// layout lists none yet, then the "Stones and the Crystal Axis" fold is opened.
fn show_stone_rows(op: &mut dyn Operator) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if model.get_stone_rows().row_count() == 0 {
        let rank = model
            .get_results()
            .row_data(0)
            .ok_or("there is no layout with stones")?
            .rank;
        let head = format!("Layout {rank}:");
        scroll::press(
            op,
            Control::starting(&head)
                .role(AccessibleRole::ListItem)
                .in_window(PLANNER),
            LIST,
        )?;
        let timeout = op.timeout();
        op.wait(timeout, &mut || model.get_selected_result() == 0);
        if model.get_stone_rows().row_count() == 0 {
            click_design_card(op)?;
        }
        op.wait_for("the selected layout lists no stone", &mut || {
            model.get_stone_rows().row_count() > 0
        })?;
    }
    if !op.shows(in_row("Reason", AccessibleRole::TextInput)) {
        scroll::press(op, button("Stones and the Crystal Axis"), LIST)?;
        op.pause(Pause::Menu)?;
    }
    scroll::reveal(op, in_row("Reason", AccessibleRole::TextInput), LIST).map(|_| ())
}

/// Gives the first stone another pose, where its row offers one, and a reason.
pub(super) fn reason_given(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_stone_rows(op)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let pose = in_row("2", AccessibleRole::RadioButton);
    if op.shows(pose) {
        scroll::press(op, pose, LIST)?;
        op.pause(Pause::Result)?;
    }
    scroll::type_into(
        op,
        in_row("Reason", AccessibleRole::TextInput),
        LIST,
        REASON,
    )?;
    op.keys_in(Some(PLANNER), "Return")?;
    op.wait_for("the stone row did not keep its reason", &mut || {
        model
            .get_stone_rows()
            .row_data(0)
            .is_some_and(|row| row.reason.as_str() == REASON)
    })?;
    op.credit("RoughPlanModel.stone_action");
    op.pause(Pause::Result)
}

/// Locks the first stone.
pub(super) fn locked(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_stone_rows(op)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    scroll::press(op, in_row("Lock", AccessibleRole::Button), LIST)?;
    op.wait_for("Lock did not lock the stone", &mut || {
        model
            .get_stone_rows()
            .row_data(0)
            .is_some_and(|row| row.locked)
    })?;
    op.credit("RoughPlanModel.stone_action");
    op.pause(Pause::Result)
}
