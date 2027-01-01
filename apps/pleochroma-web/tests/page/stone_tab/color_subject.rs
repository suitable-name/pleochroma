//! The color editor belongs to the stone it was opened for.

use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::lch_color::MATERIAL_CHANGED;
use pleochroma_web::{
    StoneModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use super::{
    VARIANTS_STORE, open_color_editor, plain_sapphire, save_variant, show_stone_tab, undo_steps,
};
use crate::designs::{center_points_design, design_text, file_text, open};

/// Opens the color editor of a sapphire and lets a tuned row solve.
fn tuned_sapphire(page: &Page) {
    open(page, &file_text(&plain_sapphire()));
    page.resize(1600, 3000);
    open_color_editor(page);
    page.ui()
        .global::<StoneModel>()
        .invoke_lch_edited(40.0, 30.0, 200.0);
    page.settle();
    page.workers().finish_solves();
}

/// Another design, opened from a file or made new, closes the editor and keeps its own color.
/// An editor that stays open over it fails.
#[test]
fn another_design_closes_the_color_editor() {
    for from_file in [true, false] {
        Browser::new().page(|page| {
            tuned_sapphire(page);
            let stone = page.ui().global::<StoneModel>();
            assert!(stone.get_color_picker_open());
            if from_file {
                let mut diamond = center_points_design(41.0);
                diamond.material = MaterialSelection {
                    name: Some("Diamond".to_owned()),
                    ..MaterialSelection::default()
                };
                open(page, &file_text(&diamond));
            } else {
                page.open_template("Empty");
                // The tab follows another design with its next poll, 100 ms of page time later.
                page.wait_ms(300);
            }
            let replacement = design_text(page);
            show_stone_tab(page);
            assert!(!stone.get_color_picker_open(), "from a file: {from_file}");
            assert_eq!(design_text(page), replacement);
            assert_eq!(undo_steps(page), 0);
        });
    }
}

/// A color matched for sapphire is refused on ruby, by Apply Color and by the save, and the
/// editor stays with its rows. A press that stores the sapphire's color fails.
#[test]
fn a_color_of_the_old_material_is_refused() {
    Browser::new().page(|page| {
        tuned_sapphire(page);
        let stone = page.ui().global::<StoneModel>();
        let ruby = stone
            .get_material_options()
            .iter()
            .position(|option| option == "Ruby")
            .expect("ruby is built in");
        stone.invoke_material_picked(i32::try_from(ruby).expect("a row"));
        page.settle();
        let before = design_text(page);
        let said = || page.toasts().last().map(|toast| toast.message.clone());

        page.scroll_into_view("Apply Color");
        page.click_control("Apply Color");
        assert_eq!(said().as_deref(), Some(MATERIAL_CHANGED));
        assert_eq!(design_text(page), before);
        assert!(stone.get_color_picker_open());

        save_variant(page, "Night");
        page.settle();
        assert_eq!(said().as_deref(), Some(MATERIAL_CHANGED));
        assert_eq!(design_text(page), before);
        assert_eq!(page.storage().records(VARIANTS_STORE).len(), 0);
    });
}
