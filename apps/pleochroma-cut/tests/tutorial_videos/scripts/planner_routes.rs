//! Filmed steps of the Rough Planner in-depth lessons (`library-planner-model-rough`,
//! `library-planner-results`, `library-planner-saved-plans` and `library-planner-open-in-editor`).
//!
//! Every step of these four lessons is listed for this file (`pure_tables::MODULE_SCRIPTED`); the
//! steps that only advance with Next are answered first by the table of
//! `harness_lessons::reading`. What a step does in the planner is the shared route of its event
//! (`pleochroma_cut::harness_routes`); only what the video adds around it is here.

use crate::{director::Film, pacing};
use pleochroma_cut::{GuideModel, RoughPlanModel, harness_kit::said, harness_support};
use pleochroma_editor::guide::viewing_events::{
    ROUGH_CUT_FROM_VIEW, ROUGH_CUT_PLAN_OPENED, ROUGH_DESIGN_SELECTED, ROUGH_MODEL_UNDONE,
    ROUGH_PLAN_EXPORTED, ROUGH_PLAN_FINISHED, ROUGH_PLAN_SAVED, ROUGH_PLANNER_OPENED,
    ROUGH_RESULT_SELECTED, ROUGH_SAVED_PLAN_OPENED, ROUGH_SHAPE_CHOSEN, ROUGH_SHOWN_IN_LIBRARY,
    ROUGH_STONE_OPENED, ROUGH_VIEW_MOVED,
};
use slint::{ComponentHandle, Model};

/// Films step `step` (from 0) of the planner lesson the film is of.
pub(super) fn drive(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    let id = film.id.clone();
    let event = match (id.as_str(), step) {
        ("library-planner-model-rough", 0) => ROUGH_PLANNER_OPENED,
        ("library-planner-model-rough", 1) => ROUGH_SHAPE_CHOSEN,
        ("library-planner-model-rough", 2) => ROUGH_VIEW_MOVED,
        ("library-planner-model-rough", 3) => ROUGH_CUT_FROM_VIEW,
        ("library-planner-model-rough", 4) => ROUGH_MODEL_UNDONE,
        (
            "library-planner-results"
            | "library-planner-saved-plans"
            | "library-planner-open-in-editor",
            0,
        ) => return plan_a_layout(film, step),
        ("library-planner-results", 1) => ROUGH_RESULT_SELECTED,
        ("library-planner-results", 2) => ROUGH_DESIGN_SELECTED,
        ("library-planner-results", 3) => ROUGH_CUT_PLAN_OPENED,
        ("library-planner-results", 5) => ROUGH_SHOWN_IN_LIBRARY,
        ("library-planner-saved-plans", 1) => ROUGH_PLAN_SAVED,
        ("library-planner-saved-plans", 2) => ROUGH_SAVED_PLAN_OPENED,
        ("library-planner-saved-plans", 3) => ROUGH_PLAN_EXPORTED,
        ("library-planner-open-in-editor", 1) => return open_stone(film, step),
        ("library-planner-open-in-editor", 2) => return film.film_inspector_tab(1),
        _ => return Err(format!("no planner route for step {} of {id}", step + 1)),
    };
    film.drive_event(step, event)
}

/// Step 1 of the lessons that need results: opens the planner and plans a block. The later steps
/// pick among layouts, so there have to be two.
fn plan_a_layout(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    film.drive_event(step, ROUGH_PLANNER_OPENED)?;
    film.drive_event(step, ROUGH_PLAN_FINISHED)?;
    let window =
        harness_support::rough_planner_window().ok_or("Rough Planner window is missing")?;
    let model = window.global::<RoughPlanModel>();
    let layouts = model.get_results().row_count();
    if layouts < 2 {
        return Err(format!(
            "the plan gave {layouts} layouts (the lessons need at least two): {}",
            model.get_error_text()
        ));
    }
    Ok(())
}

/// Opens a planned stone in the editor, then takes the planner out of the video so the editor
/// shows.
pub(super) fn open_stone(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    film.drive_event(step, ROUGH_STONE_OPENED)?;
    let guide = film.ui.global::<GuideModel>();
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || guide.get_step_done()) {
        return Err(format!(
            "the planned stone did not reach the editor: toast {}",
            said::toast(film.ui)
                .map_or_else(String::new, |toast| toast.safe(&film.cfg.private_words))
        ));
    }
    // The main window shows the design now; the planner is not part of the picture any more.
    film.detach_window();
    film.hold(pacing::RESULT_HOLD)
}
