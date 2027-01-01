//! Preferences and help: the Simple | Advanced pill, the Preferences dialog, the Help menu and
//! its windows, and the command palette.

mod help;
mod palette;

pub use help::{open_context_help, open_manual, show_shortcuts};
pub use palette::choose_diagram_view;

use super::{
    control::Control,
    library,
    operator::{Operator, Pause},
    scroll::{self, Area},
    slider,
    table::{Route, Step, event, goal},
};
use crate::{
    FacetingMachineModel, PreferencesModel,
    harness_effects::route_rules::reading::{MachineRead, MachineStep, machine_fault},
};
use pleochroma_editor::guide::viewing_events::{
    GLOSSARY_SEARCHED, HIGH_CONTRAST_CHANGED, INTERFACE_MODE_CHANGED, PALETTE_OPENED,
    PREFERENCES_CLOSED, UI_SCALE_CHANGED,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(INTERFACE_MODE_CHANGED, switch_interface),
    event(HIGH_CONTRAST_CHANGED, high_contrast),
    event(UI_SCALE_CHANGED, interface_scale),
    event(PREFERENCES_CLOSED, close_preferences),
    event(GLOSSARY_SEARCHED, help::glossary),
    event(PALETTE_OPENED, palette::diagram_view),
    goal("Ui", filters_back).for_steps(&[("library-filters", "Put everything back")]),
    goal("Ui", larger_handles).for_steps(&[("prefs-larger-handles", "Switch it on")]),
];

/// Presses the half of the header's Simple | Advanced pill that is not on.
fn switch_interface(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let simple = op.ui().global::<PreferencesModel>().get_simple_mode();
    press_interface(op, simple)
}

/// Presses the pill's half for the Advanced interface (`advanced`) or the Simple one, and
/// checks that the mode followed.
///
/// # Errors
///
/// The half cannot be pressed, or the mode did not change to it.
pub fn press_interface(op: &mut dyn Operator, advanced: bool) -> Result<(), String> {
    let label = if advanced {
        "Advanced Interface"
    } else {
        "Simple Interface"
    };
    op.press(Control::named(label).role(AccessibleRole::RadioButton))?;
    if op.ui().global::<PreferencesModel>().get_simple_mode() == advanced {
        return Err("Interface Mode click did not change the checked mode".into());
    }
    op.credit("PreferencesModel.simple_mode_changed");
    Ok(())
}

/// The state the filters lesson waits for that no event reports: every filter back.
fn filters_back(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    library::put_filters_back(op)
}

/// The state the larger handles lesson waits for that no event reports: the switch on.
fn larger_handles(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    turn_larger_handles_on(op)
}

/// Opens Preferences with Ctrl+, unless it is open.
fn open_preferences(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let prefs = ui.global::<PreferencesModel>();
    if prefs.get_dialog_open() {
        return Ok(());
    }
    op.keys("Ctrl+,")?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || prefs.get_dialog_open()) {
        return Err("Ctrl+, did not open Preferences".into());
    }
    op.pause(Pause::Menu)
}

/// Brings `control` of the Preferences dialog into the list: the list is longer than the
/// dialog, and a row below its edge would take the click on the footer instead.
fn reveal_preference(op: &mut dyn Operator, control: Control<'_>) -> Result<(), String> {
    let area = Area::Element("PreferencesDialog::pref_scroll");
    scroll::reveal(op, control, area).map(|_| ())
}

/// Flips the Preferences switch whose label starts with `prefix`.
fn flip_switch(op: &mut dyn Operator, prefix: &str) -> Result<(), String> {
    let switch = Control::starting(prefix)
        .role(AccessibleRole::Checkbox)
        .inside_component("PreferencesDialog");
    reveal_preference(op, switch)?;
    op.press(switch)
}

/// Opens Preferences and flips High Contrast; the dialog stays open for the step's close.
fn high_contrast(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_preferences(op)?;
    let ui = op.ui();
    let prefs = ui.global::<PreferencesModel>();
    let old = prefs.get_high_contrast();
    flip_switch(op, "High Contrast")?;
    if prefs.get_high_contrast() == old {
        return Err("High Contrast switch did not change".into());
    }
    op.credit("PreferencesModel.high_contrast_changed");
    op.pause(Pause::Result)
}

