//! The Retarget dialog (Shift and Optimize) and the Angle Sweep of one tier.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    palette_command, pick_in_open_list, scroll, show_editor, tier_angle, tier_is_at,
};
use crate::{
    EditorModel, RetargetModel, SweepModel, harness_lessons::start_angle::start_angle,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long an angle sweep may take.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
/// The 100-step Retarget search includes full candidate scores and validation.
const RETARGET_SEARCH_TIMEOUT: Duration = Duration::from_secs(300);
/// The pavilion main angle the sweep lesson takes over.
const SWEPT_PAVILION: f64 = 42.0;

/// The design's material as the Stone tab shows it.
fn material_is(ui: &crate::MainWindow, name: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    usize::try_from(editor.get_material_combo_index())
        .ok()
        .and_then(|at| editor.get_material_combo_options().row_data(at))
        .is_some_and(|option| option.as_str() == name)
}

/// Whether a retarget to quartz has already happened.
fn retargeted(op: &dyn Operator, step: Step<'_>) -> Result<bool, String> {
    let ui = op.ui();
    let start = start_angle(step.lesson, "Pavilion Main")?;
    Ok(material_is(&ui, "Quartz")
        && !ui.global::<RetargetModel>().get_is_open()
        && tier_angle(&ui, "Pavilion Main").is_some_and(|angle| (angle - start).abs() > 0.05))
}

/// Where the entry `name` is in a drop-down's options.
fn position(options: &ModelRc<SharedString>, name: &str) -> Result<i32, String> {
    options
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|at| i32::try_from(at).ok())
        .ok_or_else(|| format!("{name:?} is not offered"))
}

/// The Options body of the Retarget card. The modal backdrop also covers the editor's scroll views.
const OPTIONS: scroll::Area<'static> = scroll::Area::Element("RetargetDialog::options-scroll");
/// The fixed footer button is below the Options body.
const APPLY: Control<'static> = Control::named("Apply")
    .role(AccessibleRole::Button)
    .id("RetargetDialog::apply-button")
    .inside_component("RetargetDialog");

/// Sets the dialog's drop-down `label` from entry `current` to `wanted`.
fn choose(op: &mut dyn Operator, label: &str, current: i32, wanted: i32) -> Result<(), String> {
    if current == wanted {
        return Ok(());
    }
    let combo = Control::named(label)
        .role(AccessibleRole::Combobox)
        .inside_component("RetargetDialog");
    scroll::press(op, combo, OPTIONS)?;
    pick_in_open_list(op, current, wanted)
}

fn dialog_button(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    scroll::press(
        op,
        Control::named(label).inside_component("RetargetDialog"),
        OPTIONS,
    )
}

/// Opens Retarget and chooses Quartz as the target material.
fn open_for_quartz(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let retarget = ui.global::<RetargetModel>();
    if !retarget.get_is_open() {
        show_editor(op)?;
        op.press(Control::named("Retarget..."))?;
        op.wait_for("the Retarget dialog did not open", &mut || {
            retarget.get_is_open()
        })?;
    }
    let wanted = position(&retarget.get_material_options(), "Quartz")?;
    choose(
        op,
        "Target Material",
        retarget.get_target_material_index(),
        wanted,
    )?;
    op.wait_for("Target Material did not resolve to Quartz", &mut || {
        retarget.get_target_material_name().as_str() == "Quartz"
            && retarget.get_target_material_error().is_empty()
    })
}

/// Waits for the selected proposal to finish checking, then presses the enabled footer.
fn apply(op: &mut dyn Operator, start: f64) -> Result<(), String> {
    let ui = op.ui();
    let retarget = ui.global::<RetargetModel>();
    op.wait_for("the Retarget proposal check did not finish", &mut || {
        retarget.get_validity_state() >= 2 && !retarget.get_is_busy()
    })?;
    if retarget.get_validity_state() != 2 {
        return Err(format!(
            "the Retarget proposal is not valid: {}",
            retarget.get_validity_text()
        ));
    }
    let before = tier_angle(&ui, "Pavilion Main")
        .ok_or("Pavilion Main is missing before Retarget Apply")?;
    op.press(APPLY)?;
    op.wait_for("Retarget Apply did not close the dialog", &mut || {
        !retarget.get_is_open()
    })?;
    op.wait_for(
        "Retarget Apply did not set Quartz and change the Pavilion Main angle",
        &mut || {
            material_is(&ui, "Quartz")
                && tier_angle(&ui, "Pavilion Main")
                    .is_some_and(|angle| (angle - before).abs() > 0.05 && (angle - start).abs() > 0.05)
        },
    )?;
    op.credit("RetargetModel.apply");
    Ok(())
}

