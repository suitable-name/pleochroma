//! The Crystal Axis: the Solid view's toggle, the Stone tab's Crystal Axis section and the drag
//! handle over the stone.

use super::panel::{self, STONE};
use crate::{
    CrystalAxisModel, SettingsModel,
    harness_effects::route_rules::{
        reading::{approximate_note, doubling_followed},
        solving::{CancelledDrag, DragFault, axis_turned, cancel_fault},
    },
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        scroll::{self, Area},
        table::Step,
    },
    harness_support::verdicts::expected_axis_preset,
};
use pleochroma_editor::crystal_axis::SECOND_AXIS_NOTE;
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};
use uiprobe::AccessibleRole;

/// The line under the title of the CRYSTAL AXIS card over the picture, which starts like its
/// Doubling row.
const AXIS_CARD_SUBTITLE: &str = "Doubling in this view";

/// How long one look at the figures over the picture waits before the next.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// The component of the Stone tab's Crystal Axis section.
const SECTION: &str = "CrystalAxisSection";

/// The bit of the Crystal Axis card in `ParametersModel.stone_folds`.
const FOLD: i32 = 1;

/// The lesson whose Set for This Stone step also turns the axis through the table.
const SILK_LESSON: &str = "materials-silk-sapphire";

/// How far, in logical pixels, the handle is dragged to the right and down.
const DRAG: (f32, f32) = (70.0, 50.0);

/// How long the axis has to turn while the handle is held.
const TURNED: Duration = Duration::from_secs(5);

/// The stone's own tilt and azimuth, in degrees.
fn angles(settings: &SettingsModel<'_>) -> (f32, f32) {
    (
        settings.get_c_axis_tilt_deg(),
        settings.get_c_axis_azimuth_deg(),
    )
}

/// Brings the Stone tab's Crystal Axis card up, open.
fn section(op: &mut dyn Operator) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    panel::open_fold(op, "Crystal Axis", FOLD)
}

/// Presses the segment `label` of the section.
fn press_segment(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    section(op)?;
    panel::press_in_panel(
        op,
        Control::named(label)
            .role(AccessibleRole::RadioButton)
            .inside_component(SECTION),
    )
}

/// Presses Set for This Stone and waits for the stone to have an axis of its own.
fn take_own_axis(op: &mut dyn Operator) -> Result<(), String> {
    press_segment(op, "Set for This Stone")?;
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || settings.get_c_axis_override_enabled()) {
        op.credit("SettingsModel.c_axis_override_changed");
        Ok(())
    } else {
        Err("Set for This Stone did not give the stone an axis of its own".into())
    }
}

/// [`take_own_axis`], unless the stone has its own axis already.
fn ensure_own_axis(op: &mut dyn Operator) -> Result<(), String> {
    if op
        .ui()
        .global::<SettingsModel>()
        .get_c_axis_override_enabled()
    {
        return Ok(());
    }
    take_own_axis(op)
}

/// The Set for This Stone step. The silk lesson's step also asks for Through the Table.
pub(super) fn set_for_stone(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if op
        .ui()
        .global::<SettingsModel>()
        .get_c_axis_override_enabled()
    {
        return Err("the stone has an axis of its own before the lesson sets one".into());
    }
    take_own_axis(op)?;
    if step.lesson == SILK_LESSON {
        preset(op, "Through the Table")?;
    }
    Ok(())
}

/// Set for This Stone (where needed), then As Material.
pub(super) fn as_material(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    ensure_own_axis(op)?;
    press_segment(op, "As Material")?;
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || !settings.get_c_axis_override_enabled()) {
        op.credit("SettingsModel.c_axis_override_changed");
        Ok(())
    } else {
        Err("As Material did not hand the axis back to the material".into())
    }
}

