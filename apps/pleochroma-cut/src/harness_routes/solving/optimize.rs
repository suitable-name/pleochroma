//! The Optimize tab: the objective, the angle ranges, a short search, a candidate and Apply.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    open_inspector_tab, scroll, tier_angles,
};
use crate::{EditorModel, OptimizeModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long the short Optimize run may take: a multi-start search and full-quality scorings.
const OPTIMIZE_TIMEOUT: Duration = Duration::from_secs(120);

/// Anything in the Optimize tab's scrolling form.
const INSPECTOR: scroll::Area<'static> = scroll::Area::Inspector(None);

pub(super) fn choose_objective(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    let tile = Control::named("Low Windowing").role(AccessibleRole::RadioButton);
    scroll::press(op, tile, INSPECTOR)?;
    let ui = op.ui();
    let optimize = ui.global::<OptimizeModel>();
    let chosen = usize::try_from(optimize.get_preset_index())
        .ok()
        .and_then(|index| optimize.get_preset_labels().row_data(index));
    let lit = op.find(tile).first().and_then(|found| found.checked);
    if chosen.as_deref() != Some("Low Windowing") || lit != Some(true) {
        return Err(format!(
            "the Low Windowing tile did not take: preset={chosen:?}, lit={lit:?}"
        ));
    }
    op.credit("OptimizeModel.preset_changed");
    op.pause(Pause::Menu)
}

/// Opens the angle ranges, shows them and folds them again.
pub(super) fn open_ranges(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    scroll::press(op, Control::named("Edit Angle Ranges"), INSPECTOR)?;
    let ui = op.ui();
    let optimize = ui.global::<OptimizeModel>();
    if !optimize.get_ranges_open() {
        return Err("Angle Ranges did not open".to_owned());
    }
    op.pause(Pause::Result)?;
    scroll::press(op, Control::named("Hide Angle Ranges"), INSPECTOR)?;
    if optimize.get_ranges_open() {
        return Err("Angle Ranges did not close".to_owned());
    }
    Ok(())
}

/// Types a budget of 100 and two candidates, clicks Optimize and waits for the results.
pub(super) fn run_search(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    let budget = Control::named("Search Budget").role(AccessibleRole::TextInput);
    if !op.shows(budget) {
        scroll::press(op, Control::named("Run Settings"), INSPECTOR)?;
        op.pause(Pause::Menu)?;
    }
    scroll::type_into(op, budget, INSPECTOR, "100")?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    if editor.get_optimize_budget_text().as_str() != "100" {
        return Err(format!(
            "Search Budget reads {:?}, expected 100",
            editor.get_optimize_budget_text()
        ));
    }
    let candidates = Control::named("Number of Candidates to Keep").role(AccessibleRole::Spinbox);
    scroll::type_into(op, candidates, INSPECTOR, "2")?;
    let optimize = ui.global::<OptimizeModel>();
    op.wait_for("Candidates did not read back as 2", &mut || {
        optimize.get_candidates() == 2
    })?;
    scroll::press(
        op,
        Control::named("Optimize")
            .role(AccessibleRole::Button)
            .inside_component("OptimizeTab"),
        INSPECTOR,
    )?;
    op.wait_within(
        OPTIMIZE_TIMEOUT,
        "the Optimize search did not finish in time",
        &mut || !editor.get_optimize_running() && optimize.get_has_results(),
    )?;
    op.credit("EditorModel.optimize");
    Ok(())
}

pub(super) fn pick_candidate(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    let ui = op.ui();
    let optimize = ui.global::<OptimizeModel>();
    let row = optimize
        .get_candidate_rows()
        .row_data(0)
        .ok_or("the Optimize search returned no first candidate")?;
    let label = format!("Candidate {}, score {}", row.rank, row.score);
    scroll::press(
        op,
        Control::named(&label).role(AccessibleRole::ListItem),
        INSPECTOR,
    )?;
    if optimize.get_selected_candidate() == 0 {
        op.credit("OptimizeModel.select_candidate");
        Ok(())
    } else {
        Err("candidate 1 was not selected".to_owned())
    }
}

pub(super) fn apply_candidate(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    let apply = Control::named("Apply This Candidate").role(AccessibleRole::Button);
    let ui = op.ui();
    if ui.global::<OptimizeModel>().get_selected_candidate() < 0 {
        pick_candidate(op, step)?;
    }
    let before = tier_angles(&ui);
    scroll::press(op, apply, INSPECTOR)?;
    let editor = ui.global::<EditorModel>();
    op.wait_for("Apply This Candidate changed no angle", &mut || {
        !editor.get_optimize_running() && tier_angles(&ui) != before
    })?;
    op.credit("EditorModel.optimize_apply");
    Ok(())
}