/// Retarget in Shift mode to quartz.
fn shift_to_quartz(op: &mut dyn Operator, start: f64) -> Result<(), String> {
    open_for_quartz(op)?;
    let ui = op.ui();
    let retarget = ui.global::<RetargetModel>();
    if retarget.get_mode_index() != 0 {
        dialog_button(op, "1. Shift")?;
    }
    if retarget.get_mode_index() != 0 {
        return Err("the Retarget Shift mode is not active".to_owned());
    }
    op.pause(Pause::Result)?;
    apply(op, start)
}

/// Presses the real Search control and waits for this search to finish.
fn search(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let retarget = ui.global::<RetargetModel>();
    op.wait_for("the Retarget geometry check did not finish", &mut || {
        retarget.get_validity_state() != 1 && !retarget.get_is_busy()
    })?;
    let was_done = retarget.get_search_done();
    let label = if was_done {
        "Search Again"
    } else {
        "Search for Better Angles"
    };
    dialog_button(op, label)?;
    if !retarget.get_is_busy() && (was_done || !retarget.get_search_done()) {
        return Err(format!(
            "the Retarget search did not start. Search: {:?}, target: {:?}",
            retarget.get_search_error(),
            retarget.get_target_material_error()
        ));
    }
    op.wait_within(
        RETARGET_SEARCH_TIMEOUT,
        "the Retarget search did not finish",
        &mut || !retarget.get_is_busy(),
    )?;
    if !retarget.get_search_done() || retarget.get_candidates().row_count() == 0 {
        return Err(format!(
            "the Retarget search finished without candidates: {} {}",
            retarget.get_search_error(),
            retarget.get_search_summary()
        ));
    }
    Ok(())
}

/// Retarget in Optimize mode to quartz: searches, picks the first candidate, applies.
fn optimize_to_quartz(op: &mut dyn Operator, start: f64) -> Result<(), String> {
    open_for_quartz(op)?;
    let ui = op.ui();
    let retarget = ui.global::<RetargetModel>();
    if retarget.get_mode_index() != 1 {
        dialog_button(op, "2. Optimize")?;
    }
    if retarget.get_mode_index() != 1 {
        return Err("the Retarget Optimize mode is not active".to_owned());
    }
    let balanced = position(&retarget.get_objective_options(), "Balanced")?;
    choose(op, "Objective", retarget.get_objective_index(), balanced)?;
    let range = position(&retarget.get_range_options(), "6 Degrees Either Side")?;
    choose(op, "Range", retarget.get_range_index(), range)?;
    let quick = position(&retarget.get_effort_options(), "Quick (100 Steps)")?;
    choose(op, "Effort", retarget.get_effort_index(), quick)?;
    if retarget.get_objective_index() != balanced
        || retarget.get_range_index() != range
        || retarget.get_effort_index() != quick
    {
        return Err("the Retarget search settings did not take".to_owned());
    }
    search(op)?;
    op.pause(Pause::Result)?;
    let first = retarget
        .get_candidates()
        .row_data(0)
        .ok_or("Retarget candidate 1 is missing")?;
    let prefix = format!("{}. {}, score ", first.rank, first.label);
    scroll::press(
        op,
        Control::starting(&prefix).inside_component("RetargetDialog"),
        OPTIONS,
    )?;
    if retarget.get_selected_candidate() != 0 {
        return Err("Retarget candidate 1 was not selected".to_owned());
    }
    apply(op, start)
}

/// The material step of the Retarget Shift lesson.
pub(super) fn shift_material(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if retargeted(op, step)? {
        return Ok(());
    }
    shift_to_quartz(op, start_angle(step.lesson, "Pavilion Main")?)
}

