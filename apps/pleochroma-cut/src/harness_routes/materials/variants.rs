//! The color variants of the Stone tab: picking one, making a color and saving it as one.

use crate::{
    BodyColorEditorModel, ColorEditorHost, EditorModel,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        scroll::{self, Area},
        stone::panel::{self, PANEL, STONE},
        table::Step,
    },
    harness_support,
};
use pleochroma_cut_core::{MaterialSelection, material::CUSTOM_VARIANT_KEY};
use pleochroma_editor::material::BODY_COLOR_CUSTOM_LABEL;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The variant the lesson picks from the Body Color tiles.
const BUILT_IN_VARIANT: &str = "Yellow";
const BUILT_IN_KEY: &str = "sapphire.yellow";

/// The name the lesson saves its color under; the videos look for its row.
pub const SAVED_VARIANT: &str = "Sunset Sapphire";

/// The direction of the stone whose color the lesson changes.
const ALONG: &str = "Along the Axis";

/// How long the color editor may take to match a color.
const MATCH_TIMEOUT: Duration = Duration::from_secs(60);

/// The button `label` of the Stone tab.
const fn button(label: &str) -> Control<'_> {
    Control::named(label)
        .role(AccessibleRole::Button)
        .inside_component(PANEL)
}

fn press_tile(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    panel::press_in_panel(
        op,
        Control::named(name)
            .role(AccessibleRole::RadioButton)
            .inside_component(PANEL),
    )
}

fn selected_tile(model: &EditorModel<'_>, name: &str) -> bool {
    usize::try_from(model.get_body_color_index())
        .ok()
        .and_then(|at| model.get_body_color_options().row_data(at))
        .is_some_and(|label| label.as_str() == name)
}

fn current_material() -> Option<MaterialSelection> {
    harness_support::editor_design().map(|design| design.material)
}

fn has_color(key: &str) -> bool {
    current_material()
        .and_then(|material| material.color_variant_override)
        .is_some_and(|choice| choice.key == key)
}

fn opened(op: &mut dyn Operator, color: &BodyColorEditorModel<'_>) -> Result<(), String> {
    op.wait_for("the Stone tab color editor did not open", &mut || {
        color.get_open_host() == ColorEditorHost::StoneTab
    })?;
    matched(op, color)
}

/// Only a successful match in the Stone tab's own editor can be applied.
fn matched(op: &mut dyn Operator, color: &BodyColorEditorModel<'_>) -> Result<(), String> {
    op.wait_within(MATCH_TIMEOUT, "the Stone tab color did not finish matching", &mut || {
        color.get_open_host() == ColorEditorHost::StoneTab
            && color.get_has_solution()
            && !color.get_busy()
    })
}

/// Chooses the color along the axis and drags its Tone.
fn change_along_color(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let color = ui.global::<BodyColorEditorModel>();
    let axes = color.get_axis_labels();
    let row = axes
        .iter()
        .position(|label| label.as_str() == ALONG)
        .and_then(|index| i32::try_from(index).ok())
        .filter(|_| axes.row_count() > 1)
        .ok_or("the stone shows no color along and across its axis")?;
    let label = format!("{ALONG}:");
    panel::press_in_panel(
        op,
        Control::starting(&label)
            .role(AccessibleRole::Button)
            .inside_component("LchEditor"),
    )?;
    op.wait_for("the Along row did not take the sliders", &mut || {
        color.get_open_host() == ColorEditorHost::StoneTab && color.get_axis_active() == row
    })?;
    let before = color.get_tone();
    // Toward the far side of the middle, so that the drag is one to see.
    let target = if before < 50.0 { 0.65 } else { 0.35 };
    panel::drag_slider_by(op, "Tone", target - before / 100.0)?;
    let mut changed = || color.get_axis_active() == row && (color.get_tone() - before).abs() > 1.0;
    op.wait_for("the Tone drag did not change the Along color", &mut changed)?;
    matched(op, &color)?;
    if !changed() {
        return Err("the matched color did not keep the Along Tone edit".to_owned());
    }
    op.pause(Pause::Result)
}

