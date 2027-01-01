//! The Rough Planner: opening it, modeling the rough and planning. What is done with a plan's
//! layouts is in `results`, the crystal axis and the stone rows in `stones`.

mod results;
mod stones;

pub(super) use results::show_all_figures;
pub(super) use stones::read_the_rule;

use super::{
    control::Control,
    menu_bar::menu_bar_item,
    operator::{Operator, Pause},
    scroll::{self, Area},
    table::{Route, Step, event, goal},
};
use crate::{
    RoughPlanModel, RoughPlannerWindow,
    harness_effects::{plan_failure, plan_settled},
    harness_support::{self, SecondaryWindow},
};
use pleochroma_editor::guide::viewing_events::{
    ROUGH_AXIS_SET, ROUGH_CUT_FROM_VIEW, ROUGH_CUT_PLAN_OPENED, ROUGH_DESIGN_SELECTED,
    ROUGH_MODEL_UNDONE, ROUGH_PLAN_EXPORTED, ROUGH_PLAN_FINISHED, ROUGH_PLAN_SAVED,
    ROUGH_PLANNER_OPENED, ROUGH_RESULT_SELECTED, ROUGH_SAVED_PLAN_OPENED, ROUGH_SHAPE_CHOSEN,
    ROUGH_SHOWN_IN_LIBRARY, ROUGH_STONE_LOCKED, ROUGH_STONE_OPENED, ROUGH_STONE_REASON_GIVEN,
    ROUGH_VIEW_MOVED,
};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};
use uiprobe::AccessibleRole;

/// The planner's window.
pub(super) const PLANNER: SecondaryWindow = SecondaryWindow::RoughPlanner;

/// How long a plan of the lesson's rough may take.
const PLAN_TIMEOUT: Duration = Duration::from_secs(180);

/// The scroll area of the planner's left column (the steps).
pub const STEPS: Area<'static> = Area::Element("::left_scroll");

/// The block rough the lessons model, in millimeters.
const BLOCK: [(&str, &str); 3] = [
    ("Rough X (mm)", "18.4"),
    ("Rough Y (mm)", "11.0"),
    ("Rough Z (mm)", "9.6"),
];

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(ROUGH_PLANNER_OPENED, opened),
    event(ROUGH_PLAN_FINISHED, plan_finished),
    event(ROUGH_SHAPE_CHOSEN, shape_chosen),
    event(ROUGH_VIEW_MOVED, view_moved),
    event(ROUGH_CUT_FROM_VIEW, cut_from_view),
    event(ROUGH_MODEL_UNDONE, model_undone),
    event(ROUGH_RESULT_SELECTED, results::result_selected),
    event(ROUGH_DESIGN_SELECTED, results::design_selected),
    event(ROUGH_CUT_PLAN_OPENED, results::cut_plan_opened),
    event(ROUGH_SHOWN_IN_LIBRARY, results::shown_in_library),
    event(ROUGH_PLAN_SAVED, results::plan_saved),
    event(ROUGH_SAVED_PLAN_OPENED, results::saved_plan_opened),
    event(ROUGH_PLAN_EXPORTED, results::plan_exported),
    event(ROUGH_STONE_OPENED, results::stone_opened),
    goal("RoughAxisKnown", stones::axis_known),
    event(ROUGH_AXIS_SET, stones::axis_set),
    event(ROUGH_STONE_REASON_GIVEN, stones::reason_given),
    event(ROUGH_STONE_LOCKED, stones::locked),
];

/// The planner's window, which an earlier press opened.
pub(super) fn planner() -> Result<RoughPlannerWindow, String> {
    harness_support::rough_planner_window()
        .ok_or_else(|| "the Rough Planner window is not open".to_owned())
}

/// The control `label` of role `role` in the planner's window.
pub(super) const fn in_planner(label: &str, role: AccessibleRole) -> Control<'_> {
    Control::named(label).role(role).in_window(PLANNER)
}

