//! The real result of Design Paths for the gallery shots: the Rich Teaching Design on the bench, a
//! Quick run through the model's callbacks, and the traced pictures the cards show.
//!
//! The shots `paths_3_gallery`, `paths_4_detail`, `paths_6_popout` and `paths_9_preview_bar` call
//! [`result`] first and then one of [`open_detail`], [`start_preview`] or [`popout`]. The app is
//! relaunched on a fresh profile before every shot, so each shot makes the design and runs the
//! search again. The flow is the lesson's (`optimizing-explore-paths`): "Look at This Design", the
//! Quick size, "Explore Paths", with the model's callbacks in place of the pointer.

use crate::{
    kit::{Sc, size_window},
    support::app::pump,
};
use pleochroma_cut::{
    EditorModel, PathsModel, PathsWindow, SolidPreviewModel, TemplateGalleryModel,
};
use slint::{ComponentHandle, Model};
use std::fmt::Write as _;
use uiprobe::screenshot::Shot;

/// The wide window of these shots, logical pixels.
const WIDE: (u32, u32) = (1440, 900);
/// The pop-out window's size, logical pixels.
const POPOUT_SIZE: (u32, u32) = (1100, 760);
/// The words every shot's design is found by in the New Design dialog.
const TEMPLATE_TITLE: &str = "Rich Teaching Design";
/// The Optimize tab's index in the inspector.
const OPTIMIZE_TAB: i32 = 2;
/// The `PathsModel.size` of the Quick tile.
const QUICK: i32 = 0;
/// The `PathsModel.mode` of the split layout (the 3D view beside the gallery).
const SPLIT_MODE: i32 = 3;
/// The `PathsModel.mode` of the gallery in its own window.
const WINDOW_MODE: i32 = 4;
/// How long the New Design dialog may take to list its cards, in seconds.
const DIALOG_SECS: u64 = 15;
/// How long a template design may take to be created and solved, in seconds.
const CREATE_SECS: u64 = 180;
/// How long "Look at This Design" may take, in seconds.
const SENSE_SECS: u64 = 120;
/// How long a Quick run may take, in seconds.
const EXPLORE_SECS: u64 = 600;
/// How long the pictures of the cards may take to be traced, in seconds.
const PICTURE_SECS: u64 = 180;
/// How long the detail page may take to measure its figures, in seconds.
const DETAIL_SECS: u64 = 120;
/// How long a preview may take to come on, in seconds.
const PREVIEW_SECS: u64 = 30;

// ---------------------------------------------------------------------------------------------
// The design and the run
// ---------------------------------------------------------------------------------------------

/// Creates the Rich Teaching Design from the New Design dialog's model and waits until it is solved.
fn create_design(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    let gallery = ui.global::<TemplateGalleryModel>();
    editor.set_new_dialog_open(true);
    let listed = Sc::wait(DIALOG_SECS, || {
        gallery.get_shapes().row_count() > 0
            && gallery.get_gear_options().row_count() > 0
            && gallery.get_material_options().row_count() > 0
    });
    if !listed {
        return Err(format!(
            "the New Design dialog listed no templates within {DIALOG_SECS} s"
        ));
    }
    let titles: Vec<(String, i32)> = gallery
        .get_shapes()
        .iter()
        .chain(gallery.get_variants().iter())
        .chain(gallery.get_blank().iter())
        .map(|card| (card.name.to_string(), card.template_index))
        .collect();
    let Some(index) = titles
        .iter()
        .find(|(name, _)| name.contains(TEMPLATE_TITLE))
        .map(|(_, index)| *index)
    else {
        let seen: Vec<&str> = titles.iter().map(|(name, _)| name.as_str()).collect();
        return Err(format!(
            "no template called {TEMPLATE_TITLE:?} in the New Design dialog; titles seen: {seen:?}"
        ));
    };
    editor.set_new_template_index(index);
    gallery.invoke_template_chosen(index);
    pump(200);
    gallery.invoke_create(
        index,
        gallery.get_gear_index(),
        gallery.get_material_index(),
        gallery.get_width_text(),
    );
    pump(200);
    if editor.get_new_dialog_open() {
        editor.set_new_dialog_open(false);
    }
    let made = Sc::wait(CREATE_SECS, || {
        editor.get_has_design()
            && editor.get_tiers().row_count() > 0
            && !editor.get_solve_running()
            && editor.get_facet_count() > 0
    });
    if !made {
        return Err(format!(
            "the {TEMPLATE_TITLE} was not created and solved within {CREATE_SECS} s"
        ));
    }
    let solid = ui.global::<SolidPreviewModel>();
    let _ = Sc::wait(60, || solid.get_has_solid());
    editor.invoke_material_suggestion_dismiss();
    pump(600);
    sc.ctx.app.clear_notice();
    Ok(())
}

