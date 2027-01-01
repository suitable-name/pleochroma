//! The Stone tab's edits through its controls: the material, the color tiles, the girdle width,
//! the effect sliders, "Save as Variant..." and what a lesson leaves usable.

use pleochroma::optics::materials::{
    GemMaterial,
    variants::{ColorVariant, VariantTensorRows},
};
use pleochroma_cut_core::{
    Design, MaterialSelection,
    material::{
        VariantChoice,
        pattern::{PatternAxis, TemplateId, template},
    },
};
use pleochroma_editor::{
    guide::viewing_events::{STONE_EDGE_ROUNDING_CHANGED, STONE_HAZE_CHANGED, STONE_WIDTH_SET},
    material::listed_variants,
};
use pleochroma_web::{
    ClarityModel, GuideModel, PreferencesModel, StoneModel, StructureCardModel,
    harness::{Browser, Page, database::Hold},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, center_points_design, design_text, file_text, open};

mod color_subject;
mod custom_index;
mod header_material;
mod typed_index;

/// The inspector's Stone tab.
const STONE: i32 = 5;
/// The lesson and step that change the design's material.
pub const MATERIAL_STEP: (&str, &str) = ("viewing-live-render", "The stone's material");
/// The store of the saved color variants.
const VARIANTS_STORE: &str = "color_variants";

pub fn show_stone_tab(page: &Page) {
    page.show_inspector_tab(STONE);
    page.settle();
}

fn material(page: &Page) -> MaterialSelection {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.material.clone()
}

pub fn design(page: &Page) -> Design {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.clone()
}

pub fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

/// The first of sapphire's built-in variants whose two directions differ.
fn directional_variant() -> ColorVariant {
    let host = GemMaterial::by_name("Sapphire").expect("sapphire is built in");
    listed_variants(&host, &[])
        .into_iter()
        .find(|variant| {
            let rows = VariantTensorRows::from_tensor(&variant.absorption);
            rows.o_ray != rows.e_ray
        })
        .expect("sapphire has a variant with two colors")
}

/// A sapphire design with its own specific gravity and a two-color variant.
fn sapphire_with_variant() -> Design {
    let mut design = center_points_design(41.0);
    design.material = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        specific_gravity_override: Some(4.0),
        color_variant_override: Some(VariantChoice::from_variant(&directional_variant())),
        ..MaterialSelection::default()
    };
    design
}

/// The row after the design's own in the Material list, picked with the keyboard.
fn pick_next_material(page: &Page) -> String {
    let model = page.ui().global::<StoneModel>();
    let next = usize::try_from(model.get_material_index()).expect("a row") + 1;
    let name = model
        .get_material_options()
        .row_data(next)
        .expect("a material after it")
        .to_string();
    page.scroll_into_view("Material");
    page.click_control("Material");
    page.press("Down");
    page.press("Escape");
    name
}

