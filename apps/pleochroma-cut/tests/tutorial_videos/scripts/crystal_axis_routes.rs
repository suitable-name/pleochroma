//! Filmed routes of the five Crystal Axis lessons (`materials-orient-sapphire`,
//! `materials-tourmaline-axis-in-table`, `materials-best-blue-tanzanite`,
//! `materials-set-crystal-axis` and `planning-override-orientation`).
//!
//! Every step of these lessons is listed for this file (`pure_tables::MODULE_SCRIPTED`).
//! `Film::explicit_script` first works a reading step that the table of `harness_lessons::reading`
//! names, and asks `handles` after that. Each route
//! works the control the step names with the real pointer and then reads one model value back, so
//! a renamed button or a click that did nothing stops the video with a sentence instead of filming
//! something else.
//! The editor's steps run the shared routes (`harness_routes::stone`), the Rough Planner's steps
//! those of `harness_routes::planner`.
//!
//! The Tourmaline lesson measures the solved Emerald Step Cut for Along the Width. The other
//! lessons start from the Rich Teaching Design. The planner also needs the fixture library.

use super::planner_routes;
use crate::{director::Film, pacing};
use pleochroma_cut::{
    RoughPlanModel, SettingsModel,
    harness_lessons::film_command::FilmCommand,
    harness_routes::table::Key,
    harness_support,
};
use pleochroma_editor::guide::{
    viewing_events::{
        CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN, CRYSTAL_AXIS_AS_MATERIAL, CRYSTAL_AXIS_BEST_BLUE_CHOSEN,
        CRYSTAL_AXIS_DRAG_CANCELLED, CRYSTAL_AXIS_DRAGGED, CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
        CRYSTAL_AXIS_SET_FOR_STONE, CRYSTAL_AXIS_SHOWN, CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
        CRYSTAL_AXIS_VIOLET_CHOSEN, CRYSTAL_SECOND_AXIS_CHANGED, ROUGH_AXIS_SET,
        ROUGH_PLAN_FINISHED, ROUGH_PLANNER_OPENED, ROUGH_STONE_LOCKED, ROUGH_STONE_REASON_GIVEN,
    },
};
use slint::{ComponentHandle, Model};

/// The lessons this file routes.
const LESSONS: [&str; 5] = [
    "materials-orient-sapphire",
    "materials-tourmaline-axis-in-table",
    "materials-best-blue-tanzanite",
    "materials-set-crystal-axis",
    "planning-override-orientation",
];

/// Whether this module routes the lesson `id`.
pub(super) fn handles(id: &str) -> bool {
    LESSONS.contains(&id)
}

/// Films step `step` (from 0) of the Crystal Axis lesson the film is of.
pub(super) fn drive(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    let id = film.id.clone();
    match (id.as_str(), step) {
        ("materials-orient-sapphire" | "materials-set-crystal-axis", 1) => {
            film.film_material("Sapphire")
        }
        ("materials-tourmaline-axis-in-table", 1) => film.film_material("Tourmaline"),
        ("materials-best-blue-tanzanite", 1) => film.film_material("Tanzanite"),
        (
            "materials-orient-sapphire"
            | "materials-tourmaline-axis-in-table"
            | "materials-best-blue-tanzanite",
            2,
        ) => film.film_view_mode(1),
        ("materials-set-crystal-axis", 5) => undo_turn(film),
        ("planning-override-orientation", 1) => rough_set_axis(film, step),
        ("planning-override-orientation", 2) => film.drive_event(step, ROUGH_AXIS_SET),
        ("planning-override-orientation", 4) => film.drive_event(step, ROUGH_PLAN_FINISHED),
        ("planning-override-orientation", 5) => film.drive_event(step, ROUGH_STONE_REASON_GIVEN),
        ("planning-override-orientation", 6) => lock_and_replan(film, step),
        ("planning-override-orientation", 7) => planner_routes::open_stone(film, step),
        _ => shared_key(&id, step).map_or_else(
            || {
                Err(format!(
                    "no Crystal Axis route for step {} of {id}",
                    step + 1
                ))
            },
            |key| film.film_shared_step(key, step),
        ),
    }
}

/// The wait of the steps the shared routes do (`harness_routes::stone`).
fn shared_key(id: &str, step: usize) -> Option<Key> {
    let event = match (id, step) {
        ("materials-orient-sapphire", 3) | ("materials-set-crystal-axis", 2) => CRYSTAL_AXIS_SHOWN,
        ("materials-orient-sapphire", 4) => CRYSTAL_AXIS_SET_FOR_STONE,
        ("materials-orient-sapphire", 5) => CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
        ("materials-tourmaline-axis-in-table", 3) => CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
        ("materials-tourmaline-axis-in-table", 4) => {
            return Some(Key::Goal("the tourmaline axis runs lengthwise"));
        }
        ("materials-tourmaline-axis-in-table", 5) => CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN,
        ("materials-best-blue-tanzanite", 3) => CRYSTAL_SECOND_AXIS_CHANGED,
        ("materials-best-blue-tanzanite", 4) => CRYSTAL_AXIS_BEST_BLUE_CHOSEN,
        ("materials-best-blue-tanzanite", 5) => CRYSTAL_AXIS_VIOLET_CHOSEN,
        ("materials-set-crystal-axis", 3) => CRYSTAL_AXIS_DRAGGED,
        ("materials-set-crystal-axis", 4) => CRYSTAL_AXIS_DRAG_CANCELLED,
        ("materials-set-crystal-axis", 6) => CRYSTAL_AXIS_AS_MATERIAL,
        _ => return None,
    };
    Some(Key::Event(event))
}

// --- The editor ---------------------------------------------------------------------------

/// Undo takes the whole turn back.
fn undo_turn(film: &mut Film<'_>) -> Result<(), String> {
    let settings = film.ui.global::<SettingsModel>();
    film.film_command(FilmCommand::Undo)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
        !settings.get_c_axis_override_enabled()
    }) {
        return Err("Undo did not take the turn of the axis back".into());
    }
    film.hold(pacing::RESULT_HOLD)
}

// --- The Rough Planner --------------------------------------------------------------------

/// Step 2: opens the planner, models a block of Sapphire and presses Known in the Crystal Axis
/// step (the shared route of the `RoughAxisKnown` goal).
fn rough_set_axis(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    film.drive_event(step, ROUGH_PLANNER_OPENED)?;
    film.run_shared(Key::Goal("RoughAxisKnown"), step)?;
    film.hold(pacing::RESULT_HOLD)
}

/// Step 7: Lock on the first stone row, then Plan again. A locked stone is cut first, so the
/// new plan keeps it in its first row.
fn lock_and_replan(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    film.drive_event(step, ROUGH_STONE_LOCKED)?;
    film.drive_event(step, ROUGH_PLAN_FINISHED)?;
    let window =
        harness_support::rough_planner_window().ok_or("Rough Planner window is missing")?;
    let model = window.global::<RoughPlanModel>();
    if !model
        .get_stone_rows()
        .row_data(0)
        .is_some_and(|row| row.locked)
    {
        return Err("the second plan did not keep the locked stone in its first row".into());
    }
    film.hold(pacing::RESULT_HOLD)
}