/// Picks the built-in variant from the Body Color tiles.
pub(super) fn built_in_chosen(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    press_tile(op, BUILT_IN_VARIANT)?;
    op.wait_for("the Yellow Body Color tile was not applied", &mut || {
        selected_tile(&editor, BUILT_IN_VARIANT) && has_color(BUILT_IN_KEY)
    })?;
    op.credit("EditorModel.body_color_picked");
    op.pause(Pause::Result)
}

/// Custom, the color along the axis, its Tone and Apply Color.
pub(super) fn custom_color_applied(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let color = ui.global::<BodyColorEditorModel>();
    let before = current_material().ok_or("the lesson has no design to color")?;
    let row = editor.get_body_color_index();
    if color.get_open_host() == ColorEditorHost::StoneTab {
        return Err("the Stone tab color editor is already open".to_owned());
    }
    if !selected_tile(&editor, BUILT_IN_VARIANT)
        || before.color_variant_override.as_ref().is_none_or(|choice| choice.key != BUILT_IN_KEY)
    {
        return Err("the lesson needs the applied Yellow variant before opening Custom".to_owned());
    }
    press_tile(op, BODY_COLOR_CUSTOM_LABEL)?;
    opened(op, &color)?;
    change_along_color(op)?;
    if editor.get_body_color_index() != row || current_material().as_ref() != Some(&before) {
        return Err("the color editor changed the design before Apply Color".to_owned());
    }
    panel::press_in_panel(op, button("Apply Color"))?;
    op.wait_for("Apply Color did not put Custom on the design and close the editor", &mut || {
        color.get_open_host() != ColorEditorHost::StoneTab
            && selected_tile(&editor, BODY_COLOR_CUSTOM_LABEL)
            && current_material().is_some_and(|material| {
                material.name == before.name
                    && material.color_variant_override.is_some_and(|choice| choice.key == CUSTOM_VARIANT_KEY)
            })
    })?;
    op.credit("BodyColorEditorModel.apply_requested");
    op.pause(Pause::Result)
}

/// Choose Color..., a changed tone, Save as Variant..., the name and Save.
pub(super) fn variant_saved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    let ui = op.ui();
    let model = ui.global::<EditorModel>();
    let color = ui.global::<BodyColorEditorModel>();
    let before = current_material().ok_or("the lesson has no design with a Custom Color")?;
    if color.get_open_host() == ColorEditorHost::StoneTab {
        return Err("the Stone tab color editor is already open".to_owned());
    }
    if !selected_tile(&model, BODY_COLOR_CUSTOM_LABEL) || !has_color(CUSTOM_VARIANT_KEY) {
        return Err("the design does not yet have the applied Custom Color".to_owned());
    }
    panel::press_in_panel(op, button("Choose Color..."))?;
    opened(op, &color)?;
    change_along_color(op)?;
    panel::press_in_panel(op, button("Save as Variant..."))?;
    op.wait_for("the variant name field did not open", &mut || color.get_naming())?;
    let name = Control::named("Variant Name")
        .role(AccessibleRole::TextInput)
        .inside_component(PANEL);
    scroll::reveal(op, name, Area::FirstIn(PANEL))?;
    op.type_into(name, SAVED_VARIANT)?;
    op.wait_for("the new variant name was not entered", &mut || {
        color.get_variant_name().as_str() == SAVED_VARIANT
    })?;
    op.pause(Pause::Result)?;
    panel::press_in_panel(op, button("Save"))?;
    op.wait_for("the variant was not saved and put on the design", &mut || {
        color.get_open_host() != ColorEditorHost::StoneTab
            && selected_tile(&model, SAVED_VARIANT)
            && current_material().is_some_and(|material| {
                material.name == before.name
                    && material.color_variant_override.is_some_and(|choice| {
                        choice.label == SAVED_VARIANT && choice.key.starts_with("user.")
                    })
            })
    })?;
    op.pause(Pause::Result)
}