/// The values of `CrystalAxisModel.active_preset` that light up for the preset `label`.
fn lit_values(op: &dyn Operator, label: &str) -> Result<Vec<i32>, String> {
    let ui = op.ui();
    let names: Vec<String> = ui
        .global::<CrystalAxisModel>()
        .get_color_preset_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let own = expected_axis_preset(label, &names)
        .ok_or_else(|| format!("the preset {label:?} is not one the Crystal Axis section lists"))?;
    let mut lit = vec![own];
    // The card lights the first preset in display order that matches: on a stone whose width
    // runs along In the Table Plane, that one.
    if label == "Along the Width" {
        lit.extend(expected_axis_preset("In the Table Plane", &names));
    }
    Ok(lit)
}

/// Presses the preset button `label` and waits for it to light up.
fn preset(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    section(op)?;
    panel::press_in_panel(
        op,
        Control::named(label)
            .role(AccessibleRole::Button)
            .inside_component(SECTION),
    )?;
    let lit = lit_values(op, label)?;
    let ui = op.ui();
    let model = ui.global::<CrystalAxisModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || lit.contains(&model.get_active_preset())) {
        if matches!(
            label,
            "Through the Table" | "In the Table Plane" | "Along the Width"
        ) {
            op.credit("CrystalAxisModel.geometry_preset_chosen");
        } else {
            op.credit("CrystalAxisModel.color_preset_chosen");
        }
        Ok(())
    } else {
        Err(format!(
            "the preset {label:?} did not light up (it reads {})",
            model.get_active_preset()
        ))
    }
}

pub(super) fn through_table(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    preset(op, "Through the Table")
}

pub(super) fn in_table_plane(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    preset(op, "In the Table Plane")
}

pub(super) fn along_width(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    preset(op, "Along the Width")
}

pub(super) fn best_blue(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    preset(op, "Best Blue Face-Up")
}

pub(super) fn violet(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    preset(op, "Violet Face-Up")
}

/// Whether the stone's own axis lies flat in the table plane at one of `azimuths` degrees.
fn lies_flat(op: &dyn Operator, azimuths: &[f32]) -> bool {
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    settings.get_c_axis_override_enabled()
        && (89.5..=90.0).contains(&settings.get_c_axis_tilt_deg())
        && azimuths.contains(&settings.get_c_axis_azimuth_deg().round())
}

/// The check of the In the Table Plane step: the preset is pressed unless the axis lies there.
pub(super) fn flat_at_zero(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    if !lies_flat(op, &[0.0]) {
        preset(op, "In the Table Plane")?;
    }
    if lies_flat(op, &[0.0]) {
        Ok(())
    } else {
        Err("In the Table Plane did not lay the axis at 90 degrees of tilt and 0 of azimuth".into())
    }
}

/// The check of the Along the Width step: the preset is pressed unless the axis lies across.
pub(super) fn flat_across(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    const ACROSS: [f32; 3] = [0.0, 180.0, 360.0];
    if !lies_flat(op, &ACROSS) {
        preset(op, "Along the Width")?;
    }
    if lies_flat(op, &ACROSS) {
        Ok(())
    } else {
        Err("Along the Width did not lay the axis across the girdle".into())
    }
}

/// Turns the flat axis a quarter turn with the Azimuth slider.
pub(super) fn flat_lengthwise(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    if !settings.get_c_axis_override_enabled()
        || !(89.5..=90.0).contains(&settings.get_c_axis_tilt_deg())
    {
        preset(op, "In the Table Plane")?;
    }
    section(op)?;
    panel::set_slider(op, "Crystal Axis Azimuth in Degrees", 360.0, 90.0, &|| {
        settings.get_c_axis_azimuth_deg()
    })?;
    if lies_flat(op, &[90.0]) {
        op.credit("SettingsModel.c_axis_angles_changed");
        Ok(())
    } else {
        Err(format!(
            "expected the stone's Tilt and Azimuth at 90 degrees, got {} and {}",
            settings.get_c_axis_tilt_deg(),
            settings.get_c_axis_azimuth_deg()
        ))
    }
}

/// What the row of the figures over the picture that starts with `start` reads now.
fn figure_row(op: &mut dyn Operator, start: &str) -> Option<String> {
    let row = Control::starting(start)
        .role(AccessibleRole::Text)
        .inside_component("EditFigures");
    op.find(row)
        .into_iter()
        .map(|found| found.label)
        .find(|label| label != AXIS_CARD_SUBTITLE)
}

