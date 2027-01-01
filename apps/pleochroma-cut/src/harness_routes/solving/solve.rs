//! Solve, auto-solve, Deep Solve, the verdict and its Fix buttons, the preform and the yield.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    open_inspector_tab, scroll, show_editor,
};
use crate::{
    EditorModel, VerdictModel,
    harness_effects::{
        DeepSolveState, deep_solve_failure, deep_solve_settled, judges::states::replaced_entry,
    },
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long a Deep Solve run may take.
const DEEP_SOLVE_TIMEOUT: Duration = Duration::from_secs(90);
/// The label of the verdict popup's close button, which is on screen while it is open.
const VERDICT_CLOSE: &str = "Close the Verdict";
/// The scale value of the girdle width the worked example types, in millimeters.
const WORKED_EXAMPLE_GIRDLE_MM: &str = "6.5";

/// The command bar's Solve button.
const fn solve_button<'a>() -> Control<'a> {
    Control::named("Solve").role(AccessibleRole::Button)
}

/// A solved stone: Solve where the button offers it, else auto-solve has done it.
pub(super) fn solved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_editor(op)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    op.wait_for("a solve did not finish", &mut || !editor.get_solve_running())?;
    let pressed = op.shows(solve_button());
    if pressed {
        op.press(solve_button())?;
    }
    op.wait_for("the solve did not finish", &mut || {
        !editor.get_solve_running()
    })?;
    if pressed {
        op.credit("EditorModel.solve");
    }
    Ok(())
}

/// Opens the Solve button's chevron menu and picks `item` ("Auto-Solve Off", "Auto-Solve 150
/// ms", "Auto-Solve 300 ms", "Auto-Solve 1 s" or "Auto-Solve 3 s").
///
/// # Errors
///
/// The chevron or the item cannot be pressed.
pub fn pick_auto_solve(op: &mut dyn Operator, item: &str) -> Result<(), String> {
    show_editor(op)?;
    op.press(Control::named("Auto-Solve").role(AccessibleRole::Button))?;
    op.pause(Pause::Menu)?;
    op.press(Control::named(item))
}

/// Checks that the auto-solve time reads `wanted` milliseconds.
fn require_budget(op: &dyn Operator, wanted: i32) -> Result<(), String> {
    let shown = budget(op);
    if shown == wanted {
        Ok(())
    } else {
        Err(format!(
            "the Auto-Solve time reads {shown} ms, expected {wanted} ms"
        ))
    }
}

/// The auto-solve time in milliseconds as the model holds it.
fn budget(op: &dyn Operator) -> i32 {
    op.ui().global::<EditorModel>().get_auto_solve_budget_ms()
}

pub(super) fn auto_solve_off(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let before = budget(op);
    pick_auto_solve(op, "Auto-Solve Off")?;
    require_budget(op, 0)?;
    if before != 0 {
        op.credit("EditorModel.auto_solve_budget_ms_changed");
    }
    Ok(())
}

pub(super) fn auto_solve_on(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let before = budget(op);
    pick_auto_solve(op, "Auto-Solve 300 ms")?;
    require_budget(op, 300)?;
    if before != 300 {
        op.credit("EditorModel.auto_solve_budget_ms_changed");
    }
    Ok(())
}

/// Waits until the verdict describes the design on screen.
fn settle_verdict(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    op.wait_for("the verdict stayed out of date", &mut || {
        !editor.get_solve_running()
            && verdict.get_level() >= 0
            && !verdict.get_stale()
            && !verdict.get_busy()
    })
}

/// Opens the verdict's reasons with the badge, which stay open.
pub(super) fn verdict_opened(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_editor(op)?;
    settle_verdict(op)?;
    if op.shows(Control::named(VERDICT_CLOSE)) {
        op.keys("Escape")?;
    }
    op.press(Control::starting("Overall Verdict: "))?;
    if op.shows(Control::named(VERDICT_CLOSE)) {
        Ok(())
    } else {
        Err("the verdict badge did not open its reasons".to_owned())
    }
}

/// Opens the reasons and presses `fix` of the reason that offers it.
fn verdict_fix(op: &mut dyn Operator, step: Step<'_>, fix: &str) -> Result<(), String> {
    show_editor(op)?;
    settle_verdict(op)?;
    if !op.shows(Control::named(VERDICT_CLOSE)) {
        verdict_opened(op, step)?;
    }
    op.pause(Pause::Menu)?;
    let label = format!("{fix} for Reason ");
    op.press(Control::starting(&label))?;
    let ui = op.ui();
    let verdict = ui.global::<VerdictModel>();
    op.wait_for("the verdict was still busy after the Fix", &mut || {
        !verdict.get_busy()
    })?;
    if op.shows(Control::named(VERDICT_CLOSE)) {
        return Err(format!(
            "the verdict popup stayed open after the {fix:?} click"
        ));
    }
    Ok(())
}

pub(super) fn add_table_fix(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    verdict_fix(op, step, "Add a Table")?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    op.wait_for("Add a Table added no Table tier", &mut || {
        editor
            .get_tiers()
            .iter()
            .any(|row| row.name.as_str() == "Table")
    })?;
    op.credit("VerdictModel.fix_reason");
    Ok(())
}

