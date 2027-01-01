//! The real results of Design Paths for the shots: the Rich Teaching Design on the bench, a look
//! and a Quick run through the model's callbacks, and the traced pictures the cards show.
//!
//! The shots `paths_3_gallery`, `paths_4_detail`, `paths_6_popout` and `paths_9_preview_bar`, at
//! both sizes, call [`result`] first and then one of [`open_detail`], [`start_preview`] or
//! [`popout`]; `paths_2_sensed` and `paths_7_live_layers` stop after the look
//! ([`create_design`], [`look_at_design`]). The app is relaunched on a fresh profile before every
//! shot, so each shot makes the design and runs the search again. The flow is the lesson's
//! (`optimizing-explore-paths`): "Look at This Design", the Quick size, "Explore Paths", with the
//! model's callbacks in place of the pointer. The pop-out shot shows the program's own window.

use crate::{
    kit::{Sc, WIDE_SIZE, size_window},
    support::{app::pump, reach},
};
use pleochroma_cut::{
    CommandModel, EditorModel, PathsModel, SolidPreviewModel, TemplateGalleryModel, harness_support,
};
use pleochroma_cut_test_support::{screens_gate::exact_name, shot_rules::gallery_shown};
use slint::{ComponentHandle, Model};
use std::{fmt::Write as _, time::Duration};
use uiprobe::screenshot::Shot;

/// The pop-out window's size, logical pixels.
pub const POPOUT_SIZE: (u32, u32) = (1100, 760);
/// How long the pop-out window may take to open, in seconds.
const WINDOW_SECS: u64 = 15;
/// The name of every shot's template card in the New Design dialog.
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
/// How long a preview may take to come on, in seconds.
const PREVIEW_SECS: u64 = 30;

// ---------------------------------------------------------------------------------------------
// The design and the run
// ---------------------------------------------------------------------------------------------

/// Creates the Rich Teaching Design from the New Design dialog's model and waits until it is
/// solved.
///
/// # Errors
///
/// The dialog lists no template, or the design is not created and solved.
pub fn create_design(sc: &Sc<'_, '_>) -> Result<(), String> {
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
    let names: Vec<String> = titles.iter().map(|(name, _)| name.clone()).collect();
    let index = titles[exact_name("template", &names, TEMPLATE_TITLE)?].1;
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
    reach("the solid picture", Duration::from_secs(60), || {
        solid.get_has_solid()
    })?;
    editor.invoke_material_suggestion_dismiss();
    pump(600);
    sc.ctx.app.clear_notice();
    Ok(())
}

/// "Look at This Design": waits until the sensing has landed.
///
/// # Errors
///
/// The sensing does not land.
pub fn look_at_design(sc: &Sc<'_, '_>) -> Result<(), String> {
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
    model.invoke_size_picked();
    pump(300);
    let commands = ui.global::<CommandModel>();
    if !commands.invoke_can("solve.explore_paths".into()) {
        return Err(format!(
            "Explore Paths is not offered: {:?}",
            commands
                .invoke_why_not("solve.explore_paths".into())
                .to_string()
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

/// Waits until every picture of `model` is traced.
///
/// # Errors
///
/// The pictures stand still.
pub fn wait_for_pictures(sc: &Sc<'_, '_>, model: &PathsModel<'_>) -> Result<(), String> {
    sc.until_done("the pictures of the paths", || {
        let cards = model.get_cards().row_count();
        let pictures = model.get_card_pictures();
        let traced = pictures.iter().filter(|picture| picture.tag.is_empty()).count();
        (
            cards > 0 && pictures.row_count() == cards && !still_tracing(model),
            format!("{traced} of {cards} cards without a tracing tag"),
        )
    })?;
    pump(500);
    Ok(())
}

/// The Rich Teaching Design with a finished Quick run and the gallery open.
///
/// Afterwards the design is on the bench in a 1440 x 900 window, the inspector shows the Optimize
/// tab's Paths view, the run has at least one path with its traced pictures, and the gallery is
/// open.
///
/// # Errors
///
/// The design is not created, the run does not land, it finds no path, or its pictures are not
/// traced.
pub fn result(sc: &Sc<'_, '_>) -> Result<(), String> {
    create_design(sc)?;
    size_window(sc.ctx.app.ui(), WIDE_SIZE);
    sc.set_inspector_tab(OPTIMIZE_TAB);
    sc.open_paths();
    look_at_design(sc)?;
    explore_quick(sc)?;
    wait_for_pictures(sc, &sc.ui().global::<PathsModel>())?;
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
/// There is no first path, or its figures are not measured.
pub fn open_detail(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    if model.get_cards().row_count() == 0 {
        return Err("the result has no first path to open".to_owned());
    }
    model.invoke_select(0);
    model.invoke_open_detail(0);
    pump(300);
    sc.until_done("the figures of the detail page", || {
        let groups = model.get_detail_groups();
        let measured = groups.iter().filter(|group| !group.measuring).count();
        (
            groups.row_count() > 0 && measured == groups.row_count(),
            format!("{measured} of {} groups measured", groups.row_count()),
        )
    })?;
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
    }
    pump(500);
    let solid = ui.global::<SolidPreviewModel>();
    reach("the solid picture", Duration::from_secs(60), || {
        solid.get_has_solid()
    })?;
    pump(1000);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The pop-out window
// ---------------------------------------------------------------------------------------------

/// The gallery with the real result in the program's own window of `size` logical pixels, opened
/// the way "Pop Out" does it.
///
/// # Errors
///
/// The window does not open, lists no path or has not laid out its cards, or the capture fails.
pub fn popout(sc: &Sc<'_, '_>, size: (u32, u32)) -> Result<Shot, String> {
    let ui = sc.ui();
    ui.global::<PathsModel>().invoke_pop_out();
    reach("the Paths window", Duration::from_secs(WINDOW_SECS), || {
        harness_support::paths_window().is_some()
    })?;
    let window =
        harness_support::paths_window().ok_or_else(|| "the Paths window is gone".to_owned())?;
    size_window(&window, size);
    pump(500);
    let model = window.global::<PathsModel>();
    wait_for_pictures(sc, &model)?;
    gallery_shown(model.get_cards().row_count(), model.get_grid_cols())?;
    sc.snap_window("PathsWindow", &window)
}
