//! The shots of the color variants: the Stone tab's Body Color tiles on a sapphire (its color
//! variants, no generic colors) and on a diamond (the nine generic colors), the per-direction
//! Custom color editor on a uniaxial (sapphire) and a biaxial (tanzanite) stone, a design that
//! keeps an old single color on a sapphire (the legacy note with "Convert..." and "Nearest
//! Variant"), the Color Variants section of the Gem Material Editor, a Color Pattern zone whose
//! Source is Variant, and the color popup of a library design shown view-only as a sapphire. Each
//! drives the real app through the model calls its controls make.
//!
//! The Stone tab shots work on a design in the editor (a library design shown view-only has a
//! color popup instead); the popup shot works on a library design held back from the editor by
//! unsaved changes in the open design.

use crate::{
    dialog_shots::open_material_editor,
    frame::{Pane, ScreenRect, card_rect, heading, panel_rect},
    kit::{Sc, click_first, size_window},
    nav::{FVS, STUDIO},
    support::{SecondaryWindow, app::pump, reach},
};
use pleochroma_cut::{
    BodyColorEditorModel, ColorPatternModel, ColorVariantsModel, EditorModel, ViewportModel,
    Zoning, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    screens_gate::exact_name,
    shot_rules::{holds_row, pattern_drawn, section_crop},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, screenshot::Shot};

/// The design of the editor shots in `material`, in the Design place with the side panel on its
/// Stone tab.
fn stone_tab_of(sc: &Sc<'_, '_>, material: &str) -> Result<(), String> {
    sc.open_in_editor(FVS)?;
    sc.choose_material(material)?;
    sc.show_panel(1);
    pump(1500);
    Ok(())
}

/// Scrolls the Stone tab until the caption above the Body Color tiles is at the top of the side
/// panel, and returns the panel's rectangle and the caption's.
fn body_color_into_view(sc: &Sc<'_, '_>) -> Result<(Rect, Rect), String> {
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "ParametersPanel")?;
    let title = pane.bring_to_top("the COLOR heading", heading("COLOR"))?;
    pump(300);
    Ok((panel_rect(&sc.view())?, title))
}

/// The labels of the Body Color tiles.
fn body_color_options(sc: &Sc<'_, '_>) -> Vec<String> {
    sc.ui()
        .global::<EditorModel>()
        .get_body_color_options()
        .iter()
        .map(String::from)
        .collect()
}

/// The Stone tab of a design in `material` with the Body Color tiles in view. The tiles are always
/// drawn (one per entry, five to a row), so there is nothing to open.
fn tiles_shot(sc: &Sc<'_, '_>, material: &str) -> Result<Shot, String> {
    stone_tab_of(sc, material)?;
    let (dock, title) = body_color_into_view(sc)?;
    holds_row("the heading \"COLOR\"", dock, Some(title))?;
    let options = body_color_options(sc);
    // Each entry is a tile labelled with its option name.
    let listed = options
        .get(1)
        .is_some_and(|second| !sc.view().by_label(second).is_empty());
    if !listed {
        return Err(format!(
            "the Body Color tiles ({options:?}) did not show their entries"
        ));
    }
    let shot = sc.snap_aside()?;
    Ok(dock.crop(&shot))
}

/// `color_variants_stone_sapphire.png`: the Stone tab's Body Color list of a sapphire: its own
/// color, its color variants and Custom, with no generic colors.
///
/// # Errors
///
/// The design or the material is missing, or the tiles are not on screen.
pub fn stone_sapphire(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    tiles_shot(sc, "Sapphire")
}

/// `color_variants_stone_diamond.png`: the Stone tab's Body Color list of a diamond: its own
/// color, the nine generic colors and Custom.
///
/// # Errors
///
/// As [`stone_sapphire`].
pub fn stone_diamond(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    tiles_shot(sc, "Diamond")
}