/// One pick of the Material list commits the material, without the old material's
/// color, as one undo step. Fails when the pick is not connected, when it makes two steps, or
/// when the old variant survives.
#[test]
fn a_material_pick_is_one_step_and_drops_the_old_materials_color() {
    Browser::new().page(|page| {
        open(page, &file_text(&sapphire_with_variant()));
        show_stone_tab(page);
        let original = design_text(page);
        let effects = design(page).render_effects;
        assert_eq!(undo_steps(page), 0);

        let next = pick_next_material(page);
        assert_ne!(next, "Sapphire");
        let expected = MaterialSelection {
            name: Some(next),
            specific_gravity_override: Some(4.0),
            ..MaterialSelection::default()
        };
        assert_eq!(material(page), expected);
        assert_eq!(design(page).render_effects, effects);
        assert_eq!(undo_steps(page), 1);

        // The same row chosen again (a list reports that too) is no step.
        let model = page.ui().global::<StoneModel>();
        model.invoke_material_picked(model.get_material_index());
        page.settle();
        assert_eq!(material(page), expected);
        assert_eq!(undo_steps(page), 1);

        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

/// A pick of another material in the browser keeps no index, and "Custom RI..." changes nothing
/// until an index is typed.
#[test]
fn a_material_pick_in_the_browser_keeps_no_index() {
    Browser::new().page(|page| {
        let mut start = sapphire_with_variant();
        start.material.refractive_index_override = Some(1.8);
        open(page, &file_text(&start));
        show_stone_tab(page);

        let next = pick_next_material(page);
        let expected = MaterialSelection {
            name: Some(next),
            specific_gravity_override: Some(4.0),
            ..MaterialSelection::default()
        };
        assert_eq!(material(page), expected);
        assert_eq!(undo_steps(page), 1);

        let model = page.ui().global::<StoneModel>();
        let last = model.get_material_options().row_count() - 1;
        model.invoke_material_picked(i32::try_from(last).expect("a short list"));
        page.settle();
        assert_eq!(material(page), expected);
        assert_eq!(undo_steps(page), 1);
        assert!(model.get_custom_ri_pending());
    });
}

/// The RI override commits once on Enter, an unchanged value and a refused one commit
/// nothing. Fails when a second Enter adds a step or a bad value edits the design.
#[test]
fn an_accepted_ri_override_is_one_step_and_a_refused_one_none() {
    Browser::new().page(|page| {
        open(page, &file_text(&sapphire_with_variant()));
        show_stone_tab(page);
        page.ui()
            .global::<PreferencesModel>()
            .set_simple_mode(false);
        page.ui().global::<StoneModel>().set_ri_open(true);
        page.settle();
        let original = design_text(page);
        let before = material(page);

        page.scroll_into_view("Refractive Index Override");
        page.click_control("Refractive Index Override");
        page.type_text("0.5");
        page.press("Return");
        assert_eq!(design_text(page), original);
        assert_eq!(undo_steps(page), 0);
        assert!(page.toasts().iter().any(|toast| toast.kind == "error"));

        page.press("Ctrl+A");
        page.type_text("1.8");
        page.press("Return");
        let expected = MaterialSelection {
            refractive_index_override: Some(1.8),
            ..before
        };
        assert_eq!(material(page), expected, "the color stays with the species");
        assert_eq!(undo_steps(page), 1);

        page.press("Return");
        assert_eq!(undo_steps(page), 1, "the same value again");

        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

/// A split tile puts its own two-color variant on the stone, once. Fails when the
/// tile is not connected or picks its neighbor.
///
/// A tile is split when the color face up differs from the color across the crystal axis.
/// Sapphire has no such tile: its axis stands along the table normal, so face up shows the
/// color across the axis. Tourmaline's axis lies in the table plane, so face up mixes both.
#[test]
fn a_split_tile_puts_its_two_colors_on_the_design() {
    Browser::new().page(|page| {
        let mut start = plain_sapphire();
        start.material.name = Some("Tourmaline".to_owned());
        open(page, &file_text(&start));
        show_stone_tab(page);
        let original = design_text(page);

        let model = page.ui().global::<StoneModel>();
        let host = GemMaterial::by_name("Tourmaline").expect("tourmaline is built in");
        let variants = listed_variants(&host, &[]);
        // The second split variant tile, so that a pick of a neighbor is told apart.
        let (row, variant) = model
            .get_color_options()
            .iter()
            .enumerate()
            .filter(|&(row, _)| model.get_color_split().row_data(row) == Some(true))
            .filter_map(|(row, label)| {
                variants
                    .iter()
                    .find(|variant| variant.label == label.as_str())
                    .map(|variant| (row, variant))
            })
            .nth(1)
            .expect("tourmaline has two split variant tiles");
        assert_ne!(
            model.get_color_swatches().row_data(row),
            model.get_color_across().row_data(row),
            "the tile shows two colors"
        );

        page.scroll_into_view(&variant.label);
        page.click_control(&variant.label);
        let picked = material(page);
        assert_eq!(picked.name.as_deref(), Some("Tourmaline"));
        assert_eq!(
            picked.color_variant_override,
            Some(VariantChoice::from_variant(variant))
        );
        assert_eq!(usize::try_from(model.get_color_index()), Ok(row));
        assert_eq!(undo_steps(page), 1);

        page.click_control(&variant.label);
        assert_eq!(undo_steps(page), 1, "the same tile again");

        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

fn width(page: &Page) -> Option<f64> {
    design(page).girdle_diameter_mm
}

/// Replaces the width field's text with `text`.
pub fn type_width(page: &Page, text: &str) {
    page.scroll_into_view("Girdle Width in Millimeters");
    page.click_control("Girdle Width in Millimeters");
    page.press("Ctrl+A");
    if text.is_empty() {
        page.press("Backspace");
    } else {
        page.type_text(text);
    }
}

fn saw(page: &Page, event: &str) -> bool {
    page.lesson_events().iter().any(|seen| seen == event)
}

/// Leaving the width field commits the typed arithmetic once and reports the event;
/// Enter does too; a refused value reports nothing. Fails when focus loss is ignored, when a
/// second commit follows or when a failed or cleared width raises the event.
#[test]
fn the_girdle_width_commits_on_leaving_the_field_and_on_enter() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        show_stone_tab(page);
        assert_eq!(width(page), None);

        // Leaving the field alone commits.
        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        type_width(page, "6.5+0.25");
        assert_eq!(width(page), None, "nothing before the field is left");
        page.press("Tab");
        assert_eq!(width(page), Some(6.75));
        assert_eq!(undo_steps(page), 1);
        assert!(saw(page, STONE_WIDTH_SET));

        // Leaving it again commits nothing more and reports nothing.
        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        page.click_control("Girdle Width in Millimeters");
        page.press("Tab");
        assert_eq!(undo_steps(page), 1);
        assert!(!saw(page, STONE_WIDTH_SET));

        // A refused value changes and reports nothing, on Enter and on leaving.
        type_width(page, "abc");
        page.press("Return");
        page.press("Tab");
        assert_eq!(width(page), Some(6.75));
        assert_eq!(undo_steps(page), 1);
        assert!(!saw(page, STONE_WIDTH_SET));
        assert!(page.toasts().iter().any(|toast| toast.kind == "error"));

        // Enter commits.
        type_width(page, "7");
        page.press("Return");
        assert_eq!(width(page), Some(7.0));
        assert_eq!(undo_steps(page), 2);
        assert!(saw(page, STONE_WIDTH_SET));

        // Blank clears the width, which is not the lesson's "set a width".
        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        type_width(page, "");
        page.press("Return");
        assert_eq!(width(page), None);
        assert_eq!(undo_steps(page), 3);
        assert!(!saw(page, STONE_WIDTH_SET));

        page.click("Undo");
        assert_eq!(width(page), Some(7.0));
    });
}

/// A haze gesture left over from one design neither edits nor announces anything on
/// the next, and an Undo retires one too. Fails when the gesture is not bound to its design.
///
/// The haze moves and releases are the slider's own callbacks: a held pointer cannot also
/// switch designs.
#[test]
fn a_haze_gesture_stays_with_the_design_it_started_on() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        show_stone_tab(page);
        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        let stone = page.ui().global::<StoneModel>();
        let moved = |position: f32| {
            stone.invoke_haze_moved(position);
            page.settle();
        };
        let released = || {
            stone.invoke_haze_released();
            page.settle();
        };

        // A completed gesture on A: one step, one event.
        moved(0.2);
        moved(0.3);
        released();
        assert_eq!(undo_steps(page), 1);
        assert!(saw(page, STONE_HAZE_CHANGED));

        // A gesture on A that is never released there.
        moved(0.6);
        page.ui().global::<GuideModel>().set_open(false);
        let mut other = center_points_design(44.0);
        other.render_effects.girdle_frosted = true;
        page.open_design(&file_text(&other));
        page.click_control("Discard");
        page.wait_ms(300);
        page.workers().finish_solves();
        show_stone_tab(page);
        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        let second = design_text(page);

        moved(0.8);
        released();
        assert_eq!(design_text(page), second, "the late move and release");
        assert_eq!(undo_steps(page), 0);
        assert!(!saw(page, STONE_HAZE_CHANGED));

        // Undo in the middle of a gesture retires it.
        moved(0.4);
        assert_eq!(undo_steps(page), 1);
        page.press("Ctrl+Z");
        moved(0.7);
        released();
        assert_eq!(design_text(page), second);
        assert!(!saw(page, STONE_HAZE_CHANGED));

        // A fresh rounding gesture with the pointer on the new design.
        stone.set_edges_folded(false);
        page.settle();
        page.scroll_into_view("Clarity");
        page.click_id("TipSlider::tip-slider");
        assert!(design(page).render_effects.edge_rounding_radius > 0.0);
        assert_eq!(undo_steps(page), 1);
        assert!(saw(page, STONE_EDGE_ROUNDING_CHANGED));
        assert!(!saw(page, STONE_HAZE_CHANGED));
        page.click("Undo");
        assert_eq!(design_text(page), second);
    });
}

/// In the Clarity and Play-of-Color cards: an Undo in the middle of a slider gesture
/// retires it, so the rest of the drag edits nothing. Fails when the gesture is not bound to
/// the design it started on.
#[test]
fn an_undo_retires_the_clarity_and_structure_slider_gestures() {
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        show_stone_tab(page);

        let clarity = page.ui().global::<ClarityModel>();
        let preset = clarity
            .get_names()
            .row_data(0)
            .expect("sapphire has an inclusion preset");
        clarity.invoke_preset_chosen(preset);
        page.settle();
        let silked = design_text(page);
        assert_eq!(undo_steps(page), 1);
        clarity.invoke_density_moved(0.8);
        page.settle();
        assert_eq!(undo_steps(page), 2);
        page.press("Ctrl+Z");
        clarity.invoke_density_moved(0.9);
        page.settle();
        clarity.invoke_density_released();
        page.settle();
        assert_eq!(design_text(page), silked, "density");
        assert_eq!(undo_steps(page), 1);

        let structure = page.ui().global::<StructureCardModel>();
        structure.set_on(true);
        structure.invoke_structure_edited();
        page.settle();
        let flashing = design_text(page);
        assert_eq!(undo_steps(page), 2);
        structure.set_purity(0.13);
        structure.invoke_structure_moved();
        page.settle();
        assert_eq!(undo_steps(page), 3);
        page.press("Ctrl+Z");
        structure.set_purity(0.77);
        structure.invoke_structure_moved();
        page.settle();
        structure.invoke_structure_released();
        page.settle();
        assert_eq!(design_text(page), flashing, "play-of-color");
        assert_eq!(undo_steps(page), 2);
    });
}

/// Opens the Custom color editor of the open sapphire and lets its solve finish.
fn open_color_editor(page: &Page) {
    show_stone_tab(page);
    let custom = page
        .ui()
        .global::<StoneModel>()
        .get_color_options()
        .iter()
        .last()
        .expect("the Custom entry");
    page.scroll_into_view(&custom);
    page.click_control(&custom);
    // The color solves only: the render Workers would trace the picture over and over.
    page.workers().finish_solves();
    assert!(page.ui().global::<StoneModel>().get_lch_can_save_variant());
}

/// Saturation and brightness as the two sliders of the picker's square read them.
fn picked(page: &Page) -> (i32, i32) {
    let read = |label: &str| {
        page.value_of(label)
            .parse::<i32>()
            .expect("a whole number")
    };
    (read("Picker Saturation"), read("Picker Brightness"))
}

/// Fails when the square of the picker no longer follows the arrow keys or the pointer, or a
/// screen reader cannot read its two values.
#[test]
fn the_picker_square_can_be_moved_without_a_pointer() {
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        open_color_editor(page);
        page.scroll_into_view("Use picker...");
        page.click_control("Use picker...");
        page.scroll_into_view("Saturation and Brightness");

        page.click_id("ColorPicker::sv-focus");
        let (sat, val) = picked(page);
        page.press("Right");
        page.press("Down");
        assert_eq!(picked(page), ((sat + 5).min(100), (val - 5).max(0)));

        // A press a quarter in from the left and from the top.
        let (x, y, width, height) = page.rect_of_id("ColorPicker::sv-focus");
        page.click_at((width.mul_add(0.25, x), height.mul_add(0.25, y)));
        let (sat, val) = picked(page);
        assert!((sat - 25).abs() <= 1, "{sat}");
        assert!((val - 75).abs() <= 1, "{val}");
    });
}

