//! The Material Editor: opening it from the Stone tab and saving the lessons' materials.

use crate::harness_routes::lists::pick_entry;
use crate::{
    BodyColorEditorModel, EditorModel, ViewportModel,
    harness_support,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        slider::drag_to,
        scroll::{self, Area},
        stone::panel::{self, STONE},
        table::Step,
    },
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The editor's component.
const DIALOG: &str = "MaterialEditorDialog";

/// The scrolling body between the editor's header and its footer buttons.
const BODY: Area<'static> = Area::Dialog(DIALOG);

/// The Refractive Index slider of the Simple curve, its target and its range and step.
const INDEX: Curve = Curve {
    label: "Refractive Index (nd):",
    target: 1.8,
    lower: 1.3,
    upper: 3.2,
    step: 0.001,
};

/// The Dispersion slider of the Simple curve.
const DISPERSION: Curve = Curve {
    label: "Dispersion (Fire \u{394}nF-C):",
    target: 0.01,
    lower: 0.0,
    upper: 0.21,
    step: 0.0005,
};

/// A slider of the Simple curve.
struct Curve {
    label: &'static str,
    target: f32,
    lower: f32,
    upper: f32,
    step: f32,
}

/// The button `label` of the editor.
const fn button(label: &str) -> Control<'_> {
    Control::named(label)
        .role(AccessibleRole::Button)
        .inside_component(DIALOG)
}

/// The text field `label` of the editor.
const fn field(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::TextInput)
}

/// The drop-down `label` of the editor.
const fn combo(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::Combobox)
}

/// Opens the Material Editor through the Stone tab's Material Menu, unless it is open.
pub(super) fn open(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let viewport = ui.global::<ViewportModel>();
    if viewport.get_material_editor_open() {
        return Ok(());
    }
    panel::show_tab(op, STONE)?;
    panel::press_in_panel(
        op,
        Control::named("Material Menu")
            .role(AccessibleRole::Button)
            .inside_component(panel::PANEL),
    )?;
    op.pause(Pause::Menu)?;
    op.press(Control::named("New/Edit Material...").role(AccessibleRole::Button))?;
    op.wait_for("the Material Editor did not open", &mut || {
        viewport.get_material_editor_open()
    })?;
    op.pause(Pause::Menu)
}

/// Presses the footer button `label`, which saves or closes, and waits for the editor to close.
pub(super) fn close_with(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    let ui = op.ui();
    let viewport = ui.global::<ViewportModel>();
    op.press(button(label))?;
    op.wait_for("the Material Editor did not close", &mut || {
        !viewport.get_material_editor_open()
    })?;
    op.pause(Pause::Result)
}

/// Presses `control` in the editor's body.
pub(super) fn press_in_body(op: &mut dyn Operator, control: Control<'_>) -> Result<(), String> {
    scroll::press(op, control, BODY)
}

/// Types the material's name.
fn name_it(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    scroll::type_into(op, field("Material Name"), BODY, name)
}

/// The number a field or slider of the editor shows.
fn number(value: Option<&str>, what: &str) -> Result<f32, String> {
    value
        .and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("{what} shows no number: {value:?}"))
}

/// Drags one Simple curve slider to its target.
fn drag_curve(op: &mut dyn Operator, curve: &Curve) -> Result<(), String> {
    let slider = Control::named(curve.label).role(AccessibleRole::Slider);
    let found = scroll::reveal(op, slider, BODY)?;
    let before = number(found.value.as_deref(), curve.label)?;
    let fraction = (curve.target - curve.lower) / (curve.upper - curve.lower);
    drag_to(op, slider, fraction)?;
    let value = op
        .find(slider)
        .into_iter()
        .next()
        .and_then(|found| found.value);
    let after = number(value.as_deref(), curve.label)?;
    if (after - before).abs() < curve.step / 2.0 || (after - curve.target).abs() > curve.step {
        return Err(format!(
            "{} drag did not read back near {}: before={before}, after={after}",
            curve.label, curve.target
        ));
    }
    op.pause(Pause::Result)
}