/// Opens the Paths view of the Optimize tab (the segment's work).
fn open_paths(sc: &Sc<'_, '_>) {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    model.set_active(true);
    model.invoke_mode_changed();
    pump(500);
}

/// "Look at This Design": waits until the sensing has landed.
fn look_at_design(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    model.invoke_look_at_design();
    pump(300);
    let landed = Sc::wait(SENSE_SECS, || {
        model.get_has_sensing() && !model.get_looking()
    });
    if !landed {
        return Err(format!(
            "the sensing did not land within {SENSE_SECS} s: looking={}, has_sensing={}, status={:?}",
            model.get_looking(),
            model.get_has_sensing(),
            model.get_status().to_string()
        ));
    }
    pump(300);
    Ok(())
}

/// The finding for a run that returned no path: what the app itself says about the empty result.
fn no_path_finding(model: &PathsModel<'_>) -> String {
    let mut text = format!(
        "the Quick run found no path on the {TEMPLATE_TITLE}: {}",
        model.get_summary()
    );
    for (name, value) in [
        ("status", model.get_status().to_string()),
        ("notice", model.get_notice().to_string()),
        ("what was tried", model.get_tried_line().to_string()),
        ("held back", model.get_held_back().to_string()),
    ] {
        if !value.is_empty() {
            let _ = write!(text, " | {name}: {value}");
        }
    }
    text
}

/// The Quick size, then "Explore Paths": waits until the run has a result with at least one path.
fn explore_quick(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    model.set_size(QUICK);
    model.invoke_size_picked(QUICK);
    pump(300);
    if !model.get_can_explore() {
        return Err(format!(
            "Explore Paths is not offered: {:?}",
            model.get_explore_hint().to_string()
        ));
    }
    model.invoke_explore();
    pump(300);
    let done = Sc::wait(EXPLORE_SECS, || {
        !model.get_running() && model.get_has_result()
    });
    if !done {
        return Err(format!(
            "the Quick run did not end within {EXPLORE_SECS} s: running={}, status={:?}",
            model.get_running(),
            model.get_status().to_string()
        ));
    }
    if model.get_cards().row_count() == 0 {
        return Err(no_path_finding(&model));
    }
    Ok(())
}

/// Whether the base tile or a card still carries the tracing tag.
fn still_tracing(model: &PathsModel<'_>) -> bool {
    !model.get_base_pictures().tag.is_empty()
        || model
            .get_card_pictures()
            .iter()
            .any(|pictures| !pictures.tag.is_empty())
}

/// Waits until every picture is traced; a timeout is a note, not an error.
fn wait_for_pictures(sc: &mut Sc<'_, '_>) {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    let traced = Sc::wait(PICTURE_SECS, || {
        let cards = model.get_cards().row_count();
        cards > 0 && model.get_card_pictures().row_count() == cards && !still_tracing(&model)
    });
    if !traced {
        sc.note(format!(
            "the pictures of the paths were still being traced after {PICTURE_SECS} s; photographed anyway"
        ));
    }
    pump(500);
}