/// "Save as Variant...", a name and Enter.
fn save_variant(page: &Page, name: &str) {
    page.scroll_into_view("Save as Variant...");
    page.click_control("Save as Variant...");
    page.click_control("Variant Name");
    page.type_text(name);
    page.press("Return");
}

/// A sapphire without a color override.
fn plain_sapphire() -> Design {
    let mut design = sapphire_with_variant();
    design.material.color_variant_override = None;
    design
}

fn said_not_put_on(page: &Page) -> bool {
    page.toasts()
        .iter()
        .any(|toast| toast.message.contains("not put on the design"))
}

/// Cancel in the color editor leaves the tiles as the design is, Apply lights Custom and
/// Undo lights the design's row again. Fails when a tile press writes the lit row.
#[test]
fn cancel_in_the_color_editor_leaves_the_tiles_as_the_design_is() {
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        // Tall enough for the whole tab: `has` does not see what is scrolled out of view.
        page.resize(1600, 3000);
        let original = design_text(page);
        let model = page.ui().global::<StoneModel>();
        let read = || {
            (
                model.get_color_index(),
                model.get_color_picker_open(),
                page.has("Choose Color..."),
                undo_steps(page),
            )
        };

        open_color_editor(page);
        assert_eq!(read(), (0, true, false, 0), "editor open");

        page.click_control("Cancel");
        assert_eq!(read(), (0, false, false, 0), "after Cancel");
        assert_eq!(design_text(page), original);

        open_color_editor(page);
        model.invoke_lch_edited(40.0, 30.0, 200.0);
        page.settle();
        page.workers().finish_solves();
        page.scroll_into_view("Apply Color");
        page.click_control("Apply Color");
        let custom = model.get_color_options().row_count() - 1;
        let custom = i32::try_from(custom).expect("a short list");
        assert_eq!(read(), (custom, false, true, 1), "after Apply Color");

        page.click("Undo");
        // The tab follows an Undo with its next poll, 100 ms of page time later.
        page.wait_ms(300);
        assert_eq!(read(), (0, false, false, 0), "after Undo");
    });
}

