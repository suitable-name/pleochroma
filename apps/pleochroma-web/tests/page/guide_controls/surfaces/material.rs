//! The Material Editor on a material, on a saved pattern and at its questions, and the Color
//! Pattern window with a selected zone, its gallery, its presets, its discard question and
//! on the zones of one stone.

use pleochroma_cut_core::material::pattern::TemplateId;
use pleochroma_web::{ColorPatternModel, MaterialEditorModel, PerAxisCurvesModel, harness::Page};
use slint::{ComponentHandle, Model};

use super::{
    Group, Surface,
    data::{press, press_starting, run_jobs, shows},
    group, prepare, show_tab, surface, unfolded,
};
use crate::{
    color_pattern::{finish_colors, pick_template},
    designs::{center_points, center_points_design, file_text, open},
    material_editor::{editor_open, open_stage, pick_material, press_button, rename},
};

/// The material the editor and the pattern window are filled with.
const HOST: &str = "Tourmaline";
/// The custom material saved with a pattern of its own.
const SAVED: &str = "Guide Stone";

/// Opens the Material Editor on the selected material. Its menu button is not on every screen
/// these surfaces start from, so the callback opens it.
fn open_selected(page: &Page) {
    model(page).invoke_open_for_selection();
    page.settle();
}

/// The Material Editor on the built-in host.
fn editor(page: &Page) {
    open_stage(page, &center_points(41.0));
    prepare(page);
    pick_material(page, HOST);
    open_selected(page);
    shows(page, "Preset Template");
}

fn model(page: &Page) -> MaterialEditorModel<'_> {
    page.ui().global::<MaterialEditorModel>()
}

fn pattern_window(page: &Page) -> ColorPatternModel<'_> {
    page.ui().global::<ColorPatternModel>()
}

/// A custom material with a body color, open in the editor. Only such a material is offered a
/// color pattern: a built-in host has no record, and its section stays hidden.
fn own_material(page: &Page) {
    editor(page);
    rename(page, SAVED);
    // A color pattern starts from band rows, which the color editor writes; a preset swatch
    // stores a tint only, and the section then asks for a color. The editor of a built-in
    // host opens on a colorless template, so a color is chosen before it is applied: a blue.
    model(page).invoke_pick_open();
    run_jobs(page);
    model(page).invoke_pick_edited(60.0, 40.0, 250.0);
    run_jobs(page);
    press(page, "Apply Color");
    run_jobs(page);
    press_button(page, "save-button");
    run_jobs(page);
    if !editor_open(page) {
        pick_material(page, SAVED);
        open_selected(page);
    }
}

/// A custom material that holds a saved Watermelon pattern, open in the editor.
fn saved_pattern(page: &Page) {
    own_material(page);
    press(page, "Add Pattern...");
    pick_template(page, SAVED, TemplateId::Watermelon);
    finish_colors(page);
    press(page, "Save to Material");
    run_jobs(page);
    if !editor_open(page) {
        pick_material(page, SAVED);
        open_selected(page);
    }
    shows(page, "Edit Pattern...");
}

/// The Color Pattern window on the Watermelon pattern, with one preset saved, then closed.
fn pattern(page: &Page) {
    own_material(page);
    press(page, "Add Pattern...");
    pick_template(page, SAVED, TemplateId::Watermelon);
    finish_colors(page);
    let window = pattern_window(page);
    window.invoke_save_preset();
    window.invoke_preset_name_committed("Moss".into());
    run_jobs(page);
    // The gallery is filled by the window's own command, not by the flag that shows it.
    window.invoke_open_gallery();
    page.settle();
    shows(page, "Delete preset Moss");
    window.invoke_close_gallery();
    window.set_open(false);
    page.settle();
}

fn open_window(page: &Page) {
    pattern_window(page).set_open(true);
    page.settle();
}

fn close_window(page: &Page) {
    pattern_window(page).set_open(false);
}

/// Selects the zone called Core, so that its properties show. A selected zone holds its color
/// tiles inside its row: a click on the middle of the row would open the picker.
fn open_zone(page: &Page) {
    open_window(page);
    let window = pattern_window(page);
    let row = window
        .get_zone_rows()
        .iter()
        .position(|zone| zone.name == "Core")
        .expect("the Watermelon pattern has a Core zone");
    window.invoke_select_layer(crate::color_pattern_edit::layer_id(page, row));
    page.settle();
    assert!(
        !window.get_picker_open(),
        "selecting a zone opens no color picker"
    );
}

/// Shows the editor as it was left. Only the stored pattern needs that: [`EDITOR`] opens the
/// editor anew for each surface, so that no surface reads what the one before it typed.
fn show_editor(page: &Page) {
    model(page).set_open(true);
    page.settle();
}

fn hide_editor(page: &Page) {
    model(page).set_open(false);
    page.settle();
}

/// [`editor`], closed again: its surfaces are read against the window behind it.
fn closed_editor(page: &Page) {
    editor(page);
    hide_editor(page);
}

