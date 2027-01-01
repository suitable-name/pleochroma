//! An accepted pattern color in the open dialog.

use super::{ruby_mode, json_of};
use crate::{
    MainWindow, PhysicscolorModel,
    gui::optics::{
        custom_materials::merge_pattern_color, dialog_color::DialogColor,
        draft_session::DraftSession, physics_state::PhysicsState, physics_ui::SharedState,
    },
};
use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut_core::material::absorption_bands_to_json;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_editor::form::CUSTOM_KEEP_COLOR_INDEX;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

fn opened() -> DialogColor {
    DialogColor {
        bands: Some(vec![[500.0, 40.0, 0.25]]),
        triple: Some([0.1, 0.2, 0.3]),
        rays: None,
    }
}

#[test]
fn the_dialog_says_when_it_keeps_the_cutters_color() {
    on_ui_thread(|| {
        let cat = ChromophoreCatalogue::global();
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let model = ui.global::<PhysicscolorModel>();
        let json = absorption_bands_to_json(&[[500.0, 40.0, 0.5]]).expect("bands serialize");
        let state: SharedState = Arc::new(Mutex::new(PhysicsState::open(
            &json_of(&ruby_mode()),
            [0.0; 3],
            "Ruby",
            6.0,
            cat,
            0,
        )));
        let drafts = DraftSession::default();
        drafts.open_with_color(opened(), None);
        drafts.remember_physics(&state);

        merge_pattern_color(&ui, &drafts, &json);
        assert_eq!(model.get_fantasy_serial(), 1);
        assert_eq!(model.get_fantasy_idx(), CUSTOM_KEEP_COLOR_INDEX);
        assert!(!model.get_active());
        assert_eq!(ui.get_toast_message(), "");

        drafts.open_with_color(opened(), None);
        assert!(state.lock().unwrap().add_item("Fe", cat));
        merge_pattern_color(&ui, &drafts, &json);
        assert_eq!(model.get_fantasy_serial(), 1);
        assert!(model.get_dirty());
        assert_eq!(
            ui.get_toast_message(),
            "The color you changed in the Material Editor is kept. The base color of the \
             pattern was not taken over."
        );

        let alone = DraftSession::default();
        alone.open_with_color(opened(), None);
        merge_pattern_color(&ui, &alone, &json);
        assert_eq!(model.get_fantasy_serial(), 2);
    });
}