/// Looks again and again until `read` answers or the route's time is over; `what` is the error.
fn look_until<T>(
    op: &mut dyn Operator,
    what: &str,
    mut read: impl FnMut(&mut dyn Operator) -> Option<T>,
) -> Result<T, String> {
    let limit = op.timeout();
    let started = Instant::now();
    loop {
        if let Some(seen) = read(op) {
            return Ok(seen);
        }
        if started.elapsed() >= limit {
            return Err(what.to_owned());
        }
        op.wait(LOOK_AGAIN, &mut || false);
    }
}

/// Opens the figures card over the picture and watches the Doubling while the axis goes into
/// the table plane.
pub(in crate::harness_routes) fn read_doubling(
    op: &mut dyn Operator,
    _: Step<'_>,
) -> Result<(), String> {
    let fold = Control::named("Show Figures").inside_component("EditFigures");
    if op.shows(fold) {
        op.press(fold)?;
        op.pause(Pause::Menu)?;
    }
    let old = look_until(op, "the figures over the picture show no Doubling", |op| {
        figure_row(op, "Doubling ")
    })?;
    op.pause(Pause::Result)?;
    preset(op, "In the Table Plane")?;
    look_until(
        op,
        "Doubling did not follow the axis into the table plane",
        |op| {
            let axis = figure_row(op, "Axis ")?;
            let doubling = figure_row(op, "Doubling")?;
            doubling_followed(&old, &axis, &doubling).then_some(())
        },
    )
}

/// Turns the Tourmaline axis along the table, then across the width.
pub(in crate::harness_routes) fn compare_axis_turns(
    op: &mut dyn Operator,
    step: Step<'_>,
) -> Result<(), String> {
    flat_lengthwise(op, step)?;
    op.pause(Pause::Result)?;
    flat_across(op, step)?;
    op.pause(Pause::Result)
}

/// Clicks Not Set under Second Axis, shows the note about the approximate color and sets the
/// axis again with Violet Face-Up.
pub(in crate::harness_routes) fn show_second_axis_note(
    op: &mut dyn Operator,
    _: Step<'_>,
) -> Result<(), String> {
    press_segment(op, "Not Set")?;
    let ui = op.ui();
    let model = ui.global::<CrystalAxisModel>();
    op.wait_for(
        "Not Set did not bring the note about the approximate color",
        &mut || approximate_note(model.get_second_set(), &model.get_note()),
    )?;
    scroll::reveal(
        op,
        Control::named(SECOND_AXIS_NOTE).role(AccessibleRole::Text),
        Area::FirstIn(panel::PANEL),
    )?;
    op.pause(Pause::Result)?;
    preset(op, "Violet Face-Up")?;
    op.wait_for("Violet Face-Up did not set the Second Axis again", &mut || {
        model.get_second_set()
    })
}

/// Set for This Stone (where needed), the Second Axis switch and a drag of its Turn slider.
pub(super) fn second_axis(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    turn_second_axis(op)
}

/// [`second_axis`], for the routes that need a Second Axis on the way to another result.
pub(super) fn turn_second_axis(op: &mut dyn Operator) -> Result<(), String> {
    ensure_own_axis(op)?;
    let ui = op.ui();
    let model = ui.global::<CrystalAxisModel>();
    if !model.get_biaxial() {
        return Err("the material is not biaxial, so there is no Second Axis".into());
    }
    if !model.get_second_set() {
        press_segment(op, "Set")?;
        let limit = op.timeout();
        if !op.wait(limit, &mut || model.get_second_set()) {
            return Err("the Second Axis switch did not turn on".into());
        }
    }
    section(op)?;
    let before = model.get_second_deg();
    let fraction = if before > 90.0 { -0.3 } else { 0.3 };
    panel::drag_slider_by(op, "Second Axis Turn in Degrees", fraction)?;
    if (model.get_second_deg() - before).abs() < 0.5 {
        return Err("dragging the Turn slider did not change the Second Axis".into());
    }
    op.credit("CrystalAxisModel.second_axis_changed");
    Ok(())
}

