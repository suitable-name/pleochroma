//! The browser halves of the shared Color Pattern rules: the window's history clock, hidden
//! layers, outline and swatches, the session and the stored rows and the
//! Material Editor's section. The desktop's cases are in `gui/color_pattern`.

use pleochroma_cut_core::{
    Design, MaterialSelection, PreformSpec,
    material::{
        ColorMode,
        pattern::{ColorPattern, PatternAxis, PatternColor, TemplateId, ZoneColor, template},
    },
    rough_plan::zoned_plan::decode_zoned,
};
use pleochroma_editor::{
    color_pattern::{edit::add_zone, records::pattern_save_records, zone_rows::ShapeKind},
    guide::viewing_events::PATTERN_TEMPLATE_PICKED,
};
use pleochroma_web::{
    ColorPatternModel, ColorPatternSectionModel,
    harness::{
        Browser, Page,
        database::{Fault, fail_next},
    },
};
use pleochroma_web_core::custom_material_store::{
    StoredCustomMaterial, encode, stored_with_pattern,
};
use slint::{ComponentHandle, Model};

use crate::{
    color_pattern::finish_colors,
    color_pattern_save::{gamma_editor, with_gamma},
    designs::{center_points, center_points_design, file_text, open},
    material_editor::{
        MATERIALS, material, open_editor, open_stage, pick_material, press_button, put_raw, raw,
        stored,
    },
};

/// The inspector's Stone tab.
const STONE: i32 = 5;

fn window(page: &Page) -> ColorPatternModel<'_> {
    page.ui().global::<ColorPatternModel>()
}

/// The number of the layer in list row `row`. Read again after each edit that adds or removes a
/// layer.
pub fn layer_id(page: &Page, row: usize) -> i32 {
    window(page)
        .get_zone_rows()
        .row_data(row)
        .expect("a layer")
        .id
}

/// `pattern` with every unsolved color given `rows`, one row each, in order.
fn solved(mut pattern: ColorPattern, rows: &[[f32; 3]]) -> ColorPattern {
    for (at, row) in pattern
        .unsolved_colors()
        .into_iter()
        .zip(rows.iter().cycle())
    {
        assert!(pattern.set_color_bands(at, vec![*row]));
    }
    pattern
}

/// Opens `design` and the Color Pattern window on its stone.
fn open_stone_window(page: &Page, design: &Design) {
    open(page, &file_text(design));
    page.show_inspector_tab(STONE);
    page.settle();
    page.scroll_into_view("Color Pattern...");
    page.click_control("Color Pattern...");
    assert!(window(page).get_open());
    finish_colors(page);
}

/// A stone of the built-in `name` that carries `pattern`.
fn stone_with(name: &str, pattern: ColorPattern) -> Design {
    let mut design = center_points_design(41.0);
    design.material = MaterialSelection {
        name: Some(name.to_owned()),
        color_pattern_override: Some(pattern),
        ..MaterialSelection::default()
    };
    design
}

/// The `(name, hidden)` of the layer rows, top first.
fn rows(page: &Page) -> Vec<(String, bool)> {
    window(page)
        .get_zone_rows()
        .iter()
        .map(|row| (row.name.to_string(), row.hidden))
        .collect()
}

/// Two softness changes 100 ms apart are one
/// Ctrl+Z step and 2000 ms apart two, by the page's clock. Fails when the browser passes the
/// session no clock or one of its own.
#[test]
fn softness_changes_join_by_the_pages_clock() {
    for (gap, joined) in [(100, true), (2000, false)] {
        Browser::new().page(|page| {
            let pattern = solved(
                template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL),
                &[[610.0, 45.0, 0.25], [520.0, 35.0, 0.75]],
            );
            open_stone_window(page, &stone_with("Sapphire", pattern));
            let start = window(page).get_softness();
            window(page).invoke_softness_changed(0.83);
            page.settle();
            let first = window(page).get_softness();
            page.wait_ms(gap);
            window(page).invoke_softness_changed(0.37);
            page.settle();
            assert_ne!(window(page).get_softness(), first);

            page.press("Ctrl+Z");
            let expected = if joined { start } else { first };
            assert_eq!(window(page).get_softness(), expected, "{gap} ms");
            assert_eq!(window(page).get_can_undo(), !joined, "{gap} ms");
        });
    }
}

