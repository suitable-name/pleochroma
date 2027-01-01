//! "Custom RI..." in the Material list: a question that a typed index answers.

use pleochroma_web::{
    MaterialEditorModel, MaterialReferenceModel, PreferencesModel, StoneModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use super::{material, plain_sapphire, show_stone_tab, type_width, undo_steps};
use crate::{
    designs::{design_text, file_text, open},
    material_editor::open_editor,
};

const FIELD: &str = "Refractive Index Override";
const CUSTOM: &str = "Custom RI...";

/// Picks the last row of the Material list through its callback.
fn pick_custom(page: &Page) {
    let stone = page.ui().global::<StoneModel>();
    let last = stone.get_material_options().row_count() - 1;
    stone.invoke_material_picked(i32::try_from(last).expect("a short list"));
    page.settle();
}

/// The tab of a sapphire whose question ended without an answer.
fn assert_sapphire(page: &Page, simple: bool, original: &str, steps: usize) {
    assert_eq!(design_text(page), original);
    assert_eq!(undo_steps(page), steps);
    // The captions over the list carry the same word, as on the desktop.
    assert_eq!(page.control_value("Material"), "Sapphire");
    if simple {
        assert!(!page.has(FIELD));
    }
}

/// The pick asks and changes nothing; the typed index changes material and index in one step;
/// Escape, the material's own row and an Undo end the question. A pick that clears the
/// material fails at once.
#[test]
fn custom_ri_asks_for_the_index_in_both_interfaces() {
    for simple in [true, false] {
        Browser::new().page(|page| {
            open(page, &file_text(&plain_sapphire()));
            // Tall enough for the whole tab: `has` does not see what is scrolled out of view.
            page.resize(1600, 3000);
            page.ui()
                .global::<PreferencesModel>()
                .set_simple_mode(simple);
            show_stone_tab(page);
            let stone = page.ui().global::<StoneModel>();
            let own_row = stone.get_material_index();
            let original = design_text(page);

            // The material editor opens on the design's material, with or without a question.
            let editor = page.ui().global::<MaterialEditorModel>();
            open_editor(page);
            let sapphire_form = editor.get_name_text();
            editor.set_open(false);
            page.settle();
            pick_custom(page);
            open_editor(page);
            assert_eq!(editor.get_name_text(), sapphire_form);
            editor.set_open(false);
            page.settle();
            stone.invoke_material_picked(own_row);
            page.settle();

            pick_custom(page);
            assert_sapphire_pending(page, &original);
            page.type_text("1.66");
            page.press("Return");
            assert_eq!(material(page).name, None);
            assert_eq!(material(page).refractive_index_override, Some(1.66));
            assert_eq!(stone.get_material_name(), "Custom RI");
            assert_eq!(page.control_value("Material"), CUSTOM);
            assert_eq!(undo_steps(page), 1);

            // The reference opens its table, not the page of a material.
            page.click_control("Material Menu");
            page.click_control("Material Reference...");
            let reference = page.ui().global::<MaterialReferenceModel>();
            assert!(reference.get_is_open());
            assert_eq!(reference.get_detail_name(), "");
            reference.set_is_open(false);
            page.settle();

            page.click("Undo");
            // The tab follows an Undo with its next poll, 100 ms of page time later.
            page.wait_ms(300);
            assert_sapphire(page, simple, &original, 0);
            assert_eq!(stone.get_material_name(), "Sapphire");

            pick_custom(page);
            page.press("Escape");
            page.settle();
            assert_sapphire(page, simple, &original, 0);

            pick_custom(page);
            stone.invoke_material_picked(own_row);
            page.settle();
            assert_sapphire(page, simple, &original, 0);

            type_width(page, "7");
            page.press("Return");
            pick_custom(page);
            page.click("Undo");
            page.wait_ms(300);
            assert_sapphire(page, simple, &original, 0);
        });
    }
}

/// The screen while the question is open: nothing changed, the list asks and the blank field
/// has the keyboard.
fn assert_sapphire_pending(page: &Page, original: &str) {
    let stone = page.ui().global::<StoneModel>();
    assert_eq!(design_text(page), original);
    assert_eq!(undo_steps(page), 0);
    assert_eq!(page.control_value("Material"), CUSTOM);
    assert_eq!(stone.get_material_name(), "Sapphire");
    assert_eq!(page.focused_label().as_deref(), Some(FIELD));
    assert_eq!(stone.get_ri_text(), "");
}
