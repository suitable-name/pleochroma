//! Filmed routes of the six render-effects lessons (`materials-polish-quality`,
//! `materials-scratch-direction`, `materials-silk-sapphire`, `materials-opal-play-of-color`,
//! `materials-labradorite-schiller` and `materials-axis-curves`).
//!
//! Every step of these lessons, reading steps included, is listed for this file
//! (`pure_tables::MODULE_SCRIPTED`). `Film::explicit_script` first works a reading step that the
//! table of `harness_lessons::reading` names, and asks `handles` after that. The steps
//! without a recipe run the shared routes (`harness_routes::stone` and `materials`). What is worked here waits for
//! nothing (the toolbar's Surface Finish pill, the Play-of-Color switch): each reads one model
//! value back, so a renamed button or a click that did nothing stops the video with a sentence
//! instead of filming something else.
//!
//! What the routes need at run time: the Rich Teaching Design on the bench (the lessons start from
//! it) and, for the surface finish steps, the Advanced controls (the lessons unlock them).

use crate::{director::Film, pacing, targets};
use pleochroma_cut::{RenderEffectsModel, SurfaceModel, harness_routes::table::Key};
use pleochroma_editor::guide::viewing_events::{
    AXIS_CURVE_SAVED, CRYSTAL_AXIS_SET_FOR_STONE, STONE_HAZE_CHANGED,
};
use slint::ComponentHandle;

/// The lessons this file routes.
const LESSONS: [&str; 6] = [
    "materials-polish-quality",
    "materials-scratch-direction",
    "materials-silk-sapphire",
    "materials-opal-play-of-color",
    "materials-labradorite-schiller",
    "materials-axis-curves",
];

/// The Material Name typed for the curves lesson.
const CURVES_NAME: &str = "Tutorial curves";

/// Whether this module routes the lesson `id`.
pub(super) fn handles(id: &str) -> bool {
    LESSONS.contains(&id)
}

/// Films step `step` (from 0) of the render-effects lesson the film is of.
pub(super) fn drive(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    let id = film.id.clone();
    match (id.as_str(), step) {
        // Use it on the design: the saved material is picked in the Stone tab's Material list,
        // where it is listed after the built-ins.
        ("materials-axis-curves", 2) => {
            film.film_material(CURVES_NAME)?;
            film.hold(pacing::RESULT_HOLD)
        }
        // The Path-Traced step every lesson but the last has.
        ("materials-polish-quality" | "materials-scratch-direction", 1)
        | (
            "materials-silk-sapphire"
            | "materials-opal-play-of-color"
            | "materials-labradorite-schiller",
            2,
        ) => film.film_view_mode(1),
        ("materials-silk-sapphire", 1) => film.film_material("Sapphire"),
        ("materials-opal-play-of-color", 1) => film.film_material("Precious Opal (White)"),
        ("materials-labradorite-schiller", 1) => film.film_material("Labradorite"),
        // Surface finish: the reading step that shows the overlay.
        ("materials-scratch-direction", 3) => show_surface_finish(film),
        // Play-of-color.
        ("materials-opal-play-of-color", 3) => show_structure_switch(film, "Show Play-of-Color"),
        ("materials-labradorite-schiller", 3) => show_structure_switch(film, "Show Schiller"),
        ("materials-opal-play-of-color", 7) => film.film_material("Precious Opal (Black)"),
        // The Material Editor.
        ("materials-axis-curves", 1) => film.drive_event(step, AXIS_CURVE_SAVED),
        _ => shared_key(&id, step).map_or_else(
            || {
                Err(format!(
                    "no render-effects route for step {} of {id}",
                    step + 1
                ))
            },
            |key| film.film_shared_step(key, step),
        ),
    }
}

/// The wait of the steps the shared routes do (`harness_routes::stone` and `materials`).
fn shared_key(id: &str, step: usize) -> Option<Key> {
    let goal = match (id, step) {
        ("materials-polish-quality", 2) => "Crown Main polished to Commercial",
        ("materials-polish-quality", 3) => "Crown Main polished to Prepolish",
        ("materials-polish-quality", 5) => "Crown Main back to Ideal",
        ("materials-scratch-direction", 2) => "Pavilion Main polished to Prepolish",
        ("materials-scratch-direction", 5) => "Pavilion Main with a Custom Angle",
        ("materials-polish-quality", 4) => return Some(Key::Event(STONE_HAZE_CHANGED)),
        ("materials-silk-sapphire", 3) => return Some(Key::Event(CRYSTAL_AXIS_SET_FOR_STONE)),
        ("materials-silk-sapphire", 4) => "an inclusion preset chosen",
        ("materials-silk-sapphire", 5) => "Silk Turn dragged",
        ("materials-silk-sapphire", 6) => "the Cat's-Eye Silk preset chosen",
        ("materials-opal-play-of-color", 4) => "the Pinfire pattern chosen",
        ("materials-opal-play-of-color", 5) => "the Color Range changed",
        ("materials-opal-play-of-color", 6) => "a new seed drawn",
        ("materials-labradorite-schiller", 4) => "the Coverage changed",
        _ => return None,
    };
    Some(Key::Goal(goal))
}

// --- Surface finish -------------------------------------------------------------------------

/// The Solid view's Surface Finish toggle: on the toolbar, or in the Show menu of a narrow view.
fn show_surface_finish(film: &mut Film<'_>) -> Result<(), String> {
    let model = film.ui.global::<SurfaceModel>();
    if model.get_show_overlay() {
        return Err("Show Surface Finish is already on before the lesson clicks it".into());
    }
    film.click_solid_toggle("Surface Finish")
        .map_err(|why| format!("{why} (it is hidden in the Diagram view)"))?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || model.get_show_overlay()) {
        return Err("clicking the Surface Finish pill did not show the overlay".into());
    }
    film.hold(pacing::RESULT_HOLD)
}

// --- The Stone tab --------------------------------------------------------------------------

/// Opens the Stone tab's Play-of-Color (Schiller) fold card, which starts folded. Its title is the
/// material's own ("Play-of-Color" or "Schiller") while one is available.
fn open_structure_card(film: &mut Film<'_>) -> Result<(), String> {
    let model = film.ui.global::<RenderEffectsModel>();
    let title = if model.get_structure_available() {
        model.get_structure_title().to_string()
    } else {
        "Play-of-Color".to_owned()
    };
    film.open_stone_fold(&title, 8)
}

/// The reading step on the switch of the Play-of-Color (Schiller) card: choosing the material
/// switched it on, so the card is opened, the cursor rests on the switch and nothing is clicked.
fn show_structure_switch(film: &mut Film<'_>, label: &str) -> Result<(), String> {
    let model = film.ui.global::<RenderEffectsModel>();
    if !model.get_structure_on() {
        return Err(format!(
            "{label} is off: choosing the material did not switch it on"
        ));
    }
    open_structure_card(film)?;
    let switch = film.stone_control(label, |view| targets::run_label(view, label))?;
    film.glide_to(switch.center())?;
    film.hold(pacing::RESULT_HOLD)
}