/// A hidden
/// layer keeps its identity and its mark through a reorder, Ctrl+Z and Ctrl+Y. Fails when the
/// eye stays on its old row.
#[test]
fn a_hidden_layer_stays_hidden_through_reorder_undo_and_redo() {
    Browser::new().page(|page| {
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        for _ in 0..2 {
            pattern = add_zone(&pattern, ShapeKind::Slab, 7.0).expect("room").0;
        }
        for (zone, name) in pattern.zones.iter_mut().zip(["A", "B", "C"]) {
            name.clone_into(&mut zone.name);
        }
        let pattern = solved(pattern, &[[610.0, 45.0, 0.25]]);
        open_stone_window(page, &stone_with("Sapphire", pattern));
        let layers = |page: &Page| rows(page)[..3].to_vec();
        let expect = |names: [&str; 3]| names.map(|name| (name.to_owned(), name == "B")).to_vec();

        // Row 1 of C, B, A is the zone B.
        window(page).invoke_toggle_layer(layer_id(page, 1));
        page.settle();
        assert_eq!(layers(page), expect(["C", "B", "A"]));
        window(page).invoke_reorder_layer(layer_id(page, 2), 0);
        page.settle();
        assert_eq!(layers(page), expect(["A", "C", "B"]));
        assert_eq!(window(page).get_selected_row(), 0, "the moved layer");

        page.press("Ctrl+Z");
        assert_eq!(layers(page), expect(["C", "B", "A"]));
        page.press("Ctrl+Y");
        assert_eq!(layers(page), expect(["A", "C", "B"]));
    });
}

/// The near-white pixels of the Slice picture: the stone's outline.
fn outline_pixels(page: &Page) -> Vec<(u32, u32)> {
    let image = window(page).get_preview_image();
    let buffer = image.to_rgba8().expect("a raster");
    let width = buffer.width();
    buffer
        .as_slice()
        .iter()
        .zip(0_u32..)
        .filter(|(pixel, _)| pixel.r >= 235 && pixel.g >= 235 && pixel.b >= 235)
        .map(|(_, at)| (at % width, at / width))
        .collect()
}

/// The Slice of a square block stone is outlined
/// by a square: as wide as high, each side drawn from corner to corner. Fails when the window
/// draws the circle it falls back to without the design's solved planes.
#[test]
fn the_slice_of_a_block_stone_is_outlined_by_a_square() {
    Browser::new().page(|page| {
        let mut design = Design::try_fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62)
            .expect("a new design");
        design.material.name = Some("Sapphire".to_owned());
        open_stone_window(page, &design);
        // With a design on view the window starts on the Stone render.
        page.click_control("Slice");

        let pixels = outline_pixels(page);
        let min_x = pixels.iter().map(|p| p.0).min().expect("an outline");
        let max_x = pixels.iter().map(|p| p.0).max().expect("an outline");
        let min_y = pixels.iter().map(|p| p.1).min().expect("an outline");
        let max_y = pixels.iter().map(|p| p.1).max().expect("an outline");
        let (width, height) = (max_x - min_x, max_y - min_y);
        assert!(
            width > 50 && width.abs_diff(height) <= 3,
            "{width} x {height}"
        );
        // A square's side is as long as the picture of the stone; a circle only touches it.
        let along = |side: &dyn Fn(&(u32, u32)) -> bool| pixels.iter().filter(|p| side(p)).count();
        let need = usize::try_from(width).expect("a width") * 9 / 10;
        assert!(along(&|p| p.1 <= min_y + 1) >= need, "top");
        assert!(along(&|p| p.1 + 1 >= max_y) >= need, "bottom");
        assert!(along(&|p| p.0 <= min_x + 1) >= need, "left");
        assert!(along(&|p| p.0 + 1 >= max_x) >= need, "right");
    });
}

