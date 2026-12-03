//! Filmed route of the Explore Paths lesson (`optimizing-explore-paths`).
//!
//! Every step of the lesson is routed here (`pure_tables::MODULE_SCRIPTED`), reading steps
//! included, so the match in `scripts.rs` stays a list of arms. Each route works the control the
//! step names with the real pointer, found by its accessible role and label (the Paths view's
//! controls, the gallery's cards and the detail page), and then waits on the state of `PathsModel`
//! (the sensing has landed, the run has ended, the preview is on), never on a fixed time. The
//! route never raises a tutorial event: the app reports `paths_sensed`, `paths_finished`,
//! `paths_previewed` and `paths_applied` itself.
//!
//! A card's label holds the path's title, which the route cannot know in advance: it reads the
//! title of the first card from `PathsModel.cards` and builds the label from it ("Preview <title>",
//! "More about <title>", "Apply <title>").
//!
//! What the route needs at run time: the Rich Teaching Design on the bench (the lesson starts from
//! it), the Optimize tab with its Paths segment, and a run that returns at least one path.

use crate::{
    director::Film,
    pacing,
    targets::{self, Spot},
};
use pleochroma_cut::{EditorModel, GuideModel, PathsModel};
use pleochroma_editor::guide::CMD_UNDO;
use slint::{ComponentHandle, Model};
use std::{fmt::Write as _, time::Duration};
use uiprobe::AccessibleRole;

/// The lesson this file routes.
const LESSON: &str = "optimizing-explore-paths";

/// How long a "Look at This Design" sensing may take: a few seconds of tracing, more on a loaded
/// machine.
const SENSE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a Quick run may take.
const EXPLORE_TIMEOUT: Duration = Duration::from_secs(600);

/// The Optimize tab's index in the inspector.
const OPTIMIZE_TAB: i32 = 2;

/// The `PathsModel.size` of the Quick tile.
const QUICK: i32 = 0;

/// The `PathsModel.mode` of the split layout (the 3D view beside the gallery, no preview bar).
const SPLIT_MODE: i32 = 3;

/// Whether this module routes the lesson `id`.
pub(super) fn handles(id: &str) -> bool {
    id == LESSON
}

/// Films step `step` (from 0) of the Explore Paths lesson.
pub(super) fn drive(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    match step {
        // The first step only looks at the stone face up.
        0 => film.hold(pacing::TARGET_HOLD),
        1 => sense(film),
        2 => explore(film),
        3 => preview(film),
        4 => read_the_costs(film),
        5 => apply_and_undo(film),
        _ => Err(format!(
            "no Explore Paths route for step {} of {LESSON}",
            step + 1
        )),
    }
}

/// The control in the inspector's form with `label`, tried with each of `roles` in turn.
fn form_control(
    film: &mut Film<'_>,
    label: &str,
    roles: &[AccessibleRole],
) -> Result<Spot, String> {
    for &role in roles {
        if let Some(spot) = film.inspector_form_control(label, role)? {
            return Ok(spot);
        }
    }
    Err(format!("{label:?} is not visible in the Paths view"))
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

/// Opens the Optimize tab and picks the Paths segment, unless the Paths view is open already.
fn open_paths_mode(film: &mut Film<'_>) -> Result<(), String> {
    if film.ui.global::<EditorModel>().get_inspector_tab() != OPTIMIZE_TAB {
        film.film_inspector_tab(OPTIMIZE_TAB)?;
    }
    let paths = film.ui.global::<PathsModel>();
    if paths.get_active() {
        return Ok(());
    }
    let segment = form_control(
        film,
        "Paths",
        &[
            AccessibleRole::RadioButton,
            AccessibleRole::Tab,
            AccessibleRole::Button,
        ],
    )?;
    film.click_and_invoke(&segment)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || paths.get_active()) {
        return Err("the Paths segment did not open the Paths view".into());
    }
    film.hold(pacing::MENU_HOLD)
}

/// Step 2: opens the Paths view and clicks Look at This Design.
fn sense(film: &mut Film<'_>) -> Result<(), String> {
    open_paths_mode(film)?;
    let button = form_control(film, "Look at This Design", &[AccessibleRole::Button])?;
    film.click_and_invoke(&button)?;
    let paths = film.ui.global::<PathsModel>();
    if !pacing::wait_lapse(&mut film.rec, SENSE_TIMEOUT, || {
        paths.get_has_sensing() && !paths.get_looking()
    })? {
        return Err(format!(
            "the sensing did not land in time: looking={}, has_sensing={}",
            paths.get_looking(),
            paths.get_has_sensing()
        ));
    }
    film.hold(pacing::RESULT_HOLD)
}

/// Step 3: picks Quick, clicks Explore Paths and waits for the cards.
fn explore(film: &mut Film<'_>) -> Result<(), String> {
    let paths = film.ui.global::<PathsModel>();
    let quick = form_control(
        film,
        "Quick",
        &[AccessibleRole::RadioButton, AccessibleRole::Button],
    )?;
    film.click_and_invoke(&quick)?;
    if paths.get_size() != QUICK {
        return Err(format!(
            "the Quick tile did not select the Quick run size: size={}",
            paths.get_size()
        ));
    }
    film.hold(pacing::MENU_HOLD)?;
    let button = form_control(film, "Explore Paths", &[AccessibleRole::Button])?;
    film.click_and_invoke(&button)?;
    if !pacing::wait_lapse(&mut film.rec, EXPLORE_TIMEOUT, || {
        !paths.get_running() && paths.get_has_result()
    })? {
        return Err(format!(
            "the Design Paths run did not end in time: running={}, status={:?}",
            paths.get_running(),
            paths.get_status()
        ));
    }
    if paths.get_cards().row_count() == 0 {
        return Err(no_path_finding(&paths));
    }
    film.hold(pacing::RESULT_HOLD)
}

