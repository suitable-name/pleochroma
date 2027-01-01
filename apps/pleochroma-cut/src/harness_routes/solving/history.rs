//! The History tab's steps and variants, the Baseline and its comparisons.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    open_inspector_tab, pick_in_open_list, scroll, show_editor, tuning,
};
use crate::{
    CompareModel, HistoryModel, RetargetModel, VariantsModel,
    harness_effects::route_rules::solving::{one_named, variants_presses},
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::collections::HashSet;
use uiprobe::AccessibleRole;

/// The names the Variants lesson asks for, in order of saving.
const VARIANT_NAMES: [&str; 2] = ["Variant 1", "Steeper crown"];
/// The Variants view, whose list scrolls inside the inspector.
const VARIANTS: scroll::Area<'static> = scroll::Area::Inspector(Some("VariantsSection"));

/// Shows the History tab's Variants view; the list of variants is on screen when it returns
/// `Ok`.
///
/// # Errors
///
/// The pill or the Variants segment cannot be pressed, or an open text comparison does not
/// close.
pub fn show_variants(op: &mut dyn Operator) -> Result<(), String> {
    open_inspector_tab(op, 4)?;
    let ui = op.ui();
    let variants = ui.global::<VariantsModel>();
    let presses = variants_presses(variants.get_view(), variants.get_diff_open());
    if presses.segment {
        scroll::press(
            op,
            Control::named("Variants").kind("KitSegment"),
            scroll::Area::Inspector(None),
        )?;
        op.wait_for("the Variants view did not open", &mut || {
            variants.get_view() == 1
        })?;
    }
    if presses.back {
        close_comparison(op)?;
    }
    Ok(())
}

/// Closes the text comparison with Back to Variants.
fn close_comparison(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let variants = ui.global::<VariantsModel>();
    scroll::press(
        op,
        Control::named("Back to Variants"),
        scroll::Area::Inspector(None),
    )?;
    op.wait_for("Back to Variants did not close the comparison", &mut || {
        !variants.get_diff_open()
    })?;
    op.credit("VariantsModel.close_diff");
    Ok(())
}

/// Saves the design as the variant `name` through the form.
///
/// # Errors
///
/// The form cannot be filled or the variant is not saved.
pub fn save_variant(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    show_variants(op)?;
    let ui = op.ui();
    let variants = ui.global::<VariantsModel>();
    let before: HashSet<String> = variants
        .get_rows()
        .iter()
        .map(|row| row.key.to_string())
        .collect();
    scroll::press(op, Control::named("Save as Variant..."), VARIANTS)?;
    scroll::type_into(
        op,
        Control::named("Variant Name").role(AccessibleRole::TextInput),
        VARIANTS,
        name,
    )?;
    let ok = variants.get_form_ok();
    scroll::press(
        op,
        Control::named(&ok).inside_component("VariantForm"),
        VARIANTS,
    )?;
    let limit = op.timeout();
    let saved = op.wait(limit, &mut || {
        !variants.get_busy()
            && variants
                .get_rows()
                .iter()
                .any(|row| row.name.as_str() == name && !before.contains(row.key.as_str()))
    });
    if saved {
        op.credit("VariantsModel.submit_form");
        Ok(())
    } else {
        Err(format!(
            "variant {name:?} was not saved: {}",
            variants.get_form_error()
        ))
    }
}

/// The saving steps of the Variants lesson, which ask for two names in turn.
pub(super) fn save_variant_step(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let count = op.ui().global::<VariantsModel>().get_rows().row_count();
    save_variant(
        op,
        VARIANT_NAMES
            .get(count)
            .copied()
            .unwrap_or("Another variant"),
    )
}

/// Opens the saved variant `name` with its Open button.
///
/// # Errors
///
/// There is not exactly one such variant, or Open does not set it as the one worked from.
pub fn open_variant(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    show_variants(op)?;
    let ui = op.ui();
    let variants = ui.global::<VariantsModel>();
    let key = one_named(
        variants
            .get_rows()
            .iter()
            .map(|row| (row.name.to_string(), row.key)),
        name,
    )?;
    let label = format!("Open {name}");
    scroll::press(op, Control::named(&label), VARIANTS)?;
    op.wait_for(
        "Open did not set the variant as the one worked from",
        &mut || {
            !variants.get_busy()
                && variants
                    .get_rows()
                    .iter()
                    .any(|row| row.key == key && row.opened_from)
        },
    )?;
    op.credit("VariantsModel.open_variant");
    Ok(())
}

/// Deletes the variant `name` through its card's menu and confirms.
///
/// # Errors
///
/// The menu or the confirmation cannot be pressed, or the variant stays.
pub fn delete_variant(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    show_variants(op)?;
    let ui = op.ui();
    let variants = ui.global::<VariantsModel>();
    let key = one_named(
        variants
            .get_rows()
            .iter()
            .map(|row| (row.name.to_string(), row.key)),
        name,
    )?;
    let more = format!("More for {name}");
    scroll::press(op, Control::named(&more), VARIANTS)?;
    op.pause(Pause::Menu)?;
    let delete = format!("Delete {name}");
    op.press(Control::named(&delete).role(AccessibleRole::Button))?;
    op.wait_for("Delete did not ask for confirmation", &mut || {
        variants.get_form_mode() == 4
    })?;
    let confirm = variants.get_form_ok();
    scroll::press(
        op,
        Control::named(&confirm).inside_component("VariantForm"),
        VARIANTS,
    )?;
    op.wait_for("the deleted variant is still listed", &mut || {
        !variants.get_busy() && !variants.get_rows().iter().any(|row| row.key == key)
    })
}

/// Sets the drop-down `label` of the Variants view to entry `wanted`.
fn choose(op: &mut dyn Operator, label: &str, current: i32, wanted: i32) -> Result<(), String> {
    if current == wanted {
        return Ok(());
    }
    scroll::press(
        op,
        Control::named(label).role(AccessibleRole::Combobox),
        VARIANTS,
    )?;
    pick_in_open_list(op, current, wanted)
}

/// Compares Variant 1 with the current design through Compare Text, then goes back.
pub(super) fn compare_variants(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_variants(op)?;
    let ui = op.ui();
    let variants = ui.global::<VariantsModel>();
    let first = variants
        .get_choices()
        .iter()
        .position(|choice| choice.as_str() == "Variant 1")
        .and_then(|at| i32::try_from(at).ok())
        .ok_or("there is no Variant 1 choice to compare")?;
    choose(
        op,
        "First Design to Compare",
        variants.get_compare_first(),
        first,
    )?;
    choose(
        op,
        "Second Design to Compare",
        variants.get_compare_second(),
        0,
    )?;
    if variants.get_compare_first() != first || variants.get_compare_second() != 0 {
        return Err("the two designs to compare did not take".to_owned());
    }
    scroll::press(op, Control::named("Compare Text"), VARIANTS)?;
    op.wait_for("Compare Text did not open the comparison", &mut || {
        variants.get_diff_open() && !variants.get_diff_busy()
    })?;
    op.credit("VariantsModel.compare_text");
    op.pause(Pause::Result)?;
    close_comparison(op)
}

/// Jumps to the history step at `position` by clicking its row.
///
/// # Errors
///
/// The row is missing or the jump does not happen.
pub fn jump(op: &mut dyn Operator, position: i32) -> Result<(), String> {
    open_inspector_tab(op, 4)?;
    let ui = op.ui();
    if ui.global::<VariantsModel>().get_view() != 0 {
        scroll::press(
            op,
            Control::named("Steps").kind("KitSegment"),
            scroll::Area::Inspector(None),
        )?;
    }
    let history = ui.global::<HistoryModel>();
    let row = history
        .get_rows()
        .iter()
        .find(|row| row.position == position)
        .ok_or_else(|| format!("there is no history row for position {position}"))?;
    let moves = history.get_current_position() != position;
    let now = if moves { "" } else { ", now" };
    let label = format!("{}, {}{now}", row.title, row.detail);
    scroll::press(
        op,
        Control::named(&label).role(AccessibleRole::ListItem),
        scroll::Area::Inspector(Some("HistoryTab")),
    )?;
    op.wait_for("the history row click did not jump there", &mut || {
        history.get_current_position() == position
    })?;
    if moves {
        op.credit("HistoryModel.jump");
    }
    Ok(())
}

/// Goes forward again to the newest history step.
pub(super) fn forward_to_newest(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let newest = op
        .ui()
        .global::<HistoryModel>()
        .get_rows()
        .iter()
        .map(|row| row.position)
        .max()
        .ok_or("there is no history")?;
    jump(op, newest)
}

/// The template's own crown and pavilion again, by opening the first variant.
pub(super) fn open_first_variant(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_variant(op, VARIANT_NAMES[0])
}

/// The template's own crown and pavilion again, by restoring the first trial.
pub(super) fn restore_template_angles(
    op: &mut dyn Operator,
    step: Step<'_>,
) -> Result<(), String> {
    if tuning::template_angles(&op.ui(), step)? {
        Ok(())
    } else {
        tuning::restore_first_trial(op, step)
    }
}

/// Opens the command bar's Baseline menu and presses its item `item`.
fn baseline_menu(op: &mut dyn Operator, item: &str) -> Result<(), String> {
    show_editor(op)?;
    // The rows are in the menu's popup, which is not inside the button's group.
    let entry = Control::named(item).inside_labelled("Baseline Menu");
    if !op.shows(entry) {
        op.press(Control::named("Baseline").inside_component("SnapshotGroup"))?;
        op.pause(Pause::Menu)?;
    }
    op.press(entry)
}

/// Makes the second trial the Baseline.
pub(super) fn set_trial_baseline(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    tuning::trial_to_baseline(op, 2)
}

/// Opens the tier-by-tier comparison with the Baseline.
fn open_compare_table(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let table = ui.global::<RetargetModel>();
    let pressed = !table.get_compare_open();
    if pressed {
        baseline_menu(op, "Compare to Baseline")?;
    }
    op.wait_for("Compare did not show its populated tier table", &mut || {
        table.get_compare_open() && table.get_compare_rows().row_count() > 0
    })?;
    if pressed {
        op.credit("EditorModel.compare_to_snapshot");
    }
    Ok(())
}

/// Opens the comparison table, reads it and closes it.
pub(super) fn compare_table(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_compare_table(op)?;
    op.pause(Pause::Result)?;
    op.press(Control::named("Close"))?;
    let ui = op.ui();
    let table = ui.global::<RetargetModel>();
    op.wait_for("Close did not close the comparison table", &mut || {
        !table.get_compare_open()
    })
}

/// Opens the comparison in its own window, with the pictures.
pub(super) fn compare_window(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_compare_table(op)?;
    op.press(Control::starting("Compare Visually"))?;
    op.wait_for("Compare Visually opened no comparison window", &mut || {
        harness_support::compare_window()
            .is_some_and(|window| window.global::<CompareModel>().get_is_open())
    })?;
    op.credit("CompareModel.open_snapshot");
    Ok(())
}