/// The button `label` of the planner's window.
pub(super) const fn button(label: &str) -> Control<'_> {
    in_planner(label, AccessibleRole::Button)
}

/// The radio segment or tile `label` of the planner's window.
pub(super) const fn radio(label: &str) -> Control<'_> {
    in_planner(label, AccessibleRole::RadioButton)
}

/// Waits until `control` is on screen (`shown`) or gone, for as long as the app's background
/// work may take; `what` is the error.
pub(super) fn wait_shown(
    op: &mut dyn Operator,
    control: Control<'_>,
    shown: bool,
    what: &str,
) -> Result<(), String> {
    let limit = op.timeout();
    let started = Instant::now();
    while op.shows(control) != shown {
        if started.elapsed() >= limit {
            return Err(what.to_owned());
        }
        op.wait(Duration::from_millis(50), &mut || false);
    }
    Ok(())
}

/// Opens the planner from the Library menu, unless its window shows already.
pub(super) fn open_planner(op: &mut dyn Operator) -> Result<(), String> {
    if PLANNER.shown_window().is_none() {
        menu_bar_item(op, "Library", "Plan Rough...")?;
        op.wait_for("Library > Plan Rough did not open its window", &mut || {
            PLANNER.shown_window().is_some()
        })?;
        op.credit("RoughPlanModel.open");
    }
    op.attach(PLANNER)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    op.wait_for(
        "the planner did not count the Current Filter designs",
        &mut || model.get_filter_count() >= 0,
    )
}

/// Opens step `step` of the left column with its header, unless it is open.
///
/// The steps are 0 Rough, 1 Crystal Axis, 2 Shape Cuts and 3 Plan Settings. A closed step
/// builds no controls. The header numbers shift down by one when the material has no crystal
/// axis.
///
/// # Errors
///
/// The planner is not open, or the header did not open the step.
pub fn open_step(op: &mut dyn Operator, step: i32) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if model.get_open_step() == step {
        return Ok(());
    }
    let axis = model.get_axis_available();
    let header = match step {
        0 => "Step 1: Rough",
        1 => "Step 2: Crystal Axis",
        2 if axis => "Step 3: Shape Cuts",
        2 => "Step 2: Shape Cuts",
        _ if axis => "Step 4: Plan Settings",
        _ => "Step 3: Plan Settings",
    };
    scroll::press(op, button(header), STEPS)?;
    op.wait_for("the step's header did not open it", &mut || {
        model.get_open_step() == step
    })
}

/// Types `value` into the left column's field `label`, commits it with Return and waits for
/// `read` to show it.
fn fill(
    op: &mut dyn Operator,
    label: &str,
    value: &str,
    read: &dyn Fn() -> String,
) -> Result<(), String> {
    scroll::type_into(
        op,
        in_planner(label, AccessibleRole::TextInput),
        STEPS,
        value,
    )?;
    op.keys_in(Some(PLANNER), "Return")?;
    let timeout = op.timeout();
    if op.wait(timeout, &mut || read() == value) {
        op.credit("RoughPlanModel.base_field_committed");
        Ok(())
    } else {
        Err(format!(
            "{label} did not read back as {value:?}: it shows {:?}",
            read()
        ))
    }
}

/// Waits for the rough model's live readout.
fn model_is_valid(op: &mut dyn Operator) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let timeout = op.timeout();
    if op.wait(timeout, &mut || {
        !model.get_model_text().is_empty() && model.get_model_error().is_empty()
    }) {
        Ok(())
    } else {
        Err(format!(
            "the rough model gave no valid readout: {:?}",
            model.get_model_error()
        ))
    }
}