/// Control: an unchanged session puts the saved variant on the design once, is
/// settled and undoes to the design before it.
#[test]
fn a_saved_variant_goes_on_the_design_it_was_saved_from() {
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        let original = design_text(page);
        open_color_editor(page);
        page.storage()
            .hold(Hold::Commits(VARIANTS_STORE.to_owned()));
        save_variant(page, "Night");
        assert_eq!(design_text(page), original, "not before the store answers");
        page.storage().release_all();

        assert_eq!(page.storage().records(VARIANTS_STORE).len(), 1);
        assert_eq!(undo_steps(page), 1);
        assert_eq!(
            material(page)
                .color_variant_override
                .map(|choice| choice.label),
            Some("Night".to_owned())
        );
        page.scroll_into_view("Apply Color");
        page.click_control("Apply Color");
        assert_eq!(undo_steps(page), 1, "the editor shows what is stored");
        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

/// A design opened while the store is busy keeps its own material and pattern; the
/// variant is listed. Fails when the completion applies to whatever is open.
#[test]
fn a_late_save_leaves_another_design_alone() {
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        open_color_editor(page);
        page.storage()
            .hold(Hold::Commits(VARIANTS_STORE.to_owned()));
        save_variant(page, "Night");
        // The name field is gone with its Enter; the next shortcut needs a focused control.
        page.scroll_into_view("Girdle Width in Millimeters");
        page.click_control("Girdle Width in Millimeters");

        let mut other = plain_sapphire();
        // A design file takes a pattern only when every zone has a color.
        let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]));
        }
        other.material.color_pattern_override = Some(pattern);
        open(page, &file_text(&other));
        let replacement = design_text(page);
        page.storage().release_all();

        assert_eq!(page.storage().records(VARIANTS_STORE).len(), 1);
        assert_eq!(design_text(page), replacement);
        assert_eq!(undo_steps(page), 0);
        assert!(said_not_put_on(page));
    });
}