/// The Stone tab of a design in `material` with the Custom color editor open (its last tile,
/// Custom, pressed), once it solved its `rows` direction rows.
fn custom_editor(sc: &Sc<'_, '_>, material: &str, rows: usize) -> Result<Shot, String> {
    stone_tab_of(sc, material)?;
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    let options = editor.get_body_color_options();
    let custom = options
        .row_data(options.row_count().saturating_sub(1))
        .map_or_default(|name| name.to_string());
    body_color_into_view(sc)?;
    // The last tile is Custom: pressing it opens the editor under the tiles.
    if !click_first(&sc.view(), &custom) {
        return Err(format!("the Stone tab shows no {custom:?} tile"));
    }
    let colour = ui.global::<BodyColorEditorModel>();
    if !Sc::wait(60, || colour.get_has_solution() && !colour.get_busy()) {
        return Err("the color editor never finished its first solve".to_owned());
    }
    pump(1000);
    let shown = colour.get_axis_labels().row_count();
    if shown != rows {
        return Err(format!(
            "the editor of {material} shows {shown} direction row(s), not {rows}"
        ));
    }
    let (dock, title) = body_color_into_view(sc)?;
    holds_row("the heading \"COLOR\"", dock, Some(title))?;
    let shot = sc.snap_aside()?;
    Ok(dock.crop(&shot))
}

/// `color_variants_custom_sapphire.png`: the Custom color editor of a sapphire (a uniaxial
/// crystal): a row for the color Along the Axis and one for Across the Axis.
///
/// # Errors
///
/// As [`stone_sapphire`], or the editor does not solve.
pub fn custom_sapphire(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    custom_editor(sc, "Sapphire", 2)
}

/// `color_variants_custom_tanzanite.png`: the Custom color editor of a tanzanite (a biaxial
/// crystal): a row each for the three principal rays (Alpha, the middle ray and Gamma).
///
/// # Errors
///
/// As [`custom_sapphire`].
pub fn custom_tanzanite(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    custom_editor(sc, "Tanzanite", 3)
}

/// `color_variants_legacy.png`: a sapphire that keeps a single saved color: the Stone tab says so
/// and offers "Convert..." and "Nearest Variant".
///
/// The color is a generic preset picked on a diamond and carried to the sapphire by one Apply, as
/// the app's own controls do.
///
/// # Errors
///
/// As [`stone_sapphire`], or the preset or the note does not show.
pub fn legacy_color(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_tab_of(sc, "Diamond")?;
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    // [Material Default, the nine generic colors, Custom]: the third color is the one to find.
    let presets = pleochroma_editor::material::body_color_options();
    let wanted = presets
        .get(3)
        .ok_or_else(|| "the editor knows no generic color".to_owned())?;
    let options = body_color_options(sc);
    let row = options
        .iter()
        .position(|option| option == wanted)
        .ok_or_else(|| format!("a diamond's Body Color list {options:?} has no {wanted:?}"))?;
    let listed: Vec<String> = editor
        .get_material_combo_options()
        .iter()
        .map(String::from)
        .collect();
    let sapphire = exact_name("material", &listed, "Sapphire")?;
    let row = i32::try_from(row).unwrap_or(0);
    editor.invoke_body_color_picked(row);
    if !Sc::wait(15, || editor.get_body_color_index() == row) {
        return Err(format!("a diamond did not take {wanted:?}"));
    }
    editor.invoke_material_picked(i32::try_from(sapphire).unwrap_or(0));
    if !Sc::wait(15, || editor.get_body_color_legacy_note()) {
        return Err(format!(
            "{wanted:?} on a sapphire did not show the legacy color note"
        ));
    }
    sc.solved("the material change")?;
    pump(1500);
    let (dock, title) = body_color_into_view(sc)?;
    holds_row("the heading \"COLOR\"", dock, Some(title))?;
    let shot = sc.snap_aside()?;
    Ok(dock.crop(&shot))
}