/// Models the lessons' block rough in the Rough step.
///
/// # Errors
///
/// The planner is not open, or a size did not reach a valid rough.
pub fn model_block(op: &mut dyn Operator) -> Result<(), String> {
    open_step(op, 0)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if model.get_base_kind() != 0 {
        scroll::press(op, radio("Block"), STEPS)?;
        op.wait_for("Block did not select the block rough", &mut || {
            model.get_base_kind() == 0
        })?;
    }
    for (label, value) in BLOCK {
        fill(op, label, value, &|| {
            match label {
                "Rough X (mm)" => model.get_rough_x(),
                "Rough Y (mm)" => model.get_rough_y(),
                _ => model.get_rough_z(),
            }
            .to_string()
        })?;
    }
    model_is_valid(op)
}

/// Sets Most Designs per Layout to `wanted` with the minus and plus of its stepper.
fn set_designs(op: &mut dyn Operator, wanted: i32) -> Result<(), String> {
    open_step(op, 3)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let have = model.get_max_designs();
    if have != wanted {
        let stepper = scroll::reveal(
            op,
            in_planner("Most Designs per Layout", AccessibleRole::Spinbox),
            STEPS,
        )?
        .rect;
        // The minus button is the stepper's left 30 px, the plus button its right 30 px.
        let x = if wanted < have {
            stepper.x + 15.0
        } else {
            stepper.x + stepper.w - 15.0
        };
        for _ in 0..(have - wanted).abs().min(98) {
            op.click_at(Some(PLANNER), (x, stepper.center().1))?;
        }
    }
    op.wait_for("Most Designs per Layout did not read back", &mut || {
        model.get_max_designs() == wanted
    })
}

/// Picks the Current Filter designs as candidates. The segment's label carries their count.
fn choose_current_filter(op: &mut dyn Operator) -> Result<(), String> {
    open_step(op, 3)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if !model.get_use_filter() {
        scroll::press(
            op,
            Control::starting("Current Filter")
                .role(AccessibleRole::RadioButton)
                .in_window(PLANNER),
            STEPS,
        )?;
    }
    op.wait_for("Current Filter was not selected", &mut || {
        model.get_use_filter()
    })
}

/// Presses Plan, answers the question about unsaved layouts and waits for this dispatch.
fn plan(op: &mut dyn Operator) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    op.wait_for("Plan is not ready", &mut || {
        model.get_filter_count() > 0 && !model.get_running() && !model.get_mesh_busy()
    })?;
    let (pressed, mut action) = harness_support::capture_plan_dispatch(|| op.press(button("Plan")));
    pressed?;
    // Layouts that were never saved are only replaced after a question.
    let timeout = op.timeout();
    if !op.wait(timeout, &mut || {
        let error = model.get_error_text();
        model.get_confirm_replace_open()
            || model.get_running()
            || plan_settled(harness_support::planner_plan_state(&window, action, &error))
    }) {
        return Err("Plan neither started nor asked about replacing the layouts".to_owned());
    }
    let asked = model.get_confirm_replace_open();
    if asked {
        op.pause(Pause::Menu)?;
        let (pressed, replacement) =
            harness_support::capture_plan_dispatch(|| op.press(button("Replace")));
        pressed?;
        action = replacement;
    }
    if !op.wait(PLAN_TIMEOUT, &mut || {
        let error = model.get_error_text();
        plan_settled(harness_support::planner_plan_state(&window, action, &error))
    }) {
        return Err("the requested plan did not end in time".to_owned());
    }
    let error = model.get_error_text();
    if let Some(why) = plan_failure(harness_support::planner_plan_state(&window, action, &error)) {
        return Err(why);
    }
    op.credit("RoughPlanModel.plan");
    if asked {
        op.credit("RoughPlanModel.confirm_replace");
    }
    op.pause(Pause::Result)
}

fn opened(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_planner(op)
}

fn plan_finished(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    open_planner(op)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    // The in-depth lessons name the block to type; the others plan what was modeled before.
    let type_block = step.lesson.starts_with("library-planner-")
        || model.get_model_text().is_empty()
        || !model.get_model_error().is_empty();
    if type_block {
        model_block(op)?;
    }
    set_designs(op, 1)?;
    choose_current_filter(op)?;
    plan(op)
}

