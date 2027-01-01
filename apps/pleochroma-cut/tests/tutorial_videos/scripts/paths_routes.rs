//! Filmed steps of the Explore Paths lesson (`optimizing-explore-paths`).
//!
//! Every step of this lesson is listed for this file (`pure_tables::MODULE_SCRIPTED`).
//! `Film::explicit_script` first works a reading step that the table of `harness_lessons::reading`
//! names, and asks `handles` after that. The steps that act run the shared routes (`harness_routes::solving::paths`); this file adds what only the video shows:
//! the hover over a card's rocked picture, the detail page and the Undo after Apply.

use crate::{
    director::Film,
    pacing,
    targets::{self, Spot},
};
use pleochroma_cut::{
    GuideModel, PathsModel, harness_lessons::film_command::FilmCommand,
    harness_routes::solving::paths,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The lesson this file routes.
const LESSON: &str = "optimizing-explore-paths";

/// Whether this module routes the lesson `id`.
pub(super) fn handles(id: &str) -> bool {
    id == LESSON
}

/// Films step `step` (from 0) of the Explore Paths lesson.
pub(super) fn drive(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    match step {
        1 => film.drive_event(step, "paths_sensed"),
        2 => film.drive_event(step, "paths_finished"),
        3 => preview(film, step),
        4 => read_the_costs(film),
        5 => apply_and_undo(film, step),
        _ => Err(format!(
            "no Explore Paths route for step {} of {LESSON}",
            step + 1
        )),
    }
}

/// The enabled button `label` anywhere in the main window (the gallery is not in the inspector).
fn window_button(film: &Film<'_>, label: &str) -> Result<Spot, String> {
    targets::role_label(&film.view(), label, AccessibleRole::Button, None)
        .ok_or_else(|| format!("the button {label:?} is not visible or not enabled"))
}

/// The title of the first card of the result.
fn first_title(film: &Film<'_>) -> Result<String, String> {
    film.ui
        .global::<PathsModel>()
        .get_cards()
        .row_data(0)
        .map(|card| card.title.to_string())
        .ok_or_else(|| "the run found no path, so there is no first card".to_owned())
}

/// The card of the path titled `title`.
fn card(film: &Film<'_>, title: &str) -> Option<Spot> {
    targets::role_label(
        &film.view(),
        &format!("Path {title}"),
        AccessibleRole::ListItem,
        None,
    )
}

/// The rocked picture of the card `card`, not the picture of another card or of the base tile.
fn rocked_picture_in(film: &Film<'_>, card: &Spot) -> Option<Spot> {
    let view = film.view();
    let size = view.size;
    view.root
        .query_descendants()
        .match_accessible_role(AccessibleRole::Image)
        .match_predicate(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.starts_with("Rocked "))
        })
        .find_all()
        .iter()
        .map(Spot::of)
        .find(|spot| {
            let (x, y) = spot.center();
            spot.usable(size)
                && x >= card.x
                && x <= card.x + card.w
                && y >= card.y
                && y <= card.y + card.h
        })
}

/// Step 4: previews the first card through the shared route and hovers its rocked picture.
fn preview(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    let title = first_title(film)?;
    film.drive_event(step, "paths_previewed")?;
    // The rocked picture shows your design at the same pose while the pointer is over it. The
    // first grid tile is the base design's, so the picture is looked for inside the card.
    if let Some(picture) = card(film, &title).and_then(|card| rocked_picture_in(film, &card)) {
        film.glide_to(picture.center())?;
        film.hold(pacing::RESULT_HOLD)?;
    }
    Ok(())
}

/// Step 5: rests on the first card's chips, opens its detail page with More and goes back with
/// All Paths.
fn read_the_costs(film: &mut Film<'_>) -> Result<(), String> {
    let paths_model = film.ui.global::<PathsModel>();
    let title = first_title(film)?;
    paths::leave_preview_bar(film)?;
    if let Some(card) = card(film, &title) {
        film.glide_to(card.center())?;
        film.hold(pacing::TARGET_HOLD)?;
    }
    let more = window_button(film, &format!("More about {title}"))?;
    film.click_and_invoke(&more)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || paths_model.get_detail_open()) {
        return Err(format!("More about {title:?} did not open the detail page"));
    }
    film.hold(pacing::TARGET_HOLD)?;
    let all = window_button(film, "All Paths")?;
    film.click_and_invoke(&all)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || !paths_model.get_detail_open()) {
        return Err("All Paths did not close the detail page".into());
    }
    film.hold(pacing::MENU_HOLD)
}

/// Step 6: applies the first card, waits for the lesson to see it, and presses Undo.
fn apply_and_undo(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    film.drive_event(step, "paths_applied")?;
    let guide = film.ui.global::<GuideModel>();
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || guide.get_step_done()) {
        return Err("Apply did not complete the lesson step".to_owned());
    }
    film.hold(pacing::RESULT_HOLD)?;
    let before = film.settlement_start();
    film.film_command(FilmCommand::Undo)?;
    film.settle_solve_and_render(before, crate::settle_rules::SettleNeed::Observe)?;
    film.hold(pacing::RESULT_HOLD)
}
