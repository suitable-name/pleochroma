//! The two-tier Angle Sweep, Keep as Trial and the Trials view, and Tune by Hand.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    open_inspector_tab,
    retarget::{self, sweep_control},
    scroll, show_editor, tier_angle, tier_angles, tier_is_at,
};
use crate::{
    BaselineModel, EditorModel, ParametersModel, SweepModel, TrialsModel, TuneModel, VariantsModel, ViewportModel,
    gui::harness_trial_numbers,
    harness_effects::route_rules::solving::{
        title_names_tier, trial_became_baseline, trial_needs_press, trial_not_picked,
    },
    harness_kit::said,
    harness_lessons::start_angle::start_angle,
    harness_privacy::Said,
    harness_support,
};
use pleochroma_editor::guide::solving_events::{TRIAL_KEPT, TRIAL_RESTORED};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long a two-tier sweep of the default grid may take.
const SWEEP_TIMEOUT: Duration = Duration::from_secs(240);
/// The arrow keys that may move the selection off the design's own pair, in the order tried.
const NEIGHBOR_KEYS: [&str; 4] = ["Right", "Down", "Left", "Up"];
/// The Trials view, whose body scrolls inside the inspector.
const TRIALS: scroll::Area<'static> = scroll::Area::Inspector(Some("TrialsView"));

/// Opens the Angle Sweep in Two Tiers mode and runs the default grid.
pub(super) fn run_two_tier_sweep(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    retarget::open_sweep(op)?;
    let ui = op.ui();
    let sweep = ui.global::<SweepModel>();
    if sweep.get_mode() == 1 && sweep.get_has_results_2d() {
        return Ok(());
    }
    op.press(sweep_control("Two Tiers"))?;
    op.wait_for("the Two Tiers form did not open or cannot run", &mut || {
        sweep.get_mode() == 1 && sweep.get_form_ok_2d()
    })?;
    op.pause(Pause::Result)?;
    op.press(sweep_control("Run"))?;
    op.wait_within(
        SWEEP_TIMEOUT,
        "the two-tier sweep did not finish in time",
        &mut || !sweep.get_running() && sweep.get_has_results_2d(),
    )?;
    op.credit("SweepModel.run_2d");
    Ok(())
}

/// Picks an angle pair on the heat map, uses it and closes the dialog.
pub(super) fn use_two_tier_pair(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let sweep = ui.global::<SweepModel>();
    if !sweep.get_dialog_open() || !sweep.get_has_results_2d() {
        run_two_tier_sweep(op, step)?;
    }
    // A click on the middle of the map selects the cell under it and gives the map the
    // keyboard; the arrow keys then move off the design's own pair.
    let map = Control::named("Angle Pair on the Heat Map")
        .role(AccessibleRole::Slider)
        .inside_component("SweepHeatmap");
    scroll::press(op, map, scroll::Area::FirstIn("SweepTwoTier"))?;
    if !sweep.get_cell_selected() {
        return Err("the heat map click did not select a pair".to_owned());
    }
    for key in NEIGHBOR_KEYS {
        if sweep.get_cells_usable() {
            break;
        }
        op.keys(key)?;
        op.pause(Pause::Menu)?;
    }
    if !sweep.get_cells_usable() {
        return Err("no neighboring angle pair can be used".to_owned());
    }
    let before = tier_angles(&ui);
    op.press(sweep_control("Use These Angles"))?;
    op.wait_for("Use These Angles changed no tier angle", &mut || {
        tier_angles(&ui) != before
    })?;
    op.credit("SweepModel.use_cells");
    op.pause(Pause::Result)?;
    op.press(sweep_control("Close"))?;
    op.wait_for("Close did not close the Angle Sweep dialog", &mut || {
        !sweep.get_dialog_open()
    })
}

/// Keeps the design as a trial, with the figures card's button or the Trials view's.
pub(super) fn keep_trial(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_editor(op)?;
    let keep = Control::named("Keep as Trial");
    let fold = |label| Control::named(label).inside_component("EditFigures");
    let ui = op.ui();
    let baseline = ui.global::<BaselineModel>();
    // The card is measured on a worker thread after the solve, and its width follows its
    // figures: wait for them before looking for its buttons.
    op.wait_for(
        "the design's figures never filled the Baseline card",
        &mut || !baseline.get_card_copy().is_empty(),
    )?;
    let unfolded = !op.shows(keep) && op.shows(fold("Show Figures"));
    if unfolded {
        op.press(fold("Show Figures"))?;
        op.pause(Pause::Menu)?;
    }
    let before = harness_trial_numbers().ok_or("the open window has no trial list")?;
    let mark = harness_support::tutorial_events().len();
    op.press(keep)?;
    op.wait_for("Keep as Trial did not add one new trial and report it", &mut || {
        harness_trial_numbers().is_some_and(|after| {
            after.split_last().is_some_and(|(new, earlier)| {
                earlier == before && !before.contains(new)
            })
        }) && harness_support::tutorial_events().iter()
            .skip(mark)
            .filter(|event| event.as_str() == TRIAL_KEPT)
            .count() == 1
    })?;
    op.credit("TrialsModel.keep_trial");
    op.pause(Pause::Result)?;
    if unfolded {
        op.press(fold("Fold Figures"))?;
    }
    Ok(())
}