fn closed_saved_pattern(page: &Page) {
    saved_pattern(page);
    hide_editor(page);
}

const EDITOR: &[Surface] = &[
    surface(
        "Material Editor with a material",
        open_selected,
        hide_editor,
    ),
    unfolded(
        "Material Editor: coefficients",
        |page| {
            open_selected(page);
            model(page).invoke_disp_mode_chosen(1);
            page.settle();
            shows(page, "Dispersion Model");
        },
        hide_editor,
    ),
    unfolded(
        "Material Editor: per-axis curves",
        |page| {
            open_selected(page);
            model(page).set_optical_character_index(3);
            page.ui()
                .global::<PerAxisCurvesModel>()
                .invoke_mode_chosen(1);
            page.settle();
            shows(page, "Curve For");
        },
        hide_editor,
    ),
    unfolded(
        "Material Editor: color picker",
        |page| {
            open_selected(page);
            model(page).invoke_pick_open();
            run_jobs(page);
            shows(page, "Apply Color");
        },
        |page| {
            model(page).invoke_pick_cancel();
            hide_editor(page);
        },
    ),
    unfolded(
        "Material Editor: close question",
        |page| {
            open_selected(page);
            model(page).set_refractive_index(1.9);
            model(page).invoke_edited();
            model(page).invoke_close_requested();
            page.settle();
            shows(page, "Discard");
        },
        |page| {
            model(page).invoke_confirm_cancel();
            hide_editor(page);
        },
    ),
];

const STORED: &[Surface] = &[surface(
    "Material Editor: stored pattern",
    show_editor,
    hide_editor,
)];

const WINDOW: &[Surface] = &[
    surface("Color Pattern: pattern", open_window, close_window),
    unfolded("Color Pattern: zone", open_zone, close_window),
    unfolded(
        "Color Pattern: color picker",
        |page| {
            open_zone(page);
            pattern_window(page).invoke_open_picker(0);
            run_jobs(page);
            shows(page, "Use Color");
        },
        |page| {
            pattern_window(page).invoke_picker_cancelled();
            close_window(page);
        },
    ),
    unfolded(
        "Color Pattern: layer menu",
        |page| {
            open_window(page);
            page.click_nth_control("Layer menu", 0);
            page.settle();
        },
        |page| {
            page.press("Escape");
            close_window(page);
        },
    ),
    unfolded(
        "Color Pattern: gallery and presets",
        |page| {
            open_window(page);
            pattern_window(page).invoke_open_gallery();
            page.settle();
            shows(page, "Delete preset Moss");
        },
        |page| {
            pattern_window(page).invoke_close_gallery();
            close_window(page);
        },
    ),
    unfolded(
        "Color Pattern: preset name",
        |page| {
            open_window(page);
            pattern_window(page).invoke_open_gallery();
            page.settle();
            press_starting(page, "Save Current");
            shows(page, "Preset Name");
        },
        |page| {
            pattern_window(page).invoke_preset_name_cancelled();
            pattern_window(page).invoke_close_gallery();
            close_window(page);
        },
    ),
    unfolded(
        "Color Pattern: discard question",
        |page| {
            open_window(page);
            pattern_window(page).invoke_cancel();
            page.settle();
            shows(page, "Discard");
        },
        |page| {
            // A second Cancel would only ask again.
            pattern_window(page).invoke_discard_declined();
            close_window(page);
        },
    ),
];

/// A custom material with a body color and no pattern yet, its editor closed.
fn closed_own_material(page: &Page) {
    own_material(page);
    hide_editor(page);
}

const OWN: &[Surface] = &[surface(
    "Material Editor: own material without a pattern",
    |page| {
        open_selected(page);
        page.scroll_into_view("Add Pattern...");
    },
    hide_editor,
)];

/// A Tourmaline with its typical Watermelon zoning, the Color Pattern window opened from the
/// Stone tab, so it edits this stone's pattern (Done), then closed.
fn stone_pattern(page: &Page) {
    prepare(page);
    let mut design = center_points_design(41.0);
    design.material.name = Some(HOST.to_owned());
    open(page, &file_text(&design));
    show_tab(page, 5);
    run_jobs(page);
    press(page, "Watermelon");
    run_jobs(page);
    finish_colors(page);
    press(page, "Color Pattern...");
    finish_colors(page);
    close_window(page);
    page.settle();
}

const STONE_WINDOW: &[Surface] = &[unfolded(
    "Color Pattern: a stone's zone",
    |page| {
        open_zone(page);
        page.scroll_into_view("From variant");
    },
    close_window,
)];

pub(super) const GROUPS: &[Group] = &[
    group(closed_editor, true, EDITOR),
    group(closed_own_material, true, OWN),
    group(closed_saved_pattern, true, STORED),
    group(pattern, true, WINDOW),
    group(stone_pattern, true, STONE_WINDOW),
];