/// A material with a refractive index and a dispersion set with the Simple curve's sliders.
pub(super) fn glass(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    const NAME: &str = "Tutorial glass";
    let before = harness_support::editor_design().ok_or("the lesson has no design to keep")?.material;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let listed = || {
        editor.get_material_combo_options().iter().filter(|option| option.as_str() == NAME).count()
    };
    if listed() != 0 {
        return Err("Tutorial glass was already in the Material list before Save".into());
    }
    open(op)?;
    if !op.shows(Control::named(INDEX.label).role(AccessibleRole::Slider)) {
        press_in_body(
            op,
            Control::named("Simple").inside_component("MaterialDispersionCoefficients"),
        )?;
    }
    name_it(op, NAME)?;
    drag_curve(op, &INDEX)?;
    drag_curve(op, &DISPERSION)?;
    close_with(op, "Save")?;
    op.wait_for("Save did not add exactly one Tutorial glass to the Material list",
        &mut || listed() == 1)?;
    if !harness_support::editor_design().is_some_and(|design| design.material == before) {
        return Err("Save changed the design's material before the lesson picked it".into());
    }
    op.credit("ViewportModel.save_custom_material");
    Ok(())
}

/// A material with a color made with Pick..., which a Color Pattern needs.
pub(super) fn tourmaline(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open(op)?;
    name_it(op, "Tutorial tourmaline")?;
    press_in_body(op, button("Pick..."))?;
    let ui = op.ui();
    let color = ui.global::<BodyColorEditorModel>();
    op.wait_for("the picked color was not matched", &mut || {
        color.get_has_solution() && !color.get_busy()
    })?;
    op.pause(Pause::Result)?;
    press_in_body(op, button("Apply Color"))?;
    op.pause(Pause::Menu)?;
    close_with(op, "Save & Apply")?;
    op.credit("ViewportModel.save_custom_material");
    Ok(())
}

/// Changes the number in the first field starting with `label` by `by`.
fn nudge(op: &mut dyn Operator, label: &str, by: f32) -> Result<(), String> {
    let control = Control::starting(label).role(AccessibleRole::TextInput);
    let found = scroll::reveal(op, control, BODY)?;
    let old = number(found.value.as_deref(), label)?;
    op.type_into(control, &format!("{:.7}", old + by))?;
    op.pause(Pause::Result)
}

/// A material of its own curve per axis: the Sapphire template, the Curves switch and one
/// changed coefficient.
fn axis_curves(op: &mut dyn Operator) -> Result<(), String> {
    open(op)?;
    let preset = combo("Preset Template").inside_component(DIALOG);
    scroll::reveal(op, preset, BODY)?;
    pick_entry(op, preset, "Sapphire")?;
    for (control, expected) in [
        (preset, "Sapphire"),
        (field("Material Name").inside_component(DIALOG), "Custom Sapphire"),
        (combo("Optical Character").inside_component(DIALOG), "Uniaxial (\u{2212})"),
    ] {
        let shown = scroll::reveal(op, control, BODY)?;
        if shown.value.as_deref() != Some(expected) {
            return Err(format!("Sapphire did not fill {:?}: expected {expected:?}, shown {:?}",
                control.label(), shown.value));
        }
    }
    name_it(op, "Tutorial curves")?;
    press_in_body(
        op,
        Control::named("Curves").inside_component("MaterialAxisCurves"),
    )?;
    op.pause(Pause::Result)?;
    nudge(op, "Axis Curve Coefficient", 0.000_5)?;
    close_with(op, "Save")?;
    op.credit("ViewportModel.save_custom_material");
    Ok(())
}

/// The material of the lesson that waits for a changed per-axis curve.
pub(super) fn axis_curve_saved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    axis_curves(op)
}

/// A material from the Sellmeier coefficients of N-BK7, one of them changed a little.
pub(super) fn coefficients_saved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open(op)?;
    press_in_body(
        op,
        Control::named("Coefficients").inside_component("MaterialDispersionCoefficients"),
    )?;
    scroll::reveal(op, combo("Dispersion Model"), BODY)?;
    pick_entry(op, combo("Dispersion Model"), "Sellmeier, 3 Terms")?;
    let copy = combo("Copy Coefficients from a Built-In Material");
    scroll::reveal(op, copy, BODY)?;
    pick_entry(op, copy, "Glass (N-BK7)")?;
    nudge(op, "Coefficient B1", 0.001)?;
    name_it(op, "Tutorial coefficients")?;
    close_with(op, "Save")?;
    op.credit("ViewportModel.save_custom_material");
    Ok(())
}