/// Shows the History tab's Trials view.
///
/// # Errors
///
/// The pill or the Trials segment cannot be pressed.
pub fn show_trials(op: &mut dyn Operator) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    let inspector = ui.global::<EditorModel>();
    let panel = ui.global::<ParametersModel>();
    let owner = ui.global::<ViewportModel>();
    if inspector.get_inspector_tab() != 4 || inspector.get_inspector_collapsed()
        || !panel.get_open() || !panel.get_tiers_shown() || owner.get_view_owner() != 1
    {
        open_inspector_tab(op, 4)?;
    }
    let variants = ui.global::<VariantsModel>();
    let tab = Control::named("Trials").inside_component("HistoryTab").role(AccessibleRole::RadioButton);
    if variants.get_view() != 2 {
        scroll::press(op, tab, scroll::Area::InspectorHead)?;
    }
    let trials = ui.global::<TrialsModel>();
    op.wait_for("the Trials view did not show the kept trial identities", &mut || {
        variants.get_view() == 2 && harness_trial_numbers().is_some_and(|kept| {
            let mut shown: Vec<_> = trials.get_rows().iter()
                .filter_map(|row| u32::try_from(row.number).ok())
                .collect();
            shown.sort_unstable();
            trials.get_rows().row_count() == kept.len() && shown == kept
        })
    })?;
    // The selected segment and the published trial identities prove the view has opened.
    // A caller that needs a row or button reveals that exact control separately.
    let shown = scroll::reveal(op, tab, scroll::Area::InspectorHead)?;
    if shown.checked == Some(true) {
        Ok(())
    } else {
        Err("the History tab does not show Trials selected".to_owned())
    }
}

/// Picks trial `number`, unless it is the picked one, and returns once it is.
///
/// # Errors
///
/// The Trials view or that trial's row could not be reached, or the press selected a different row.
pub fn pick_trial(op: &mut dyn Operator, number: u32) -> Result<(), String> {
    show_trials(op)?;
    let ui = op.ui();
    let trials = ui.global::<TrialsModel>();
    let prefix = format!("Trial {number},");
    let row = Control::starting(&prefix)
        .role(AccessibleRole::ListItem)
        .inside_component("TrialsView");
    if !trial_needs_press(trials.get_selected(), number)? {
        scroll::reveal(op, row, TRIALS)?;
        return Ok(());
    }
    scroll::press(op, row, TRIALS)?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        trial_needs_press(trials.get_selected(), number) == Ok(false)
    }) {
        return Err(trial_not_picked(trials.get_selected(), number));
    }
    op.credit("TrialsModel.select");
    op.pause(Pause::Menu)
}

/// Presses `button` under the trials table.
fn press_trial_button(op: &mut dyn Operator, button: &str) -> Result<(), String> {
    scroll::press(
        op,
        Control::named(button).inside_component("TrialsView"),
        TRIALS,
    )
}

/// The messages the app sent since `mark`, each as `show` writes it.
fn said_since(mark: usize, show: impl Fn(&Said) -> String) -> Vec<String> {
    said::messages(mark)
        .iter()
        .map(|message| show(&message.said))
        .collect()
}

/// Restores trial 1 and waits for the template's crown and pavilion.
pub(super) fn restore_first_trial(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let (crown, pavilion) = template_mains(step)?;
    let ui = op.ui();
    let already_original = || {
        tier_is_at(&ui, "Crown Main", crown) && tier_is_at(&ui, "Pavilion Main", pavilion)
    };
    // Picking a trial changes the picture only. Inspect the live editor angles before the
    // Restore press, after the correct independently stored trial is selected.
    pick_trial(op, 1)?;
    if already_original() {
        return Err("the template's angles are already present before Restore".to_owned());
    }
    let mark = harness_support::tutorial_event_count(TRIAL_RESTORED);
    press_trial_button(op, "Restore")?;
    op.wait_for(
        "Restore did not report restoring the first trial and bring back the template's angles",
        &mut || harness_support::tutorial_event_count(TRIAL_RESTORED) == mark + 1 && already_original(),
    )?;
    op.credit("TrialsModel.restore");
    Ok(())
}

/// The crown and pavilion main angles the lesson's template has.
fn template_mains(step: Step<'_>) -> Result<(f64, f64), String> {
    Ok((
        start_angle(step.lesson, "Crown Main")?,
        start_angle(step.lesson, "Pavilion Main")?,
    ))
}

/// Whether the crown and pavilion mains are the template's.
pub(super) fn template_angles(ui: &crate::MainWindow, step: Step<'_>) -> Result<bool, String> {
    let (crown, pavilion) = template_mains(step)?;
    Ok(tier_is_at(ui, "Crown Main", crown) && tier_is_at(ui, "Pavilion Main", pavilion))
}

