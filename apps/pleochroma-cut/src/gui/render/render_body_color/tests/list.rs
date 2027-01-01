//! Where the control's list of saved colors comes from, and when the control is asked for.

use std::cell::Cell;

use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{Model, SharedString};

use super::*;
use crate::EditorModel;

/// Counts how often the window asks for the color control from here on.
fn counted_refreshes(ui: &MainWindow) -> Rc<Cell<u32>> {
    let asked = Rc::new(Cell::new(0_u32));
    let counter = Rc::clone(&asked);
    ui.global::<ViewportModel>()
        .on_render_color_refresh(move || counter.set(counter.get() + 1));
    pump(0);
    asked.set(0);
    asked
}

/// The requests of the turn that ends now.
fn taken(asked: &Cell<u32>) -> u32 {
    pump(0);
    asked.replace(0)
}

#[test]
fn one_design_change_asks_for_the_colors_once() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let asked = counted_refreshes(&ui);
        let editor = ui.global::<EditorModel>();
        let viewport = ui.global::<ViewportModel>();

        viewport.set_view_owner(1);
        editor.set_stone_width_pulse(1);
        editor.set_design_material_is_physics(true);
        editor.set_design_material_is_zoned(true);
        viewport.set_view_material_name("Ruby".into());
        editor.set_body_color_readout("Probe".into());
        assert_eq!(taken(&asked), 1, "six parts in one turn");

        viewport.set_view_owner(2);
        assert_eq!(taken(&asked), 1, "the owner");
        editor.set_stone_width_pulse(2);
        assert_eq!(taken(&asked), 1, "the width");
        viewport.set_view_material_name("Topaz".into());
        assert_eq!(viewport.get_traced_material_name(), "Topaz");
        assert_eq!(taken(&asked), 1, "the material");
        editor.set_design_material_is_physics(false);
        assert_eq!(taken(&asked), 1, "the physics flag");
        editor.set_design_material_is_zoned(false);
        assert_eq!(taken(&asked), 1, "the zoned flag");
        editor.set_body_color_readout("Other".into());
        assert_eq!(taken(&asked), 1, "the readout");

        viewport.set_view_owner(2);
        editor.set_stone_width_pulse(2);
        viewport.set_view_material_name("Topaz".into());
        editor.set_design_material_is_physics(false);
        editor.set_design_material_is_zoned(false);
        editor.set_body_color_readout("Other".into());
        assert_eq!(taken(&asked), 0, "the present values again");
        editor.set_form_reset_pulse(9);
        assert_eq!(taken(&asked), 0, "a form reset");
        editor.set_design_opened_pulse(9);
        assert_eq!(taken(&asked), 0, "another design is announced by Rust");
    });
}

#[test]
fn two_different_states_never_have_the_same_key() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let asked = counted_refreshes(&ui);
        let editor = ui.global::<EditorModel>();
        let viewport = ui.global::<ViewportModel>();

        viewport.set_view_owner(1);
        editor.set_stone_width_pulse(12);
        taken(&asked);
        viewport.set_view_owner(11);
        editor.set_stone_width_pulse(2);
        assert_eq!(taken(&asked), 1, "owner and width");

        editor.set_design_material_is_physics(true);
        editor.set_design_material_is_zoned(false);
        taken(&asked);
        editor.set_design_material_is_physics(false);
        editor.set_design_material_is_zoned(true);
        assert_eq!(taken(&asked), 1, "the two flags exchanged");

        viewport.set_view_material_name("A".into());
        editor.set_body_color_readout(SharedString::new());
        taken(&asked);
        viewport.set_view_material_name(SharedString::new());
        editor.set_body_color_readout("A".into());
        assert_eq!(taken(&asked), 1, "material and readout");
    });
}

#[test]
fn a_refresh_asks_for_the_list_once_and_shows_it() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let asked = Rc::new(Cell::new(0_u32));
        let counter = Rc::clone(&asked);
        // The first look finds nothing read yet; the list has landed by the second.
        let port = DesignColorPort {
            current: Box::new(|| Some(MaterialSelection::none())),
            apply: Box::new(|_| Ok(())),
            saved_variants: Box::new(move |_| {
                counter.set(counter.get() + 1);
                if counter.get() == 1 {
                    Vec::new()
                } else {
                    vec![saved_variant()]
                }
            }),
        };
        let ctx = Arc::new(Mutex::new(RenderContext {
            material_name: "Sapphire".to_owned(),
            follows: unlinked(),
            ..Default::default()
        }));
        let lists_mine = || {
            ui.global::<ViewportModel>()
                .get_render_color_row_labels()
                .iter()
                .any(|label| label.as_str() == "Mine")
        };

        refresh(&ui, &ctx, &port);
        assert_eq!(asked.get(), 1);
        assert!(!lists_mine());

        refresh(&ui, &ctx, &port);
        assert_eq!(asked.get(), 2);
        assert!(lists_mine());

        RenderContext::lock(&ctx).material_name = "No Such Stone".to_owned();
        refresh(&ui, &ctx, &port);
        assert_eq!(asked.get(), 2, "an unknown material has no list to ask for");
    });
}