/// The Crown Main index list as the tier table shows it.
fn crown_indices(op: &dyn Operator) -> Option<String> {
    op.ui()
        .global::<EditorModel>()
        .get_tiers()
        .iter()
        .find(|row| row.name.as_str() == "Crown Main")
        .map(|row| row.indices_full.to_string())
}

/// Whether every index of the list is a whole gear tooth.
fn all_on_gear(indices: &str) -> bool {
    indices.split(',').all(|part| {
        part.trim()
            .parse::<f64>()
            .is_ok_and(|index| (index - index.round()).abs() <= 1e-9)
    })
}

pub(super) fn snap_to_teeth_fix(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    solved(op, step)?;
    verdict_fix(op, step, "Snap to Teeth")?;
    let done = crown_indices(op).is_some_and(|indices| all_on_gear(&indices));
    if done {
        op.credit("VerdictModel.fix_reason");
        Ok(())
    } else {
        Err("Snap to Teeth left a Crown Main index between two teeth".to_owned())
    }
}

/// Selects the Crown Main row and turns its index 12 into 12.4 in the Indices box.
pub(super) fn index_between_teeth(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 0)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let row = editor
        .get_tiers()
        .iter()
        .find(|row| row.name.as_str() == "Crown Main")
        .ok_or("there is no Crown Main tier")?;
    let prefix = format!("Tier {}, ", row.index + 1);
    scroll::press(
        op,
        Control::starting(&prefix).role(AccessibleRole::ListItem),
        scroll::Area::Component("EditorTierTable"),
    )?;
    let indices = replaced_entry(&row.indices_full, "12", "12.4")
        .ok_or_else(|| format!("Crown Main has no index 12: {:?}", row.indices_full))?;
    scroll::type_into(
        op,
        Control::named("Index Positions").role(AccessibleRole::TextInput),
        scroll::Area::Inspector(None),
        &indices,
    )?;
    op.keys("Return")?;
    op.wait_for("the Indices entry did not apply", &mut || {
        editor
            .get_tiers()
            .iter()
            .any(|row| row.name.as_str() == "Crown Main" && !all_on_gear(row.indices_full.as_str()))
    })
}

pub(super) fn widen_rough(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 1)?;
    scroll::type_into(
        op,
        Control::named("Half-Width (Model Units, Girdle Half-Width = 1)")
            .role(AccessibleRole::TextInput),
        scroll::Area::Inspector(None),
        "1.8",
    )?;
    scroll::press(
        op,
        Control::named("Apply Preform, changes not applied yet"),
        scroll::Area::Inspector(None),
    )?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    op.wait_for("Apply Preform did not keep Half-Width at 1.8", &mut || {
        editor
            .get_preform_half_width()
            .trim()
            .parse::<f64>()
            .is_ok_and(|width| (width - 1.8).abs() <= 1e-6)
    })?;
    op.credit("EditorModel.commit_preform");
    Ok(())
}

/// The worked example's yield step: the Preform tab's Girdle Width, typed and entered.
pub(super) fn apply_yield(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 1)?;
    scroll::reveal(
        op,
        Control::element("EditorInspector::inspector-scroll"),
        scroll::Area::Element("EditorView::dock-scroll"),
    )?;
    scroll::type_into(
        op,
        Control::named("Girdle Width (mm)")
            .role(AccessibleRole::TextInput)
            .inside_component("PreformTab"),
        scroll::Area::Inspector(None),
        WORKED_EXAMPLE_GIRDLE_MM,
    )?;
    op.keys("Return")?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    op.wait_for(
        "the Girdle Width field did not apply a typed width",
        &mut || editor.get_design_girdle_diameter_text().parse::<f64>()
            .is_ok_and(|width| (width - 6.5).abs() < 1e-6),
    )?;
    op.credit("EditorModel.commit_stone_width");
    Ok(())
}

/// Clicks Deep Solve and waits for a run or a new status.
pub(super) fn deep_solve_started(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_editor(op)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let before = editor.get_deep_solve_status();
    op.press(Control::named("Deep Solve").role(AccessibleRole::Button))?;
    op.wait_for("the Deep Solve click started no run", &mut || {
        editor.get_deep_solve_running() || editor.get_deep_solve_status() != before
    })?;
    op.credit("EditorModel.deep_solve");
    Ok(())
}

/// Hands `judge` what the editor shows of Deep Solve right now.
fn deep_solve_now<R>(
    editor: &EditorModel<'_>,
    judge: impl FnOnce(DeepSolveState<'_>) -> R,
) -> R {
    let status = editor.get_deep_solve_status();
    judge(DeepSolveState {
        ended: harness_support::last_deep_solve_end(),
        running: editor.get_deep_solve_running(),
        status: &status,
    })
}

/// Waits for the running Deep Solve, starting one if none ran yet; a run that did not finish
/// fails the step.
pub(super) fn deep_solve_finished(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    if !editor.get_deep_solve_running() && editor.get_deep_solve_status().is_empty() {
        deep_solve_started(op, step)?;
    }
    // An expired wait needs no words of its own: the verdict says that the run still goes.
    op.wait(DEEP_SOLVE_TIMEOUT, &mut || {
        deep_solve_now(&editor, deep_solve_settled)
    });
    deep_solve_now(&editor, deep_solve_failure).map_or(Ok(()), Err)
}