/// Makes trial `number` the Baseline.
///
/// # Errors
///
/// The trial's row or button cannot be pressed, or the app did not say that this trial is the
/// Baseline now.
pub fn trial_to_baseline(op: &mut dyn Operator, number: u32) -> Result<(), String> {
    pick_trial(op, number)?;
    let mark = harness_support::message_mark();
    press_trial_button(op, "Set as Baseline")?;
    let limit = op.timeout();
    // The wanted sentence holds no private word, so the filter leaves it as it is.
    if op.wait(limit, &mut || {
        trial_became_baseline(number, &said_since(mark, |said| said.safe(&[]))).is_ok()
    }) {
        op.credit("TrialsModel.set_as_baseline");
        Ok(())
    } else {
        trial_became_baseline(number, &said_since(mark, |said| op.show(said)))
    }
}

/// Shows the Optimize tab's Tune view.
///
/// # Errors
///
/// The view does not open on a design.
pub fn show_tune(op: &mut dyn Operator) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    let ui = op.ui();
    let tune = ui.global::<TuneModel>();
    if !tune.get_active() {
        scroll::press(
            op,
            Control::named("Tune").kind("KitSegment"),
            scroll::Area::Inspector(None),
        )?;
    }
    op.wait_for("the Tune view did not open on a design", &mut || {
        tune.get_active() && tune.get_has_design()
    })
}

/// Clicks the Tune list's row of the tier called `name`.
fn tune_pick(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    show_tune(op)?;
    let ui = op.ui();
    let tune = ui.global::<TuneModel>();
    let row = tune
        .get_tiers()
        .iter()
        .find(|row| row.name.as_str() == name)
        .ok_or_else(|| format!("the Tune list has no tier {name:?}"))?;
    let prefix = format!("{} {}, ", row.code, row.name);
    scroll::press(
        op,
        Control::starting(&prefix).role(AccessibleRole::ListItem),
        scroll::Area::Inspector(None),
    )?;
    wait_picked(op, "the click on its row", name)
}

/// Waits for the Tune view to name the tier `name`; `how` is what should have picked it.
fn wait_picked(op: &mut dyn Operator, how: &str, name: &str) -> Result<(), String> {
    let ui = op.ui();
    let tune = ui.global::<TuneModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        tune.get_has_selection() && title_names_tier(&tune.get_title(), name)
    }) {
        Ok(())
    } else {
        Err(format!(
            "{how} did not pick {name}; the title reads \"{}\"",
            tune.get_title()
        ))
    }
}

/// Presses a button of the Tune tab, scrolled into view.
fn tune_button(op: &mut dyn Operator, label: &str) -> Result<(), String> {
    scroll::press(
        op,
        Control::named(label).inside_component("TuneTab"),
        scroll::Area::Inspector(None),
    )
}

/// Nudges the picked tier, the one called `name`, by 0.1 degrees.
fn nudge_picked(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    let ui = op.ui();
    let before = tier_angle(&ui, name);
    tune_button(op, "+0.1")?;
    op.wait_for("+0.1 did not move the tier's angle", &mut || {
        tier_angle(&ui, name) != before
    })?;
    op.credit("TuneModel.nudge");
    op.pause(Pause::Result)
}

/// Whether the tier called `name` still has the template's angle. A nudging step waits for the
/// event and for a moved angle, and one nudge brings both, so a moved tier is done already.
fn unmoved(op: &dyn Operator, step: Step<'_>, name: &str) -> Result<bool, String> {
    let start = start_angle(step.lesson, name)?;
    Ok(tier_is_at(&op.ui(), name, start))
}

/// The nudge of the pavilion main, picked with its row.
pub(super) fn nudge_pavilion(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let name = "Pavilion Main";
    if !unmoved(op, step, name)? {
        return Ok(());
    }
    tune_pick(op, name)?;
    nudge_picked(op, name)
}

/// The nudge of the crown main, picked with Next Tier.
pub(super) fn nudge_crown(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let name = "Crown Main";
    if !unmoved(op, step, name)? {
        return Ok(());
    }
    show_tune(op)?;
    tune_button(op, "Next Tier")?;
    wait_picked(op, "Next Tier", name)?;
    op.credit("TuneModel.next_tier");
    nudge_picked(op, name)
}

/// Accepts the picked tier.
pub(super) fn accept(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_tune(op)?;
    let ui = op.ui();
    let tune = ui.global::<TuneModel>();
    op.wait_for("Accept stayed disabled in the Tune view", &mut || {
        tune.get_can_accept()
    })?;
    let accepted = || tune.get_tiers().iter().filter(|row| row.accepted).count();
    let before = accepted();
    tune_button(op, "Accept")?;
    op.wait_for("Accept ticked no tier", &mut || accepted() > before)?;
    op.credit("TuneModel.accept");
    op.pause(Pause::Result)
}