/// The swatch of a layer follows its band rows: a base that
/// absorbs red shows bluish, one that absorbs blue reddish. Fails when the swatches are not
/// the stored rows'.
#[test]
fn the_layer_swatches_show_what_the_band_rows_absorb() {
    for (center, bluish) in [(650.0, true), (450.0, false)] {
        Browser::new().page(|page| {
            let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
            pattern.base.color = PatternColor::Single(ZoneColor::solved(
                [50.0, 30.0, 100.0],
                vec![[center, 60.0, 1.0]],
            ));
            open_stone_window(page, &stone_with("Diamond", pattern));
            let swatch = window(page)
                .get_zone_rows()
                .row_data(0)
                .expect("the base row")
                .swatch;
            assert_eq!(swatch.blue() > swatch.red(), bluish, "{center} nm");
        });
    }
}

/// A Watermelon picked in the gallery raises its
/// event alone and selects the top layer; Escape asks before discarding and keeps the window;
/// Ctrl+Z and Ctrl+Y step over the pick. Fails when the browser keeps its own selection,
/// events or history.
#[test]
fn a_template_pick_and_a_cancel_go_through_the_session() {
    with_gamma().page(|page| {
        gamma_editor(page);
        page.click_control("Add Pattern...");
        page.enter_lesson_step("viewing-color-pattern", "Add the Watermelon pattern");
        page.click_control("Start From...");
        page.click_control("Watermelon");
        finish_colors(page);

        assert_eq!(page.lesson_events(), [PATTERN_TEMPLATE_PICKED]);
        assert_eq!(rows(page).len(), 2);
        assert_eq!(window(page).get_selected_row(), 0, "the top layer");
        page.press("Escape");
        assert!(window(page).get_confirm_discard());
        page.press("Escape");
        assert!(window(page).get_open() && !window(page).get_confirm_discard());
        page.press("Ctrl+Z");
        assert_eq!(rows(page).len(), 1);
        assert!(!window(page).get_can_undo());
        page.press("Ctrl+Y");
        assert_eq!(rows(page).len(), 2);
    });
}

/// The written Watermelon: base rows at 610 nm, core rows at 520 nm.
fn written_watermelon() -> ColorPattern {
    solved(
        template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL),
        &[[610.0, 45.0, 0.25], [520.0, 35.0, 0.75]],
    )
}

/// A stored material `name` carrying [`written_watermelon`].
fn melon(name: &str) -> StoredCustomMaterial {
    let base = material(name, 1.7);
    let records =
        pattern_save_records(&base.record, &written_watermelon(), 7.0).expect("the pattern saves");
    stored_with_pattern(&base, records)
}

/// A save in the browser writes
/// the written-down base rows, drops the color recipe and stores zones that do not depend on
/// the stone's width; a failed commit writes nothing; the reload reopens the same boundary.
/// Fails when the zones are stored at the save width or the recipe stays.
#[test]
fn a_saved_pattern_holds_the_written_rows_at_every_width() {
    let mut held = melon("Melon");
    held.record.color_recipe_json = Some(
        ColorMode::fantasy([0.1, 0.2, 0.3])
            .try_to_json()
            .expect("serializes"),
    );
    let held = encode(&held);

    let mut zones = Vec::new();
    let mut last = Browser::new();
    for width in [9.0, 2.0] {
        let mut browser = Browser::new();
        browser.page(|_| put_raw("Melon", &held));
        let json = browser.page(|page| {
            let mut design = center_points_design(41.0);
            design.girdle_diameter_mm = Some(width);
            design.material.name = Some("Melon".to_owned());
            open_stage(page, &file_text(&design));
            open_editor(page);
            page.click_control("Edit Pattern...");
            window(page).invoke_softness_changed(0.6);
            page.settle();
            let before = raw(page, "Melon");
            fail_next(
                Fault::Commit(MATERIALS.to_owned()),
                "QuotaExceededError: full",
            );
            page.click_control("Save to Material");
            assert_eq!(raw(page, "Melon"), before, "nothing was committed");
            assert!(window(page).get_open() && window(page).get_dirty());

            page.click_control("Save to Material");
            assert!(!window(page).get_open());
            assert_ne!(raw(page, "Melon"), before);
            let saved = stored(page, "Melon").expect("stored");
            let bands: Vec<[f32; 3]> = serde_json::from_str(
                saved
                    .record
                    .absorption_bands_json
                    .as_deref()
                    .expect("bands"),
            )
            .expect("rows");
            assert_eq!(bands, [[610.0, 45.0, 0.25]], "the base zone's rows");
            assert_eq!(saved.record.color_recipe_json, None);
            assert!(saved.zoning_relative);
            saved.zoning_json.expect("zones")
        });
        zones.push(json);
        last = browser;
    }
    assert_eq!(
        zones[0], zones[1],
        "the width of the save is nowhere in them"
    );
    let decoded = decode_zoned(&zones[0]).expect("zones");
    assert_eq!(decoded.zones.len(), 1);

    last.page(|page| {
        open_stage(page, &center_points(41.0));
        pick_material(page, "Melon");
        open_editor(page);
        page.click_control("Edit Pattern...");
        assert_eq!(rows(page).len(), 2);
        assert!(!window(page).get_dirty());
        let reopened = stored(page, "Melon")
            .and_then(|held| held.pattern_json)
            .expect("a pattern");
        let reopened =
            pleochroma_cut_core::material::pattern::decode_pattern(&reopened).expect("readable");
        assert_eq!(reopened.zones[0].shape, written_watermelon().zones[0].shape);
    });
}