/// A draft changed or an editor reopened while the store is busy keeps the design as
/// it is. Fails when the completion does not look at the draft.
#[test]
fn a_late_save_leaves_a_newer_draft_alone() {
    for reopen in [false, true] {
        Browser::new().page(|page| {
            open(page, &file_text(&plain_sapphire()));
            let original = design_text(page);
            open_color_editor(page);
            page.storage()
                .hold(Hold::Commits(VARIANTS_STORE.to_owned()));
            save_variant(page, "Night");
            let stone = page.ui().global::<StoneModel>();
            if reopen {
                stone.invoke_lch_open();
            } else {
                stone.invoke_lch_edited(40.0, 30.0, 200.0);
            }
            page.settle();
            page.workers().finish_solves();
            page.storage().release_all();

            assert_eq!(page.storage().records(VARIANTS_STORE).len(), 1);
            assert_eq!(design_text(page), original, "reopened: {reopen}");
            assert!(said_not_put_on(page), "reopened: {reopen}");
        });
    }
}

/// Of two saves only the newer one goes on the design. Fails when the older
/// completion still applies.
#[test]
fn only_the_newest_save_goes_on_the_design() {
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        open_color_editor(page);
        page.storage()
            .hold(Hold::Commits(VARIANTS_STORE.to_owned()));
        save_variant(page, "One");
        save_variant(page, "Two");
        // Both commits land, in the order they were asked for.
        page.storage().release_all();

        assert_eq!(page.storage().records(VARIANTS_STORE).len(), 2);
        assert_eq!(undo_steps(page), 1);
        assert_eq!(
            material(page)
                .color_variant_override
                .map(|choice| choice.label),
            Some("Two".to_owned())
        );
    });
}

/// The material step leaves the Material list and its menu usable, a pick there is one
/// step and undoes; the step next to it keeps them locked. Fails when the step lacks the
/// design settings.
#[test]
fn the_material_lesson_step_leaves_the_material_controls_usable() {
    Browser::new().page(|page| {
        open(page, &file_text(&sapphire_with_variant()));
        show_stone_tab(page);
        let original = design_text(page);

        page.enter_lesson_step("viewing-live-render", "Render Settings");
        show_stone_tab(page);
        assert_eq!(page.control_enabled("Material"), Some(false));

        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        show_stone_tab(page);
        assert_eq!(page.control_enabled("Material"), Some(true));
        page.click_control("Material Menu");
        assert_eq!(page.control_enabled("RI Override"), Some(true));
        assert_eq!(page.control_enabled("New/Edit Material..."), Some(true));
        page.click_control("Material Menu");

        let next = pick_next_material(page);
        assert_eq!(material(page).name, Some(next));
        assert_eq!(undo_steps(page), 1);
        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}