/// Opens Preferences and turns Larger Handles on unless it already is; the dialog stays open
/// for the step's close.
fn turn_larger_handles_on(op: &mut dyn Operator) -> Result<(), String> {
    open_preferences(op)?;
    let ui = op.ui();
    let prefs = ui.global::<PreferencesModel>();
    if prefs.get_large_handles() {
        return Ok(());
    }
    flip_switch(op, "Larger Handles")?;
    if !prefs.get_large_handles() {
        return Err("Larger Handles switch did not turn on".into());
    }
    op.credit("PreferencesModel.large_handles_changed");
    op.pause(Pause::Result)
}

/// Opens Preferences and picks another Interface Scale: the first alternate value from
/// Automatic, else back to Automatic.
fn interface_scale(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_preferences(op)?;
    let ui = op.ui();
    let prefs = ui.global::<PreferencesModel>();
    let old = prefs.get_ui_scale_index();
    if prefs.get_ui_scale_options().row_count() < 2 {
        return Err("Interface Scale has no alternate value".into());
    }
    let combo = Control::named("Interface Scale")
        .role(AccessibleRole::Combobox)
        .inside_component("PreferencesDialog");
    reveal_preference(op, combo)?;
    op.press(combo)?;
    op.pause(Pause::Menu)?;
    let (key, presses, wanted) = if old == 0 {
        ("Down", 1, 1)
    } else {
        ("Up", old, 0)
    };
    for _ in 0..presses {
        op.keys(key)?;
    }
    op.keys("Return")?;
    if prefs.get_ui_scale_index() != wanted {
        return Err(format!(
            "Interface Scale reads position {} instead of {wanted}",
            prefs.get_ui_scale_index()
        ));
    }
    op.credit("PreferencesModel.ui_scale_changed");
    op.pause(Pause::Result)
}

/// Presses the pill `label` of the Faceting Machine section.
fn press_machine(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    let control = Control::named(label)
        .role(AccessibleRole::RadioButton)
        .inside_component("PreferencesDialog");
    reveal_preference(op, control)?;
    op.press(control)
}

/// Checks that the machine stands as `step` leaves it.
fn machine_is(op: &mut dyn Operator, step: MachineStep) -> Result<(), String> {
    let ui = op.ui();
    let machine = ui.global::<FacetingMachineModel>();
    let read = MachineRead {
        mast_mm: machine.get_mast_distance_mm(),
        sweep: machine.get_sweep_preset(),
    };
    if let Some(why) = machine_fault(step, read) {
        return Err(why.to_owned());
    }
    op.pause(Pause::Result)
}

/// Sets the Faceting Machine as the lesson asks: the mast to the side and along its slider,
/// back to the lap center, the wide sweep, then Done.
pub(super) fn faceting_machine(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    open_preferences(op)?;
    machine_is(op, MachineStep::Start)?;
    press_machine(op, "Mast to the Side")?;
    machine_is(op, MachineStep::SideMast)?;
    op.credit("FacetingMachineModel.value_changed");
    let from_mm = op
        .ui()
        .global::<FacetingMachineModel>()
        .get_mast_distance_mm();
    let mast = Control::named("Mast Position in Millimeters")
        .role(AccessibleRole::Slider)
        .inside_component("PreferencesDialog");
    reveal_preference(op, mast)?;
    slider::drag_to(op, mast, 0.8)?;
    machine_is(op, MachineStep::Slid { from_mm })?;
    press_machine(op, "Arm Points at the Lap Center")?;
    machine_is(op, MachineStep::CenterArm)?;
    press_machine(op, "Wide")?;
    machine_is(op, MachineStep::Wide)?;
    op.credit("FacetingMachineModel.sweep_preset_chosen");
    close_preferences(op, step)?;
    machine_is(op, MachineStep::Done)
}

/// Closes Preferences with its Done button, opening it first when it is not open.
fn close_preferences(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_preferences(op)?;
    op.press(Control::named("Done").inside_component("PreferencesDialog"))?;
    let ui = op.ui();
    let prefs = ui.global::<PreferencesModel>();
    if prefs.get_dialog_open() {
        return Err("Done did not close Preferences".into());
    }
    Ok(())
}