/// A drag on a layer's slider changes the value at every step, the lists stay the same objects,
/// and Undo moves the thumb back. Fails when the slider is built again during the drag or keeps
/// its own value.
#[test]
fn a_layer_slider_is_dragged_over_several_steps() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open_stone_window(page, &stone_with("Sapphire", written_watermelon()));
        window(page).invoke_select_layer(layer_id(page, 0));
        page.settle();

        let param_rows = window(page).get_param_rows();
        let axis_options = window(page).get_axis_options();
        let shape_options = window(page).get_shape_options();
        let first = param_rows.row_data(0).expect("a parameter");
        // The caption has the label too; the slider lies to its right.
        let (x, y, width, height) = page
            .rects_of(first.label.as_str())
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("the slider");
        let at = |part: f32| (width.mul_add(part, x), height.mul_add(0.5, y));
        let value = |page: &Page| {
            window(page)
                .get_param_rows()
                .row_data(0)
                .expect("a parameter")
                .value
        };

        page.hold_at(at(0.25));
        let mut before = value(page);
        for part in [0.35, 0.45, 0.55] {
            page.drag_to(at(part));
            let now = value(page);
            assert_ne!(now.to_bits(), before.to_bits(), "at {part}");
            assert_eq!(window(page).get_param_rows(), param_rows);
            assert_eq!(window(page).get_axis_options(), axis_options);
            assert_eq!(window(page).get_shape_options(), shape_options);
            before = now;
        }
        page.release_at(at(0.55));
        page.press("Ctrl+Z");
        assert_eq!(value(page).to_bits(), first.value.to_bits());
    });
}

/// The name of the layer in the first row.
fn top_name(page: &Page) -> String {
    rows(page).first().expect("a layer").0.clone()
}

/// Opens the name field of the top layer and types "Rim" into it.
fn type_rim(page: &Page) {
    window(page).invoke_start_rename(layer_id(page, 0));
    page.settle();
    page.type_text("Rim");
}