/// `color_variants_section.png`: the Color Variants section of the Gem Material Editor.
///
/// It is shot on a sapphire and shows its own color, its built-in variants (with their
/// Estimated mark and source line), and a saved copy that can be renamed and deleted.
///
/// # Errors
///
/// The design or the material is missing, or the dialog does not appear.
pub fn variants_section(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_material_editor(sc, "Sapphire")?;
    let ui = sc.ui();
    let colors = ui.global::<ColorVariantsModel>();
    reach("the color variants", Duration::from_secs(10), || {
        !colors.get_reading() && colors.get_rows().row_count() > 1
    })?;
    // Row 0 is the material's own color, row 1 the first variant of the data file.
    let key = colors
        .get_rows()
        .row_data(1)
        .map(|row| row.key)
        .ok_or_else(|| "the material has no color variant".to_owned())?;
    colors.invoke_duplicate_requested(key);
    reach("the saved copy", Duration::from_secs(10), || {
        !colors.get_saving() && !colors.get_reading()
    })?;
    pump(300);
    let pane = Pane::largest_in(&ui, "MainWindow", "MaterialEditorDialog")?;
    let title = pane.bring_to_top("the Color Variants heading", heading("Color Variants"))?;
    let shot = sc.snap_aside()?;
    let view = sc.view();
    let next = heading("Gem Data")(&view).map(|element| Rect::of(&element));
    let card = card_rect(&view, "MaterialEditorDialog")?;
    let crop = section_crop(pane.rect(), card, title, next);
    let copy = view
        .elements()
        .into_iter()
        .find(|element| {
            element.accessible_role() == Some(AccessibleRole::Text)
                && element
                    .accessible_label()
                    .is_some_and(|label| label.ends_with(" Copy"))
        })
        .map(|element| Rect::of(&element));
    holds_row("the saved copy", crop, copy)?;
    Ok(crop.crop(&shot))
}

/// `color_pattern_variant.png`: the Color Pattern window of a sapphire stone with the selected
/// layer's From variant dropdown set to a variant: its caption and the Along and Across colors of
/// the variant.
///
/// # Errors
///
/// The design or the material is missing, or the window does not open.
pub fn pattern_variant(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.choose_material("Sapphire")?;
    let ui = sc.ui();
    ui.global::<Zoning>().invoke_edit_stone_pattern();
    if !Sc::wait(30, || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    }) {
        return Err("the Color Pattern window did not open".to_owned());
    }
    let window = harness_support::color_pattern_window()
        .ok_or_else(|| "the Color Pattern window is gone".to_owned())?;
    // The window opens at its own size and scale 1; the picture is taken at `SCALE`.
    size_window(&window, (1120, 780));
    pump(1500);
    let model = window.global::<ColorPatternModel>();
    // The typical zoning of the species gives layers to look at (the gallery picks it and
    // closes); the top layer then takes the first variant of the material, when it has one.
    if model.get_typical_tiles().row_count() > 0 {
        model.invoke_typical_picked(0);
        pump(1000);
    }
    model.invoke_select_layer(model.get_zone_rows().row_data(0).map_or(-1, |row| row.id));
    pump(300);
    if model.get_variant_labels().row_count() > 1 {
        model.invoke_variant_picked(1);
        pump(800);
    }
    if model.get_variant_index() != 1 {
        return Err("the From variant dropdown did not give the layer a color variant".to_owned());
    }
    let mut picture = model.get_preview_image();
    let mut changes = 0_u32;
    sc.until_done("the Color Pattern pictures", || {
        let now = model.get_preview_image();
        if now != picture {
            picture = now;
            changes += 1;
        }
        let widths = [
            model.get_preview_image().size().width,
            model.get_inset_image().size().width,
        ];
        (
            pattern_drawn(model.get_render_state(), widths),
            format!("state {}, {changes} pictures", model.get_render_state()),
        )
    })?;
    let notice = model.get_render_notice();
    if !notice.is_empty() {
        return Err(format!("the Color Pattern pictures: {notice}"));
    }
    sc.snap_window("ColorPatternWindow", &window)
}

/// `color_variants_live_render.png`: the color popup of a library design shown view-only as a
/// sapphire (the Stone tab's Color pill, while the picture is a library design the open design
/// holds back): its own color and its color variants with their dots, the Custom Color row and
/// the zoning section, and no generic colors.
///
/// # Errors
///
/// The designs or the material are missing, the row is not shown view-only, or the popup does not
/// open.
pub fn live_render_popup(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.show_view_only(FVS, STUDIO)?;
    sc.choose_material("Sapphire")?;
    let ui = sc.ui();
    // The Color pill of a library design is the Stone tab's color control, under its Material.
    sc.show_panel(1);
    pump(1000);
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_render_color_refresh();
    pump(600);
    let label = format!("Color: {}", viewport.get_render_color_summary());
    if !click_first(&sc.view(), &label) {
        return Err(format!("the Stone tab shows no {label:?} button"));
    }
    reach("the color popup", Duration::from_secs(5), || {
        harness_support::open_popup(ui.window()).is_some()
    })?;
    pump(800);
    sc.snap_popup()
}
