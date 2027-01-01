//! Writes one page of cutting mode into `CuttingModeModel`.
//!
//! All the wording comes from `pleochroma_editor::cutting_mode::display`; this only maps it onto
//! the model's properties and rows. Setting a property to the value it holds changes nothing, so
//! pushing a page again after a tick redraws only what moved.

use crate::{
    CmChip, CmScheduleRow, CuttingModeModel, MainWindow,
    gui::{
        index_list,
        model_sync::{patch_rows, push_rows},
    },
};
use pleochroma_cut_core::SheetOrientation;
use pleochroma_editor::cutting_mode::{
    CuttingPlan, StepSide,
    axis_picture::AxisPicture,
    dial::IndexWheel,
    display::{
        StepPage, angle_text, changed_line, done_line, index_cell, state_text, stone_caption,
        wheel_caption,
    },
    progress::Progress,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

/// Writes the schedule rows of `plan` (one per step, with its state) and the step count. The
/// texts of the rows depend on the plan only, so this runs once when a plan is installed.
pub(super) fn push_steps(ui: &MainWindow, plan: &CuttingPlan, progress: &Progress) {
    let model = ui.global::<CuttingModeModel>();
    model.set_step_count(i32::try_from(plan.steps.len()).unwrap_or(i32::MAX));
    push_rows(
        &model.get_schedule(),
        plan.steps
            .iter()
            .map(|step| CmScheduleRow {
                side: match step.side {
                    StepSide::Pavilion => 0,
                    StepSide::Girdle => 1,
                    StepSide::Crown => 2,
                },
                code: step.code.as_str().into(),
                angle: angle_text(step).into(),
                indices: index_cell(step).into(),
                state: progress.state(step).code(),
            })
            .collect(),
        |rows| model.set_schedule(rows),
    );
}

/// Pushes the page of the step at `position` of `plan`, with the marks `progress` holds, and
/// the progress line under it. The schedule rows of [`push_steps`] get their states.
/// `design_name` is the window title's design name.
///
/// A `position` past the last step clears the page.
pub(super) fn push_page(
    ui: &MainWindow,
    plan: &CuttingPlan,
    progress: &Progress,
    position: usize,
    design_name: &str,
) {
    let Some(page) = StepPage::new(&plan.steps, position, progress) else {
        clear_page(ui);
        return;
    };
    let step = &plan.steps[position];
    let wheel = IndexWheel::new(plan.gear_teeth, step, progress);
    let model = ui.global::<CuttingModeModel>();

    model.set_design_name(design_name.into());
    model.set_step_index(i32::try_from(position).unwrap_or(i32::MAX));
    model.set_heading(page.heading.into());
    model.set_tier_name(page.tier_name.into());
    model.set_side_label(page.side.into());
    model.set_angle_text(page.angle.into());
    push_rows(
        &model.get_chips(),
        page.chips
            .into_iter()
            .map(|chip| CmChip {
                text: chip.text.into(),
                ticked: chip.ticked,
            })
            .collect(),
        |rows| model.set_chips(rows),
    );
    model.set_meet_text(page.meet.into());
    model.set_depth_text(page.depth.into());
    model.set_mast_text(page.mast.into());
    model.set_cheater_text(page.cheater.into());
    model.set_notes_text(page.notes.into());
    // The first step says how the rough must sit for the crystal axis (the cutting sheet's
    // Orientation block, same wording).
    let orientation = plan.orientation_note().filter(|_| position == 0);
    model.set_orientation_text(orientation.unwrap_or_default().into());
    push_axis_picture(&model, plan.orientation.as_ref().filter(|_| position == 0));
    model.set_tool_text(page.tool.into());
    model.set_step_state(page.state.code());
    model.set_state_text(page.state_text.into());
    model.set_has_previous(page.has_previous);
    model.set_has_next(page.has_next);

    push_counts(&model, plan, progress);
    model.set_stone_caption(stone_caption(step, plan.steps.len()).into());
    model.set_wheel_caption(wheel_caption(plan.gear_teeth, step).into());

    push_states(&model, plan, progress);
    push_wheel(&model, wheel);
}

/// Writes the number of done steps, the progress line and the changed steps' line.
fn push_counts(model: &CuttingModeModel<'_>, plan: &CuttingPlan, progress: &Progress) {
    let counts = progress.counts(&plan.steps);
    model.set_done_count(i32::try_from(counts.done).unwrap_or(i32::MAX));
    model.set_progress_text(done_line(counts, plan.steps.len()).into());
    model.set_changed_text(changed_line(counts).into());
}

/// Writes the states of the schedule rows that moved.
fn push_states(model: &CuttingModeModel<'_>, plan: &CuttingPlan, progress: &Progress) {
    let states: Vec<i32> = plan
        .steps
        .iter()
        .map(|step| progress.state(step).code())
        .collect();
    patch_rows(&model.get_schedule(), &states, |row, state| {
        let moved = row.state != *state;
        row.state = *state;
        moved
    });
}

/// Writes the index wheel (ticks, spokes, marks and scale numbers) into the model.
fn push_wheel(model: &CuttingModeModel<'_>, wheel: IndexWheel) {
    model.set_wheel_minor(wheel.minor_ticks.into());
    model.set_wheel_major(wheel.major_ticks.into());
    model.set_wheel_spokes(wheel.spokes.into());
    push_rows(
        &model.get_wheel_marks(),
        index_list::wheel_marks(wheel.marks),
        |rows| model.set_wheel_marks(rows),
    );
    push_rows(
        &model.get_wheel_scale(),
        index_list::wheel_scale(wheel.scale),
        |rows| model.set_wheel_scale(rows),
    );
}

/// Whether the page on screen is the step at `position` of `plan` with the rows that step needs:
/// `rows` are the numbers of schedule rows, chips and wheel marks in the model.
fn page_matches(
    shown_step: i32,
    position: usize,
    rows: (usize, usize, usize),
    plan: &CuttingPlan,
) -> bool {
    let Some(step) = plan.steps.get(position) else {
        return false;
    };
    let (schedule, chips, marks) = rows;
    usize::try_from(shown_step) == Ok(position)
        && schedule == plan.steps.len()
        && chips == step.indices.len()
        && marks == step.indices.len()
}

/// Brings the page of the step at `position` up to date after a change of marks, touching only
/// what the marks moved: the state and the progress line, the chips and wheel marks whose
/// tick changed and the schedule rows whose state changed. Every row model stays, so a mark
/// does not rebuild the whole page.
///
/// Returns `false`, having changed nothing, when the page on screen is not the step at `position`
/// or its rows differ in number from what the steps now say; the caller then pushes the whole page.
pub(super) fn push_marks(
    ui: &MainWindow,
    plan: &CuttingPlan,
    progress: &Progress,
    position: usize,
) -> bool {
    let model = ui.global::<CuttingModeModel>();
    let (chips, marks) = (model.get_chips(), model.get_wheel_marks());
    let rows = (
        model.get_schedule().row_count(),
        chips.row_count(),
        marks.row_count(),
    );
    if !page_matches(model.get_step_index(), position, rows, plan) {
        return false;
    }
    let Some(step) = plan.steps.get(position) else {
        return false;
    };
    // The wheel's marks stand in the order of the step's indices, so chip `i` is mark `i`.
    let ticked: Vec<bool> = (0..step.indices.len())
        .map(|chip| progress.chip_ticked(step, chip))
        .collect();
    push_states(&model, plan, progress);
    patch_rows(&chips, &ticked, |row, ticked| {
        let moved = row.ticked != *ticked;
        row.ticked = *ticked;
        moved
    });
    patch_rows(&marks, &ticked, |row, ticked| {
        let moved = row.ticked != *ticked;
        row.ticked = *ticked;
        moved
    });
    let state = progress.state(step);
    model.set_step_state(state.code());
    model.set_state_text(state_text(state).into());
    push_counts(&model, plan, progress);
    true
}

/// The crystal axis picture for `block`, the first step's orientation; cleared when there is none.
fn push_axis_picture(model: &CuttingModeModel<'_>, block: Option<&SheetOrientation>) {
    let picture = block.map(AxisPicture::new);
    model.set_axis_shown(picture.is_some());
    model.set_axis_frame(
        picture
            .as_ref()
            .map_or_else(SharedString::new, |p| p.frame.as_str().into()),
    );
    model.set_axis_path(
        picture
            .as_ref()
            .map_or_else(SharedString::new, |p| p.axis.as_str().into()),
    );
    model.set_axis_dots_path(
        picture
            .as_ref()
            .map_or_else(SharedString::new, |p| p.axis_dots.as_str().into()),
    );
    model.set_axis_optic_path(
        picture
            .as_ref()
            .map_or_else(SharedString::new, |p| p.optic.as_str().into()),
    );
    model.set_axis_description(
        picture
            .as_ref()
            .map_or_else(SharedString::new, |p| p.description.as_str().into()),
    );
    model.set_axis_index_label(
        picture
            .as_ref()
            .map_or_else(SharedString::new, |p| p.index_label.as_str().into()),
    );
    model.set_axis_index_x(picture.as_ref().map_or(0.0, |p| p.index_label_x));
    model.set_axis_index_y(picture.as_ref().map_or(0.0, |p| p.index_label_y));
}

/// Empties the page: nothing to show (the screen is closed, or no step could be built).
pub(super) fn clear_page(ui: &MainWindow) {
    let model = ui.global::<CuttingModeModel>();
    model.set_step_count(0);
    model.set_step_index(0);
    model.set_heading(SharedString::new());
    model.set_tier_name(SharedString::new());
    model.set_side_label(SharedString::new());
    model.set_angle_text(SharedString::new());
    model.set_chips(ModelRc::default());
    model.set_meet_text(SharedString::new());
    model.set_depth_text(SharedString::new());
    model.set_mast_text(SharedString::new());
    model.set_cheater_text(SharedString::new());
    model.set_notes_text(SharedString::new());
    model.set_orientation_text(SharedString::new());
    push_axis_picture(&model, None);
    model.set_tool_text(SharedString::new());
    model.set_step_state(0);
    model.set_state_text(SharedString::new());
    model.set_has_previous(false);
    model.set_has_next(false);
    model.set_done_count(0);
    model.set_progress_text(SharedString::new());
    model.set_changed_text(SharedString::new());
    model.set_stone_caption(SharedString::new());
    model.set_wheel_caption(SharedString::new());
    model.set_schedule(ModelRc::default());
    model.set_wheel_minor(SharedString::new());
    model.set_wheel_major(SharedString::new());
    model.set_wheel_spokes(SharedString::new());
    model.set_wheel_marks(ModelRc::default());
    model.set_wheel_scale(ModelRc::default());
    super::picture::blank(ui);
}

#[cfg(test)]
mod tests;