/// Done, Undo and Cancel apply the name that is still in the field. Fails when the old name is
/// stored, when Undo finds nothing of the rename or when Cancel closes without asking.
#[test]
fn a_name_still_in_the_field_is_part_of_what_is_saved() {
    Browser::new().page(|page| {
        open_stone_window(page, &stone_with("Sapphire", written_watermelon()));
        type_rim(page);
        page.click_control("Done");
        assert!(!window(page).get_open());
        let app = page.app();
        let design = &app.design.as_ref().expect("a design").session.design;
        let pattern = design.material.color_pattern_override.as_ref();
        let pattern = pattern.expect("a pattern");
        assert!(pattern.zones.iter().any(|zone| zone.name == "Rim"));
    });
    Browser::new().page(|page| {
        open_stone_window(page, &stone_with("Sapphire", written_watermelon()));
        window(page).invoke_softness_changed(0.83);
        page.wait_ms(2000);
        let old = top_name(page);
        let softness = window(page).get_softness();
        type_rim(page);
        // The window's own Undo, in its header: the toolbar's, lower on the page and behind
        // the window, carries the same name, as on the desktop.
        let (x, y, width, height) = page
            .rects_of("Undo")
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("the window's Undo");
        page.click_at((width.mul_add(0.5, x), height.mul_add(0.5, y)));
        assert!(window(page).get_can_redo());
        assert_eq!(top_name(page), old);
        assert_eq!(window(page).get_softness().to_bits(), softness.to_bits());
        // The name field went with the click; the keyboard's watch brings it home, at the
        // latest 100 ms of page time later.
        page.wait_ms(300);
        page.press("Ctrl+Y");
        assert_eq!(top_name(page), "Rim", "a key reaches the dialog again");
    });
    Browser::new().page(|page| {
        open_stone_window(page, &stone_with("Sapphire", written_watermelon()));
        type_rim(page);
        page.click_control("Cancel");
        assert!(window(page).get_confirm_discard());
    });
}

/// The section's state and its offered buttons, as written numbers and labels.
fn section(page: &Page) -> (i32, [bool; 3]) {
    let state = page.ui().global::<ColorPatternSectionModel>().get_state();
    let offered = [
        "Add Pattern...",
        "Edit Pattern...",
        "Remove Pattern",
    ]
    .map(|label| page.has(label));
    (state, offered)
}

/// A browser with "Bands" (band color), "Melon" (a pattern), "Wizard" (stored zones alone, no
/// bands) and "Clear" (no bands).
fn with_section_materials() -> Browser {
    let mut bands = material("Bands", 1.7);
    bands.record.absorption_bands_json = Some("[[550.0,40.0,0.5]]".to_owned());
    let mut wizard = melon("Wizard");
    wizard.pattern_json = None;
    wizard.record.absorption_bands_json = None;
    let records = [bands, melon("Melon"), wizard, material("Clear", 1.7)];
    let mut browser = Browser::new();
    browser.page(|_| {
        for held in &records {
            put_raw(&held.record.name, &encode(held));
        }
    });
    browser
}

/// The Material Editor shows
/// each material's section with exactly its buttons; stored zones win over missing bands.
/// Fails when the browser decides on its own, a built-in gets a button or a stored pattern
/// loses Edit.
#[test]
fn the_material_section_shows_each_material_with_its_buttons() {
    const NONE: [bool; 3] = [false; 3];
    with_section_materials().page(|page| {
        open_stage(page, &center_points(41.0));
        for (name, expected) in [
            ("Bands", (0, [true, false, false])),
            ("Melon", (1, [false, true, true])),
            ("Wizard", (1, [false, true, true])),
            ("Ametrine", (2, NONE)),
            ("Clear", (3, NONE)),
            ("Sapphire", (4, NONE)),
        ] {
            pick_material(page, name);
            open_editor(page);
            assert_eq!(section(page), expected, "{name}");
            press_button(page, "cancel-button");
        }
    });
}

/// A button the section does not offer refuses its callback too: no
/// window seeds over a stored pattern and nothing is rewritten. Fails when the handlers act
/// whatever the section decided.
#[test]
fn an_unoffered_section_button_does_nothing() {
    with_section_materials().page(|page| {
        open_stage(page, &center_points(41.0));
        let buttons = page.ui().global::<ColorPatternSectionModel>();

        pick_material(page, "Melon");
        open_editor(page);
        buttons.invoke_add_pattern();
        page.settle();
        assert!(!window(page).get_open(), "no seed over a stored pattern");
        press_button(page, "cancel-button");

        pick_material(page, "Bands");
        open_editor(page);
        let before = raw(page, "Bands");
        buttons.invoke_remove_pattern();
        page.settle();
        assert_eq!(raw(page, "Bands"), before);
    });
}