/// The finding for a run that returned no path: what the app itself says about the empty result.
///
/// This is not a lookup problem: the later steps need a card, and the lesson design gave none.
fn no_path_finding(paths: &PathsModel<'_>) -> String {
    let mut text = format!(
        "the Quick run found no path on the lesson design: {}",
        paths.get_summary()
    );
    for (name, value) in [
        ("status", paths.get_status().to_string()),
        ("notice", paths.get_notice().to_string()),
        ("what was tried", paths.get_tried_line().to_string()),
        ("held back", paths.get_held_back().to_string()),
    ] {
        if !value.is_empty() {
            let _ = write!(text, " | {name}: {value}");
        }
    }
    text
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

/// Goes back from the viewport-alone preview to the cards, when the preview bar is up.
///
/// In the whole-slot and cover layouts the bar hides the cards, so every card control needs it
/// gone first.
fn leave_preview_bar(film: &mut Film<'_>) -> Result<(), String> {
    let paths = film.ui.global::<PathsModel>();
    if !paths.get_preview_alone() {
        return Ok(());
    }
    let back = window_button(film, "Back to Paths")?;
    film.click_and_invoke(&back)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || !paths.get_preview_alone()) {
        return Err("Back to Paths did not bring the cards back".into());
    }
    film.hold(pacing::MENU_HOLD)
}

/// Step 4, in the lesson's order: previews the first card, goes back to the cards when the
/// viewport took their place, and hovers the card's rocked picture.
fn preview(film: &mut Film<'_>) -> Result<(), String> {
    let paths = film.ui.global::<PathsModel>();
    let title = first_title(film)?;
    let button = window_button(film, &format!("Preview {title}"))?;
    film.click_and_invoke(&button)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || paths.get_previewed() == 0) {
        return Err(format!(
            "the preview of {title:?} did not come on: previewed={}",
            paths.get_previewed()
        ));
    }
    film.hold(pacing::RESULT_HOLD)?;
    // In the cover and whole-slot layouts the preview shows the viewport alone under its bar;
    // the split layout keeps the cards beside it and has no bar to go back from.
    if paths.get_preview_alone() {
        leave_preview_bar(film)?;
    } else if paths.get_mode() != SPLIT_MODE {
        film.note_once(
            "paths-no-preview-bar",
            "Explore Paths step 4: the gallery covers the 3D view here and no preview bar came up, \
             so there was no Back to Paths control to click"
                .to_owned(),
        );
    }
    // The rocked picture shows your design at the same pose while the pointer is over it. The
    // first grid tile is the base design's, so the picture is looked for inside the card.
    let card = targets::role_label(
        &film.view(),
        &format!("Path {title}"),
        AccessibleRole::ListItem,
        None,
    );
    let picture = card.and_then(|card| rocked_picture_in(film, &card));
    if let Some(picture) = picture {
        film.glide_to(picture.center())?;
        film.hold(pacing::RESULT_HOLD)?;
    }
    Ok(())
}

/// Step 5: rests on the first card's chips, opens its detail page with More and goes back with
/// All Paths.
fn read_the_costs(film: &mut Film<'_>) -> Result<(), String> {
    let paths = film.ui.global::<PathsModel>();
    let title = first_title(film)?;
    leave_preview_bar(film)?;
    let card = targets::role_label(
        &film.view(),
        &format!("Path {title}"),
        AccessibleRole::ListItem,
        None,
    );
    if let Some(card) = card {
        film.glide_to(card.center())?;
        film.hold(pacing::TARGET_HOLD)?;
    }
    let more = window_button(film, &format!("More about {title}"))?;
    film.click_and_invoke(&more)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || paths.get_detail_open()) {
        return Err(format!("More about {title:?} did not open the detail page"));
    }
    film.hold(pacing::TARGET_HOLD)?;
    let all = window_button(film, "All Paths")?;
    film.click_and_invoke(&all)?;
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || !paths.get_detail_open()) {
        return Err("All Paths did not close the detail page".into());
    }
    film.hold(pacing::MENU_HOLD)
}

/// Step 6: applies the first card, waits for the lesson to see it, and presses Undo.
fn apply_and_undo(film: &mut Film<'_>) -> Result<(), String> {
    let title = first_title(film)?;
    leave_preview_bar(film)?;
    let apply = window_button(film, &format!("Apply {title}"))?;
    film.click_and_invoke(&apply)?;
    let guide = film.ui.global::<GuideModel>();
    if !pacing::wait_real(pacing::STEP_TIMEOUT, || guide.get_step_done()) {
        return Err(format!("Apply {title:?} did not complete the lesson step"));
    }
    film.hold(pacing::RESULT_HOLD)?;
    film.film_command(CMD_UNDO)?;
    film.settle_solve_and_render();
    film.hold(pacing::RESULT_HOLD)
}
