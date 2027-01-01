//! The index typed in the RI Override field: applied before a pick, another tab and every action
//! on the design, explained when it is no index.

use pleochroma_editor::material::with_typed_index;
use pleochroma_web::{
    PreferencesModel, StoneModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use super::{material, plain_sapphire, show_stone_tab, undo_steps};
use crate::designs::{design_text, file_text, open};

const INDEX_FIELD: &str = "Refractive Index Override";

/// The plain sapphire in the Advanced interface with `text` typed into the RI Override field
/// and not entered.
fn type_index(page: &Page, text: &str) {
    open(page, &file_text(&plain_sapphire()));
    show_stone_tab(page);
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(false);
    page.ui().global::<StoneModel>().set_ri_open(true);
    page.settle();
    page.scroll_into_view(INDEX_FIELD);
    page.click_control(INDEX_FIELD);
    page.type_text(text);
    assert_eq!(undo_steps(page), 0, "nothing before the text is applied");
}

/// Picks the row after the design's own through the Material list's callback.
fn invoke_next_material(page: &Page) {
    let model = page.ui().global::<StoneModel>();
    model.invoke_material_picked(model.get_material_index() + 1);
    page.settle();
}

fn index(page: &Page) -> Option<f64> {
    material(page).refractive_index_override
}

/// How many error messages the page showed.
fn errors(page: &Page) -> usize {
    page.toasts()
        .iter()
        .filter(|toast| toast.kind == "error")
        .count()
}

/// Fails when a typed index is overwritten by a color tile or a material pick instead of
/// being applied before it.
#[test]
fn a_typed_index_is_applied_before_a_pick() {
    Browser::new().page(|page| {
        type_index(page, "1.9");
        let tile = page
            .ui()
            .global::<StoneModel>()
            .get_color_options()
            .row_data(1)
            .expect("a second tile");
        page.scroll_into_view(&tile);
        page.click_control(&tile);
        assert_eq!(undo_steps(page), 2);
        assert!(material(page).color_variant_override.is_some());
        page.click("Undo");
        assert_eq!(index(page), Some(1.9));
        assert_eq!(material(page).color_variant_override, None);
    });
    Browser::new().page(|page| {
        type_index(page, "1.9");
        invoke_next_material(page);
        assert_eq!(undo_steps(page), 2);
        assert_ne!(material(page).name.as_deref(), Some("Sapphire"));
        assert_eq!(index(page), None);
    });
}

/// Fails when another tab, F5 or a save leaves a typed index waiting in the field.
#[test]
fn a_typed_index_is_applied_before_the_design_is_left_solved_or_saved() {
    Browser::new().page(|page| {
        type_index(page, "1.9");
        page.show_inspector_tab(0);
        assert_eq!((undo_steps(page), index(page)), (1, Some(1.9)));
    });
    Browser::new().page(|page| {
        type_index(page, "1.9");
        page.press("F5");
        assert_eq!((undo_steps(page), index(page)), (1, Some(1.9)));
    });
    Browser::new().page(|page| {
        type_index(page, "1.9");
        page.press("Ctrl+Shift+S");
        page.workers().finish_solves();
        assert_eq!((undo_steps(page), index(page)), (1, Some(1.9)));
        let file = page.downloads().pop().expect("the .asc is downloaded");
        let text = String::from_utf8(file.bytes).expect("text");
        let written = text
            .lines()
            .find_map(|line| line.strip_prefix("I "))
            .and_then(|value| value.trim().parse::<f64>().ok())
            .expect("an I line");
        assert!((written - 1.9).abs() < 1e-6, "{written}");
    });
}

/// Fails when a text that is no index is dropped, or a pick or a save goes ahead over it.
#[test]
fn a_refused_index_stops_the_pick() {
    Browser::new().page(|page| {
        type_index(page, "abc");
        let original = design_text(page);
        let refusal = with_typed_index(&material(page), "abc").expect_err("no number");

        invoke_next_material(page);
        assert_eq!(design_text(page), original);
        assert_eq!(page.control_value("Material"), "Sapphire");
        assert_eq!(page.value_of(INDEX_FIELD), "abc");
        assert_eq!(page.description_of(INDEX_FIELD), refusal);
        assert_eq!(errors(page), 1);

        page.press("Ctrl+S");
        page.workers().finish_solves();
        assert!(page.downloads().is_empty(), "no save over a refused text");

        page.show_inspector_tab(0);
        show_stone_tab(page);
        assert_eq!(page.value_of(INDEX_FIELD), "abc");
        assert_eq!(page.description_of(INDEX_FIELD), refusal);

        page.scroll_into_view(INDEX_FIELD);
        page.click_control(INDEX_FIELD);
        page.press("Ctrl+A");
        page.type_text("1.8");
        page.press("Return");
        assert_eq!((undo_steps(page), index(page)), (1, Some(1.8)));
        assert_ne!(page.description_of(INDEX_FIELD), refusal);
    });
}

/// Fails when an index that is not applied raises the note of the Simple interface.
#[test]
fn an_index_that_is_not_applied_raises_no_note() {
    const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
    Browser::new().page(|page| {
        open(page, &file_text(&plain_sapphire()));
        show_stone_tab(page);
        let model = page.ui().global::<StoneModel>();
        model.invoke_ri_typed("1.76".into());
        page.settle();
        assert_eq!(page.count(NOTE), 0);
        model.invoke_ri_accepted();
        page.settle();
        assert_eq!(page.count(NOTE), 1);
    });
}