/// The material step of the Retarget Optimize lesson.
pub(super) fn optimize_material(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if retargeted(op, step)? {
        return Ok(());
    }
    optimize_to_quartz(op, start_angle(step.lesson, "Pavilion Main")?)
}

/// Opens the Angle Sweep from the command palette.
///
/// # Errors
///
/// The dialog does not open.
pub fn open_sweep(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let sweep = ui.global::<SweepModel>();
    if sweep.get_dialog_open() {
        return Ok(());
    }
    show_editor(op)?;
    palette_command(op, "Angle Sweep", "Angle Sweep...")?;
    op.wait_for("the Angle Sweep dialog did not open", &mut || {
        sweep.get_dialog_open()
    })
}

/// A control of the Angle Sweep dialog.
pub(super) const fn sweep_control(label: &str) -> Control<'_> {
    Control::named(label).inside_component("SweepDialog")
}

/// Sweeps Pavilion Main from 38 to 42 degrees, takes the 42 degree row and closes the dialog.
pub(super) fn sweep_pavilion_and_use(
    op: &mut dyn Operator,
    _: Step<'_>,
) -> Result<(), String> {
    let ui = op.ui();
    if tier_is_at(&ui, "Pavilion Main", SWEPT_PAVILION) {
        return Ok(());
    }
    open_sweep(op)?;
    let sweep = ui.global::<SweepModel>();
    let tier = sweep
        .get_tier_names()
        .iter()
        .position(|name| name.contains("Pavilion Main"))
        .and_then(|at| i32::try_from(at).ok())
        .ok_or("Pavilion Main is not offered for the Angle Sweep")?;
    let current = sweep.get_tier_index();
    if current != tier {
        op.press(sweep_control("Tier to Sweep"))?;
        pick_in_open_list(op, current, tier)?;
    }
    if sweep.get_tier_index() != tier {
        return Err("the Angle Sweep tier did not select Pavilion Main".to_owned());
    }
    for (label, value) in [
        ("From (degrees)", "38"),
        ("To (degrees)", "42"),
        ("Step (degrees)", "1"),
    ] {
        op.type_into(sweep_control(label).role(AccessibleRole::TextInput), value)?;
    }
    if sweep.get_from_text() != "38" || sweep.get_to_text() != "42" || sweep.get_step_text() != "1"
    {
        return Err("the Angle Sweep range did not read back as 38 to 42 by 1".to_owned());
    }
    op.press(sweep_control("Run Sweep"))?;
    op.wait_within(
        SEARCH_TIMEOUT,
        "the angle sweep did not complete in time",
        &mut || !sweep.get_running() && sweep.get_has_results(),
    )?;
    op.credit("SweepModel.run");
    op.pause(Pause::Result)?;
    let row = sweep
        .get_rows()
        .iter()
        .position(|row| row.angle.as_str() == "42.00")
        .and_then(|at| i32::try_from(at).ok())
        .ok_or("the Angle 42.00 row is not in the sweep results")?;
    scroll::reveal(
        op,
        Control::element("SweepTable::list"),
        scroll::Area::Dialog("SweepDialog"),
    )?;
    scroll::press(
        op,
        Control::starting("Angle 42.00")
            .role(AccessibleRole::ListItem)
            .inside_component("SweepTable"),
        scroll::Area::Element("SweepTable::list"),
    )?;
    if sweep.get_selected_row() != row {
        return Err("the Angle Sweep row click did not select 42.00".to_owned());
    }
    let use_label = sweep.get_use_label();
    op.press(sweep_control(&use_label))?;
    op.wait_for(
        &format!(
            "{:?} did not set Pavilion Main to 42 degrees",
            use_label.as_str()
        ),
        &mut || tier_is_at(&ui, "Pavilion Main", SWEPT_PAVILION),
    )?;
    op.credit("SweepModel.use_selected");
    op.press(sweep_control("Close"))?;
    op.wait_for("the Angle Sweep Close did not close the dialog", &mut || {
        !sweep.get_dialog_open()
    })
}