fn shape_chosen(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_step(op, 0)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    scroll::press(op, radio("Cylinder"), STEPS)?;
    op.wait_for("Cylinder did not select the cylinder rough", &mut || {
        model.get_base_kind() == 1
    })?;
    op.credit("RoughPlanModel.set_base");
    fill(op, "Diameter (mm)", "12", &|| {
        model.get_cyl_diameter().to_string()
    })?;
    fill(op, "Length (mm)", "20", &|| {
        model.get_cyl_length().to_string()
    })?;
    model_is_valid(op)?;
    op.pause(Pause::Result)
}

/// The middle of the 3D view's picture.
fn picture(op: &mut dyn Operator) -> Result<(f32, f32), String> {
    op.rect(Control::element("::fit_view").in_window(PLANNER))
        .map(|rect| rect.center())
        .ok_or_else(|| "the Rough Planner's 3D view is missing".to_owned())
}

fn view_moved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    op.press(button("Front"))?;
    op.pause(Pause::Menu)?;
    op.wait_for("the 3D view kept drawing", &mut || !model.get_view_busy())?;
    let front = model.get_view_image();
    op.press(button("Top"))?;
    op.wait_for("Top did not turn the 3D view", &mut || {
        model.get_view_image() != front
    })?;
    op.credit("RoughPlanModel.view_preset");
    op.pause(Pause::Menu)?;
    op.press(button("Side"))?;
    op.pause(Pause::Menu)?;
    op.wait_for("the 3D view kept drawing", &mut || !model.get_view_busy())?;
    let side = model.get_view_image();
    let center = picture(op)?;
    op.wheel_at(Some(PLANNER), center, 0.0, 120.0)?;
    op.wait_for("the wheel did not zoom the 3D view", &mut || {
        model.get_view_image() != side
    })?;
    op.credit("RoughPlanModel.view_zoom");
    op.pause(Pause::Menu)?;
    op.wheel_at(Some(PLANNER), center, 0.0, -120.0)?;
    op.pause(Pause::Menu)?;
    op.press(button("Reset"))?;
    op.wait_for("the 3D view kept drawing", &mut || !model.get_view_busy())?;
    op.pause(Pause::Result)
}

fn cut_from_view(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    open_step(op, 2)?;
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let before = model.get_cuts().row_count();
    scroll::press(op, button("Face from View"), STEPS)?;
    op.wait_for("Face from View did not arm the picture", &mut || {
        model.get_face_from_view_armed()
    })?;
    // The pick reads the frame on screen, so that frame has to be drawn.
    op.wait_for("the 3D view kept drawing", &mut || !model.get_view_busy())?;
    let center = picture(op)?;
    op.click_at(Some(PLANNER), center)?;
    // The planner waits out its double-click interval before it adds the cut.
    op.pause(Pause::Result)?;
    let timeout = op.timeout();
    if !op.wait(timeout, &mut || model.get_cuts().row_count() == before + 1) {
        return Err(format!(
            "the click on the rough added no cut: hint={:?}, error={:?}",
            model.get_view_hint(),
            model.get_model_error()
        ));
    }
    op.credit("RoughPlanModel.view_click");
    op.pause(Pause::Result)
}

fn model_undone(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let cuts = model.get_cuts().row_count();
    if cuts == 0 {
        return Err("the model has no cut to take back".to_owned());
    }
    op.press(button("Undo"))?;
    op.wait_for("Undo did not take the cut back", &mut || {
        model.get_cuts().row_count() == cuts - 1
    })?;
    op.credit("RoughPlanModel.undo_shape");
    op.pause(Pause::Result)?;
    op.press(button("Redo"))?;
    op.wait_for("Redo did not bring the cut back", &mut || {
        model.get_cuts().row_count() == cuts
    })?;
    op.credit("RoughPlanModel.redo_shape");
    op.pause(Pause::Result)
}
