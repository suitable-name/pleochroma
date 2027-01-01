//! Edit as Text: the Crown Main angle is retyped, compared and applied.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    palette_command, show_editor, tier_is_at,
};
use crate::{RawTextModel, harness_effects::route_rules::solving::angle_token};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The angle the lesson retypes, and what it becomes.
const OLD_ANGLE: f64 = 34.5;
const NEW_ANGLE: &str = "36";
/// [`NEW_ANGLE`] in degrees.
const NEW_ANGLE_DEG: f64 = 36.0;

/// Opens the text editor from the command palette.
///
/// # Errors
///
/// The editor does not load the design's text.
pub fn open(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let raw = ui.global::<RawTextModel>();
    if !raw.get_is_open() {
        show_editor(op)?;
        palette_command(op, "text", "Edit as Text...")?;
    }
    op.wait_for("Edit as Text did not load", &mut || {
        raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty()
    })
}

/// Closes the text editor with its Close button.
///
/// # Errors
///
/// The button cannot be pressed.
pub fn close(op: &mut dyn Operator) -> Result<(), String> {
    dialog_button(op, "Close")
}

fn dialog_button(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    op.press(
        Control::named(label)
            .role(AccessibleRole::Button)
            .inside_component("RawTextDialog"),
    )
}

/// Retypes the Crown Main angle in the field, unless it already reads the new one.
fn retype(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let raw = ui.global::<RawTextModel>();
    let original = raw.get_text().to_string();
    // The caret walks lines and columns: a line break is crossed with one key whatever it is.
    let Some(token) = angle_token(&original, "Crown_Main", OLD_ANGLE, NEW_ANGLE_DEG)? else {
        return Ok(());
    };
    op.click(
        Control::named("Cutting instructions as .asc text").role(AccessibleRole::TextInput),
    )?;
    op.keys("Ctrl+Home")?;
    for _ in 0..token.line {
        op.keys("Down")?;
    }
    op.keys("Home")?;
    for _ in 0..token.column {
        op.keys("Right")?;
    }
    for _ in 0..token.len {
        op.keys("Shift+Right")?;
    }
    op.pause(Pause::Result)?;
    op.type_text(None, NEW_ANGLE)?;
    let expected = format!(
        "{}{NEW_ANGLE}{}",
        &original[..token.offset],
        &original[token.offset + token.len..]
    );
    op.wait_for(
        "the text edit changed more than the Crown_Main angle",
        &mut || raw.get_text().as_str() == expected,
    )
}

/// Opens, retypes and compares with the Baseline, then goes back to the text.
pub(super) fn show_diff(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    if tier_is_at(&ui, "Crown Main", NEW_ANGLE_DEG) {
        return Err(
            "Crown Main is at 36 degrees already, so the text has no change to show".to_owned(),
        );
    }
    open(op)?;
    retype(op)?;
    let raw = ui.global::<RawTextModel>();
    op.wait_for("the edited text does not validate", &mut || {
        raw.get_can_apply()
    })?;
    op.pause(Pause::Result)?;
    dialog_button(op, "Compare With...")?;
    dialog_button(op, "Baseline")?;
    op.wait_for("the Baseline comparison did not open", &mut || {
        raw.get_compare_open() && !raw.get_compare_busy()
    })?;
    op.credit("RawTextModel.compare");
    let rows = raw.get_diff_rows();
    for kind in [1, 2] {
        if !rows
            .iter()
            .any(|row| row.kind == kind && row.text.contains("Crown_Main"))
        {
            return Err("the comparison misses a changed Crown_Main line".to_owned());
        }
    }
    op.pause(Pause::Result)?;
    dialog_button(op, "Back to the Text")
}

/// Applies the retyped text, when the design does not have it yet.
pub(super) fn apply(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let raw = ui.global::<RawTextModel>();
    if tier_is_at(&ui, "Crown Main", NEW_ANGLE_DEG) && !raw.get_is_open() {
        return Ok(());
    }
    open(op)?;
    retype(op)?;
    op.wait_for("the edited text does not validate", &mut || {
        raw.get_can_apply()
    })?;
    dialog_button(op, "Apply")?;
    op.wait_for("Apply did not close the dialog", &mut || !raw.get_is_open())?;
    op.wait_for("Apply did not set Crown Main to 36 degrees", &mut || {
        tier_is_at(&ui, "Crown Main", NEW_ANGLE_DEG)
    })?;
    op.credit("RawTextModel.apply");
    Ok(())
}