/// Presses the Solid view's Crystal Axis toggle: on the toolbar, or in the Show menu of a
/// narrow view, which is closed again.
fn toggle_axis(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let model = ui.global::<CrystalAxisModel>();
    let before = model.get_show_axis();
    let toggle = Control::named("Crystal Axis")
        .role(AccessibleRole::Button)
        .inside_component("SolidViewportToolbar");
    let menu = Control::named("Show Overlays");
    let entry = Control::named("Crystal Axis").inside_labelled("Show Menu");
    let folded = !op.shows(toggle);
    if folded {
        op.press(menu)?;
        op.pause(Pause::Menu)?;
    }
    op.press(if folded { entry } else { toggle })?;
    // The open menu takes every press outside itself, so a press on its button closes it.
    if folded && op.shows(entry) {
        op.press(menu)?;
    }
    if model.get_show_axis() == before {
        return Err("pressing the Crystal Axis toggle did not show or hide the line".into());
    }
    op.credit("CrystalAxisModel.show_axis_toggled");
    Ok(())
}

/// Shows the Crystal Axis line; a line that is showing already is pressed twice, as the lesson
/// says.
pub(super) fn show_axis(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    let model = ui.global::<CrystalAxisModel>();
    if model.get_show_axis() {
        toggle_axis(op)?;
    }
    toggle_axis(op)?;
    if model.get_show_axis() {
        Ok(())
    } else {
        Err("the Crystal Axis line is not shown".into())
    }
}

/// The tip of the axis handle in the main window.
fn handle_tip(op: &mut dyn Operator) -> Result<(f32, f32), String> {
    op.design_place()?;
    let ui = op.ui();
    let model = ui.global::<CrystalAxisModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || model.get_overlay_visible()) {
        return Err("the Crystal Axis is not drawn over the stone".into());
    }
    let area = op
        .rect(Control::element("SolidViewportView::drag_area"))
        .ok_or("the Solid viewport's pointer surface is missing")?;
    Ok((
        area.x + model.get_axis_tip_x(),
        area.y + model.get_axis_tip_y(),
    ))
}

/// Drags the handle and lets go.
pub(super) fn drag_handle(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let start = handle_tip(op)?;
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    let before = angles(&settings);
    op.drag(None, start, (start.0 + DRAG.0, start.1 + DRAG.1))?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        settings.get_c_axis_override_enabled() && axis_turned(before, angles(&settings))
    }) {
        op.credit("CrystalAxisModel.drag_end");
        Ok(())
    } else {
        Err("dragging the handle did not turn the axis".into())
    }
}

/// Drags the handle and presses Escape before letting go, which puts the axis back.
pub(super) fn cancel_drag(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let start = handle_tip(op)?;
    let end = (start.0 + DRAG.0, start.1 + DRAG.1);
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    let model = ui.global::<CrystalAxisModel>();
    let own = settings.get_c_axis_override_enabled();
    let before = angles(&settings);
    op.pointer_down(None, start)?;
    let grabbed = model.get_dragging();
    let glided = op.glide(None, start, end);
    let changed = grabbed
        && glided.is_ok()
        && op.wait(TURNED, &mut || axis_turned(before, angles(&settings)));
    let escaped = op.keys("Escape");
    op.pointer_up(None, end)?;
    glided?;
    escaped?;
    let limit = op.timeout();
    let back = grabbed
        && changed
        && op.wait(limit, &mut || {
            !model.get_dragging()
                && settings.get_c_axis_override_enabled() == own
                && !axis_turned(before, angles(&settings))
        });
    match cancel_fault(CancelledDrag {
        grabbed,
        changed,
        back,
    }) {
        None => {
            op.credit("CrystalAxisModel.drag_cancel");
            Ok(())
        }
        Some(DragFault::NotGrabbed) => Err("the press did not grab the axis handle".into()),
        Some(DragFault::NothingChanged) => Err(
            "dragging the handle did not turn the axis, so Escape had nothing to take back".into(),
        ),
        Some(DragFault::NotBack) => Err("Escape did not put the axis back".into()),
    }
}