/// The Rich Teaching Design with a finished Quick run and the gallery open.
///
/// Afterwards the design is on the bench in a 1440 x 900 window, the inspector shows the Optimize
/// tab's Paths view, the run has at least one path with its traced pictures, and the gallery is
/// open.
///
/// # Errors
///
/// The design is not created, the run does not land, or it finds no path.
pub fn result(sc: &mut Sc<'_, '_>) -> Result<(), String> {
    create_design(sc)?;
    size_window(sc.ctx.app.ui(), WIDE);
    sc.set_inspector_tab(OPTIMIZE_TAB);
    open_paths(sc);
    look_at_design(sc)?;
    explore_quick(sc)?;
    wait_for_pictures(sc);
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    if !model.get_gallery_open() {
        model.set_gallery_open(true);
    }
    pump(600);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The shots' states
// ---------------------------------------------------------------------------------------------

/// Opens the first path's detail page and waits for its figures.
///
/// # Errors
///
/// There is no first path.
pub fn open_detail(sc: &mut Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    if model.get_cards().row_count() == 0 {
        return Err("the result has no first path to open".to_owned());
    }
    model.set_selected(0);
    model.invoke_select(0);
    model.invoke_open_detail(0);
    model.set_detail_open(true);
    pump(300);
    let measured = Sc::wait(DETAIL_SECS, || {
        let groups = model.get_detail_groups();
        groups.row_count() > 0 && !groups.iter().any(|group| group.measuring)
    });
    if !measured {
        sc.note(format!(
            "the detail page was still measuring its figures after {DETAIL_SECS} s; photographed anyway"
        ));
    }
    pump(500);
    Ok(())
}

/// Previews the first path with the viewport alone under the preview bar and lets the view settle.
///
/// # Errors
///
/// There is no first path, or the preview does not come on.
pub fn start_preview(sc: &mut Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    if model.get_cards().row_count() == 0 {
        return Err("the result has no first path to preview".to_owned());
    }
    model.set_selected(0);
    model.invoke_select(0);
    model.invoke_preview(0);
    let on = Sc::wait(PREVIEW_SECS, || model.get_previewed() == 0);
    if !on {
        return Err(format!(
            "the preview of the first path did not come on within {PREVIEW_SECS} s: previewed={}",
            model.get_previewed()
        ));
    }
    let mode = model.get_mode();
    if mode == SPLIT_MODE || mode == WINDOW_MODE {
        sc.note(format!(
            "the gallery is in mode {mode} (split or window), so the preview shows no bar over a lone viewport"
        ));
    } else {
        model.set_preview_alone(true);
    }
    crate::explore_shots::hide_gestures(sc);
    pump(500);
    let solid = ui.global::<SolidPreviewModel>();
    let _ = Sc::wait(60, || solid.get_has_solid());
    pump(1000);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The pop-out window
// ---------------------------------------------------------------------------------------------

/// Copies the base tile, the cards and their pictures, and the lines of the gallery.
fn copy_cards(source: &PathsModel<'_>, target: &PathsModel<'_>) {
    target.set_has_sensing(source.get_has_sensing());
    target.set_weaknesses(source.get_weaknesses());
    target.set_has_base(source.get_has_base());
    target.set_base_tile(source.get_base_tile());
    target.set_base_pictures(source.get_base_pictures());
    target.set_has_result(source.get_has_result());
    target.set_cards(source.get_cards());
    target.set_card_pictures(source.get_card_pictures());
    target.set_notice(source.get_notice());
    target.set_tried_line(source.get_tried_line());
    target.set_tried_rows(source.get_tried_rows());
    target.set_held_back(source.get_held_back());
    target.set_held_back_link(source.get_held_back_link());
    target.set_stopped_early(source.get_stopped_early());
    target.set_summary(source.get_summary());
    target.set_footer_text(source.get_footer_text());
    target.set_scored_on(source.get_scored_on());
    target.set_rated_tilt(source.get_rated_tilt());
}

/// Copies the selection, the preview and the remaining state the gallery and its cards read.
fn copy_state(source: &PathsModel<'_>, target: &PathsModel<'_>) {
    target.set_can_refresh_pictures(source.get_can_refresh_pictures());
    target.set_hover_label(source.get_hover_label());
    target.set_dismissed_count(source.get_dismissed_count());
    target.set_breadcrumb(source.get_breadcrumb());
    target.set_tried_open(source.get_tried_open());
    target.set_selected(source.get_selected());
    target.set_previewed(source.get_previewed());
    target.set_previewed_title(source.get_previewed_title());
    target.set_running(source.get_running());
    target.set_status(source.get_status());
    target.set_status_tone(source.get_status_tone());
    target.set_size(source.get_size());
    target.set_size_details(source.get_size_details());
    target.set_gallery_open(true);
    target.set_window_advanced(true);
}

/// The gallery with the real result in its own window of 1100 x 760 logical pixels.
///
/// The app keeps its own window out of reach, so this one is made and given the main window's
/// data: the cards, the pictures, the base tile, the summary and the footer lines. The properties
/// that only the Slint side derives (`progress`, `base_card`, `inline_run_line`) are not copied:
/// `base_card` follows `base_tile`, and the other two are not read by the gallery's cards.
///
/// # Errors
///
/// The window cannot be made or shown, or the capture fails.
pub fn popout(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let ui = sc.ui();
    let source = ui.global::<PathsModel>();
    if still_tracing(&source) {
        sc.note("the pictures were still being traced when the pop-out was copied");
    }
    let window = PathsWindow::new().map_err(|error| error.to_string())?;
    let target = window.global::<PathsModel>();
    copy_cards(&source, &target);
    copy_state(&source, &target);
    window.show().map_err(|error| error.to_string())?;
    size_window(&window, POPOUT_SIZE);
    pump(500);
    let shot = sc.snap_window("PathsWindow", &window);
    let _ = window.hide();
    shot
}
